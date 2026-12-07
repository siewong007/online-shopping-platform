use std::sync::atomic::Ordering;

use axum::{Json, extract::State, http::StatusCode};

use crate::{app_state::AppState, error};

use super::dto::HealthResponse;

// Version targets surfaced by the readiness probe. REACT_TARGET must mirror the version pinned
// in frontend/package.json — bump both together so drift is visible in review.
const RUST_TARGET: &str = match option_env!("CARGO_PKG_RUST_VERSION") {
    Some(version) => version,
    None => "1.95.0",
};
const REACT_TARGET: &str = "19.3.1";

pub async fn health(
    State(state): State<AppState>,
) -> Result<Json<HealthResponse>, error::HttpError> {
    // This is a readiness check, not merely a process check. A previous production release
    // returned 200 here while storefront queries failed because a migration was missing.
    // Keep the probe cheap while touching the critical schema used by catalogue, checkout,
    // payment capture and stock recovery.
    // Verify the critical schema once per process (with `WHERE FALSE` so Postgres
    // constant-folds the join tree without invoking GEQO), then probe connectivity
    // cheaply with `SELECT 1` on steady-state health checks.
    if !state.schema_verified.load(Ordering::Acquire) {
        sqlx::query(
            r#"
            SELECT payments.provider,
                   payments.provider_request_id,
                   orders.stock_released_at,
                   orders.stock_reacquired_at,
                   orders.customer_phone,
                   orders.loyalty_awarded_at,
                   orders.loyalty_points_awarded,
                   orders.loyalty_spend_awarded_cents,
                   orders.loyalty_email,
                   orders.offers_released_at,
                   order_sales_meta.tax_rate_bps,
                   invoices.shipping_cents,
                   invoice_payments.payment_id,
                   products.source_item_code,
                   products.shipping_class,
                   product_reviews.id,
                   product_image_metadata.product_id,
                   product_image_history.id,
                   shipping_services.code,
                   shipping_service_rates.shipping_class,
                   order_shipping_addresses.order_id,
                   shipments.id,
                   customer_sessions.user_agent,
                   customer_sessions.last_seen_at,
                   customer_sessions.mfa_verified_at,
                   admin_sessions.mfa_verified_at,
                   admin_sessions.last_seen_at,
                   admin_mfa_factors.admin_user_id,
                   customer_mfa_factors.customer_account_id,
                   payment_activation_grants.id,
                   payment_gateway_events.id,
                   payment_refunds.id,
                   payment_stock_exceptions.id,
                   payment_stock_exceptions.resolved_by,
                   order_returns.id,
                   order_return_items.id,
                   portal_lookup_attempts.id,
                   admin_login_failures.id,
                   email_outbox.id,
                   customer_password_reset_tokens.id,
                   customer_auth_throttles.id
            FROM payments
            CROSS JOIN orders
            CROSS JOIN order_sales_meta
            CROSS JOIN invoices
            CROSS JOIN invoice_payments
            CROSS JOIN products
            CROSS JOIN product_image_metadata
            CROSS JOIN product_image_history
            CROSS JOIN shipping_services
            CROSS JOIN shipping_service_rates
            CROSS JOIN order_shipping_addresses
            CROSS JOIN shipments
            CROSS JOIN customer_sessions
            CROSS JOIN admin_sessions
            CROSS JOIN admin_mfa_factors
            CROSS JOIN customer_mfa_factors
            CROSS JOIN payment_activation_grants
            CROSS JOIN payment_gateway_events
            CROSS JOIN payment_refunds
            CROSS JOIN payment_stock_exceptions
            CROSS JOIN order_returns
            CROSS JOIN order_return_items
            CROSS JOIN portal_lookup_attempts
            CROSS JOIN admin_login_failures
            CROSS JOIN email_outbox
            CROSS JOIN customer_password_reset_tokens
            CROSS JOIN customer_auth_throttles
            LEFT JOIN product_reviews ON product_reviews.product_id = products.id
            WHERE FALSE
            "#,
        )
        .execute(&state.pool)
        .await
        .map_err(|health_error| {
            tracing::error!(%health_error, "readiness schema check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "Service is not ready.".to_string(),
            )
        })?;
        state.schema_verified.store(true, Ordering::Release);
    } else {
        sqlx::query("SELECT 1")
            .execute(&state.pool)
            .await
            .map_err(|health_error| {
                tracing::error!(%health_error, "database readiness ping failed");
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Service is not ready.".to_string(),
                )
            })?;
    }

    Ok(Json(HealthResponse {
        status: "ok",
        rust_target: RUST_TARGET,
        react_target: REACT_TARGET,
        postgres_target: "19beta1",
    }))
}
