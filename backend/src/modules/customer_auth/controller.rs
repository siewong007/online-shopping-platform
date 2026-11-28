use std::net::SocketAddr;

use axum::{
    Json,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode},
};

use crate::{app_state::AppState, client_ip, error};

use super::{
    dto::{
        CustomerAuthPayload, CustomerLoginInput, CustomerMePayload,
        CustomerPasswordResetConfirmInput, CustomerPasswordResetRequestInput,
        CustomerPasswordResetRequestPayload, CustomerRegisterInput,
    },
    model::CustomerIdentity,
    service,
};

pub async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CustomerRegisterInput>,
) -> Result<(StatusCode, Json<CustomerAuthPayload>), error::HttpError> {
    service::register(&state.pool, &input, user_agent(&headers).as_deref())
        .await
        .map(|payload| (StatusCode::CREATED, Json(payload)))
}

pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<CustomerLoginInput>,
) -> Result<Json<CustomerAuthPayload>, error::HttpError> {
    let source_ip = client_ip::rate_limit_ip_with_options(
        &headers,
        peer,
        state.trust_proxy,
        state.trust_cloudflare_header,
    );
    service::login(
        &state.pool,
        &input,
        user_agent(&headers).as_deref(),
        &source_ip,
    )
    .await
    .map(Json)
}

pub async fn logout(
    State(state): State<AppState>,
    _identity: CustomerIdentity,
    headers: HeaderMap,
) -> Result<StatusCode, error::HttpError> {
    service::logout(&state.pool, &headers)
        .await
        .map(|()| StatusCode::NO_CONTENT)
}

pub async fn me(
    State(state): State<AppState>,
    identity: CustomerIdentity,
) -> Result<Json<CustomerMePayload>, error::HttpError> {
    service::me(&state.pool, &identity).await.map(Json)
}

pub async fn sessions(
    State(state): State<AppState>,
    identity: CustomerIdentity,
) -> Result<Json<Vec<super::dto::CustomerSessionView>>, error::HttpError> {
    service::sessions(&state.pool, &identity).await.map(Json)
}

pub async fn logout_session(
    State(state): State<AppState>,
    identity: CustomerIdentity,
    Path(session_id): Path<i32>,
) -> Result<StatusCode, error::HttpError> {
    service::logout_session(&state.pool, &identity, session_id)
        .await
        .map(|()| StatusCode::NO_CONTENT)
}

pub async fn logout_other_sessions(
    State(state): State<AppState>,
    identity: CustomerIdentity,
) -> Result<StatusCode, error::HttpError> {
    service::logout_other_sessions(&state.pool, &identity)
        .await
        .map(|()| StatusCode::NO_CONTENT)
}

pub async fn request_password_reset(
    State(state): State<AppState>,
    Json(input): Json<CustomerPasswordResetRequestInput>,
) -> Result<(StatusCode, Json<CustomerPasswordResetRequestPayload>), error::HttpError> {
    service::request_password_reset(&state, &input)
        .await
        .map(|payload| (StatusCode::ACCEPTED, Json(payload)))
}

pub async fn confirm_password_reset(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CustomerPasswordResetConfirmInput>,
) -> Result<Json<CustomerAuthPayload>, error::HttpError> {
    service::confirm_password_reset(&state.pool, &input, user_agent(&headers).as_deref())
        .await
        .map(Json)
}

fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.chars().take(512).collect())
}
