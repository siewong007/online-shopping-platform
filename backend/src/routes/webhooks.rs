use axum::{Router, routing::post};

use crate::{app_state::AppState, modules::payments};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/payments/senangpay/callback",
            post(payments::controller::senangpay_callback),
        )
        .route(
            "/api/payments/hitpay/webhook",
            post(payments::controller::hitpay_webhook),
        )
}
