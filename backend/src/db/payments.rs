use crate::models::*;
use anyhow::{Result, bail};
use sqlx::PgPool;
use std::collections::HashMap;

pub(crate) fn is_gateway_provider(provider: &str) -> bool {
    matches!(
        provider.trim().to_ascii_lowercase().as_str(),
        "hitpay" | "senangpay"
    )
}

pub async fn fetch_payments(pool: &PgPool) -> Result<Vec<Payment>> {
    sqlx::query_as::<_, Payment>(
        r#"
        SELECT payments.id,
               payments.order_id,
               orders.customer_name AS order_customer_name,
               orders.customer_email AS order_customer_email,
               COALESCE(meta.total_cents, orders.subtotal_cents) AS order_subtotal_cents,
               payments.idempotency_key,
               payments.amount_cents,
               payments.amount_refunded_cents,
               payments.provider,
               payments.method,
               payments.status,
               payments.reference,
               payments.notes,
               payments.processed_at::text AS processed_at,
               payments.created_at::text AS created_at,
               payments.updated_at::text AS updated_at
        FROM payments
        JOIN orders ON orders.id = payments.order_id
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        ORDER BY payments.created_at DESC, payments.id DESC
        LIMIT 1000
        "#,
    )
    .fetch_all(pool)
    .await
    .map_err(Into::into)
}

pub async fn create_payment(pool: &PgPool, input: &CreatePaymentInput) -> Result<Payment> {
    let normalized = normalize_create_payment_input(input)?;
    let mut tx = pool.begin().await?;

    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('payment_idem:' || $1))")
        .bind(&normalized.idempotency_key)
        .execute(&mut *tx)
        .await?;

    let existing_payment = sqlx::query_as::<_, Payment>(
        r#"
        SELECT payments.id,
               payments.order_id,
               orders.customer_name AS order_customer_name,
               orders.customer_email AS order_customer_email,
               COALESCE(meta.total_cents, orders.subtotal_cents) AS order_subtotal_cents,
               payments.idempotency_key,
               payments.amount_cents,
               payments.amount_refunded_cents,
               payments.provider,
               payments.method,
               payments.status,
               payments.reference,
               payments.notes,
               payments.processed_at::text AS processed_at,
               payments.created_at::text AS created_at,
               payments.updated_at::text AS updated_at
        FROM payments
        JOIN orders ON orders.id = payments.order_id
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE payments.idempotency_key = $1
        FOR UPDATE OF payments
        "#,
    )
    .bind(&normalized.idempotency_key)
    .fetch_optional(&mut *tx)
    .await?;

    if let Some(payment) = existing_payment {
        if !payment_matches_create_input(&payment, &normalized) {
            bail!("Idempotency key is already associated with a different payment.");
        }

        tx.commit().await?;
        return Ok(payment);
    }

    validate_payment_capacity(
        &mut tx,
        normalized.order_id,
        normalized.amount_cents,
        &normalized.status,
        None,
    )
    .await?;

    let payment = sqlx::query_as::<_, Payment>(
        r#"
        WITH inserted AS (
            INSERT INTO payments
                (order_id, idempotency_key, amount_cents, amount_refunded_cents, provider, method, status, reference, notes, processed_at)
            VALUES
                ($1, $2, $3, CASE WHEN $5 = 'Refunded' THEN $3 ELSE 0 END, 'manual', $4, $5, $6, $7, CASE WHEN $5 = 'Pending' THEN NULL ELSE now() END)
            RETURNING *
        )
        SELECT inserted.id,
               inserted.order_id,
               orders.customer_name AS order_customer_name,
               orders.customer_email AS order_customer_email,
               COALESCE(meta.total_cents, orders.subtotal_cents) AS order_subtotal_cents,
               inserted.idempotency_key,
               inserted.amount_cents,
               inserted.amount_refunded_cents,
               inserted.provider,
               inserted.method,
               inserted.status,
               inserted.reference,
               inserted.notes,
               inserted.processed_at::text AS processed_at,
               inserted.created_at::text AS created_at,
               inserted.updated_at::text AS updated_at
        FROM inserted
        JOIN orders ON orders.id = inserted.order_id
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        "#,
    )
    .bind(normalized.order_id)
    .bind(&normalized.idempotency_key)
    .bind(normalized.amount_cents)
    .bind(&normalized.method)
    .bind(&normalized.status)
    .bind(&normalized.reference)
    .bind(&normalized.notes)
    .fetch_one(&mut *tx)
    .await?;

    sync_order_payment_status_for_payment(&mut tx, normalized.order_id, Some(payment.id)).await?;

    tx.commit().await?;

    Ok(payment)
}

pub async fn update_payment(
    pool: &PgPool,
    payment_id: i32,
    input: &UpdatePaymentInput,
) -> Result<Payment> {
    let normalized = normalize_update_payment_input(input)?;
    let mut tx = pool.begin().await?;

    let existing = sqlx::query_as::<_, (i32, Option<String>, String)>(
        r#"
        SELECT order_id, processed_at::text, provider
        FROM payments
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(payment_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((order_id, processed_at, provider)) = existing else {
        bail!("Payment {payment_id} does not exist.");
    };

    if is_gateway_provider(&provider) {
        bail!("Gateway-managed payments cannot be edited directly.");
    }

    validate_payment_capacity(
        &mut tx,
        order_id,
        normalized.amount_cents,
        &normalized.status,
        Some(payment_id),
    )
    .await?;

    let payment = sqlx::query_as::<_, Payment>(
        r#"
        WITH updated AS (
            UPDATE payments
            SET amount_cents = $1,
                amount_refunded_cents = CASE WHEN $3 = 'Refunded' THEN $1 ELSE 0 END,
                method = $2,
                status = $3,
                reference = $4,
                notes = $5,
                processed_at = CASE
                    WHEN $3 = 'Pending' THEN NULL
                    WHEN $6::timestamptz IS NULL THEN now()
                    ELSE $6::timestamptz
                END,
                updated_at = now()
            WHERE id = $7
            RETURNING *
        )
        SELECT updated.id,
               updated.order_id,
               orders.customer_name AS order_customer_name,
               orders.customer_email AS order_customer_email,
               COALESCE(meta.total_cents, orders.subtotal_cents) AS order_subtotal_cents,
               updated.idempotency_key,
               updated.amount_cents,
               updated.amount_refunded_cents,
               updated.provider,
               updated.method,
               updated.status,
               updated.reference,
               updated.notes,
               updated.processed_at::text AS processed_at,
               updated.created_at::text AS created_at,
               updated.updated_at::text AS updated_at
        FROM updated
        JOIN orders ON orders.id = updated.order_id
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        "#,
    )
    .bind(normalized.amount_cents)
    .bind(&normalized.method)
    .bind(&normalized.status)
    .bind(&normalized.reference)
    .bind(&normalized.notes)
    .bind(processed_at)
    .bind(payment_id)
    .fetch_one(&mut *tx)
    .await?;

    sync_order_payment_status_for_payment(&mut tx, order_id, Some(payment_id)).await?;

    tx.commit().await?;

    Ok(payment)
}

pub async fn delete_payment(pool: &PgPool, payment_id: i32) -> Result<()> {
    let mut tx = pool.begin().await?;

    let row = sqlx::query_as::<_, (i32, String)>(
        r#"
        SELECT order_id, provider
        FROM payments
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(payment_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((order_id, provider)) = row else {
        bail!("Payment {payment_id} does not exist.");
    };

    if is_gateway_provider(&provider) {
        bail!("Gateway-managed payments cannot be deleted.");
    }

    sqlx::query("DELETE FROM invoice_payments WHERE payment_id = $1")
        .bind(payment_id)
        .execute(&mut *tx)
        .await?;

    sqlx::query(
        r#"
        DELETE FROM payments
        WHERE id = $1
        "#,
    )
    .bind(payment_id)
    .execute(&mut *tx)
    .await?;

    sync_order_payment_status_for_payment(&mut tx, order_id, None).await?;

    tx.commit().await?;

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayPaymentStatus {
    Pending,
    Captured,
    Failed,
}

#[derive(Debug, Clone)]
pub struct VerifiedGatewayPaymentEvent<'a> {
    pub provider: &'a str,
    pub event_key: &'a str,
    pub provider_order_id: &'a str,
    pub provider_request_id: &'a str,
    pub provider_payment_id: &'a str,
    pub amount_cents: i32,
    pub currency: &'a str,
    pub status: GatewayPaymentStatus,
    pub message: &'a str,
    pub payload_sha256: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayEventOutcome {
    Applied,
    Duplicate,
}

/// `GatewayEventOutcome` plus the one signal the customer-email hook needs: the order whose
/// payment THIS event transitioned to Captured. `None` for duplicates and non-capture events,
/// so exactly-once receipt sending falls out of the webhook's own idempotency.
#[derive(Debug, Clone)]
pub struct VerifiedGatewayEventOutcome {
    pub event: GatewayEventOutcome,
    pub newly_captured_order_id: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct GatewayPaymentRecord {
    pub payment_id: i32,
    pub order_id: i32,
    pub provider: String,
    pub provider_order_id: String,
    pub provider_request_id: String,
    pub provider_payment_id: String,
    pub amount_cents: i32,
    pub amount_refunded_cents: i32,
    pub currency: String,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct GatewayRefundPreparation {
    pub refund_id: i64,
    pub payment: GatewayPaymentRecord,
    pub amount_cents: i32,
    pub currency: String,
    pub existing_status: Option<String>,
    pub existing_provider_refund_id: String,
}

fn gateway_idempotency_key(provider: &str, provider_order_id: &str) -> Result<String> {
    let provider = provider.trim().to_ascii_lowercase();
    let provider_order_id = provider_order_id.trim();
    if provider.is_empty()
        || provider.len() > 32
        || !provider
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        bail!("Payment provider identifier is invalid.");
    }
    if provider_order_id.is_empty() || provider_order_id.len() > 96 {
        bail!("Provider order reference is invalid.");
    }
    Ok(format!("{provider}:{provider_order_id}"))
}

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
    let event_key = format!(
        "legacy:{}:{}:{}",
        provider_order_id.trim(),
        txn_trimmed,
        status_label.to_ascii_lowercase()
    );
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

                sync_order_payment_status_for_payment(&mut tx, order_id, Some(payment_id)).await?;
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
        VALUES ($1, $2, $3, $4, $5, $6, '', $7)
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
                sync_order_payment_status_for_payment(&mut tx, order_id, Some(payment_id)).await?;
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
    })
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

pub async fn prepare_gateway_refund(
    pool: &PgPool,
    payment_id: i32,
    provider: &str,
    requested_amount_cents: Option<i32>,
    idempotency_key: &str,
    requested_by: &str,
) -> Result<GatewayRefundPreparation> {
    let provider = provider.trim().to_ascii_lowercase();
    let idempotency_key = idempotency_key.trim();
    if idempotency_key.is_empty() || idempotency_key.len() > 128 {
        bail!("Refund idempotency key is required and must be 128 characters or fewer.");
    }
    let mut tx = pool.begin().await?;
    let row = sqlx::query_as::<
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
        FROM payments WHERE id = $1 FOR UPDATE
        "#,
    )
    .bind(payment_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Payment {payment_id} does not exist."))?;
    let payment = GatewayPaymentRecord {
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
    };
    if payment.provider != provider || payment.provider_payment_id.is_empty() {
        bail!("Payment is not a refundable transaction for this provider.");
    }
    if payment.status != "Captured" && payment.status != "Refunded" {
        bail!("Only a captured payment can be refunded.");
    }
    let existing = sqlx::query_as::<_, (i64, i32, i32, String, String)>(
        r#"
        SELECT id, payment_id, amount_cents, status, provider_refund_id
        FROM payment_refunds
        WHERE provider = $1 AND idempotency_key = $2
        FOR UPDATE
        "#,
    )
    .bind(&provider)
    .bind(idempotency_key)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((refund_id, existing_payment_id, existing_amount, status, provider_refund_id)) =
        existing
    {
        if existing_payment_id != payment_id {
            bail!("Refund idempotency key belongs to another payment.");
        }
        if requested_amount_cents.is_some_and(|amount| amount != existing_amount) {
            bail!("Refund idempotency key is already associated with a different amount.");
        }
        tx.commit().await?;
        return Ok(GatewayRefundPreparation {
            refund_id,
            currency: payment.currency.clone(),
            payment,
            amount_cents: existing_amount,
            existing_status: Some(status),
            existing_provider_refund_id: provider_refund_id,
        });
    }

    let has_unknown_refund = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM payment_refunds WHERE payment_id = $1 AND status = 'Unknown')",
    )
    .bind(payment_id)
    .fetch_one(&mut *tx)
    .await?;
    if has_unknown_refund {
        bail!(
            "A previous refund attempt for this payment has an uncertain outcome; reconcile it before issuing another refund."
        );
    }

    let pending_refund_cents = sqlx::query_scalar::<_, i64>(
        "SELECT COALESCE(SUM(amount_cents), 0)::bigint FROM payment_refunds WHERE payment_id = $1 AND status = 'Pending'",
    )
    .bind(payment_id)
    .fetch_one(&mut *tx)
    .await?;

    let remaining = i32::try_from(
        (i64::from(payment.amount_cents)
            - i64::from(payment.amount_refunded_cents)
            - pending_refund_cents)
            .max(0),
    )
    .unwrap_or(0);
    let amount_cents = requested_amount_cents.unwrap_or(remaining);
    if amount_cents <= 0 || amount_cents > remaining {
        bail!("Refund amount exceeds the refundable payment balance.");
    }

    let refund_id = sqlx::query_scalar::<_, i64>(
        r#"
        INSERT INTO payment_refunds
            (payment_id, provider, idempotency_key, amount_cents, currency, status, requested_by)
        VALUES ($1, $2, $3, $4, $5, 'Pending', $6)
        RETURNING id
        "#,
    )
    .bind(payment_id)
    .bind(&provider)
    .bind(idempotency_key)
    .bind(amount_cents)
    .bind(&payment.currency)
    .bind(requested_by.trim())
    .fetch_one(&mut *tx)
    .await?;
    let currency = payment.currency.clone();
    tx.commit().await?;
    Ok(GatewayRefundPreparation {
        refund_id,
        payment,
        amount_cents,
        currency,
        existing_status: None,
        existing_provider_refund_id: String::new(),
    })
}

pub async fn complete_gateway_refund(
    pool: &PgPool,
    refund_id: i64,
    provider_refund_id: &str,
    provider_payment_id: &str,
    amount_cents: i32,
    currency: &str,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let payment_id =
        sqlx::query_scalar::<_, i32>("SELECT payment_id FROM payment_refunds WHERE id = $1")
            .bind(refund_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Unknown refund request."))?;

    // Lock `payments` before `payment_refunds` to match `prepare_gateway_refund` and prevent AB-BA deadlocks.
    let (order_id, expected_payment_id, paid_cents, refunded_cents) =
        sqlx::query_as::<_, (i32, String, i32, i32)>(
            "SELECT order_id, provider_payment_id, amount_cents, amount_refunded_cents FROM payments WHERE id = $1 FOR UPDATE",
        )
        .bind(payment_id)
        .fetch_one(&mut *tx)
        .await?;

    let (expected_amount, expected_currency, refund_status) =
        sqlx::query_as::<_, (i32, String, String)>(
            "SELECT amount_cents, currency, status FROM payment_refunds WHERE id = $1 FOR UPDATE",
        )
        .bind(refund_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Unknown refund request."))?;
    if refund_status == "Succeeded" {
        tx.commit().await?;
        return Ok(());
    }
    if refund_status != "Pending" {
        bail!("Refund is not pending and cannot be completed.");
    }
    if provider_refund_id.trim().is_empty()
        || expected_payment_id != provider_payment_id.trim()
        || expected_amount != amount_cents
        || expected_currency != normalize_gateway_currency(currency)?
    {
        bail!("Refund response does not match the requested payment, amount or currency.");
    }
    let next_refunded = refunded_cents
        .checked_add(amount_cents)
        .ok_or_else(|| anyhow::anyhow!("Refund total exceeds the supported maximum."))?;
    if next_refunded > paid_cents {
        bail!("Refund response exceeds the captured payment amount.");
    }
    sqlx::query(
        "UPDATE payment_refunds SET provider_refund_id = $1, status = 'Succeeded', updated_at = now() WHERE id = $2",
    )
    .bind(provider_refund_id.trim())
    .bind(refund_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        r#"
        UPDATE payments
        SET amount_refunded_cents = $1,
            status = CASE WHEN $1 = amount_cents THEN 'Refunded' ELSE 'Captured' END,
            updated_at = now()
        WHERE id = $2
        "#,
    )
    .bind(next_refunded)
    .bind(payment_id)
    .execute(&mut *tx)
    .await?;
    sync_order_payment_status_for_payment(&mut tx, order_id, Some(payment_id)).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn settle_reconciled_gateway_refunds(
    pool: &PgPool,
    payment_id: i32,
    provider_refunded_cents: Option<i32>,
    provider_reports_refunded: bool,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let (order_id, paid_cents, local_refunded_cents) = sqlx::query_as::<_, (i32, i32, i32)>(
        "SELECT order_id, amount_cents, amount_refunded_cents FROM payments WHERE id = $1 FOR UPDATE",
    )
    .bind(payment_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Payment {payment_id} does not exist."))?;

    let unresolved = sqlx::query_as::<_, (i64, i32)>(
        r#"
        SELECT id, amount_cents
        FROM payment_refunds
        WHERE payment_id = $1 AND status IN ('Unknown', 'Pending')
        ORDER BY id
        FOR UPDATE
        "#,
    )
    .bind(payment_id)
    .fetch_all(&mut *tx)
    .await?;

    if unresolved.is_empty() {
        tx.commit().await?;
        return Ok(());
    }

    let target_refunded = if let Some(provider_total) = provider_refunded_cents {
        provider_total
    } else if provider_reports_refunded {
        paid_cents
    } else {
        tx.commit().await?;
        return Ok(());
    };

    if target_refunded == local_refunded_cents && provider_refunded_cents == Some(0) {
        sqlx::query(
            r#"
            UPDATE payment_refunds
            SET status = 'Failed',
                failure_reason = CASE
                    WHEN failure_reason = '' THEN 'Reconciled with provider: no refund recorded.'
                    ELSE failure_reason
                END,
                updated_at = now()
            WHERE payment_id = $1 AND status IN ('Unknown', 'Pending')
            "#,
        )
        .bind(payment_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(());
    }

    let delta = target_refunded - local_refunded_cents;
    let unresolved_sum: i64 = unresolved.iter().map(|(_, amt)| i64::from(*amt)).sum();
    if delta > 0 && target_refunded <= paid_cents && i64::from(delta) == unresolved_sum {
        sqlx::query(
            r#"
            UPDATE payment_refunds
            SET status = 'Succeeded',
                failure_reason = '',
                updated_at = now()
            WHERE payment_id = $1 AND status IN ('Unknown', 'Pending')
            "#,
        )
        .bind(payment_id)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            r#"
            UPDATE payments
            SET amount_refunded_cents = $1,
                status = CASE WHEN $1 = amount_cents THEN 'Refunded' ELSE 'Captured' END,
                updated_at = now()
            WHERE id = $2
            "#,
        )
        .bind(target_refunded)
        .bind(payment_id)
        .execute(&mut *tx)
        .await?;

        sync_order_payment_status_for_payment(&mut tx, order_id, Some(payment_id)).await?;
    }

    tx.commit().await?;
    Ok(())
}

pub async fn fail_gateway_refund(
    pool: &PgPool,
    refund_id: i64,
    failure_reason: &str,
    uncertain: bool,
) -> Result<()> {
    sqlx::query(
        r#"
        UPDATE payment_refunds
        SET status = $1, failure_reason = $2, updated_at = now()
        WHERE id = $3 AND status = 'Pending'
        "#,
    )
    .bind(if uncertain { "Unknown" } else { "Failed" })
    .bind(failure_reason.trim())
    .bind(refund_id)
    .execute(pool)
    .await?;
    Ok(())
}

fn normalize_gateway_currency(currency: &str) -> Result<String> {
    let currency = currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
        bail!("Payment currency is invalid.");
    }
    Ok(currency)
}

async fn sync_order_payment_status_for_payment(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i32,
    triggering_payment_id: Option<i32>,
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

    let next_payment_status =
        if total_collected >= i64::from(order_total_cents) && order_total_cents > 0 {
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
        if (stock_released || offers_released || is_canceled)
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

async fn release_unpaid_order_stock(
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

async fn resolve_late_paid_stock(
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

    if !stock_released {
        return Ok(notes.join(" "));
    }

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
            let quantity = i32::try_from(quantity)
                .map_err(|_| anyhow::anyhow!("Order quantity exceeds the supported maximum."))?;
            sqlx::query("UPDATE products SET stock_quantity = stock_quantity - $1 WHERE id = $2")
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

    Ok(notes.join(" "))
}

async fn reacquire_released_offers(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i32,
) -> Result<bool> {
    let redemptions = sqlx::query_as::<_, (Option<i32>, Option<i32>)>(
        r#"
        SELECT promotion_id, voucher_id
        FROM order_offer_redemptions
        WHERE order_id = $1
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut all_within_limit = true;
    for (promotion_id, voucher_id) in redemptions {
        if let Some(promotion_id) = promotion_id {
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
        if let Some(voucher_id) = voucher_id {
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
    }

    sqlx::query("UPDATE orders SET offers_released_at = NULL WHERE id = $1")
        .bind(order_id)
        .execute(&mut **tx)
        .await?;

    Ok(all_within_limit)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NormalizedCreatePaymentInput {
    order_id: i32,
    idempotency_key: String,
    amount_cents: i32,
    method: String,
    status: String,
    reference: String,
    notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NormalizedUpdatePaymentInput {
    amount_cents: i32,
    method: String,
    status: String,
    reference: String,
    notes: String,
}

fn normalize_create_payment_input(
    input: &CreatePaymentInput,
) -> Result<NormalizedCreatePaymentInput> {
    let method = input.method.trim();
    let status = normalize_payment_status(&input.status)?;
    let reference = input.reference.trim();
    let notes = input.notes.trim();
    let idempotency_key = input.idempotency_key.trim();

    validate_payment_input(
        input.order_id,
        input.amount_cents,
        method,
        &status,
        idempotency_key,
    )?;

    Ok(NormalizedCreatePaymentInput {
        order_id: input.order_id,
        idempotency_key: idempotency_key.to_string(),
        amount_cents: input.amount_cents,
        method: method.to_string(),
        status,
        reference: reference.to_string(),
        notes: notes.to_string(),
    })
}

fn normalize_update_payment_input(
    input: &UpdatePaymentInput,
) -> Result<NormalizedUpdatePaymentInput> {
    let method = input.method.trim();
    let status = normalize_payment_status(&input.status)?;
    let reference = input.reference.trim();
    let notes = input.notes.trim();

    validate_payment_input(1, input.amount_cents, method, &status, "existing-payment")?;

    Ok(NormalizedUpdatePaymentInput {
        amount_cents: input.amount_cents,
        method: method.to_string(),
        status,
        reference: reference.to_string(),
        notes: notes.to_string(),
    })
}

fn normalize_payment_status(status: &str) -> Result<String> {
    match status.trim().to_ascii_lowercase().as_str() {
        "pending" => Ok("Pending".to_string()),
        "captured" => Ok("Captured".to_string()),
        "refunded" => Ok("Refunded".to_string()),
        "failed" => Ok("Failed".to_string()),
        "void" => Ok("Void".to_string()),
        _ => bail!("Payment status must be Pending, Captured, Refunded, Failed or Void."),
    }
}

fn validate_payment_input(
    order_id: i32,
    amount_cents: i32,
    method: &str,
    status: &str,
    idempotency_key: &str,
) -> Result<()> {
    if order_id <= 0 {
        bail!("Select a valid order for the payment.");
    }

    if amount_cents <= 0 {
        bail!("Payment amount must be greater than zero.");
    }

    if method.is_empty() {
        bail!("Payment method is required.");
    }

    if status.is_empty() {
        bail!("Payment status is required.");
    }

    if idempotency_key.is_empty() {
        bail!("Idempotency key is required.");
    }

    if idempotency_key.len() > 128 {
        bail!("Idempotency key must be 128 characters or fewer.");
    }

    Ok(())
}

fn payment_matches_create_input(payment: &Payment, input: &NormalizedCreatePaymentInput) -> bool {
    payment.order_id == input.order_id
        && payment.idempotency_key == input.idempotency_key
        && payment.amount_cents == input.amount_cents
        && payment.method == input.method
        && payment.status == input.status
        && payment.reference == input.reference
        && payment.notes == input.notes
}

async fn validate_payment_capacity(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i32,
    amount_cents: i32,
    status: &str,
    excluding_payment_id: Option<i32>,
) -> Result<()> {
    let order_row = sqlx::query_as::<_, (i32, String, String)>(
        r#"
        SELECT COALESCE(meta.total_cents, orders.subtotal_cents),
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

    let Some((order_total_cents, fulfillment_status, sales_status)) = order_row else {
        bail!("Order {order_id} does not exist.");
    };

    if status != "Captured" {
        return Ok(());
    }

    if fulfillment_status == "canceled" || sales_status == "cancelled" {
        bail!("Cannot record a captured payment for a canceled order.");
    }

    let captured_total_cents = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COALESCE(SUM(GREATEST(amount_cents - amount_refunded_cents, 0)), 0)
        FROM payments
        WHERE order_id = $1
          AND status = 'Captured'
          AND ($2::integer IS NULL OR id <> $2)
        "#,
    )
    .bind(order_id)
    .bind(excluding_payment_id)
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

    let next_total = captured_total_cents + manual_invoice_paid + i64::from(amount_cents);
    if next_total > i64::from(order_total_cents) {
        bail!("Captured payments cannot exceed the order total.");
    }

    Ok(())
}

#[cfg(test)]
mod payment_tests {
    use super::*;

    fn create_payment_input() -> CreatePaymentInput {
        CreatePaymentInput {
            order_id: 42,
            idempotency_key: "pay-42-capture-1".to_string(),
            amount_cents: 12_500,
            method: "  Card  ".to_string(),
            status: "captured".to_string(),
            reference: "  ch_123  ".to_string(),
            notes: "  Terminal approved  ".to_string(),
        }
    }

    fn existing_payment() -> Payment {
        Payment {
            id: 7,
            order_id: 42,
            order_customer_name: "Falcon Builders".to_string(),
            order_customer_email: "ap@falconbuilders.com".to_string(),
            order_subtotal_cents: 12_500,
            idempotency_key: "pay-42-capture-1".to_string(),
            amount_cents: 12_500,
            amount_refunded_cents: 0,
            provider: "manual".to_string(),
            method: "Card".to_string(),
            status: "Captured".to_string(),
            reference: "ch_123".to_string(),
            notes: "Terminal approved".to_string(),
            processed_at: Some("2026-07-01 08:30:00+00".to_string()),
            created_at: "2026-07-01 08:30:00+00".to_string(),
            updated_at: "2026-07-01 08:30:00+00".to_string(),
        }
    }

    #[test]
    fn create_payment_normalization_trims_and_normalizes_status() {
        let normalized = normalize_create_payment_input(&create_payment_input()).unwrap();

        assert_eq!(normalized.method, "Card");
        assert_eq!(normalized.status, "Captured");
        assert_eq!(normalized.reference, "ch_123");
        assert_eq!(normalized.notes, "Terminal approved");
    }

    #[test]
    fn idempotent_payment_accepts_identical_replay() {
        let normalized = normalize_create_payment_input(&create_payment_input()).unwrap();

        assert!(payment_matches_create_input(
            &existing_payment(),
            &normalized
        ));
    }

    #[test]
    fn idempotent_payment_rejects_payload_drift() {
        let mut input = create_payment_input();
        input.amount_cents = 9_500;
        let normalized = normalize_create_payment_input(&input).unwrap();

        assert!(!payment_matches_create_input(
            &existing_payment(),
            &normalized
        ));
    }

    #[test]
    fn payment_validation_requires_idempotency_key() {
        let mut input = create_payment_input();
        input.idempotency_key = " ".to_string();

        let error = normalize_create_payment_input(&input).unwrap_err();

        assert!(error.to_string().contains("Idempotency key"));
    }

    #[test]
    fn gateway_keys_isolate_provider_namespaces() {
        assert_eq!(
            gateway_idempotency_key("hitpay", "EKW-42").unwrap(),
            "hitpay:EKW-42"
        );
        assert_eq!(
            gateway_idempotency_key("senangpay", "EKW-42").unwrap(),
            "senangpay:EKW-42"
        );
        assert!(gateway_idempotency_key("bad/provider", "EKW-42").is_err());
    }
}
