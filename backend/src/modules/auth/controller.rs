use std::net::SocketAddr;

use axum::{
    Json,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode},
};

use crate::{app_state::AppState, client_ip, error};

use super::{
    dto::{AdminLoginInput, AdminMePayload},
    model::AdminIdentity,
    service,
};

pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<AdminLoginInput>,
) -> Result<Json<crate::models::AdminLoginResponse>, error::HttpError> {
    service::login(
        &state.pool,
        &input,
        &client_ip::rate_limit_ip_with_options(
            &headers,
            peer,
            state.trust_proxy,
            state.trust_cloudflare_header,
        ),
    )
    .await
    .map(Json)
}

pub async fn logout(
    State(state): State<AppState>,
    identity: AdminIdentity,
    headers: HeaderMap,
) -> Result<StatusCode, error::HttpError> {
    service::logout(&state.pool, &identity, &headers)
        .await
        .map(|()| StatusCode::NO_CONTENT)
}

pub async fn me(
    State(state): State<AppState>,
    identity: AdminIdentity,
) -> Result<Json<AdminMePayload>, error::HttpError> {
    service::me(&state.pool, &identity).await.map(Json)
}
