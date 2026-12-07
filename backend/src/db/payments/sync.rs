use anyhow::{Result, bail};
use std::collections::HashMap;

pub(super) async fn sync_order_payment_status_for_payment(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i32,
    triggering_payment_id: Option<i32>,
) -> Result<()> {
    sync_order_payment_status_with_options(tx, order_id, triggering_payment_id, true).await
}

pub(super) async fn sync_order_payment_status_with_options(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i32,
    triggering_payment_id: Option<i32>,
    check_late_paid_stock: bool,
) -> Result<()> {
    let state = sqlx::query_as::<_, (i32, String, bool, bool, String, String)>(
        r#"
        SELECT COALESCE(meta.total_cents, orders.subtotal_cents),
               COALESCE(meta.payment_status, 'unpaid'),
               orders.stock_released_at IS NOT NULL,
               orders.offers_released_at IS NOT NULL,
               orders.fulfillment_status,
               COALESCE(meta.status, 'confirmed')
        FROM orders
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE orders.id = $1
        FOR UPDATE OF orders
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut **tx)
    .await?;

    let Some((
        order_total_cents,
        current_payment_status,
        stock_released,
        offers_released,
        fulfillment_status,
        sales_status,
    )) = state
    else {
        return Ok(());
    };

    let is_canceled = fulfillment_status == "canceled" || sales_status == "cancelled";

    let (net_captured_sum, any_refunded) = sqlx::query_as::<_, (i64, bool)>(
        r#"
        SELECT
            COALESCE(SUM(GREATEST(amount_cents - amount_refunded_cents, 0)) FILTER (WHERE status = 'Captured'), 0),
            COALESCE(BOOL_OR(status = 'Refunded' OR amount_refunded_cents > 0), FALSE)
        FROM payments
        WHERE order_id = $1
        "#,
    )
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await?;

    let manual_invoice_paid: i64 = sqlx::query_scalar::<_, Option<i64>>(
        r#"
        SELECT SUM(ip.amount_cents)::bigint
        FROM invoice_payments ip
        JOIN invoices i ON i.id = ip.invoice_id
        WHERE i.order_id = $1
          AND i.voided_at IS NULL
          AND ip.payment_id IS NULL
        "#,
    )
    .bind(order_id)
    .fetch_one(&mut **tx)
    .await?
    .unwrap_or(0);

    let total_collected = net_captured_sum + manual_invoice_paid;

    let next_payment_status = if order_total_cents == 0 {
        if total_collected == 0 && any_refunded {
            "refunded"
        } else {
            "paid"
        }
    } else if total_collected >= i64::from(order_total_cents) {
        "paid"
    } else if total_collected == 0 && any_refunded {
        "refunded"
    } else if total_collected > 0 {
        "partial"
    } else {
        "unpaid"
    };

    if next_payment_status != current_payment_status {
        sqlx::query(
            "UPDATE order_sales_meta SET payment_status = $2, updated_at = now() WHERE order_id = $1",
        )
        .bind(order_id)
        .bind(next_payment_status)
        .execute(&mut **tx)
        .await?;
    }

    if next_payment_status == "paid" {
        if !is_canceled {
            crate::db::orders::award_order_loyalty_if_needed(tx, order_id).await?;
        }
        if check_late_paid_stock
            && (stock_released || offers_released || is_canceled)
            && let Some(payment_id) = triggering_payment_id
        {
            let stock_note = resolve_late_paid_stock(tx, order_id, payment_id).await?;
            if !stock_note.is_empty() {
                sqlx::query(
                    r#"
                    UPDATE payments
                    SET notes = CASE
                            WHEN btrim(notes) = '' THEN $2
                            WHEN POSITION($2 IN notes) > 0 THEN notes
                            ELSE btrim(notes) || ' ' || $2
                        END,
                        updated_at = now()
                    WHERE id = $1
                    "#,
                )
                .bind(payment_id)
                .bind(&stock_note)
                .execute(&mut **tx)
                .await?;
            }
        }
    } else if matches!(next_payment_status, "refunded" | "unpaid") {
        crate::db::orders::reverse_order_loyalty_on_full_refund(tx, order_id).await?;
    }

    sync_active_invoice_payments(tx, order_id).await?;

    Ok(())
}

async fn sync_active_invoice_payments(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i32,
) -> Result<()> {
    let invoice = sqlx::query_as::<_, (i32, i32)>(
        r#"
        SELECT id, total_cents
        FROM invoices
        WHERE order_id = $1
          AND voided_at IS NULL
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut **tx)
    .await?;

    let Some((invoice_id, invoice_total_cents)) = invoice else {
        return Ok(());
    };

    sqlx::query(
        r#"
        DELETE FROM invoice_payments ip
        WHERE ip.invoice_id = $1
          AND ip.payment_id IS NOT NULL
          AND NOT EXISTS (
              SELECT 1
              FROM payments p
              WHERE p.id = ip.payment_id
                AND p.status = 'Captured'
                AND p.amount_cents - p.amount_refunded_cents > 0
          )
        "#,
    )
    .bind(invoice_id)
    .execute(&mut **tx)
    .await?;

    let manual_invoice_paid: i64 = sqlx::query_scalar::<_, Option<i64>>(
        r#"
        SELECT SUM(amount_cents)::bigint
        FROM invoice_payments
        WHERE invoice_id = $1
          AND payment_id IS NULL
        "#,
    )
    .bind(invoice_id)
    .fetch_one(&mut **tx)
    .await?
    .unwrap_or(0);

    let mut remaining = (i64::from(invoice_total_cents.max(0)) - manual_invoice_paid).max(0);
    let captured_payments = sqlx::query_as::<_, (i32, i32, String)>(
        r#"
        SELECT id, GREATEST(amount_cents - amount_refunded_cents, 0) AS net_cents, method
        FROM payments
        WHERE order_id = $1
          AND status = 'Captured'
          AND amount_cents - amount_refunded_cents > 0
        ORDER BY id
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await?;

    for (payment_id, net_cents, method) in captured_payments {
        let applied = i32::try_from(i64::from(net_cents).min(remaining)).unwrap_or(0);
        if applied <= 0 {
            sqlx::query("DELETE FROM invoice_payments WHERE invoice_id = $1 AND payment_id = $2")
                .bind(invoice_id)
                .bind(payment_id)
                .execute(&mut **tx)
                .await?;
            continue;
        }
        remaining -= i64::from(applied);
        sqlx::query(
            r#"
            INSERT INTO invoice_payments (invoice_id, payment_id, amount_cents, method, note)
            VALUES ($1, $2, $3, $4, 'Synced from recorded order payments')
            ON CONFLICT (invoice_id, payment_id) WHERE payment_id IS NOT NULL DO UPDATE
            SET amount_cents = EXCLUDED.amount_cents,
                method = EXCLUDED.method
            "#,
        )
        .bind(invoice_id)
        .bind(payment_id)
        .bind(applied)
        .bind(method)
        .execute(&mut **tx)
        .await?;
    }

    sqlx::query("UPDATE invoices SET updated_at = now() WHERE id = $1")
        .bind(invoice_id)
        .execute(&mut **tx)
        .await?;

    Ok(())
}

pub(super) async fn release_unpaid_order_stock(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i32,
) -> Result<bool> {
    let eligible = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT orders.stock_released_at IS NULL
               AND orders.fulfillment_status = 'received'
               AND meta.payment_status = 'unpaid'
        FROM orders
        JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE orders.id = $1
        FOR UPDATE OF orders
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut **tx)
    .await?
    .unwrap_or(false);
    if !eligible {
        return Ok(false);
    }
    crate::db::orders::release_order_offers_and_stock(tx, order_id).await?;
    Ok(true)
}

pub(super) async fn resolve_late_paid_stock(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i32,
    payment_id: i32,
) -> Result<String> {
    let (stock_released, offers_released, fulfillment_status, sales_status) =
        sqlx::query_as::<_, (bool, bool, String, String)>(
            r#"
            SELECT orders.stock_released_at IS NOT NULL,
                   orders.offers_released_at IS NOT NULL,
                   orders.fulfillment_status,
                   COALESCE(meta.status, 'confirmed')
            FROM orders
            LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
            WHERE orders.id = $1
            FOR UPDATE OF orders
            "#,
        )
        .bind(order_id)
        .fetch_one(&mut **tx)
        .await?;

    if fulfillment_status == "canceled" || sales_status == "cancelled" {
        sqlx::query(
            r#"
            INSERT INTO payment_stock_exceptions (order_id, payment_id, kind, details)
            VALUES ($1, $2, 'late-payment-on-canceled-order',
                    'Payment arrived after this order was canceled. Refund or manual resolution is required.')
            ON CONFLICT (payment_id, kind) DO NOTHING
            "#,
        )
        .bind(order_id)
        .bind(payment_id)
        .execute(&mut **tx)
        .await?;
        return Ok("PAID CANCELED-ORDER EXCEPTION: payment arrived after this order was canceled; refund or manual resolution is required.".to_string());
    }

    let mut notes = Vec::new();

    // Canonical lock order: orders -> products (id ASC) -> promotions (id ASC) -> vouchers (id ASC).
    // Acquire product locks before offer locks to match checkout and prevent AB-BA deadlocks.
    if stock_released {
        let quantities = sqlx::query_as::<_, (i32, i64)>(
            "SELECT product_id, SUM(quantity) FROM order_items WHERE order_id = $1 GROUP BY product_id ORDER BY product_id",
        )
        .bind(order_id)
        .fetch_all(&mut **tx)
        .await?;
        let product_ids: Vec<i32> = quantities
            .iter()
            .map(|(product_id, _)| *product_id)
            .collect();
        // One lock acquisition for every product instead of a per-row loop. `ORDER BY id` keeps
        // concurrent stock re-acquisitions deadlock-free.
        let locked = sqlx::query_as::<_, (i32, i32)>(
            r#"
            SELECT id, stock_quantity
            FROM products
            WHERE id = ANY($1)
            ORDER BY id
            FOR UPDATE
            "#,
        )
        .bind(&product_ids)
        .fetch_all(&mut **tx)
        .await?;
        if locked.len() != product_ids.len() {
            bail!("A product in this order no longer exists.");
        }
        let stock_by_product: HashMap<i32, i32> = locked.into_iter().collect();
        let sufficient = quantities
            .iter()
            .all(|(product_id, quantity)| i64::from(stock_by_product[product_id]) >= *quantity);
        if sufficient {
            for (product_id, quantity) in quantities {
                let quantity = i32::try_from(quantity).map_err(|_| {
                    anyhow::anyhow!("Order quantity exceeds the supported maximum.")
                })?;
                sqlx::query(
                    "UPDATE products SET stock_quantity = stock_quantity - $1 WHERE id = $2",
                )
                .bind(quantity)
                .bind(product_id)
                .execute(&mut **tx)
                .await?;
            }
            sqlx::query(
                "UPDATE orders SET stock_released_at = NULL, stock_reacquired_at = now() WHERE id = $1",
            )
            .bind(order_id)
            .execute(&mut **tx)
            .await?;
            notes.push("Stock was safely re-reserved after this late payment.");
        } else {
            sqlx::query(
                r#"
                INSERT INTO payment_stock_exceptions (order_id, payment_id, kind, details)
                VALUES ($1, $2, 'late-payment-stock-shortfall',
                        'Valid payment arrived after stock release, but one or more items are no longer available. Manual resolution is required.')
                ON CONFLICT (payment_id, kind) DO NOTHING
                "#,
            )
            .bind(order_id)
            .bind(payment_id)
            .execute(&mut **tx)
            .await?;
            notes.push("PAID STOCK EXCEPTION: stock had been released and could not be re-reserved; manual resolution is required.");
        }
    }

    if offers_released {
        let offer_ok = reacquire_released_offers(tx, order_id).await?;
        if !offer_ok {
            sqlx::query(
                r#"
                INSERT INTO payment_stock_exceptions (order_id, payment_id, kind, details)
                VALUES ($1, $2, 'late-payment-offer-limit-exceeded',
                        'Late payment arrived after an applied promotion or voucher reached its redemption limit.')
                ON CONFLICT (payment_id, kind) DO NOTHING
                "#,
            )
            .bind(order_id)
            .bind(payment_id)
            .execute(&mut **tx)
            .await?;
            notes.push("OFFER EXCEPTION: an applied promotion or voucher reached its redemption limit before this late payment arrived.");
        }
    }

    Ok(notes.join(" "))
}

pub(super) async fn reacquire_released_offers(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i32,
) -> Result<bool> {
    let redemptions = sqlx::query_as::<_, (Option<i32>, Option<i32>)>(
        r#"
        SELECT promotion_id, voucher_id
        FROM order_offer_redemptions
        WHERE order_id = $1
        ORDER BY id
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut promotion_ids: Vec<i32> = redemptions
        .iter()
        .filter_map(|(promotion_id, _)| *promotion_id)
        .collect();
    promotion_ids.sort_unstable();
    promotion_ids.dedup();

    let mut voucher_ids: Vec<i32> = redemptions
        .iter()
        .filter_map(|(_, voucher_id)| *voucher_id)
        .collect();
    voucher_ids.sort_unstable();
    voucher_ids.dedup();

    let mut all_within_limit = true;
    for promotion_id in promotion_ids {
        let incremented = sqlx::query(
            r#"
            UPDATE promotions
            SET redemption_count = redemption_count + 1,
                updated_at = now()
            WHERE id = $1
              AND (max_redemptions IS NULL OR redemption_count < max_redemptions)
            "#,
        )
        .bind(promotion_id)
        .execute(&mut **tx)
        .await?;
        if incremented.rows_affected() == 0 {
            sqlx::query(
                "UPDATE promotions SET redemption_count = redemption_count + 1, updated_at = now() WHERE id = $1",
            )
            .bind(promotion_id)
            .execute(&mut **tx)
            .await?;
            all_within_limit = false;
        }
    }
    for voucher_id in voucher_ids {
        let incremented = sqlx::query(
            r#"
            UPDATE vouchers
            SET redemption_count = redemption_count + 1,
                updated_at = now()
            WHERE id = $1
              AND (max_redemptions IS NULL OR redemption_count < max_redemptions)
            "#,
        )
        .bind(voucher_id)
        .execute(&mut **tx)
        .await?;
        if incremented.rows_affected() == 0 {
            sqlx::query(
                "UPDATE vouchers SET redemption_count = redemption_count + 1, updated_at = now() WHERE id = $1",
            )
            .bind(voucher_id)
            .execute(&mut **tx)
            .await?;
            all_within_limit = false;
        }
    }

    sqlx::query("UPDATE orders SET offers_released_at = NULL WHERE id = $1")
        .bind(order_id)
        .execute(&mut **tx)
        .await?;

    Ok(all_within_limit)
}
