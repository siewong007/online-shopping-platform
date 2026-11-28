use crate::models::{AppliedOffer, Order, OrderFulfillmentHistory, OrderItem};
use anyhow::Result;
use sqlx::{PgConnection, PgPool};
use std::collections::HashMap;

type OrderRow = (
    i32,
    String,
    String,
    String,
    i32,
    i32,
    i32,
    i32,
    i32,
    String,
    String,
    String,
    String,
);

pub async fn fetch_orders(
    pool: &PgPool,
    limit: i64,
    before: Option<i32>,
    q: Option<&str>,
) -> Result<Vec<Order>> {
    let mut builder = sqlx::QueryBuilder::new(
        "SELECT \
            orders.id, \
            orders.customer_name, \
            orders.customer_email, \
            orders.customer_phone, \
            orders.subtotal_cents, \
            COALESCE(meta.discount_cents, 0) AS discount_cents, \
            COALESCE(meta.tax_cents, 0) AS tax_cents, \
            COALESCE(meta.shipping_cents, 0) AS shipping_cents, \
            COALESCE(meta.total_cents, orders.subtotal_cents) AS total_cents, \
            orders.fulfillment_status, \
            orders.fulfillment_method, \
            COALESCE(meta.channel, 'web') AS channel, \
            orders.created_at::text \
         FROM orders \
         LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id \
         WHERE TRUE",
    );

    if let Some(before_id) = before {
        builder.push(" AND orders.id < ");
        builder.push_bind(before_id);
    }

    if let Some(pattern) = crate::db::ilike_pattern(q) {
        let stripped_pattern = q
            .map(str::trim)
            .and_then(|raw| raw.strip_prefix('#'))
            .and_then(|rest| crate::db::ilike_pattern(Some(rest)));
        builder.push(" AND (orders.id::text ILIKE ");
        builder.push_bind(stripped_pattern.unwrap_or_else(|| pattern.clone()));
        builder.push(" ESCAPE '\\' OR orders.customer_name ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR orders.customer_email ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR orders.customer_phone ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(
            " ESCAPE '\\' OR EXISTS (SELECT 1 FROM order_items oi WHERE oi.order_id = orders.id AND oi.product_name ILIKE ",
        );
        builder.push_bind(pattern);
        builder.push(" ESCAPE '\\'))");
    }

    builder.push(" ORDER BY orders.id DESC LIMIT ");
    builder.push_bind(limit);

    let orders = builder.build_query_as::<OrderRow>().fetch_all(pool).await?;

    let order_ids = orders.iter().map(|(id, ..)| *id).collect::<Vec<_>>();
    let (item_rows, mut histories_by_order, mut offers_by_order) = if order_ids.is_empty() {
        (Vec::new(), HashMap::new(), HashMap::new())
    } else {
        let items_fut = async {
            sqlx::query_as::<_, (i32, i32, String, i32, i32)>(
                r#"
                SELECT order_id, product_id, product_name, unit_price_cents, quantity
                FROM order_items
                WHERE order_id = ANY($1)
                ORDER BY order_id, id
                "#,
            )
            .bind(order_ids.as_slice())
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)
        };
        tokio::try_join!(
            items_fut,
            fetch_fulfillment_histories_for_orders(pool, &order_ids),
            fetch_applied_offers_for_orders(pool, &order_ids),
        )?
    };

    let mut items_by_order: HashMap<i32, Vec<OrderItem>> = HashMap::new();
    for (order_id, product_id, product_name, unit_price_cents, quantity) in item_rows {
        items_by_order.entry(order_id).or_default().push(OrderItem {
            product_id,
            product_name,
            unit_price_cents,
            quantity,
        });
    }

    Ok(orders
        .into_iter()
        .map(
            |(
                id,
                customer_name,
                customer_email,
                customer_phone,
                subtotal_cents,
                discount_cents,
                tax_cents,
                shipping_cents,
                total_cents,
                fulfillment_status,
                fulfillment_method,
                channel,
                created_at,
            )| Order {
                id,
                customer_name,
                customer_email,
                customer_phone,
                subtotal_cents,
                discount_cents,
                tax_cents,
                shipping_cents,
                total_cents,
                fulfillment_status,
                fulfillment_method,
                channel,
                created_at,
                items: items_by_order.remove(&id).unwrap_or_default(),
                fulfillment_history: histories_by_order.remove(&id).unwrap_or_default(),
                applied_offers: offers_by_order.remove(&id).unwrap_or_default(),
            },
        )
        .collect())
}

async fn fetch_fulfillment_histories_for_orders_conn(
    conn: &mut PgConnection,
    order_ids: &[i32],
) -> Result<HashMap<i32, Vec<OrderFulfillmentHistory>>> {
    if order_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let rows = sqlx::query_as::<_, OrderFulfillmentHistory>(
        r#"
        SELECT
            id,
            order_id,
            from_status,
            to_status,
            note,
            changed_by,
            happened_at::text AS happened_at
        FROM order_fulfillment_history
        WHERE order_id = ANY($1)
        ORDER BY order_id, happened_at, id
        "#,
    )
    .bind(order_ids)
    .fetch_all(&mut *conn)
    .await?;

    let mut histories_by_order: HashMap<i32, Vec<OrderFulfillmentHistory>> = HashMap::new();
    for row in rows {
        histories_by_order
            .entry(row.order_id)
            .or_default()
            .push(row);
    }

    Ok(histories_by_order)
}

async fn fetch_fulfillment_histories_for_orders(
    pool: &PgPool,
    order_ids: &[i32],
) -> Result<HashMap<i32, Vec<OrderFulfillmentHistory>>> {
    let mut conn = pool.acquire().await?;
    fetch_fulfillment_histories_for_orders_conn(&mut conn, order_ids).await
}

async fn fetch_applied_offers_for_orders_conn(
    conn: &mut PgConnection,
    order_ids: &[i32],
) -> Result<HashMap<i32, Vec<AppliedOffer>>> {
    if order_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let rows = sqlx::query_as::<_, (i32, Option<i32>, Option<i32>, i32, String, Option<String>)>(
        r#"
        SELECT
            order_id,
            promotion_id,
            voucher_id,
            discount_snapshot_cents,
            label_snapshot,
            code_snapshot
        FROM order_offer_redemptions
        WHERE order_id = ANY($1)
        ORDER BY order_id, id
        "#,
    )
    .bind(order_ids)
    .fetch_all(&mut *conn)
    .await?;

    let mut offers_by_order: HashMap<i32, Vec<AppliedOffer>> = HashMap::new();
    for (order_id, promotion_id, voucher_id, discount_cents, label, code) in rows {
        offers_by_order
            .entry(order_id)
            .or_default()
            .push(AppliedOffer {
                promotion_id,
                voucher_id,
                discount_cents,
                label,
                code,
            });
    }

    Ok(offers_by_order)
}

async fn fetch_applied_offers_for_orders(
    pool: &PgPool,
    order_ids: &[i32],
) -> Result<HashMap<i32, Vec<AppliedOffer>>> {
    let mut conn = pool.acquire().await?;
    fetch_applied_offers_for_orders_conn(&mut conn, order_ids).await
}

pub(crate) async fn fetch_order_by_id_conn(
    conn: &mut PgConnection,
    order_id: i32,
) -> Result<Option<Order>> {
    let order = sqlx::query_as::<_, OrderRow>(
        r#"
        SELECT
            orders.id,
            orders.customer_name,
            orders.customer_email,
            orders.customer_phone,
            orders.subtotal_cents,
            COALESCE(meta.discount_cents, 0) AS discount_cents,
            COALESCE(meta.tax_cents, 0) AS tax_cents,
            COALESCE(meta.shipping_cents, 0) AS shipping_cents,
            COALESCE(meta.total_cents, orders.subtotal_cents) AS total_cents,
            orders.fulfillment_status,
            orders.fulfillment_method,
            COALESCE(meta.channel, 'web') AS channel,
            orders.created_at::text
        FROM orders
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE orders.id = $1
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *conn)
    .await?;

    let Some((
        id,
        customer_name,
        customer_email,
        customer_phone,
        subtotal_cents,
        discount_cents,
        tax_cents,
        shipping_cents,
        total_cents,
        fulfillment_status,
        fulfillment_method,
        channel,
        created_at,
    )) = order
    else {
        return Ok(None);
    };

    let items = sqlx::query_as::<_, (i32, String, i32, i32)>(
        r#"
        SELECT product_id, product_name, unit_price_cents, quantity
        FROM order_items
        WHERE order_id = $1
        ORDER BY id
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut *conn)
    .await?;

    Ok(Some(Order {
        id,
        customer_name,
        customer_email,
        customer_phone,
        subtotal_cents,
        discount_cents,
        tax_cents,
        shipping_cents,
        total_cents,
        fulfillment_status,
        fulfillment_method,
        channel,
        created_at,
        items: items
            .into_iter()
            .map(
                |(product_id, product_name, unit_price_cents, quantity)| OrderItem {
                    product_id,
                    product_name,
                    unit_price_cents,
                    quantity,
                },
            )
            .collect(),
        fulfillment_history: fetch_fulfillment_histories_for_orders_conn(&mut *conn, &[order_id])
            .await?
            .remove(&order_id)
            .unwrap_or_default(),
        applied_offers: fetch_applied_offers_for_orders_conn(&mut *conn, &[order_id])
            .await?
            .remove(&order_id)
            .unwrap_or_default(),
    }))
}

pub async fn fetch_order_by_id(pool: &PgPool, order_id: i32) -> Result<Option<Order>> {
    let mut conn = pool.acquire().await?;
    fetch_order_by_id_conn(&mut conn, order_id).await
}
