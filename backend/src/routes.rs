use std::{sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{
        HeaderName, HeaderValue, Method, StatusCode,
        header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE},
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use serde_json::json;
use tokio::sync::Semaphore;
use tower_http::{compression::CompressionLayer, cors::CorsLayer, trace::TraceLayer};

use crate::{
    app_state::AppState,
    modules::{
        admin_users, audit, auth, catalog, customer_auth, customer_portal, dashboard, health,
        invoices, mfa, offers, orders, payments, permissions, reviews, sales, settings, storefront,
        support,
    },
    rate_limit, turnstile,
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

    let turnstile_layer = middleware::from_fn_with_state(state.clone(), turnstile::verify);
    let rate_limit_layer = middleware::from_fn_with_state(state.clone(), rate_limit::limit);
    let catalog_import_guard =
        middleware::from_fn_with_state(state.clone(), require_catalog_import_permission);
    let product_image_import_guard =
        middleware::from_fn_with_state(state.clone(), require_product_image_import_permission);
    let concurrency_semaphore = Arc::new(Semaphore::new(128));

    // Unauthenticated surfaces a bot can hammer cheaply sit behind the fixed-window per-IP
    // limiter. Provider webhooks and `/api/health` stay outside it.
    let public = Router::new()
        .route("/api/storefront", get(storefront::controller::storefront))
        .route(
            "/api/storefront/sitemap.xml",
            get(storefront::controller::sitemap),
        )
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
        .route(
            "/api/checkout",
            post(orders::controller::checkout).route_layer(turnstile_layer.clone()),
        )
        .route(
            "/api/checkout/payment",
            post(payments::controller::checkout_with_gateway).route_layer(turnstile_layer.clone()),
        )
        // Deliberately unprotected: the storefront re-quotes automatically on every cart change
        // and Turnstile tokens are single-use; the rate limiter stays this route's only gate.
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
        .route_layer(rate_limit_layer.clone());

    Router::new()
        .merge(public)
        .route("/api/health", get(health::controller::health))
        .route(
            "/api/customer-portal/me/membership",
            get(customer_portal::controller::membership).route_layer(rate_limit_layer.clone()),
        )
        .route(
            "/api/customer-portal/me/benefits",
            get(customer_portal::controller::benefits).route_layer(rate_limit_layer.clone()),
        )
        .route(
            "/api/customer-portal/me/transactions",
            get(customer_portal::controller::transactions).route_layer(rate_limit_layer.clone()),
        )
        .route(
            "/api/admin/login",
            post(auth::controller::login)
                .route_layer(turnstile_layer.clone())
                .route_layer(rate_limit_layer.clone()),
        )
        .route(
            "/api/admin/login/verify",
            post(mfa::controller::login_verify).route_layer(rate_limit_layer.clone()),
        )
        .route("/api/admin/logout", post(auth::controller::logout))
        .route(
            "/api/admin/mfa/enrollment",
            post(mfa::controller::begin_enrollment).route_layer(rate_limit_layer.clone()),
        )
        .route(
            "/api/admin/mfa/enrollment/verify",
            post(mfa::controller::confirm_enrollment).route_layer(rate_limit_layer.clone()),
        )
        .route(
            "/api/admin/mfa/disable",
            post(mfa::controller::disable_factor).route_layer(rate_limit_layer.clone()),
        )
        .route("/api/admin/mfa/status", get(mfa::controller::status))
        .route("/api/admin/me", get(auth::controller::me))
        .route(
            "/api/admin/me/password",
            put(admin_users::controller::change_own_password).route_layer(rate_limit_layer),
        )
        .route(
            "/api/admin/users",
            get(admin_users::controller::list_users).post(admin_users::controller::create_user),
        )
        .route(
            "/api/admin/users/{user_id}",
            put(admin_users::controller::update_profile),
        )
        .route(
            "/api/admin/users/{user_id}/status",
            put(admin_users::controller::set_active),
        )
        .route(
            "/api/admin/users/{user_id}/password",
            put(admin_users::controller::admin_reset_password),
        )
        .route(
            "/api/admin/users/{user_id}/mfa",
            delete(mfa::controller::admin_reset_user_mfa),
        )
        .route(
            "/api/admin/dashboard",
            get(dashboard::controller::admin_dashboard),
        )
        .route(
            "/api/admin/audit-events",
            get(audit::controller::admin_audit_events),
        )
        .route(
            "/api/admin/support/conversations",
            get(support::controller::admin_inbox),
        )
        .route(
            "/api/admin/support/conversations/{conversation_id}",
            put(support::controller::update_admin_conversation),
        )
        .route(
            "/api/admin/support/conversations/{conversation_id}/messages",
            get(support::controller::admin_thread).post(support::controller::post_admin_message),
        )
        .route(
            "/api/admin/promotions",
            get(offers::controller::admin_promotions).post(offers::controller::create_promotion),
        )
        .route(
            "/api/admin/promotions/{promotion_id}",
            put(offers::controller::update_promotion).delete(offers::controller::delete_promotion),
        )
        .route(
            "/api/admin/vouchers",
            get(offers::controller::admin_vouchers).post(offers::controller::create_voucher),
        )
        .route(
            "/api/admin/vouchers/{voucher_id}",
            put(offers::controller::update_voucher).delete(offers::controller::delete_voucher),
        )
        .route(
            "/api/admin/orders",
            get(orders::controller::admin_orders).post(orders::controller::admin_create_order),
        )
        .route(
            "/api/admin/orders/{order_id}",
            put(orders::controller::admin_update_order)
                .delete(orders::controller::admin_delete_order),
        )
        .route(
            "/api/admin/orders/{order_id}/fulfillment",
            put(orders::controller::admin_update_order_fulfillment),
        )
        .route(
            "/api/admin/payments",
            get(payments::controller::admin_payments)
                .post(payments::controller::admin_create_payment),
        )
        .route(
            "/api/admin/payments/{payment_id}",
            put(payments::controller::admin_update_payment)
                .delete(payments::controller::admin_delete_payment),
        )
        .route("/api/admin/sales", get(sales::controller::admin_sales))
        .route(
            "/api/admin/sales/summary",
            get(sales::controller::admin_sales_summary),
        )
        .route(
            "/api/admin/sales/{order_id}",
            put(sales::controller::admin_update_sales_details),
        )
        .route(
            "/api/admin/sales/{order_id}/status",
            put(sales::controller::admin_update_sales_status),
        )
        .route(
            "/api/admin/invoices",
            get(invoices::controller::admin_invoices),
        )
        .route(
            "/api/admin/invoices/from-order/{order_id}",
            post(invoices::controller::admin_create_invoice_from_order),
        )
        .route(
            "/api/admin/invoices/autocount-export",
            post(invoices::controller::admin_export_autocount_invoices),
        )
        .route(
            "/api/admin/invoices/{invoice_id}",
            put(invoices::controller::admin_update_invoice_billing),
        )
        .route(
            "/api/admin/invoices/{invoice_id}/void",
            post(invoices::controller::admin_void_invoice),
        )
        .route(
            "/api/admin/invoices/{invoice_id}/payments",
            post(invoices::controller::admin_record_invoice_payment),
        )
        .route(
            "/api/admin/settings",
            get(settings::controller::admin_settings),
        )
        .route(
            "/api/admin/settings/{key}",
            put(settings::controller::admin_update_setting),
        )
        .route(
            "/api/admin/customer-portal",
            get(customer_portal::controller::customer_portal_profiles)
                .post(customer_portal::controller::create_customer_portal_profile),
        )
        .route(
            "/api/admin/customer-portal/{profile_id}",
            put(customer_portal::controller::update_customer_portal_profile)
                .delete(customer_portal::controller::delete_customer_portal_profile),
        )
        .route(
            "/api/admin/permissions",
            get(permissions::controller::admin_permissions),
        )
        .route(
            "/api/admin/roles",
            post(permissions::controller::create_role),
        )
        .route(
            "/api/admin/roles/{role_id}",
            put(permissions::controller::update_role).delete(permissions::controller::delete_role),
        )
        .route(
            "/api/admin/role-permissions",
            put(permissions::controller::update_role_permission),
        )
        .route(
            "/api/admin/categories",
            post(catalog::controller::create_category),
        )
        .route(
            "/api/admin/categories/{slug}",
            put(catalog::controller::update_category).delete(catalog::controller::delete_category),
        )
        .route(
            "/api/admin/catalog",
            get(catalog::controller::admin_catalog),
        )
        .route(
            "/api/admin/products",
            post(catalog::controller::create_product),
        )
        .route(
            "/api/admin/products/{product_id}",
            put(catalog::controller::update_product).delete(catalog::controller::delete_product),
        )
        .route(
            "/api/admin/products/{product_id}/stock",
            put(catalog::controller::update_product_stock),
        )
        .route(
            "/api/admin/catalogue/import",
            // The full AutoCount export is ~1 MB of CSV, over Axum's 2 MB default once the
            // catalogue grows; give this one route its own ceiling, gated by auth+RBAC before
            // the body is buffered.
            post(catalog::controller::import_catalogue)
                .route_layer(catalog_import_guard)
                .layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/api/admin/payments/activation-grants",
            post(payments::controller::admin_create_activation_grant),
        )
        .route(
            "/api/admin/payments/{payment_id}/reconcile",
            post(payments::controller::admin_reconcile_payment),
        )
        .route(
            "/api/admin/payments/{payment_id}/refund",
            post(payments::controller::admin_refund_payment),
        )
        .route(
            "/api/admin/catalogue/images/import",
            post(catalog::controller::import_product_image_manifest)
                .route_layer(product_image_import_guard)
                .layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/api/payments/senangpay/callback",
            post(payments::controller::senangpay_callback),
        )
        .route(
            "/api/payments/hitpay/webhook",
            post(payments::controller::hitpay_webhook),
        )
        .with_state(state)
        .layer(CompressionLayer::new())
        .layer(middleware::from_fn(security_headers))
        .layer(middleware::from_fn(request_timeout))
        .layer(middleware::from_fn(move |request, next| {
            concurrency_limit(Arc::clone(&concurrency_semaphore), request, next)
        }))
        .layer(TraceLayer::new_for_http())
        .layer(cors)
}

async fn authenticate_catalog_import(
    state: &AppState,
    token: &str,
    require_create: bool,
) -> Result<(), crate::error::HttpError> {
    let identity = auth::service::authenticate_token(&state.pool, token).await?;
    if require_create {
        permissions::service::ensure_permission(
            &state.pool,
            &identity,
            permissions::model::ADMIN_CATALOG_PAGE,
            permissions::model::PermissionAction::Create,
            "catalog",
        )
        .await?;
    }
    permissions::service::ensure_permission(
        &state.pool,
        &identity,
        permissions::model::ADMIN_CATALOG_PAGE,
        permissions::model::PermissionAction::Update,
        "catalog",
    )
    .await
}

async fn require_catalog_import_permission(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let token = match auth::service::bearer_token_from_headers(request.headers()) {
        Ok(token) => token.to_string(),
        Err(err) => return err.into_response(),
    };
    match authenticate_catalog_import(&state, &token, true).await {
        Ok(()) => next.run(request).await,
        Err(err) => err.into_response(),
    }
}

async fn require_product_image_import_permission(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let token = match auth::service::bearer_token_from_headers(request.headers()) {
        Ok(token) => token.to_string(),
        Err(err) => return err.into_response(),
    };
    match authenticate_catalog_import(&state, &token, false).await {
        Ok(()) => next.run(request).await,
        Err(err) => err.into_response(),
    }
}

async fn concurrency_limit(semaphore: Arc<Semaphore>, request: Request, next: Next) -> Response {
    let Ok(_permit) = semaphore.try_acquire_owned() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Service temporarily busy. Please retry shortly." })),
        )
            .into_response();
    };
    next.run(request).await
}

async fn request_timeout(request: Request, next: Next) -> Response {
    match tokio::time::timeout(Duration::from_secs(30), next.run(request)).await {
        Ok(response) => response,
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(json!({ "error": "Request timed out." })),
        )
            .into_response(),
    }
}

async fn security_headers(request: Request, next: Next) -> Response {
    let is_sitemap = request.uri().path() == "/api/storefront/sitemap.xml";
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    if !is_sitemap && !headers.contains_key(CACHE_CONTROL) {
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}
