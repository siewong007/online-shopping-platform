use std::{
    collections::HashMap,
    env,
    sync::{Arc, Mutex as StdMutex, OnceLock},
};

use anyhow::{Result, bail};
use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, StatusCode, request::Parts},
};
use sqlx::PgPool;
use tokio::sync::Mutex as AsyncMutex;

use crate::{
    app_state::AppState,
    db,
    error::HttpError,
    modules::audit,
    security::{
        generate_session_token, hash_admin_password_async, sha256_hex,
        verify_admin_password_or_dummy_async,
    },
};

use super::{
    dto::{AdminAuthPayload, AdminLoginInput, AdminMePayload},
    model::{AdminIdentity, AdminUser, AdminUserCredentials},
    repository,
};

const DEFAULT_ADMIN_USERNAME: &str = "admin";
const DEFAULT_ADMIN_DISPLAY_NAME: &str = "Admin";
const MIN_ADMIN_SEED_PASSWORD_LENGTH: usize = 16;
// Failed sign-ins authenticate with (username, password) guesses, so both identifier sides get
// a cap per window before the endpoint starts refusing. The username cap doubles as an
// account-lockout against remote password grinding; the higher IP cap tolerates a shared
// office NAT where several staff sign in from one address.
const MAX_ADMIN_LOGIN_FAILURES_PER_USERNAME_15_MINUTES: i64 = 5;
const MAX_ADMIN_LOGIN_FAILURES_PER_IP_15_MINUTES: i64 = 20;
const MAX_LOGIN_PASSWORD_BYTES: usize = 128;
const MAX_ADMIN_USERNAME_BYTES: usize = 128;

pub(crate) fn admin_login_throttle_key(username: &str) -> String {
    format!("login:{}", username.trim().to_lowercase())
}

fn username_login_lock(username_key: &str) -> Arc<AsyncMutex<()>> {
    static LOCKS: OnceLock<StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| StdMutex::new(HashMap::new()));
    let mut guard = map
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() > 2048 {
        guard.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    guard
        .entry(username_key.to_string())
        .or_insert_with(|| Arc::new(AsyncMutex::new(())))
        .clone()
}

fn admin_login_rate_limit_error() -> HttpError {
    (
        StatusCode::TOO_MANY_REQUESTS,
        "Too many failed sign-in attempts. Try again later.".to_string(),
    )
}

pub async fn ensure_seed_admin(pool: &PgPool) -> Result<()> {
    if repository::count_admin_users(pool).await? > 0 {
        return Ok(());
    }

    let password = validated_seed_password(env::var("ADMIN_SEED_PASSWORD").ok())?;

    let role = repository::fetch_super_admin_role(pool).await?;
    let password_hash = hash_admin_password_async(password).await?;

    repository::create_admin_user(
        pool,
        DEFAULT_ADMIN_USERNAME,
        DEFAULT_ADMIN_DISPLAY_NAME,
        &password_hash,
        role.id,
    )
    .await?;

    Ok(())
}

fn validated_seed_password(configured_password: Option<String>) -> Result<String> {
    let Some(password) = configured_password else {
        bail!("ADMIN_SEED_PASSWORD must be set before initializing the first admin user");
    };

    if password.len() < MIN_ADMIN_SEED_PASSWORD_LENGTH {
        bail!(
            "ADMIN_SEED_PASSWORD must be at least {MIN_ADMIN_SEED_PASSWORD_LENGTH} characters long"
        );
    }
    if password.len() > MAX_LOGIN_PASSWORD_BYTES {
        bail!("ADMIN_SEED_PASSWORD must be at most {MAX_LOGIN_PASSWORD_BYTES} characters long");
    }

    Ok(password)
}

pub async fn login(
    pool: &PgPool,
    input: &AdminLoginInput,
    source_ip: &str,
) -> Result<crate::models::AdminLoginResponse, HttpError> {
    let username = input.username.trim();
    let password = input.password.as_str();

    if username.is_empty()
        || username.len() > MAX_ADMIN_USERNAME_BYTES
        || password.is_empty()
        || password.len() > MAX_LOGIN_PASSWORD_BYTES
    {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Invalid username or password.".to_string(),
        ));
    }

    let throttle_key = admin_login_throttle_key(username);
    let lock = username_login_lock(&sha256_hex(
        format!("{throttle_key}:{source_ip}").as_bytes(),
    ));
    let _login_guard = lock.lock().await;

    let (failures_for_username, failures_from_ip) =
        repository::count_recent_admin_login_failures(pool, &throttle_key, source_ip)
            .await
            .map_err(map_auth_lookup_error)?;
    if failures_for_username >= MAX_ADMIN_LOGIN_FAILURES_PER_USERNAME_15_MINUTES
        || failures_from_ip >= MAX_ADMIN_LOGIN_FAILURES_PER_IP_15_MINUTES
    {
        return Err(admin_login_rate_limit_error());
    }

    // Unknown usernames, deactivated accounts and wrong passwords are indistinguishable by
    // design (constant Argon2 latency), and each burns one entry of throttle budget.
    let candidate = repository::fetch_admin_user_by_username(pool, username)
        .await
        .map_err(map_auth_lookup_error)?;
    let active_hash = candidate
        .as_ref()
        .filter(|user| user.is_active)
        .map(|user| user.password_hash.clone());
    let password_matches = verify_admin_password_or_dummy_async(password.to_string(), active_hash)
        .await
        .map_err(map_auth_lookup_error)?;

    let admin_user = match candidate {
        Some(admin_user) if admin_user.is_active && password_matches => admin_user,
        _ => {
            repository::record_admin_login_failure(pool, &throttle_key, source_ip)
                .await
                .map_err(map_auth_lookup_error)?;
            return Err((
                StatusCode::UNAUTHORIZED,
                "Invalid username or password.".to_string(),
            ));
        }
    };

    // An enrolled factor turns the rest of login into a second step: no session exists until
    // the authenticator code is verified by the MFA module's complete_login, and failure debt is
    // cleared only after MFA succeeds.
    if db::fetch_active_admin_factor(pool, admin_user.id)
        .await
        .map_err(map_auth_lookup_error)?
        .is_some()
    {
        let challenge_token =
            crate::modules::mfa::service::create_login_challenge(pool, admin_user.id)
                .await
                .map_err(map_auth_lookup_error)?;
        return Ok(crate::models::AdminLoginResponse::MfaRequired {
            mfa_required: true,
            challenge_token,
        });
    }

    if let Err(error) = repository::clear_admin_login_failures(pool, &throttle_key, source_ip).await
    {
        tracing::warn!("failed to clear admin login failures: {error:?}");
    }

    if let Err(error) = repository::delete_expired_admin_sessions(pool).await {
        tracing::warn!("failed to purge expired admin sessions: {error:?}");
    }

    let token = generate_session_token();
    repository::insert_admin_session(pool, admin_user.id, &token)
        .await
        .map_err(map_auth_lookup_error)?;

    let username = admin_user.username.clone();
    let payload = build_auth_payload(pool, admin_user, token).await?;

    audit::service::record_event(pool, &username, "login", "admin_user", &username, "").await;

    Ok(crate::models::AdminLoginResponse::Authenticated(Box::new(
        payload,
    )))
}

pub async fn logout(
    pool: &PgPool,
    identity: &AdminIdentity,
    headers: &HeaderMap,
) -> Result<(), HttpError> {
    let token = bearer_token_from_headers(headers)?;

    repository::delete_admin_session(pool, token)
        .await
        .map_err(map_auth_lookup_error)?;

    audit::service::record_event(
        pool,
        &identity.username,
        "logout",
        "admin_user",
        &identity.username,
        "",
    )
    .await;

    Ok(())
}

async fn load_role_pages_and_permissions(
    pool: &PgPool,
    role_id: i32,
) -> Result<
    (
        crate::models::Role,
        Vec<crate::models::PermissionPage>,
        Vec<crate::models::RolePagePermission>,
    ),
    HttpError,
> {
    let (role, pages, permission_rows) = tokio::try_join!(
        repository::fetch_role(pool, role_id),
        repository::fetch_permission_pages(pool),
        repository::fetch_role_page_permission_rows(pool, role_id),
    )
    .map_err(map_auth_lookup_error)?;

    let permissions = crate::db::expand_role_page_permissions(
        role_id,
        role.is_super_admin,
        &pages,
        permission_rows,
    );
    Ok((role, pages, permissions))
}

pub async fn me(pool: &PgPool, identity: &AdminIdentity) -> Result<AdminMePayload, HttpError> {
    let admin_user_fut = async {
        repository::fetch_admin_user_by_username(pool, &identity.username)
            .await
            .map_err(map_auth_lookup_error)
    };
    let role_meta_fut = load_role_pages_and_permissions(pool, identity.role_id);

    let (admin_user_opt, (role, pages, permissions)) =
        tokio::try_join!(admin_user_fut, role_meta_fut)?;
    let Some(admin_user) = admin_user_opt else {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Admin session is no longer valid.".to_string(),
        ));
    };

    let user = public_admin_user(&admin_user);

    Ok(AdminMePayload {
        user,
        role,
        pages,
        permissions,
    })
}

pub async fn authenticate_token(pool: &PgPool, token: &str) -> Result<AdminIdentity, HttpError> {
    repository::authenticate_admin_session(pool, token)
        .await
        .map_err(map_auth_lookup_error)?
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                "Admin session is missing or expired.".to_string(),
            )
        })
}

pub fn bearer_token_from_headers(headers: &HeaderMap) -> Result<&str, HttpError> {
    let header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                "Admin authorization is required.".to_string(),
            )
        })?;

    header.strip_prefix("Bearer ").ok_or_else(|| {
        (
            StatusCode::UNAUTHORIZED,
            "Admin authorization must use a Bearer token.".to_string(),
        )
    })
}

impl FromRequestParts<AppState> for AdminIdentity {
    type Rejection = HttpError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = bearer_token_from_headers(&parts.headers)?;
        authenticate_token(&state.pool, token).await
    }
}

fn public_admin_user(admin_user: &AdminUserCredentials) -> AdminUser {
    AdminUser {
        id: admin_user.id,
        username: admin_user.username.clone(),
        display_name: admin_user.display_name.clone(),
        role_id: admin_user.role_id,
        is_active: admin_user.is_active,
        created_at: admin_user.created_at.clone(),
        updated_at: admin_user.updated_at.clone(),
    }
}

pub async fn build_auth_payload(
    pool: &PgPool,
    admin_user: AdminUserCredentials,
    token: String,
) -> Result<AdminAuthPayload, HttpError> {
    let user = public_admin_user(&admin_user);
    let (role, pages, permissions) =
        load_role_pages_and_permissions(pool, admin_user.role_id).await?;

    Ok(AdminAuthPayload {
        token,
        user,
        role,
        pages,
        permissions,
    })
}

fn map_auth_lookup_error(error: anyhow::Error) -> HttpError {
    if crate::security::is_argon2_busy_error(&error) {
        tracing::warn!("admin auth throttled by Argon2 concurrency guard: {error:?}");
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "Authentication service is temporarily busy. Please try again shortly.".to_string(),
        );
    }
    tracing::error!("admin auth lookup failed: {error:?}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Unable to verify admin credentials.".to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::validated_seed_password;

    #[test]
    fn seed_password_is_required_and_minimum_length() {
        assert!(validated_seed_password(None).is_err());
        assert!(validated_seed_password(Some("short".to_string())).is_err());
        assert_eq!(
            validated_seed_password(Some("0123456789abcdef".to_string()))
                .expect("a 16-character seed password should be accepted"),
            "0123456789abcdef"
        );
    }
}
