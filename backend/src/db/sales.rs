use crate::db::settings::{compute_tax_and_total, fetch_setting_int_conn};
use crate::models::*;
use anyhow::{Result, bail};
use sqlx::{PgPool, Postgres, Transaction};

// `fulfilled` is reachable directly from `confirmed`/`processing` (not just `paid`) because
// the fulfillment flow (order_fulfillment_history) can legitimately reach a terminal fulfillment
// state before payment is recorded — this is the single source of truth both call sites use;
// see `advance_sales_status_for_fulfillment` below.
const SALES_TRANSITIONS: &[(&str, &[&str])] = &[
    ("confirmed", &["processing", "fulfilled", "cancelled"]),
    ("processing", &["paid", "fulfilled", "cancelled"]),
    ("paid", &["fulfilled", "cancelled"]),
    ("fulfilled", &[]),
    ("cancelled", &[]),
];

const SALES_STATUSES: &[&str] = &["confirmed", "processing", "paid", "fulfilled", "cancelled"];

fn ensure_valid_sales_transition(from: &str, to: &str) -> Result<()> {
    let allowed = SALES_TRANSITIONS
        .iter()
        .find(|(status, _)| *status == from)
        .map(|(_, next)| *next)
        .unwrap_or(&[]);

    if !allowed.contains(&to) {
        bail!("Cannot move a sale from {from} to {to}.");
    }

    Ok(())
}

/// Advances `order_sales_meta.status` from within an already-open transaction, validating the
/// move against the same `SALES_TRANSITIONS` table `update_sales_status` uses. Unlike
/// `update_sales_status`, this never touches `payment_status` — fulfillment reaching a terminal
/// state must never be mistaken for a payment event. No-ops if the sale is already terminal or
/// has no meta row yet (defensive; `create_order` always inserts one).
pub async fn advance_sales_status_for_fulfillment(
    tx: &mut Transaction<'_, Postgres>,
    order_id: i32,
    to_status: &str,
    note: &str,
) -> Result<()> {
    let current_status = sqlx::query_scalar::<_, String>(
        r#"
        SELECT status
        FROM order_sales_meta
        WHERE order_id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut **tx)
    .await?;

    let Some(from_status) = current_status else {
        return Ok(());
    };

    if matches!(from_status.as_str(), "fulfilled" | "cancelled") {
        return Ok(());
    }

    ensure_valid_sales_transition(&from_status, to_status)?;

    sqlx::query(
        r#"
        UPDATE order_sales_meta
        SET status = $1, updated_at = now()
        WHERE order_id = $2
        "#,
    )
    .bind(to_status)
    .bind(order_id)
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO sales_status_history (order_id, from_status, to_status, note)
        VALUES ($1, $2, $3, $4)
        "#,
    )
    .bind(order_id)
    .bind(&from_status)
    .bind(to_status)
    .bind(note)
    .execute(&mut **tx)
    .await?;

    Ok(())
}

/// Mirror of `advance_sales_status_for_fulfillment` for the reverse direction: cancelling a sale
/// also cancels its fulfillment, so the two pipelines can't end up in contradictory terminal
/// states (e.g. `delivered` + `cancelled`). No-ops if fulfillment is already terminal.
async fn cancel_fulfillment_for_sale(
    tx: &mut Transaction<'_, Postgres>,
    order_id: i32,
    changed_by: &str,
) -> Result<()> {
    let current_status = sqlx::query_scalar::<_, String>(
        r#"
        SELECT fulfillment_status
        FROM orders
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut **tx)
    .await?;

    let Some(from_status) = current_status else {
        return Ok(());
    };

    if matches!(from_status.as_str(), "completed" | "delivered" | "canceled") {
        return Ok(());
    }

    sqlx::query(
        r#"
        UPDATE orders
        SET fulfillment_status = 'canceled'
        WHERE id = $1
        "#,
    )
    .bind(order_id)
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO order_fulfillment_history (order_id, from_status, to_status, note, changed_by)
        VALUES ($1, $2, 'canceled', 'Sale was cancelled.', $3)
        "#,
    )
    .bind(order_id)
    .bind(&from_status)
    .bind(changed_by)
    .execute(&mut **tx)
    .await?;

    Ok(())
}

pub async fn fetch_sales(
    pool: &PgPool,
    limit: i64,
    before: Option<i32>,
    q: Option<&str>,
) -> Result<Vec<SalesRecord>> {
    let mut builder = sqlx::QueryBuilder::new(
        "WITH paged AS ( \
            SELECT \
                orders.id AS order_id, \
                orders.customer_name, \
                orders.customer_email, \
                orders.subtotal_cents, \
                COALESCE(meta.status, 'confirmed') AS status, \
                COALESCE(meta.payment_status, 'unpaid') AS payment_status, \
                COALESCE(meta.channel, 'web') AS channel, \
                COALESCE(meta.sales_rep, '') AS sales_rep, \
                COALESCE(meta.discount_cents, 0) AS discount_cents, \
                meta.manual_discount_cents, \
                COALESCE(meta.tax_cents, 0) AS tax_cents, \
                COALESCE(meta.total_cents, orders.subtotal_cents) AS total_cents, \
                orders.created_at::text AS created_at, \
                COALESCE(meta.updated_at, orders.created_at)::text AS updated_at \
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
        builder.push(" ESCAPE '\\' OR COALESCE(meta.sales_rep, '') ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR COALESCE(meta.channel, 'web') ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR COALESCE(meta.payment_status, 'unpaid') ILIKE ");
        builder.push_bind(pattern);
        builder.push(" ESCAPE '\\')");
    }

    builder.push(" ORDER BY orders.id DESC LIMIT ");
    builder.push_bind(limit);
    builder.push(
        ") \
         SELECT \
            paged.order_id, \
            paged.customer_name, \
            paged.customer_email, \
            paged.subtotal_cents, \
            paged.status, \
            paged.payment_status, \
            paged.channel, \
            paged.sales_rep, \
            paged.discount_cents, \
            COALESCE(offers.offer_discount_cents, 0)::int AS offer_discount_cents, \
            COALESCE(paged.manual_discount_cents, GREATEST(paged.discount_cents - COALESCE(offers.offer_discount_cents, 0)::int, 0)) AS manual_discount_cents, \
            paged.tax_cents, \
            paged.total_cents, \
            paged.created_at, \
            paged.updated_at \
         FROM paged \
         LEFT JOIN LATERAL ( \
             SELECT COALESCE(SUM(discount_snapshot_cents), 0) AS offer_discount_cents \
             FROM order_offer_redemptions \
             WHERE order_id = paged.order_id \
         ) offers ON TRUE \
         ORDER BY paged.order_id DESC",
    );

    builder
        .build_query_as::<SalesRecord>()
        .fetch_all(pool)
        .await
        .map_err(Into::into)
}

async fn fetch_sales_record(pool: &PgPool, order_id: i32) -> Result<SalesRecord> {
    sqlx::query_as::<_, SalesRecord>(
        r#"
        SELECT
            orders.id AS order_id,
            orders.customer_name,
            orders.customer_email,
            orders.subtotal_cents,
            COALESCE(meta.status, 'confirmed') AS status,
            COALESCE(meta.payment_status, 'unpaid') AS payment_status,
            COALESCE(meta.channel, 'web') AS channel,
            COALESCE(meta.sales_rep, '') AS sales_rep,
            COALESCE(meta.discount_cents, 0) AS discount_cents,
            COALESCE(offers.offer_discount_cents, 0)::int AS offer_discount_cents,
            COALESCE(meta.manual_discount_cents, GREATEST(COALESCE(meta.discount_cents, 0) - COALESCE(offers.offer_discount_cents, 0)::int, 0)) AS manual_discount_cents,
            COALESCE(meta.tax_cents, 0) AS tax_cents,
            COALESCE(meta.total_cents, orders.subtotal_cents) AS total_cents,
            orders.created_at::text AS created_at,
            COALESCE(meta.updated_at, orders.created_at)::text AS updated_at
        FROM orders
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        LEFT JOIN (
            SELECT order_id, COALESCE(SUM(discount_snapshot_cents), 0) AS offer_discount_cents
            FROM order_offer_redemptions
            GROUP BY order_id
        ) offers ON offers.order_id = orders.id
        WHERE orders.id = $1
        "#,
    )
    .bind(order_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Order {order_id} does not exist."))
}

pub async fn update_sales_details(
    pool: &PgPool,
    order_id: i32,
    input: &UpdateSalesDetailsInput,
) -> Result<SalesRecord> {
    let channel = input.channel.trim();
    if channel.is_empty() {
        bail!("Sales channel is required.");
    }

    if input.discount_cents < 0 {
        bail!("Discount must be zero or greater.");
    }

    let mut tx = pool.begin().await?;

    let subtotal_cents = sqlx::query_scalar::<_, i32>(
        r#"
        SELECT subtotal_cents
        FROM orders
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Order {order_id} does not exist."))?;

    let meta_state = sqlx::query_as::<_, (String, i32, Option<i32>, i32)>(
        r#"
        SELECT COALESCE(status, 'confirmed'),
               COALESCE(shipping_cents, 0),
               tax_rate_bps,
               COALESCE(manual_discount_cents, 0)
        FROM order_sales_meta
        WHERE order_id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;

    let (current_sales_status, shipping_cents, stored_tax_rate_bps, existing_manual_discount_cents) =
        meta_state.unwrap_or_else(|| ("confirmed".to_string(), 0, None, 0));
    if matches!(current_sales_status.as_str(), "fulfilled" | "cancelled") {
        bail!("Sale for order {order_id} is {current_sales_status} and can no longer be edited.");
    }

    let tax_rate_bps = match stored_tax_rate_bps {
        Some(rate) => rate,
        None => fetch_setting_int_conn(&mut tx, "sales.default_tax_rate_bps", 0).await?,
    };

    if input.discount_cents != existing_manual_discount_cents {
        let has_blocking_payment = sqlx::query_scalar::<_, bool>(
            r#"
            SELECT EXISTS(
                SELECT 1
                FROM payments
                WHERE order_id = $1
                  AND status IN ('Pending', 'Captured', 'Refunded')
            )
            "#,
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await?;
        if has_blocking_payment {
            bail!("Cannot modify pricing for an order with active or completed payments.");
        }

        let has_active_invoice = sqlx::query_scalar::<_, bool>(
            r#"
            SELECT EXISTS(
                SELECT 1
                FROM invoices
                WHERE order_id = $1
                  AND voided_at IS NULL
            )
            "#,
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await?;
        if has_active_invoice {
            bail!("Cannot modify sales pricing after an invoice has been issued.");
        }
    }

    let offer_discount_cents = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COALESCE(SUM(discount_snapshot_cents), 0)::bigint
        FROM order_offer_redemptions
        WHERE order_id = $1
        "#,
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await?;
    let maximum_manual_discount_cents = (i64::from(subtotal_cents) - offer_discount_cents).max(0);

    if i64::from(input.discount_cents) > maximum_manual_discount_cents {
        bail!("Discount cannot exceed the order subtotal after applied offers.");
    }

    let discount_cents = i32::try_from(offer_discount_cents + i64::from(input.discount_cents))
        .map_err(|_| anyhow::anyhow!("Discount exceeds the supported maximum."))?;
    let existing_meta = sqlx::query_as::<_, (i32, String)>(
        r#"
        SELECT total_cents, payment_status
        FROM order_sales_meta
        WHERE order_id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;

    let (tax_cents, merchandise_total_cents) =
        compute_tax_and_total(subtotal_cents, discount_cents, tax_rate_bps)?;
    let total_cents = merchandise_total_cents
        .checked_add(shipping_cents)
        .ok_or_else(|| anyhow::anyhow!("Order total exceeds the supported maximum."))?;
    let transitioned_zero_to_positive =
        existing_meta
            .as_ref()
            .is_some_and(|(prev_total, prev_pay)| {
                *prev_total == 0 && prev_pay == "paid" && total_cents > 0
            });
    let next_payment_status = if total_cents == 0 {
        Some("paid")
    } else if transitioned_zero_to_positive {
        let collected = sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COALESCE((
                SELECT SUM(GREATEST(amount_cents - amount_refunded_cents, 0))
                FROM payments
                WHERE order_id = $1 AND status IN ('Captured', 'Refunded')
            ), 0) + COALESCE((
                SELECT SUM(ip.amount_cents)::bigint
                FROM invoice_payments ip
                JOIN invoices i ON i.id = ip.invoice_id
                WHERE i.order_id = $1 AND i.voided_at IS NULL AND ip.payment_id IS NULL
            ), 0)
            "#,
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await?;
        if collected >= i64::from(total_cents) {
            Some("paid")
        } else if collected > 0 {
            Some("partial")
        } else {
            Some("unpaid")
        }
    } else {
        None
    };

    sqlx::query(
        r#"
        INSERT INTO order_sales_meta
            (order_id, channel, sales_rep, discount_cents, tax_cents, total_cents, manual_discount_cents, tax_rate_bps, payment_status)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, COALESCE($9, 'unpaid'))
        ON CONFLICT (order_id) DO UPDATE SET
            channel = EXCLUDED.channel,
            sales_rep = EXCLUDED.sales_rep,
            discount_cents = EXCLUDED.discount_cents,
            tax_cents = EXCLUDED.tax_cents,
            total_cents = EXCLUDED.total_cents,
            manual_discount_cents = EXCLUDED.manual_discount_cents,
            tax_rate_bps = EXCLUDED.tax_rate_bps,
            payment_status = COALESCE($9, order_sales_meta.payment_status),
            updated_at = now()
        "#,
    )
    .bind(order_id)
    .bind(channel)
    .bind(input.sales_rep.trim())
    .bind(discount_cents)
    .bind(tax_cents)
    .bind(total_cents)
    .bind(input.discount_cents)
    .bind(tax_rate_bps)
    .bind(next_payment_status)
    .execute(&mut *tx)
    .await?;

    if total_cents == 0 {
        crate::db::orders::award_order_loyalty_if_needed(&mut tx, order_id).await?;
    } else if matches!(next_payment_status, Some("unpaid")) {
        crate::db::orders::reverse_order_loyalty_on_full_refund(&mut tx, order_id).await?;
    }

    tx.commit().await?;

    fetch_sales_record(pool, order_id).await
}

pub async fn update_sales_status(
    pool: &PgPool,
    order_id: i32,
    input: &UpdateSalesStatusInput,
    changed_by: &str,
) -> Result<SalesRecord> {
    let to_status = input.status.trim().to_lowercase();
    if !SALES_STATUSES.contains(&to_status.as_str()) {
        bail!("Unknown sales status {to_status}.");
    }

    let mut tx = pool.begin().await?;

    // Canonical lock order: lock `orders` before `order_sales_meta` to match `update_order_fulfillment`.
    let (fulfillment_status, stock_released) = sqlx::query_as::<_, (String, bool)>(
        "SELECT fulfillment_status, stock_released_at IS NOT NULL FROM orders WHERE id = $1 FOR UPDATE",
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Order {order_id} does not exist."))?;

    let (current_status, current_payment_status, order_total_cents) =
        sqlx::query_as::<_, (String, String, i32)>(
            r#"
            SELECT status, payment_status, total_cents
            FROM order_sales_meta
            WHERE order_id = $1
            FOR UPDATE
            "#,
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Order {order_id} has no sales record."))?;

    ensure_valid_sales_transition(&current_status, &to_status)?;

    if matches!(to_status.as_str(), "paid" | "fulfilled") {
        if fulfillment_status == "canceled" {
            bail!("Cannot mark a canceled order's sale as {to_status}.");
        }
        if stock_released {
            bail!(
                "Stock for this order has been released and must be re-reserved before marking {to_status}."
            );
        }
        if to_status == "paid" && order_total_cents > 0 && current_payment_status != "paid" {
            let net_gateway_or_manual_paid = sqlx::query_scalar::<_, i64>(
                r#"
                SELECT COALESCE(SUM(GREATEST(amount_cents - amount_refunded_cents, 0)), 0)::bigint
                FROM payments
                WHERE order_id = $1 AND status = 'Captured'
                "#,
            )
            .bind(order_id)
            .fetch_one(&mut *tx)
            .await?;

            let manual_invoice_paid = sqlx::query_scalar::<_, i64>(
                r#"
                SELECT COALESCE(SUM(ip.amount_cents), 0)::bigint
                FROM invoice_payments ip
                JOIN invoices inv ON inv.id = ip.invoice_id
                WHERE inv.order_id = $1
                  AND inv.voided_at IS NULL
                  AND ip.payment_id IS NULL
                "#,
            )
            .bind(order_id)
            .fetch_one(&mut *tx)
            .await?;

            if net_gateway_or_manual_paid + manual_invoice_paid < i64::from(order_total_cents) {
                bail!(
                    "Cannot mark sale as paid without recorded payments covering the order total."
                );
            }
        }
    }

    if to_status == "cancelled" {
        let has_net_captured_payment = sqlx::query_scalar::<_, bool>(
            r#"
            SELECT EXISTS(
                SELECT 1
                FROM payments
                WHERE order_id = $1
                  AND status = 'Captured'
                  AND amount_cents - amount_refunded_cents > 0
            )
            "#,
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await?;
        if has_net_captured_payment {
            bail!("Cannot cancel a sale with captured payments; refund payments first.");
        }

        let has_active_invoice = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM invoices WHERE order_id = $1 AND voided_at IS NULL)",
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await?;
        if has_active_invoice {
            bail!("Cannot cancel a sale with an active invoice; void the invoice first.");
        }
    }

    let next_payment_status = if to_status == "paid" {
        "paid"
    } else {
        current_payment_status.as_str()
    };

    sqlx::query(
        r#"
        UPDATE order_sales_meta
        SET status = $1, payment_status = $2, updated_at = now()
        WHERE order_id = $3
        "#,
    )
    .bind(&to_status)
    .bind(next_payment_status)
    .bind(order_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO sales_status_history (order_id, from_status, to_status, note)
        VALUES ($1, $2, $3, $4)
        "#,
    )
    .bind(order_id)
    .bind(&current_status)
    .bind(&to_status)
    .bind(input.note.trim())
    .execute(&mut *tx)
    .await?;

    if to_status == "paid" {
        crate::db::orders::award_order_loyalty_if_needed(&mut tx, order_id).await?;
    } else if to_status == "cancelled" {
        cancel_fulfillment_for_sale(&mut tx, order_id, changed_by).await?;
        sqlx::query(
            r#"
            UPDATE shipments
            SET status = 'canceled', updated_at = now()
            WHERE order_id = $1
              AND status NOT IN ('delivered', 'canceled')
            "#,
        )
        .bind(order_id)
        .execute(&mut *tx)
        .await?;
        crate::db::orders::reverse_order_loyalty_on_full_refund(&mut tx, order_id).await?;
        if fulfillment_status == "received" {
            crate::db::orders::release_order_offers_and_stock(&mut tx, order_id).await?;
        } else {
            crate::db::orders::release_order_offers_only(&mut tx, order_id).await?;
        }
    }

    tx.commit().await?;

    fetch_sales_record(pool, order_id).await
}

pub async fn fetch_sales_summary(pool: &PgPool) -> Result<SalesSummaryPayload> {
    let by_status_fut = async {
        sqlx::query_as::<_, SalesStatusCount>(
            r#"
            WITH payment_totals AS (
                SELECT
                    order_id,
                    COALESCE(SUM(amount_refunded_cents), 0)::bigint AS refunded_cents,
                    COALESCE(SUM(GREATEST(amount_cents - amount_refunded_cents, 0)) FILTER (WHERE status = 'Captured'), 0)::bigint AS net_captured_cents
                FROM payments
                WHERE status IN ('Captured', 'Refunded')
                GROUP BY order_id
            ),
            manual_invoice_totals AS (
                SELECT inv.order_id, COALESCE(SUM(ip.amount_cents), 0)::bigint AS manual_paid_cents
                FROM invoice_payments ip
                JOIN invoices inv ON inv.id = ip.invoice_id
                WHERE inv.voided_at IS NULL
                  AND ip.payment_id IS NULL
                GROUP BY inv.order_id
            )
            SELECT
                COALESCE(meta.status, 'confirmed') AS status,
                COUNT(*) AS count,
                COALESCE(SUM(CASE
                    WHEN COALESCE(meta.status, 'confirmed') = 'cancelled'
                      OR COALESCE(meta.payment_status, 'unpaid') = 'refunded'
                      OR (orders.stock_released_at IS NOT NULL AND COALESCE(meta.payment_status, 'unpaid') = 'unpaid')
                    THEN 0
                    ELSE LEAST(
                        COALESCE(meta.total_cents, orders.subtotal_cents)::bigint,
                        GREATEST(
                            COALESCE(meta.total_cents, orders.subtotal_cents)::bigint - COALESCE(pay.refunded_cents, 0),
                            COALESCE(pay.net_captured_cents, 0) + COALESCE(inv_pay.manual_paid_cents, 0),
                            0
                        )
                    )
                END), 0)::bigint AS total_cents
            FROM orders
            LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
            LEFT JOIN payment_totals pay ON pay.order_id = orders.id
            LEFT JOIN manual_invoice_totals inv_pay ON inv_pay.order_id = orders.id
            GROUP BY COALESCE(meta.status, 'confirmed')
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let by_channel_fut = async {
        sqlx::query_as::<_, SalesChannelCount>(
            r#"
            WITH payment_totals AS (
                SELECT
                    order_id,
                    COALESCE(SUM(amount_refunded_cents), 0)::bigint AS refunded_cents,
                    COALESCE(SUM(GREATEST(amount_cents - amount_refunded_cents, 0)) FILTER (WHERE status = 'Captured'), 0)::bigint AS net_captured_cents
                FROM payments
                WHERE status IN ('Captured', 'Refunded')
                GROUP BY order_id
            ),
            manual_invoice_totals AS (
                SELECT inv.order_id, COALESCE(SUM(ip.amount_cents), 0)::bigint AS manual_paid_cents
                FROM invoice_payments ip
                JOIN invoices inv ON inv.id = ip.invoice_id
                WHERE inv.voided_at IS NULL
                  AND ip.payment_id IS NULL
                GROUP BY inv.order_id
            )
            SELECT
                COALESCE(meta.channel, 'web') AS channel,
                COUNT(*) AS count,
                COALESCE(SUM(LEAST(
                    COALESCE(meta.total_cents, orders.subtotal_cents)::bigint,
                    GREATEST(
                        COALESCE(meta.total_cents, orders.subtotal_cents)::bigint - COALESCE(pay.refunded_cents, 0),
                        COALESCE(pay.net_captured_cents, 0) + COALESCE(inv_pay.manual_paid_cents, 0),
                        0
                    )
                )), 0)::bigint AS total_cents
            FROM orders
            LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
            LEFT JOIN payment_totals pay ON pay.order_id = orders.id
            LEFT JOIN manual_invoice_totals inv_pay ON inv_pay.order_id = orders.id
            WHERE COALESCE(meta.status, 'confirmed') <> 'cancelled'
              AND COALESCE(meta.payment_status, 'unpaid') <> 'refunded'
              AND NOT (orders.stock_released_at IS NOT NULL AND COALESCE(meta.payment_status, 'unpaid') = 'unpaid')
            GROUP BY COALESCE(meta.channel, 'web')
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let (by_status, by_channel) = tokio::try_join!(by_status_fut, by_channel_fut)?;

    let total_revenue_cents = by_channel.iter().map(|row| row.total_cents).sum();
    let order_count = by_channel.iter().map(|row| row.count).sum();

    Ok(SalesSummaryPayload {
        total_revenue_cents,
        order_count,
        by_status,
        by_channel,
    })
}
