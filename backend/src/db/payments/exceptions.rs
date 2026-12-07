use std::collections::HashMap;

use anyhow::{Result, bail};
use sqlx::PgPool;

use super::sync::reacquire_released_offers;
use crate::models::PaymentStockExceptionRecord;

pub async fn list_payment_stock_exceptions(
    pool: &PgPool,
    status_filter: Option<&str>,
) -> Result<Vec<PaymentStockExceptionRecord>> {
    let filter = status_filter
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "all".to_string());

    if !matches!(filter.as_str(), "all" | "open" | "resolved") {
        bail!("Unknown stock exception status filter '{filter}'.");
    }

    sqlx::query_as::<_, PaymentStockExceptionRecord>(
        r#"
        SELECT
            e.id,
            e.payment_id,
            e.order_id,
            o.customer_name,
            o.customer_email,
            o.fulfillment_status AS order_fulfillment_status,
            (o.stock_released_at IS NOT NULL) AS order_stock_released,
            p.amount_cents AS payment_amount_cents,
            p.status AS payment_status,
            e.kind,
            e.details,
            e.created_at::text AS created_at,
            e.resolved_at::text AS resolved_at,
            e.resolved_by,
            e.resolution_action,
            e.resolution_note
        FROM payment_stock_exceptions e
        JOIN orders o ON o.id = e.order_id
        JOIN payments p ON p.id = e.payment_id
        WHERE ($1 = 'all')
           OR ($1 = 'open' AND e.resolved_at IS NULL)
           OR ($1 = 'resolved' AND e.resolved_at IS NOT NULL)
        ORDER BY (e.resolved_at IS NOT NULL) ASC, e.id DESC
        LIMIT 200
        "#,
    )
    .bind(&filter)
    .fetch_all(pool)
    .await
    .map_err(Into::into)
}

pub async fn resolve_payment_stock_exception(
    pool: &PgPool,
    exception_id: i64,
    action: &str,
    note: &str,
    resolved_by: &str,
) -> Result<PaymentStockExceptionRecord> {
    let normalized_action = action.trim().to_ascii_lowercase();
    if !matches!(
        normalized_action.as_str(),
        "reacquire_stock" | "acknowledge"
    ) {
        bail!("Resolution action must be 'reacquire_stock' or 'acknowledge'.");
    }
    let trimmed_note = note.trim();
    if trimmed_note.len() > 500 {
        bail!("Resolution note must be 500 characters or fewer.");
    }
    let resolved_by = match resolved_by.trim() {
        "" => "admin",
        value => value,
    };

    let mut tx = pool.begin().await?;

    let target = sqlx::query_as::<_, (i32, i32, Option<String>)>(
        r#"
        SELECT order_id, payment_id, resolved_at::text
        FROM payment_stock_exceptions
        WHERE id = $1
        "#,
    )
    .bind(exception_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Stock exception {exception_id} does not exist."))?;

    let (order_id, _payment_id, already_resolved) = target;
    if already_resolved.is_some() {
        bail!("Stock exception {exception_id} has already been resolved.");
    }

    // Canonical lock order: `orders` before `payment_stock_exceptions` and `products` (`id ASC`).
    let order_state = sqlx::query_as::<_, (String, String, bool, bool)>(
        r#"
        SELECT o.fulfillment_status,
               COALESCE(meta.status, 'confirmed'),
               o.stock_released_at IS NOT NULL,
               o.offers_released_at IS NOT NULL
        FROM orders o
        LEFT JOIN order_sales_meta meta ON meta.order_id = o.id
        WHERE o.id = $1
        FOR UPDATE OF o
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Order {order_id} does not exist."))?;

    let still_open = sqlx::query_scalar::<_, bool>(
        "SELECT resolved_at IS NULL FROM payment_stock_exceptions WHERE id = $1 FOR UPDATE",
    )
    .bind(exception_id)
    .fetch_one(&mut *tx)
    .await?;
    if !still_open {
        bail!("Stock exception {exception_id} has already been resolved.");
    }

    let (fulfillment_status, sales_status, stock_released, offers_released) = order_state;
    let final_note: String;

    if normalized_action == "reacquire_stock" {
        if fulfillment_status == "canceled" || sales_status == "cancelled" {
            bail!("Cannot re-reserve stock on a canceled order; acknowledge after refunding.");
        }
        if !stock_released {
            bail!("Stock for this order is already reserved.");
        }

        let quantities = sqlx::query_as::<_, (i32, i64)>(
            "SELECT product_id, SUM(quantity) FROM order_items WHERE order_id = $1 GROUP BY product_id ORDER BY product_id",
        )
        .bind(order_id)
        .fetch_all(&mut *tx)
        .await?;

        let product_ids: Vec<i32> = quantities.iter().map(|(id, _)| *id).collect();
        let locked = sqlx::query_as::<_, (i32, String, i32)>(
            r#"
            SELECT id, name, stock_quantity
            FROM products
            WHERE id = ANY($1)
            ORDER BY id ASC
            FOR UPDATE
            "#,
        )
        .bind(&product_ids)
        .fetch_all(&mut *tx)
        .await?;
        if locked.len() != product_ids.len() {
            bail!("A product in this order no longer exists.");
        }

        let stock_by_product: HashMap<i32, (String, i32)> = locked
            .into_iter()
            .map(|(id, name, stock)| (id, (name, stock)))
            .collect();

        for (product_id, required) in &quantities {
            let (name, available) = &stock_by_product[product_id];
            if i64::from(*available) < *required {
                bail!(
                    "Insufficient stock to re-reserve '{name}' (needed {required}, available {available})."
                );
            }
        }

        for (product_id, required) in quantities {
            let qty = i32::try_from(required)
                .map_err(|_| anyhow::anyhow!("Order quantity exceeds supported maximum."))?;
            sqlx::query("UPDATE products SET stock_quantity = stock_quantity - $1 WHERE id = $2")
                .bind(qty)
                .bind(product_id)
                .execute(&mut *tx)
                .await?;
        }

        sqlx::query(
            "UPDATE orders SET stock_released_at = NULL, stock_reacquired_at = now() WHERE id = $1",
        )
        .bind(order_id)
        .execute(&mut *tx)
        .await?;

        if offers_released {
            let _ = reacquire_released_offers(&mut tx, order_id).await?;
        }

        final_note = if trimmed_note.is_empty() {
            "Stock re-reserved manually against current warehouse inventory.".to_string()
        } else {
            trimmed_note.to_string()
        };
    } else {
        if trimmed_note.is_empty() {
            bail!("Add a resolution note explaining how this stock exception was handled.");
        }
        final_note = trimmed_note.to_string();
    }

    sqlx::query(
        r#"
        UPDATE payment_stock_exceptions
        SET resolved_at = now(),
            resolved_by = $2,
            resolution_action = $3,
            resolution_note = $4
        WHERE id = $1
        "#,
    )
    .bind(exception_id)
    .bind(resolved_by)
    .bind(&normalized_action)
    .bind(&final_note)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    let updated = sqlx::query_as::<_, PaymentStockExceptionRecord>(
        r#"
        SELECT
            e.id,
            e.payment_id,
            e.order_id,
            o.customer_name,
            o.customer_email,
            o.fulfillment_status AS order_fulfillment_status,
            (o.stock_released_at IS NOT NULL) AS order_stock_released,
            p.amount_cents AS payment_amount_cents,
            p.status AS payment_status,
            e.kind,
            e.details,
            e.created_at::text AS created_at,
            e.resolved_at::text AS resolved_at,
            e.resolved_by,
            e.resolution_action,
            e.resolution_note
        FROM payment_stock_exceptions e
        JOIN orders o ON o.id = e.order_id
        JOIN payments p ON p.id = e.payment_id
        WHERE e.id = $1
        "#,
    )
    .bind(exception_id)
    .fetch_one(pool)
    .await?;

    Ok(updated)
}
