use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Result, bail};
use sqlx::{PgConnection, PgPool};

use crate::models::{
    CreateOrderReturnInput, InspectOrderReturnInput, InspectOrderReturnItemInput,
    OrderReturnItemRecord, OrderReturnRecord,
};
use crate::security::contains_control_chars;

#[derive(sqlx::FromRow)]
struct OrderReturnHeaderRow {
    id: i32,
    order_id: i32,
    customer_name: String,
    customer_email: String,
    order_fulfillment_status: String,
    status: String,
    reason: String,
    inspection_note: String,
    idempotency_key: String,
    created_by: String,
    inspected_by: String,
    inspected_at: Option<String>,
    restocked_at: Option<String>,
    created_at: String,
    updated_at: String,
}

async fn hydrate_return_records(
    conn: &mut PgConnection,
    headers: Vec<OrderReturnHeaderRow>,
) -> Result<Vec<OrderReturnRecord>> {
    if headers.is_empty() {
        return Ok(Vec::new());
    }

    let return_ids: Vec<i32> = headers.iter().map(|row| row.id).collect();
    let items = sqlx::query_as::<_, OrderReturnItemRecord>(
        r#"
        SELECT
            id,
            return_id,
            product_id,
            product_name,
            ordered_quantity,
            requested_quantity,
            received_quantity,
            accepted_quantity,
            rejected_quantity,
            condition_note,
            restocked_at::text AS restocked_at
        FROM order_return_items
        WHERE return_id = ANY($1)
        ORDER BY return_id ASC, product_id ASC
        "#,
    )
    .bind(&return_ids)
    .fetch_all(&mut *conn)
    .await?;

    let mut items_by_return: HashMap<i32, Vec<OrderReturnItemRecord>> = HashMap::new();
    for item in items {
        items_by_return
            .entry(item.return_id)
            .or_default()
            .push(item);
    }

    Ok(headers
        .into_iter()
        .map(|row| OrderReturnRecord {
            id: row.id,
            order_id: row.order_id,
            customer_name: row.customer_name,
            customer_email: row.customer_email,
            order_fulfillment_status: row.order_fulfillment_status,
            status: row.status,
            reason: row.reason,
            inspection_note: row.inspection_note,
            idempotency_key: row.idempotency_key,
            created_by: row.created_by,
            inspected_by: row.inspected_by,
            inspected_at: row.inspected_at,
            restocked_at: row.restocked_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
            items: items_by_return.remove(&row.id).unwrap_or_default(),
        })
        .collect())
}

async fn fetch_order_return_by_id_conn(
    conn: &mut PgConnection,
    return_id: i32,
) -> Result<OrderReturnRecord> {
    let headers = sqlx::query_as::<_, OrderReturnHeaderRow>(
        r#"
        SELECT
            r.id,
            r.order_id,
            o.customer_name,
            o.customer_email,
            o.fulfillment_status AS order_fulfillment_status,
            r.status,
            r.reason,
            r.inspection_note,
            r.idempotency_key,
            r.created_by,
            r.inspected_by,
            r.inspected_at::text AS inspected_at,
            r.restocked_at::text AS restocked_at,
            r.created_at::text AS created_at,
            r.updated_at::text AS updated_at
        FROM order_returns r
        JOIN orders o ON o.id = r.order_id
        WHERE r.id = $1
        "#,
    )
    .bind(return_id)
    .fetch_all(&mut *conn)
    .await?;

    hydrate_return_records(conn, headers)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("Return {return_id} does not exist."))
}

pub async fn list_order_returns(
    pool: &PgPool,
    order_id: Option<i32>,
    status_filter: Option<&str>,
) -> Result<Vec<OrderReturnRecord>> {
    let status = status_filter
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "all".to_string());

    if !matches!(
        status.as_str(),
        "all" | "requested" | "inspected" | "closed"
    ) {
        bail!("Unknown return status filter '{status}'.");
    }

    let mut conn = pool.acquire().await?;
    let headers = sqlx::query_as::<_, OrderReturnHeaderRow>(
        r#"
        SELECT
            r.id,
            r.order_id,
            o.customer_name,
            o.customer_email,
            o.fulfillment_status AS order_fulfillment_status,
            r.status,
            r.reason,
            r.inspection_note,
            r.idempotency_key,
            r.created_by,
            r.inspected_by,
            r.inspected_at::text AS inspected_at,
            r.restocked_at::text AS restocked_at,
            r.created_at::text AS created_at,
            r.updated_at::text AS updated_at
        FROM order_returns r
        JOIN orders o ON o.id = r.order_id
        WHERE ($1::int IS NULL OR r.order_id = $1)
          AND ($2 = 'all' OR r.status = $2)
        ORDER BY (r.status = 'requested') DESC, r.id DESC
        LIMIT 200
        "#,
    )
    .bind(order_id)
    .bind(&status)
    .fetch_all(&mut *conn)
    .await?;

    hydrate_return_records(&mut conn, headers).await
}

pub async fn create_order_return(
    pool: &PgPool,
    order_id: i32,
    input: &CreateOrderReturnInput,
    created_by: &str,
) -> Result<(OrderReturnRecord, bool)> {
    let reason = input.reason.trim();
    if reason.is_empty() || reason.len() > 500 || contains_control_chars(reason) {
        bail!("Return reason is required and must be 500 printable characters or fewer.");
    }
    if input.items.is_empty() {
        bail!("Select at least one order item to return.");
    }

    let idempotency_key = match input
        .idempotency_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(key) => {
            if key.len() > 128 || contains_control_chars(key) {
                bail!("Return idempotency key must be 128 printable characters or fewer.");
            }
            key.to_string()
        }
        None => format!("ret-{order_id}-{}", uuid::Uuid::new_v4()),
    };

    let mut requested_by_product: BTreeMap<i32, i32> = BTreeMap::new();
    for item in &input.items {
        if item.requested_quantity <= 0 {
            bail!("Requested return quantity must be greater than zero.");
        }
        if requested_by_product
            .insert(item.product_id, item.requested_quantity)
            .is_some()
        {
            bail!(
                "Product {} appears more than once in this return request.",
                item.product_id
            );
        }
    }

    let created_by = match created_by.trim() {
        "" => "admin",
        value => value,
    };

    let mut tx = pool.begin().await?;

    let order_state = sqlx::query_as::<_, (String, bool)>(
        r#"
        SELECT fulfillment_status, stock_released_at IS NOT NULL
        FROM orders
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Order {order_id} does not exist."))?;

    if let Some((existing_return_id, existing_order_id)) = sqlx::query_as::<_, (i32, i32)>(
        "SELECT id, order_id FROM order_returns WHERE idempotency_key = $1",
    )
    .bind(&idempotency_key)
    .fetch_optional(&mut *tx)
    .await?
    {
        if existing_order_id != order_id {
            bail!("Return idempotency key belongs to another order.");
        }
        let existing = fetch_order_return_by_id_conn(&mut tx, existing_return_id).await?;
        tx.commit().await?;
        return Ok((existing, false));
    }

    let (fulfillment_status, stock_released) = order_state;
    if stock_released {
        bail!(
            "Stock for this order was already released automatically; no return restock is needed."
        );
    }
    if fulfillment_status == "received" {
        bail!(
            "Orders still at 'received' have not been picked; cancel the order instead of creating a return."
        );
    }

    let order_lines = sqlx::query_as::<_, (i32, String, i64)>(
        r#"
        SELECT product_id, MIN(product_name) AS product_name, SUM(quantity)::bigint AS ordered_qty
        FROM order_items
        WHERE order_id = $1
        GROUP BY product_id
        ORDER BY product_id ASC
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut *tx)
    .await?;

    let order_line_map: HashMap<i32, (String, i32)> = order_lines
        .into_iter()
        .filter_map(|(product_id, name, qty)| {
            i32::try_from(qty)
                .ok()
                .map(|ordered_qty| (product_id, (name, ordered_qty)))
        })
        .collect();

    let prior_return_rows = sqlx::query_as::<_, (i32, i64)>(
        r#"
        SELECT
            ori.product_id,
            COALESCE(SUM(
                CASE WHEN r.status = 'requested' THEN ori.requested_quantity
                     ELSE ori.received_quantity
                END
            ), 0)::bigint AS accounted_qty
        FROM order_return_items ori
        JOIN order_returns r ON r.id = ori.return_id
        WHERE r.order_id = $1
        GROUP BY ori.product_id
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut *tx)
    .await?;

    let accounted_map: HashMap<i32, i64> = prior_return_rows.into_iter().collect();

    let mut validated_lines: Vec<(i32, String, i32, i32)> =
        Vec::with_capacity(requested_by_product.len());
    for (product_id, requested_qty) in requested_by_product {
        let Some((product_name, ordered_qty)) = order_line_map.get(&product_id) else {
            bail!("Product {product_id} is not on order #{order_id}.");
        };
        let already_accounted = accounted_map.get(&product_id).copied().unwrap_or(0);
        let remaining_returnable = i64::from(*ordered_qty) - already_accounted;
        if i64::from(requested_qty) > remaining_returnable {
            bail!(
                "Cannot request return of {requested_qty} unit(s) for '{product_name}'; only {} unit(s) remain returnable.",
                remaining_returnable.max(0)
            );
        }
        validated_lines.push((
            product_id,
            product_name.clone(),
            *ordered_qty,
            requested_qty,
        ));
    }

    let return_id = sqlx::query_scalar::<_, i32>(
        r#"
        INSERT INTO order_returns (order_id, status, reason, idempotency_key, created_by)
        VALUES ($1, 'requested', $2, $3, $4)
        RETURNING id
        "#,
    )
    .bind(order_id)
    .bind(reason)
    .bind(&idempotency_key)
    .bind(created_by)
    .fetch_one(&mut *tx)
    .await?;

    for (product_id, product_name, ordered_qty, requested_qty) in validated_lines {
        sqlx::query(
            r#"
            INSERT INTO order_return_items
                (return_id, product_id, product_name, ordered_quantity, requested_quantity)
            VALUES ($1, $2, $3, $4, $5)
            "#,
        )
        .bind(return_id)
        .bind(product_id)
        .bind(&product_name)
        .bind(ordered_qty)
        .bind(requested_qty)
        .execute(&mut *tx)
        .await?;
    }

    let created = fetch_order_return_by_id_conn(&mut tx, return_id).await?;
    tx.commit().await?;

    Ok((created, true))
}

pub async fn inspect_order_return(
    pool: &PgPool,
    return_id: i32,
    input: &InspectOrderReturnInput,
    inspected_by: &str,
) -> Result<OrderReturnRecord> {
    let inspection_note = input.inspection_note.as_deref().unwrap_or("").trim();
    if inspection_note.len() > 500 || contains_control_chars(inspection_note) {
        bail!("Inspection note must be 500 printable characters or fewer.");
    }
    if input.items.is_empty() {
        bail!("Inspection must include all return line items.");
    }

    let mut item_inputs: HashMap<i32, &InspectOrderReturnItemInput> =
        HashMap::with_capacity(input.items.len());
    for item in &input.items {
        if item.received_quantity < 0 || item.accepted_quantity < 0 || item.rejected_quantity < 0 {
            bail!("Inspection quantities cannot be negative.");
        }
        if item.accepted_quantity + item.rejected_quantity > item.received_quantity {
            bail!("Accepted plus rejected quantity cannot exceed received quantity.");
        }
        if let Some(cond) = item.condition_note.as_deref() {
            let trimmed = cond.trim();
            if trimmed.len() > 300 || contains_control_chars(trimmed) {
                bail!("Item condition note must be 300 printable characters or fewer.");
            }
        }
        if item_inputs.insert(item.product_id, item).is_some() {
            bail!(
                "Product {} appears more than once in inspection items.",
                item.product_id
            );
        }
    }

    let inspected_by = match inspected_by.trim() {
        "" => "admin",
        value => value,
    };

    let mut tx = pool.begin().await?;

    let order_id = sqlx::query_scalar::<_, i32>("SELECT order_id FROM order_returns WHERE id = $1")
        .bind(return_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Return {return_id} does not exist."))?;

    // Canonical lock order: orders -> order_returns -> order_return_items -> products (id ASC).
    let stock_released = sqlx::query_scalar::<_, bool>(
        "SELECT stock_released_at IS NOT NULL FROM orders WHERE id = $1 FOR UPDATE",
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await?;
    if stock_released {
        bail!(
            "Stock for order #{order_id} was already released automatically; return cannot restock."
        );
    }

    let (status, restocked_already) = sqlx::query_as::<_, (String, bool)>(
        "SELECT status, restocked_at IS NOT NULL FROM order_returns WHERE id = $1 FOR UPDATE",
    )
    .bind(return_id)
    .fetch_one(&mut *tx)
    .await?;

    if status != "requested" || restocked_already {
        bail!("Return #{return_id} has already been inspected.");
    }

    let return_items = sqlx::query_as::<_, (i32, i32, String, i32)>(
        r#"
        SELECT id, product_id, product_name, requested_quantity
        FROM order_return_items
        WHERE return_id = $1
        ORDER BY product_id ASC
        FOR UPDATE
        "#,
    )
    .bind(return_id)
    .fetch_all(&mut *tx)
    .await?;

    if return_items.is_empty() {
        bail!("Return #{return_id} has no items.");
    }

    let expected_product_ids: HashSet<i32> =
        return_items.iter().map(|(_, pid, _, _)| *pid).collect();
    for provided_pid in item_inputs.keys() {
        if !expected_product_ids.contains(provided_pid) {
            bail!("Product {provided_pid} is not part of return #{return_id}.");
        }
    }

    let mut restock_targets: Vec<(i32, i32)> = Vec::new();
    let mut updates: Vec<(i32, i32, i32, i32, i32, String)> =
        Vec::with_capacity(return_items.len());
    let mut total_accepted: i64 = 0;

    for (item_row_id, product_id, product_name, requested_qty) in return_items {
        let Some(decision) = item_inputs.get(&product_id) else {
            bail!("Inspection decision is missing for '{product_name}'.");
        };
        if decision.received_quantity > requested_qty {
            bail!(
                "Received quantity ({}) exceeds requested return quantity ({requested_qty}) for '{product_name}'.",
                decision.received_quantity
            );
        }
        let cond_note = decision
            .condition_note
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_string();
        if decision.accepted_quantity > 0 {
            restock_targets.push((product_id, decision.accepted_quantity));
            total_accepted += i64::from(decision.accepted_quantity);
        }
        updates.push((
            item_row_id,
            product_id,
            decision.received_quantity,
            decision.accepted_quantity,
            decision.rejected_quantity,
            cond_note,
        ));
    }

    if !restock_targets.is_empty() {
        // `return_items` was ordered by `product_id ASC`, so `restock_product_ids` is strictly
        // ascending and preserves canonical `products.id ASC` lock order.
        let restock_product_ids: Vec<i32> = restock_targets.iter().map(|(pid, _)| *pid).collect();
        sqlx::query("SELECT id FROM products WHERE id = ANY($1) ORDER BY id ASC FOR UPDATE")
            .bind(&restock_product_ids)
            .fetch_all(&mut *tx)
            .await?;

        for (product_id, accepted_qty) in restock_targets {
            sqlx::query("UPDATE products SET stock_quantity = stock_quantity + $1 WHERE id = $2")
                .bind(accepted_qty)
                .bind(product_id)
                .execute(&mut *tx)
                .await?;
        }
    }

    for (item_row_id, _product_id, received_qty, accepted_qty, rejected_qty, cond_note) in updates {
        sqlx::query(
            r#"
            UPDATE order_return_items
            SET received_quantity = $2,
                accepted_quantity = $3,
                rejected_quantity = $4,
                condition_note = $5,
                restocked_at = CASE WHEN $3 > 0 THEN now() ELSE NULL END
            WHERE id = $1
            "#,
        )
        .bind(item_row_id)
        .bind(received_qty)
        .bind(accepted_qty)
        .bind(rejected_qty)
        .bind(&cond_note)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query(
        r#"
        UPDATE order_returns
        SET status = 'inspected',
            inspection_note = $2,
            inspected_by = $3,
            inspected_at = now(),
            restocked_at = CASE WHEN $4 THEN now() ELSE NULL END,
            updated_at = now()
        WHERE id = $1
        "#,
    )
    .bind(return_id)
    .bind(inspection_note)
    .bind(inspected_by)
    .bind(total_accepted > 0)
    .execute(&mut *tx)
    .await?;

    let updated = fetch_order_return_by_id_conn(&mut tx, return_id).await?;
    tx.commit().await?;

    Ok(updated)
}
