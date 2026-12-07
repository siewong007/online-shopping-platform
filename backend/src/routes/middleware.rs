use std::{sync::Arc, time::Duration};

use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderName, HeaderValue, StatusCode, header::CACHE_CONTROL},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;
use tokio::sync::Semaphore;

use crate::{
    app_state::AppState,
    modules::{auth, permissions},
};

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

pub(super) async fn require_catalog_import_permission(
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

pub(super) async fn require_product_image_import_permission(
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

pub(super) async fn require_public_storefront_enabled(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if !state.public_storefront_enabled {
        return (StatusCode::NOT_FOUND, "Not found.".to_string()).into_response();
    }
    next.run(request).await
}

pub(super) async fn concurrency_limit(
    semaphore: Arc<Semaphore>,
    request: Request,
    next: Next,
) -> Response {
    let Ok(_permit) = semaphore.try_acquire_owned() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Service temporarily busy. Please retry shortly." })),
        )
            .into_response();
    };
    next.run(request).await
}

pub(super) async fn request_timeout(request: Request, next: Next) -> Response {
    match tokio::time::timeout(Duration::from_secs(30), next.run(request)).await {
        Ok(response) => response,
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(json!({ "error": "Request timed out." })),
        )
            .into_response(),
    }
}

pub(super) async fn security_headers(request: Request, next: Next) -> Response {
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
