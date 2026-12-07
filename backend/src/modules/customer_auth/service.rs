use std::{
    collections::HashMap,
    sync::{Arc, Mutex as StdMutex, OnceLock},
};

use anyhow::Result;
use axum::{
    extract::{FromRequestParts, OptionalFromRequestParts},
    http::{HeaderMap, StatusCode, request::Parts},
};
use sqlx::PgPool;
use tokio::sync::Mutex as AsyncMutex;

use crate::{
    app_state::AppState,
    error::HttpError,
    security::{
        contains_control_chars, generate_session_token, hash_password_async, is_valid_email,
        sha256_hex, verify_password_or_dummy_async,
    },
};

use super::{
    dto::{
        CustomerAuthPayload, CustomerLoginInput, CustomerMePayload,
        CustomerPasswordResetConfirmInput, CustomerPasswordResetRequestInput,
        CustomerPasswordResetRequestPayload, CustomerRegisterInput, CustomerSessionView,
    },
    model::{CustomerAccount, CustomerIdentity},
    repository,
};

const MIN_PASSWORD_LENGTH: usize = 8;
const MAX_PASSWORD_LENGTH: usize = 128;
const MAX_DISPLAY_NAME_CHARS: usize = 80;
const MAX_CUSTOMER_LOGIN_FAILURES_15_MINUTES: i64 = 10;
const MAX_CUSTOMER_LOGIN_FAILURES_PER_IP_15_MINUTES: i64 = 20;
const MAX_PASSWORD_RESET_REQUESTS_15_MINUTES: i64 = 3;
const INVALID_CREDENTIALS: &str = "Invalid email or password.";

fn customer_email_lock(email_key: &str) -> Arc<AsyncMutex<()>> {
    static LOCKS: OnceLock<StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| StdMutex::new(HashMap::new()));
    let mut guard = map
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() > 2048 {
        guard.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    guard
        .entry(email_key.to_string())
        .or_insert_with(|| Arc::new(AsyncMutex::new(())))
        .clone()
}

/// Matches both the pre-check in `db::create_customer_account` (bails with this exact
/// message) and the unique-index violation that check races against, so a concurrent
/// duplicate registration still gets classified as a 400 rather than a 500.
fn is_duplicate_email_error(error: &anyhow::Error) -> bool {
    if error.to_string() == "Unable to register." {
        return true;
    }

    error
        .downcast_ref::<sqlx::Error>()
        .and_then(|error| error.as_database_error())
        .is_some_and(|error| error.is_unique_violation())
}

pub async fn register(
    pool: &PgPool,
    input: &CustomerRegisterInput,
    user_agent: Option<&str>,
) -> Result<CustomerAuthPayload, HttpError> {
    let email = input.email.trim();
    let display_name = input.display_name.trim();

    if !is_valid_email(email) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Enter a valid email address.".to_string(),
        ));
    }

    if display_name.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Display name is required.".to_string(),
        ));
    }

    if contains_control_chars(display_name) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Display name contains invalid characters.".to_string(),
        ));
    }

    if display_name.chars().count() > MAX_DISPLAY_NAME_CHARS {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Display name must be {MAX_DISPLAY_NAME_CHARS} characters or fewer."),
        ));
    }

    if input.password.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Password cannot be blank.".to_string(),
        ));
    }

    if input.password.len() < MIN_PASSWORD_LENGTH {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Password must be at least {MIN_PASSWORD_LENGTH} characters."),
        ));
    }

    if input.password.len() > MAX_PASSWORD_LENGTH {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Password must be at most {MAX_PASSWORD_LENGTH} characters."),
        ));
    }

    let password_hash = hash_password_async(input.password.clone())
        .await
        .map_err(map_customer_error)?;

    let account = repository::create_customer_account(pool, email, &password_hash, display_name)
        .await
        .map_err(|error| {
            if is_duplicate_email_error(&error) {
                (StatusCode::BAD_REQUEST, "Unable to register.".to_string())
            } else {
                map_customer_error(error)
            }
        })?;

    let token = generate_session_token();
    repository::insert_customer_session(pool, account.id, &token, user_agent)
        .await
        .map_err(map_customer_error)?;

    Ok(CustomerAuthPayload { token, account })
}

pub async fn login(
    pool: &PgPool,
    input: &CustomerLoginInput,
    user_agent: Option<&str>,
    source_ip: &str,
) -> Result<CustomerAuthPayload, HttpError> {
    let email = input.email.trim();
    if email.is_empty()
        || email.len() > 254
        || input.password.is_empty()
        || input.password.len() > MAX_PASSWORD_LENGTH
    {
        return Err((StatusCode::UNAUTHORIZED, INVALID_CREDENTIALS.to_string()));
    }

    let lower_email = email.to_lowercase();
    let lock_key = sha256_hex(format!("login:{lower_email}:{source_ip}").as_bytes());
    let lock = customer_email_lock(&lock_key);
    let _guard = lock.lock().await;

    let throttle_bucket = format!("login:{lower_email}:{source_ip}");
    let ip_throttle_bucket = format!("loginip:{source_ip}");
    let (failures, ip_failures) = tokio::try_join!(
        repository::count_recent_customer_auth_throttles(pool, &throttle_bucket, 15),
        repository::count_recent_customer_auth_throttles(pool, &ip_throttle_bucket, 15),
    )
    .map_err(map_customer_error)?;
    if failures >= MAX_CUSTOMER_LOGIN_FAILURES_15_MINUTES
        || ip_failures >= MAX_CUSTOMER_LOGIN_FAILURES_PER_IP_15_MINUTES
    {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            "Too many failed sign-in attempts. Try again later.".to_string(),
        ));
    }

    let credentials = repository::fetch_customer_account_by_email(pool, email)
        .await
        .map_err(map_customer_error)?;

    let password_hash = credentials
        .as_ref()
        .map(|creds| creds.password_hash.clone());
    let password_matches = verify_password_or_dummy_async(input.password.clone(), password_hash)
        .await
        .map_err(map_customer_error)?;
    if !password_matches {
        let _ = repository::record_customer_auth_throttle(pool, &throttle_bucket).await;
        let _ = repository::record_customer_auth_throttle(pool, &ip_throttle_bucket).await;
        return Err((StatusCode::UNAUTHORIZED, INVALID_CREDENTIALS.to_string()));
    }

    let Some(credentials) = credentials else {
        return Err((StatusCode::UNAUTHORIZED, INVALID_CREDENTIALS.to_string()));
    };

    let _ = repository::clear_customer_auth_throttles(pool, &throttle_bucket).await;
    if let Err(error) = repository::delete_expired_customer_sessions_and_resets(pool).await {
        tracing::warn!("failed to prune expired customer sessions: {error:?}");
    }

    let token = generate_session_token();
    repository::insert_customer_session(pool, credentials.id, &token, user_agent)
        .await
        .map_err(map_customer_error)?;

    Ok(CustomerAuthPayload {
        token,
        account: CustomerAccount {
            id: credentials.id,
            email: credentials.email,
            display_name: credentials.display_name,
            created_at: credentials.created_at,
            updated_at: credentials.updated_at,
        },
    })
}

pub async fn logout(pool: &PgPool, headers: &HeaderMap) -> Result<(), HttpError> {
    let token = bearer_token_from_headers(headers)?;

    repository::delete_customer_session(pool, token)
        .await
        .map_err(map_customer_error)
}

pub async fn me(
    pool: &PgPool,
    identity: &CustomerIdentity,
) -> Result<CustomerMePayload, HttpError> {
    repository::fetch_customer_me(pool, identity.customer_account_id)
        .await
        .map_err(map_customer_error)
}

pub async fn sessions(
    pool: &PgPool,
    identity: &CustomerIdentity,
) -> Result<Vec<CustomerSessionView>, HttpError> {
    repository::fetch_customer_sessions(pool, identity.customer_account_id)
        .await
        .map_err(map_customer_error)
        .map(|sessions| {
            sessions
                .into_iter()
                .map(|session| CustomerSessionView {
                    id: session.id,
                    user_agent: session.user_agent,
                    created_at: session.created_at,
                    last_seen_at: session.last_seen_at,
                    expires_at: session.expires_at,
                    is_current: session.id == identity.session_id,
                })
                .collect()
        })
}

pub async fn logout_session(
    pool: &PgPool,
    identity: &CustomerIdentity,
    session_id: i32,
) -> Result<(), HttpError> {
    if session_id == identity.session_id {
        return Err((
            StatusCode::BAD_REQUEST,
            "Use logout to end this device's session.".to_string(),
        ));
    }

    let deleted = repository::delete_customer_session_for_account(
        pool,
        identity.customer_account_id,
        session_id,
    )
    .await
    .map_err(map_customer_error)?;

    if deleted {
        Ok(())
    } else {
        Err((StatusCode::NOT_FOUND, "Session not found.".to_string()))
    }
}

pub async fn logout_other_sessions(
    pool: &PgPool,
    identity: &CustomerIdentity,
) -> Result<(), HttpError> {
    repository::delete_other_customer_sessions(
        pool,
        identity.customer_account_id,
        identity.session_id,
    )
    .await
    .map_err(map_customer_error)
}

pub fn build_password_reset_url(frontend_origin: &str, raw_token: &str) -> String {
    let origin = frontend_origin.trim_end_matches('/');
    format!("{origin}/shop#reset_token={raw_token}")
}

pub async fn request_password_reset(
    state: &AppState,
    input: &CustomerPasswordResetRequestInput,
) -> Result<CustomerPasswordResetRequestPayload, HttpError> {
    let email = input.email.trim();
    if !is_valid_email(email) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Enter a valid email address.".to_string(),
        ));
    }

    let reset_bucket = format!("reset:{}", email.to_lowercase());
    let lock = customer_email_lock(&reset_bucket);
    let _guard = lock.lock().await;

    let recent_requests =
        repository::count_recent_customer_auth_throttles(&state.pool, &reset_bucket, 15)
            .await
            .map_err(map_customer_error)?;
    if recent_requests >= MAX_PASSWORD_RESET_REQUESTS_15_MINUTES {
        return Ok(CustomerPasswordResetRequestPayload { accepted: true });
    }
    repository::record_customer_auth_throttle(&state.pool, &reset_bucket)
        .await
        .map_err(map_customer_error)?;

    if !state.emailer.is_enabled() {
        return Ok(CustomerPasswordResetRequestPayload { accepted: true });
    }

    if let Some(account) = repository::fetch_customer_account_by_email(&state.pool, email)
        .await
        .map_err(map_customer_error)?
    {
        let raw_token = generate_session_token();
        let token_hash = sha256_hex(raw_token.as_bytes());
        repository::create_password_reset_token(&state.pool, account.id, &token_hash)
            .await
            .map_err(map_customer_error)?;
        let reset_url = build_password_reset_url(&state.frontend_origin, &raw_token);
        state
            .emailer
            .enqueue_password_reset(
                &state.pool,
                &account.email,
                &account.display_name,
                &reset_url,
            )
            .await;
    }

    Ok(CustomerPasswordResetRequestPayload { accepted: true })
}

pub async fn confirm_password_reset(
    pool: &PgPool,
    input: &CustomerPasswordResetConfirmInput,
    user_agent: Option<&str>,
) -> Result<CustomerAuthPayload, HttpError> {
    let raw_token = input.token.trim();
    if raw_token.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "This password reset link is invalid or has expired.".to_string(),
        ));
    }

    if input.new_password.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Password cannot be blank.".to_string(),
        ));
    }

    if input.new_password.len() < MIN_PASSWORD_LENGTH {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Password must be at least {MIN_PASSWORD_LENGTH} characters."),
        ));
    }

    if input.new_password.len() > MAX_PASSWORD_LENGTH {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Password must be at most {MAX_PASSWORD_LENGTH} characters."),
        ));
    }

    let token_hash = sha256_hex(raw_token.as_bytes());
    if !repository::has_live_password_reset_token(pool, &token_hash)
        .await
        .map_err(map_customer_error)?
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "This password reset link is invalid or has expired.".to_string(),
        ));
    }

    let password_hash = hash_password_async(input.new_password.clone())
        .await
        .map_err(map_customer_error)?;

    let Some(account) = repository::consume_password_reset_token_and_update_password(
        pool,
        &token_hash,
        &password_hash,
    )
    .await
    .map_err(map_customer_error)?
    else {
        return Err((
            StatusCode::BAD_REQUEST,
            "This password reset link is invalid or has expired.".to_string(),
        ));
    };

    let _ = repository::clear_customer_auth_throttles(
        pool,
        &format!("login:{}", account.email.to_lowercase()),
    )
    .await;

    // Email inbox ownership was proven by redeeming the reset token; link any matching unlinked portal profile.
    repository::link_portal_profile_to_account(pool, account.id, &account.email)
        .await
        .map_err(map_customer_error)?;

    let session_token = generate_session_token();
    repository::insert_customer_session(pool, account.id, &session_token, user_agent)
        .await
        .map_err(map_customer_error)?;

    Ok(CustomerAuthPayload {
        token: session_token,
        account,
    })
}

pub async fn authenticate_token(pool: &PgPool, token: &str) -> Result<CustomerIdentity, HttpError> {
    let (identity, needs_touch) = repository::authenticate_customer_session(pool, token)
        .await
        .map_err(map_customer_error)?
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                "Customer session is missing or expired.".to_string(),
            )
        })?;

    if needs_touch {
        repository::touch_customer_session(pool, identity.session_id)
            .await
            .map_err(map_customer_error)?;
    }

    Ok(identity)
}

fn bearer_token_from_headers(headers: &HeaderMap) -> Result<&str, HttpError> {
    let header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                "Customer authorization is required.".to_string(),
            )
        })?;

    header.strip_prefix("Bearer ").ok_or_else(|| {
        (
            StatusCode::UNAUTHORIZED,
            "Customer authorization must use a Bearer token.".to_string(),
        )
    })
}

impl FromRequestParts<AppState> for CustomerIdentity {
    type Rejection = HttpError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = bearer_token_from_headers(&parts.headers)?;
        authenticate_token(&state.pool, token).await
    }
}

impl OptionalFromRequestParts<AppState> for CustomerIdentity {
    type Rejection = HttpError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Option<Self>, Self::Rejection> {
        let Some(header) = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
        else {
            return Ok(None);
        };
        let Some(token) = header.strip_prefix("Bearer ") else {
            return Ok(None);
        };

        match authenticate_token(&state.pool, token).await {
            Ok(identity) => Ok(Some(identity)),
            Err((StatusCode::UNAUTHORIZED, _)) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn map_customer_error(error: anyhow::Error) -> HttpError {
    if crate::security::is_argon2_busy_error(&error) {
        tracing::warn!("customer auth throttled by Argon2 concurrency guard: {error:?}");
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "Authentication service is temporarily busy. Please try again shortly.".to_string(),
        );
    }
    tracing::error!("customer auth failed: {error:?}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Unable to process this request.".to_string(),
    )
}
