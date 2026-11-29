mod admin;
mod middleware;
mod public;
mod webhooks;

use std::sync::Arc;

use axum::{
    Router,
    http::{
        HeaderName, HeaderValue, Method,
        header::{AUTHORIZATION, CONTENT_TYPE},
    },
    middleware as axum_middleware,
    routing::get,
};
use tokio::sync::Semaphore;
use tower_http::{compression::CompressionLayer, cors::CorsLayer, trace::TraceLayer};

use crate::{
    app_state::AppState,
    modules::{health, payments},
};

pub fn build_router(state: AppState, frontend_origin: HeaderValue) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(frontend_origin)
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        // Allowing the activation header only lets an operator present a secret they were
        // separately issued; it grants nothing on its own, and preflighting it is what makes a
        // controlled-mode UAT executable through the real storefront rather than a side channel.
        // The Turnstile header carries a one-shot bot-check token the widget issued; it
        // authorizes nothing beyond letting the middleware verify the submission.
        .allow_headers([
            CONTENT_TYPE,
            AUTHORIZATION,
            HeaderName::from_static(payments::activation::ACTIVATION_HEADER),
            HeaderName::from_static("cf-turnstile-token"),
        ]);

    let concurrency_semaphore = Arc::new(Semaphore::new(128));

    Router::new()
        .merge(public::router(&state))
        .route("/api/health", get(health::controller::health))
        .merge(admin::router(&state))
        .merge(webhooks::router())
        .with_state(state)
        .layer(CompressionLayer::new())
        .layer(axum_middleware::from_fn(middleware::security_headers))
        .layer(axum_middleware::from_fn(middleware::request_timeout))
        .layer(axum_middleware::from_fn(move |request, next| {
            middleware::concurrency_limit(Arc::clone(&concurrency_semaphore), request, next)
        }))
        .layer(TraceLayer::new_for_http())
        .layer(cors)
}
