use super::sync::sync_order_payment_status_for_payment;
use super::{GatewayPaymentRecord, GatewayRefundPreparation, normalize_gateway_currency};
use anyhow::{Result, bail};
use sqlx::PgPool;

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

    let has_pending_refund = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM payment_refunds WHERE payment_id = $1 AND status = 'Pending')",
    )
    .bind(payment_id)
    .fetch_one(&mut *tx)
    .await?;
    if has_pending_refund {
        bail!(
            "Another refund request for this payment is currently in progress; wait for it to finish or reconcile before issuing another refund."
        );
    }

    let remaining = i32::try_from(
        (i64::from(payment.amount_cents) - i64::from(payment.amount_refunded_cents)).max(0),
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
        if !provider_refund_id.trim().is_empty() {
            sqlx::query(
                "UPDATE payment_refunds SET provider_refund_id = $1, updated_at = now() WHERE id = $2 AND provider_refund_id = ''",
            )
            .bind(provider_refund_id.trim())
            .bind(refund_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        return Ok(());
    }
    if !matches!(refund_status.as_str(), "Pending" | "Unknown" | "Failed") {
        bail!("Refund is in an unsupported state and cannot be completed.");
    }
    if refund_status != "Pending" {
        tracing::warn!(
            refund_id,
            payment_id,
            previous_status = %refund_status,
            "completing provider-confirmed refund after reconciliation/failure state"
        );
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
        "UPDATE payment_refunds SET provider_refund_id = $1, status = 'Succeeded', failure_reason = '', updated_at = now() WHERE id = $2",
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
    let _ = settle_reconciled_gateway_refunds_with_delta(
        pool,
        payment_id,
        provider_refunded_cents,
        provider_reports_refunded,
    )
    .await?;
    Ok(())
}

pub async fn settle_reconciled_gateway_refunds_with_delta(
    pool: &PgPool,
    payment_id: i32,
    provider_refunded_cents: Option<i32>,
    provider_reports_refunded: bool,
) -> Result<i32> {
    let mut tx = pool.begin().await?;
    let delta = settle_reconciled_gateway_refunds_tx(
        &mut tx,
        payment_id,
        provider_refunded_cents,
        provider_reports_refunded,
    )
    .await?;
    tx.commit().await?;
    Ok(delta)
}

/// Reconciles gateway refund state inside an existing database transaction so webhook/reconcile
/// deduplication and refund settlement commit or roll back atomically.
pub(crate) async fn settle_reconciled_gateway_refunds_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    payment_id: i32,
    provider_refunded_cents: Option<i32>,
    provider_reports_refunded: bool,
) -> Result<i32> {
    let (order_id, paid_cents, local_refunded_cents, provider, currency) =
        sqlx::query_as::<_, (i32, i32, i32, String, String)>(
            "SELECT order_id, amount_cents, amount_refunded_cents, provider, currency FROM payments WHERE id = $1 FOR UPDATE",
        )
        .bind(payment_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Payment {payment_id} does not exist."))?;

    let unresolved = sqlx::query_as::<_, (i64, i32, String, bool)>(
        r#"
        SELECT id, amount_cents, status, (created_at < now() - interval '5 minutes') AS is_stale
        FROM payment_refunds
        WHERE payment_id = $1 AND status IN ('Unknown', 'Pending')
        ORDER BY id
        FOR UPDATE
        "#,
    )
    .bind(payment_id)
    .fetch_all(&mut **tx)
    .await?;

    let target_refunded = if let Some(provider_total) = provider_refunded_cents {
        provider_total
    } else if provider_reports_refunded {
        paid_cents
    } else {
        return Ok(0);
    };

    // Only auto-fail 'Unknown' rows or stale (>5m) 'Pending' rows when the provider shows no
    // unrecorded refund delta; never interrupt a fresh in-flight 'Pending' refund HTTP call.
    if target_refunded == local_refunded_cents {
        let stale_or_unknown_ids: Vec<i64> = unresolved
            .iter()
            .filter_map(|(id, _, status, is_stale)| {
                (status == "Unknown" || *is_stale).then_some(*id)
            })
            .collect();
        if !stale_or_unknown_ids.is_empty() {
            sqlx::query(
                r#"
                UPDATE payment_refunds
                SET status = 'Failed',
                    failure_reason = CASE
                        WHEN failure_reason = '' THEN 'Reconciled with provider: no refund recorded.'
                        ELSE failure_reason
                    END,
                    updated_at = now()
                WHERE id = ANY($1)
                "#,
            )
            .bind(stale_or_unknown_ids.as_slice())
            .execute(&mut **tx)
            .await?;
        }
        return Ok(0);
    }

    let delta = target_refunded - local_refunded_cents;
    let mut newly_refunded = 0;
    if delta > 0 && target_refunded <= paid_cents {
        let unresolved_sum: i64 = unresolved
            .iter()
            .map(|(_, amt, _, _)| i64::from(*amt))
            .sum();
        let stale_or_unknown_ids: Vec<i64> = unresolved
            .iter()
            .filter_map(|(id, _, status, is_stale)| {
                (status == "Unknown" || *is_stale).then_some(*id)
            })
            .collect();
        let stale_or_unknown_sum: i64 = unresolved
            .iter()
            .filter_map(|(_, amt, status, is_stale)| {
                (status == "Unknown" || *is_stale).then_some(i64::from(*amt))
            })
            .sum();

        let matched_fifo_ids: Option<Vec<i64>> = if !unresolved.is_empty() {
            if let Some((exact_id, _, _, _)) =
                unresolved.iter().find(|(_, amt, _, _)| *amt == delta)
            {
                Some(vec![*exact_id])
            } else {
                let mut acc = 0_i64;
                let mut prefix_ids = Vec::new();
                for (id, amt, _, _) in &unresolved {
                    acc += i64::from(*amt);
                    prefix_ids.push(*id);
                    if acc >= i64::from(delta) {
                        break;
                    }
                }
                if acc == i64::from(delta) {
                    Some(prefix_ids)
                } else {
                    None
                }
            }
        } else {
            None
        };

        if !unresolved.is_empty() && i64::from(delta) == unresolved_sum {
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
            .execute(&mut **tx)
            .await?;
        } else if !stale_or_unknown_ids.is_empty() && i64::from(delta) == stale_or_unknown_sum {
            sqlx::query(
                r#"
                UPDATE payment_refunds
                SET status = 'Succeeded',
                    failure_reason = '',
                    updated_at = now()
                WHERE id = ANY($1)
                "#,
            )
            .bind(stale_or_unknown_ids.as_slice())
            .execute(&mut **tx)
            .await?;
        } else if let Some(matched_ids) = matched_fifo_ids {
            sqlx::query(
                r#"
                UPDATE payment_refunds
                SET status = 'Succeeded',
                    failure_reason = '',
                    updated_at = now()
                WHERE id = ANY($1)
                "#,
            )
            .bind(matched_ids.as_slice())
            .execute(&mut **tx)
            .await?;
        } else {
            let synthetic_delta = if !unresolved.is_empty() && i64::from(delta) > unresolved_sum {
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
                .execute(&mut **tx)
                .await?;
                i32::try_from(i64::from(delta) - unresolved_sum).unwrap_or(0)
            } else {
                delta
            };

            if synthetic_delta > 0 {
                // Reconcile out-of-band / HitPay dashboard refunds with an explicit audit row.
                let synthetic_key = format!(
                    "provider-reconcile:{payment_id}:{target_refunded}:{}",
                    uuid::Uuid::new_v4()
                );
                sqlx::query(
                    r#"
                    INSERT INTO payment_refunds
                        (payment_id, provider, idempotency_key, amount_cents, currency, status, requested_by)
                    VALUES ($1, $2, $3, $4, $5, 'Succeeded', 'provider-reconcile')
                    "#,
                )
                .bind(payment_id)
                .bind(&provider)
                .bind(&synthetic_key)
                .bind(synthetic_delta)
                .bind(&currency)
                .execute(&mut **tx)
                .await?;
            }
        }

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
        .execute(&mut **tx)
        .await?;

        sync_order_payment_status_for_payment(tx, order_id, Some(payment_id)).await?;
        newly_refunded = delta;
    }

    Ok(newly_refunded)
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
