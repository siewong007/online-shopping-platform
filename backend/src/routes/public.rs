use axum::{
    Router, middleware,
    routing::{delete, get, post},
};

use crate::{
    app_state::AppState,
    modules::{
        customer_auth, customer_portal, offers, orders, payments, reviews, storefront, support,
    },
    rate_limit,
    routes::middleware::require_public_storefront_enabled,
    turnstile,
};

pub(super) fn router(state: &AppState) -> Router<AppState> {
    let turnstile_layer = middleware::from_fn_with_state(state.clone(), turnstile::verify);
    let rate_limit_layer = middleware::from_fn_with_state(state.clone(), rate_limit::limit);
    let storefront_enabled_layer =
        middleware::from_fn_with_state(state.clone(), require_public_storefront_enabled);

    // Shopper-facing catalog, cart quotes, accounts, reviews, portal, and support routes all fail
    // closed (404) while `PUBLIC_STOREFRONT_ENABLED=false` (showcase-only deployments).
    let shop_routes = Router::new()
        .route("/api/storefront", get(storefront::controller::storefront))
        .route(
            "/api/storefront/products/{product_id}",
            get(reviews::controller::product_detail),
        )
        .route("/api/offers", get(offers::controller::public_offers))
        .route(
            "/api/support/conversations",
            post(support::controller::create_conversation).route_layer(turnstile_layer.clone()),
        )
        .route(
            "/api/support/conversation",
            get(support::controller::support_conversation)
                .put(support::controller::close_conversation),
        )
        .route(
            "/api/support/messages",
            get(support::controller::support_messages)
                .post(support::controller::post_guest_message)
                .route_layer(turnstile_layer.clone()),
        )
        .route(
            "/api/customer-portal/lookup",
            get(customer_portal::controller::lookup_customer_portal),
        )
        // Deliberately unprotected by Turnstile: the storefront re-quotes automatically on every
        // cart change and Turnstile tokens are single-use; the rate limiter stays this route's gate.
        .route("/api/checkout/quote", post(orders::controller::quote))
        .route(
            "/api/account/register",
            post(customer_auth::controller::register).route_layer(turnstile_layer.clone()),
        )
        .route(
            "/api/account/login",
            post(customer_auth::controller::login).route_layer(turnstile_layer.clone()),
        )
        .route(
            "/api/account/password-reset/request",
            post(customer_auth::controller::request_password_reset)
                .route_layer(turnstile_layer.clone()),
        )
        .route(
            "/api/account/password-reset/confirm",
            post(customer_auth::controller::confirm_password_reset),
        )
        .route(
            "/api/account/logout",
            post(customer_auth::controller::logout),
        )
        .route("/api/account/me", get(customer_auth::controller::me))
        .route(
            "/api/account/sessions",
            get(customer_auth::controller::sessions),
        )
        .route(
            "/api/account/sessions/others",
            delete(customer_auth::controller::logout_other_sessions),
        )
        .route(
            "/api/account/sessions/{session_id}",
            delete(customer_auth::controller::logout_session),
        )
        .route(
            "/api/account/products/{product_id}/reviews",
            post(reviews::controller::create_review).route_layer(turnstile_layer.clone()),
        )
        .route(
            "/api/customer-portal/me/membership",
            get(customer_portal::controller::membership),
        )
        .route(
            "/api/customer-portal/me/benefits",
            get(customer_portal::controller::benefits),
        )
        .route(
            "/api/customer-portal/me/transactions",
            get(customer_portal::controller::transactions),
        )
        .route_layer(storefront_enabled_layer)
        .route_layer(rate_limit_layer.clone());

    // Unauthenticated surfaces a bot can hammer cheaply sit behind the fixed-window per-IP
    // limiter. Provider webhooks and `/api/health` stay outside it.
    let public = Router::new()
        .route(
            "/api/storefront/sitemap.xml",
            get(storefront::controller::sitemap),
        )
        .route(
            "/api/checkout",
            post(orders::controller::checkout).route_layer(turnstile_layer.clone()),
        )
        .route(
            "/api/checkout/payment",
            post(payments::controller::checkout_with_gateway).route_layer(turnstile_layer),
        )
        .route_layer(rate_limit_layer);

    Router::new().merge(shop_routes).merge(public)
}
