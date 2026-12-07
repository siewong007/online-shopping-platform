use super::sync::{
    release_unpaid_order_stock, resolve_late_paid_stock, sync_order_payment_status_with_options,
};
use super::{
    GatewayEventOutcome, GatewayPaymentRecord, GatewayPaymentStatus, GatewayRefundSync,
    VerifiedGatewayEventOutcome, VerifiedGatewayPaymentEvent, gateway_idempotency_key,
    normalize_gateway_currency,
};
use anyhow::{Result, bail};
use sqlx::PgPool;

/// Creates or re-opens one gateway payment record for an order. Provider + provider order ID is
/// the idempotency key, so retries cannot create duplicate receivables across gateway adapters.
pub async fn begin_gateway_payment(
    pool: &PgPool,
    provider: &str,
    order_id: i32,
    provider_order_id: &str,
    amount_cents: i32,
) -> Result<()> {
    begin_gateway_payment_with_currency(
        pool,
        provider,
        order_id,
        provider_order_id,
        amount_cents,
        "MYR",
    )
    .await
}

pub async fn begin_gateway_payment_with_currency(
    pool: &PgPool,
    provider: &str,
    order_id: i32,
    provider_order_id: &str,
    amount_cents: i32,
    currency: &str,
) -> Result<()> {
    let provider = provider.trim().to_ascii_lowercase();
    let provider_order_id = provider_order_id.trim();
    let currency = normalize_gateway_currency(currency)?;
    let idempotency_key = gateway_idempotency_key(&provider, provider_order_id)?;
    let mut tx = pool.begin().await?;

    let existing = sqlx::query_as::<_, (i32, i32, String, String)>(
        r#"
        SELECT id, amount_cents, status, currency
        FROM payments
        WHERE idempotency_key = $1
        FOR UPDATE
        "#,
    )
    .bind(&idempotency_key)
    .fetch_optional(&mut *tx)
    .await?;

    if let Some((_, existing_amount_cents, status, existing_currency)) = existing {
        if existing_amount_cents != amount_cents || existing_currency != currency {
            bail!("Payment amount or currency no longer matches the order total.");
        }
        if matches!(status.as_str(), "Captured" | "Refunded") {
            bail!("This order has already been paid.");
        }

        sqlx::query(
            r#"
            UPDATE payments
            SET status = 'Pending', reference = $1, notes = '', processed_at = NULL,
                provider = $2, provider_order_id = $1, currency = $3, updated_at = now()
            WHERE idempotency_key = $4
            "#,
        )
        .bind(provider_order_id)
        .bind(&provider)
        .bind(&currency)
        .bind(&idempotency_key)
        .execute(&mut *tx)
        .await?;
    } else {
        let total_cents = sqlx::query_scalar::<_, i32>(
            r#"
            SELECT COALESCE(meta.total_cents, orders.subtotal_cents)
            FROM orders
            LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
            WHERE orders.id = $1
            FOR UPDATE OF orders
            "#,
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Order {order_id} does not exist."))?;

        if total_cents != amount_cents {
            bail!("Payment amount no longer matches the order total.");
        }

        sqlx::query(
            r#"
            INSERT INTO payments
                (order_id, idempotency_key, amount_cents, method, status, reference, notes,
                 provider, provider_order_id, currency)
            VALUES ($1, $2, $3, $4, 'Pending', $5, '', $4, $5, $6)
            "#,
        )
        .bind(order_id)
        .bind(&idempotency_key)
        .bind(amount_cents)
        .bind(&provider)
        .bind(provider_order_id)
        .bind(&currency)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

pub async fn cleanup_unbound_gateway_payment(
    pool: &PgPool,
    provider: &str,
    order_id: i32,
) -> Result<()> {
    sqlx::query(
        r#"
        DELETE FROM payments
        WHERE order_id = $1
          AND provider = $2
          AND provider_request_id = ''
          AND status = 'Pending'
        "#,
    )
    .bind(order_id)
    .bind(provider.trim().to_ascii_lowercase())
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn bind_gateway_payment_request(
    pool: &PgPool,
    provider: &str,
    provider_order_id: &str,
    provider_request_id: &str,
    amount_cents: i32,
    currency: &str,
) -> Result<()> {
    let provider = provider.trim().to_ascii_lowercase();
    let provider_request_id = provider_request_id.trim();
    if provider_request_id.is_empty() || provider_request_id.len() > 128 {
        bail!("Provider payment request identifier is invalid.");
    }
    let currency = normalize_gateway_currency(currency)?;
    let idempotency_key = gateway_idempotency_key(&provider, provider_order_id)?;
    let result = sqlx::query(
        r#"
        UPDATE payments
        SET provider_request_id = $1, updated_at = now()
        WHERE idempotency_key = $2
          AND amount_cents = $3
          AND currency = $4
          AND (provider_request_id = '' OR provider_request_id = $1)
        "#,
    )
    .bind(provider_request_id)
    .bind(idempotency_key)
    .bind(amount_cents)
    .bind(currency)
    .execute(pool)
    .await?;
    if result.rows_affected() != 1 {
        bail!("Gateway payment request does not match the pending payment.");
    }
    Ok(())
}

/// Applies a verified gateway notification. The caller must authenticate the provider signature
/// before calling this. Repeated callbacks are deliberately harmless.
pub async fn apply_gateway_payment_event(
    pool: &PgPool,
    provider: &str,
    provider_order_id: &str,
    status: GatewayPaymentStatus,
    transaction_id: &str,
    message: &str,
    dedup_signature_or_hash: &str,
) -> Result<Option<i32>> {
    // Some(order id) when this call transitioned the payment to Captured — the exactly-once
    // receipt-email signal for the senangPay path.
    let idempotency_key = gateway_idempotency_key(provider, provider_order_id)?;
    let provider_key = provider.trim().to_ascii_lowercase();
    let txn_trimmed = transaction_id.trim();
    let status_label = match status {
        GatewayPaymentStatus::Pending => "Pending",
        GatewayPaymentStatus::Captured => "Captured",
        GatewayPaymentStatus::Failed => "Failed",
    };
    let normalized_sig = dedup_signature_or_hash.trim().to_ascii_lowercase();
    let payload_sha256 = crate::security::sha256_hex(normalized_sig.as_bytes());
    let event_key = if normalized_sig.is_empty() {
        format!(
            "legacy:{}:{}:{}",
            provider_order_id.trim(),
            txn_trimmed,
            status_label.to_ascii_lowercase()
        )
    } else {
        // Deduplicate on the verified gateway MAC/hash so byte-shifted recuts between
        // transaction_id and msg sharing the same signature cannot replay or bloat events.
        format!(
            "legacy:{}:{}:{}",
            provider_order_id.trim(),
            status_label.to_ascii_lowercase(),
            payload_sha256
        )
    };
    let mut tx = pool.begin().await?;

    let (payment_id, order_id, current_status, provider_request_id) =
        sqlx::query_as::<_, (i32, i32, String, String)>(
            r#"
            SELECT id, order_id, status, provider_request_id
            FROM payments
            WHERE idempotency_key = $1
            FOR UPDATE
            "#,
        )
        .bind(&idempotency_key)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Unknown payment gateway order reference."))?;

    let duplicate = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM payment_gateway_events WHERE provider = $1 AND event_key = $2",
    )
    .bind(&provider_key)
    .bind(&event_key)
    .fetch_one(&mut *tx)
    .await?
        > 0;
    if duplicate {
        tx.commit().await?;
        return Ok(None);
    }

    let is_terminal = matches!(current_status.as_str(), "Captured" | "Refunded" | "Void");
    let mut captured_now = false;
    let mut outcome = "ignored-terminal";
    match status {
        GatewayPaymentStatus::Captured => {
            if !is_terminal {
                captured_now = true;
                outcome = "captured";
                let stock_note = resolve_late_paid_stock(&mut tx, order_id, payment_id).await?;
                let notes = if stock_note.is_empty() {
                    message.to_string()
                } else if message.trim().is_empty() {
                    stock_note
                } else {
                    format!("{} {stock_note}", message.trim())
                };
                sqlx::query(
                    r#"
                    UPDATE payments
                    SET status = 'Captured',
                        provider_payment_id = CASE WHEN $1 = '' THEN provider_payment_id ELSE $1 END,
                        reference = $1,
                        notes = $2,
                        processed_at = now(),
                        updated_at = now()
                    WHERE id = $3
                    "#,
                )
                .bind(txn_trimmed)
                .bind(notes)
                .bind(payment_id)
                .execute(&mut *tx)
                .await?;

                sync_order_payment_status_with_options(&mut tx, order_id, Some(payment_id), false)
                    .await?;
            }
        }
        GatewayPaymentStatus::Failed => {
            if !is_terminal {
                outcome = "failed-stock-released";
                release_unpaid_order_stock(&mut tx, order_id).await?;
                sqlx::query(
                    r#"
                    UPDATE payments
                    SET status = 'Failed',
                        provider_payment_id = CASE WHEN $1 = '' THEN provider_payment_id ELSE $1 END,
                        reference = $1,
                        notes = $2,
                        processed_at = now(),
                        updated_at = now()
                    WHERE id = $3
                    "#,
                )
                .bind(txn_trimmed)
                .bind(message)
                .bind(payment_id)
                .execute(&mut *tx)
                .await?;
            }
        }
        GatewayPaymentStatus::Pending => {
            if !is_terminal {
                outcome = "pending";
                sqlx::query(
                    r#"
                    UPDATE payments
                    SET status = 'Pending', reference = $1, notes = $2, updated_at = now()
                    WHERE id = $3
                    "#,
                )
                .bind(txn_trimmed)
                .bind(message)
                .bind(payment_id)
                .execute(&mut *tx)
                .await?;
            }
        }
    }

    sqlx::query(
        r#"
        INSERT INTO payment_gateway_events
            (payment_id, provider, event_key, provider_request_id, provider_payment_id,
             event_status, payload_sha256, outcome)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        "#,
    )
    .bind(payment_id)
    .bind(&provider_key)
    .bind(&event_key)
    .bind(if provider_request_id.is_empty() {
        provider_order_id.trim()
    } else {
        provider_request_id.as_str()
    })
    .bind(txn_trimmed)
    .bind(status_label)
    .bind(&payload_sha256)
    .bind(outcome)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(captured_now.then_some(order_id))
}

/// Applies one already-authenticated provider event. Every provider identifier and all monetary
/// fields are checked against the pending ledger row before any payment, order or stock mutation.
pub async fn apply_verified_gateway_payment_event(
    pool: &PgPool,
    event: &VerifiedGatewayPaymentEvent<'_>,
) -> Result<VerifiedGatewayEventOutcome> {
    apply_verified_gateway_payment_event_with_refund(pool, event, None).await
}

/// Atomically applies an already-authenticated provider event alongside any reported refund
/// totals so webhook/reconciliation deduplication and refund settlement share one transaction.
pub async fn apply_verified_gateway_payment_event_with_refund(
    pool: &PgPool,
    event: &VerifiedGatewayPaymentEvent<'_>,
    refund_sync: Option<GatewayRefundSync>,
) -> Result<VerifiedGatewayEventOutcome> {
    let provider = event.provider.trim().to_ascii_lowercase();
    let currency = normalize_gateway_currency(event.currency)?;
    if event.event_key.trim().is_empty() || event.event_key.len() > 256 {
        bail!("Gateway event identifier is invalid.");
    }
    if event.provider_request_id.trim().is_empty()
        || event.provider_order_id.trim().is_empty()
        || event.amount_cents <= 0
    {
        bail!("Gateway event identifiers or amount are invalid.");
    }
    if event.status == GatewayPaymentStatus::Captured && event.provider_payment_id.trim().is_empty()
    {
        bail!("Captured gateway event is missing its payment identifier.");
    }

    let mut tx = pool.begin().await?;
    let row = sqlx::query_as::<_, (i32, i32, String, String, String, i32, String, String)>(
        r#"
        SELECT id, order_id, provider_order_id, provider_request_id,
               provider_payment_id, amount_cents, currency, status
        FROM payments
        WHERE provider = $1 AND provider_request_id = $2
        FOR UPDATE
        "#,
    )
    .bind(&provider)
    .bind(event.provider_request_id.trim())
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Unknown gateway payment request identifier."))?;

    let (
        payment_id,
        order_id,
        expected_order_id,
        expected_request_id,
        existing_payment_id,
        expected_amount_cents,
        expected_currency,
        current_status,
    ) = row;

    if expected_order_id != event.provider_order_id.trim()
        || expected_request_id != event.provider_request_id.trim()
    {
        bail!("Gateway event reference does not match the payment.");
    }
    if expected_amount_cents != event.amount_cents {
        bail!("Gateway event amount does not match the payment.");
    }
    if expected_currency != currency {
        bail!("Gateway event currency does not match the payment.");
    }
    let payment_id_mismatch =
        !existing_payment_id.is_empty() && existing_payment_id != event.provider_payment_id.trim();
    let failed_then_captured =
        current_status == "Failed" && event.status == GatewayPaymentStatus::Captured;
    let terminal_status_blocked =
        matches!(current_status.as_str(), "Captured" | "Refunded" | "Void")
            && event.status != GatewayPaymentStatus::Captured;
    if payment_id_mismatch && !failed_then_captured && !terminal_status_blocked {
        bail!("Gateway event payment identifier does not match the payment.");
    }

    let duplicate = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM payment_gateway_events WHERE provider = $1 AND event_key = $2",
    )
    .bind(&provider)
    .bind(event.event_key.trim())
    .fetch_one(&mut *tx)
    .await?
        > 0;
    if duplicate {
        tx.commit().await?;
        return Ok(VerifiedGatewayEventOutcome {
            event: GatewayEventOutcome::Duplicate,
            newly_captured_order_id: None,
            newly_refunded: None,
        });
    }

    let is_terminal = matches!(current_status.as_str(), "Captured" | "Refunded" | "Void");
    let mut captured_now = false;
    let mut outcome = "ignored-terminal";
    match event.status {
        GatewayPaymentStatus::Captured => {
            if !is_terminal {
                let stock_note = resolve_late_paid_stock(&mut tx, order_id, payment_id).await?;
                let notes = if stock_note.is_empty() {
                    event.message.trim().to_string()
                } else if event.message.trim().is_empty() {
                    stock_note
                } else {
                    format!("{} {stock_note}", event.message.trim())
                };
                sqlx::query(
                    r#"
                    UPDATE payments
                    SET status = 'Captured', provider_payment_id = $1, reference = $1,
                        notes = $2, processed_at = now(), updated_at = now()
                    WHERE id = $3
                    "#,
                )
                .bind(event.provider_payment_id.trim())
                .bind(notes)
                .bind(payment_id)
                .execute(&mut *tx)
                .await?;
                sync_order_payment_status_with_options(&mut tx, order_id, Some(payment_id), false)
                    .await?;
                outcome = "captured";
                captured_now = true;
            }
        }
        GatewayPaymentStatus::Failed => {
            if !is_terminal {
                release_unpaid_order_stock(&mut tx, order_id).await?;
                sqlx::query(
                    r#"
                    UPDATE payments
                    SET status = 'Failed', provider_payment_id = CASE WHEN $1 = '' THEN provider_payment_id ELSE $1 END,
                        reference = $1, notes = $2, processed_at = now(), updated_at = now()
                    WHERE id = $3
                    "#,
                )
                .bind(event.provider_payment_id.trim())
                .bind(event.message.trim())
                .bind(payment_id)
                .execute(&mut *tx)
                .await?;
                outcome = "failed-stock-released";
            }
        }
        GatewayPaymentStatus::Pending => {
            if !is_terminal {
                sqlx::query(
                    "UPDATE payments SET status = 'Pending', notes = $1, updated_at = now() WHERE id = $2",
                )
                .bind(event.message.trim())
                .bind(payment_id)
                .execute(&mut *tx)
                .await?;
                outcome = "pending";
            }
        }
    }

    let mut newly_refunded = None;
    if let Some(sync) = refund_sync
        && (sync.provider_refunded_cents.is_some() || sync.provider_reports_refunded)
    {
        let delta = super::refunds::settle_reconciled_gateway_refunds_tx(
            &mut tx,
            payment_id,
            sync.provider_refunded_cents,
            sync.provider_reports_refunded,
        )
        .await?;
        if delta > 0 {
            newly_refunded = Some((order_id, delta));
        }
    }

    sqlx::query(
        r#"
        INSERT INTO payment_gateway_events
            (payment_id, provider, event_key, provider_request_id, provider_payment_id,
             event_status, payload_sha256, outcome)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        "#,
    )
    .bind(payment_id)
    .bind(&provider)
    .bind(event.event_key.trim())
    .bind(event.provider_request_id.trim())
    .bind(event.provider_payment_id.trim())
    .bind(match event.status {
        GatewayPaymentStatus::Pending => "Pending",
        GatewayPaymentStatus::Captured => "Captured",
        GatewayPaymentStatus::Failed => "Failed",
    })
    .bind(event.payload_sha256.trim())
    .bind(outcome)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(VerifiedGatewayEventOutcome {
        event: GatewayEventOutcome::Applied,
        newly_captured_order_id: captured_now.then_some(order_id),
        newly_refunded,
    })
}

pub async fn fetch_gateway_payment_id_by_request(
    pool: &PgPool,
    provider: &str,
    provider_request_id: &str,
) -> Result<Option<(i32, i32)>> {
    sqlx::query_as::<_, (i32, i32)>(
        "SELECT id, order_id FROM payments WHERE provider = $1 AND provider_request_id = $2",
    )
    .bind(provider.trim().to_ascii_lowercase())
    .bind(provider_request_id.trim())
    .fetch_optional(pool)
    .await
    .map_err(Into::into)
}

pub async fn fetch_gateway_payment(pool: &PgPool, payment_id: i32) -> Result<GatewayPaymentRecord> {
    sqlx::query_as::<
        _,
        (
            i32,
            i32,
            String,
            String,
            String,
            String,
            i32,
            i32,
            String,
            String,
        ),
    >(
        r#"
        SELECT id, order_id, provider, provider_order_id, provider_request_id,
               provider_payment_id, amount_cents, amount_refunded_cents, currency, status
        FROM payments WHERE id = $1
        "#,
    )
    .bind(payment_id)
    .fetch_optional(pool)
    .await?
    .map(|row| GatewayPaymentRecord {
        payment_id: row.0,
        order_id: row.1,
        provider: row.2,
        provider_order_id: row.3,
        provider_request_id: row.4,
        provider_payment_id: row.5,
        amount_cents: row.6,
        amount_refunded_cents: row.7,
        currency: row.8,
        status: row.9,
    })
    .ok_or_else(|| anyhow::anyhow!("Payment {payment_id} does not exist."))
}
