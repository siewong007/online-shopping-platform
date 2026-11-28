use std::{
    collections::HashMap,
    sync::{Arc, Mutex as StdMutex, OnceLock},
};

use anyhow::Result;
use axum::http::StatusCode;
use sqlx::PgPool;
use tokio::sync::Mutex as AsyncMutex;

use crate::{
    db,
    error::{self, HttpError},
    modules::{audit, auth::model::AdminIdentity},
    security::{hash_admin_password_async, verify_admin_password_async},
};

use super::{
    dto::{
        AdminResetPasswordInput, ChangeOwnPasswordInput, CreateAdminUserInput,
        SetAdminUserActiveInput, UpdateAdminUserProfileInput,
    },
    model::{ADMIN_PERMISSIONS_PAGE, AdminUser, PermissionAction},
    repository,
};

const MIN_ADMIN_PASSWORD_LENGTH: usize = 8;
const MAX_ADMIN_PASSWORD_LENGTH: usize = 128;

fn self_password_lock(user_id: i32) -> Arc<AsyncMutex<()>> {
    static LOCKS: OnceLock<StdMutex<HashMap<i32, Arc<AsyncMutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| StdMutex::new(HashMap::new()));
    let mut guard = map
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() > 2048 {
        guard.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    guard
        .entry(user_id)
        .or_insert_with(|| Arc::new(AsyncMutex::new(())))
        .clone()
}

fn validate_admin_password(password: &str) -> Result<(), HttpError> {
    if password.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Password cannot be empty.".to_string(),
        ));
    }
    if password.len() < MIN_ADMIN_PASSWORD_LENGTH {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Password must be at least {MIN_ADMIN_PASSWORD_LENGTH} characters."),
        ));
    }
    if password.len() > MAX_ADMIN_PASSWORD_LENGTH {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Password must be at most {MAX_ADMIN_PASSWORD_LENGTH} characters."),
        ));
    }
    Ok(())
}

pub async fn list_users(
    pool: &PgPool,
    identity: &AdminIdentity,
) -> Result<Vec<AdminUser>, HttpError> {
    ensure_permission(pool, identity, PermissionAction::Read).await?;

    repository::fetch_admin_users(pool)
        .await
        .map_err(|error| error::map_admin_query_error("admin users query failed", error))
}

pub async fn create_user(
    pool: &PgPool,
    identity: &AdminIdentity,
    input: &CreateAdminUserInput,
) -> Result<AdminUser, HttpError> {
    ensure_permission(pool, identity, PermissionAction::Create).await?;
    ensure_can_manage_super_admin(pool, identity, None, Some(input.role_id)).await?;
    validate_admin_password(&input.password)?;

    let password_hash = hash_admin_password_async(input.password.clone())
        .await
        .map_err(error::map_admin_error)?;

    let user = repository::create_admin_user_as_actor(
        pool,
        &input.username,
        &input.display_name,
        &password_hash,
        input.role_id,
        identity.user_id,
    )
    .await
    .map_err(map_admin_management_error)?;

    audit::service::record_event(
        pool,
        &identity.username,
        "create",
        "admin_user",
        &user.id.to_string(),
        &user.username,
    )
    .await;

    Ok(user)
}

pub async fn update_profile(
    pool: &PgPool,
    identity: &AdminIdentity,
    target_id: i32,
    input: &UpdateAdminUserProfileInput,
) -> Result<AdminUser, HttpError> {
    ensure_permission(pool, identity, PermissionAction::Update).await?;

    if target_id == identity.user_id && input.role_id != identity.role_id {
        return Err((
            StatusCode::FORBIDDEN,
            "Administrators cannot change their own role.".to_string(),
        ));
    }
    let user = repository::update_admin_user_profile(
        pool,
        target_id,
        &input.display_name,
        input.role_id,
        identity.user_id,
    )
    .await
    .map_err(map_admin_management_error)?;

    audit::service::record_event(
        pool,
        &identity.username,
        "update",
        "admin_user",
        &user.id.to_string(),
        &user.username,
    )
    .await;

    Ok(user)
}

pub async fn set_active(
    pool: &PgPool,
    identity: &AdminIdentity,
    target_id: i32,
    input: &SetAdminUserActiveInput,
) -> Result<AdminUser, HttpError> {
    ensure_permission(pool, identity, PermissionAction::Update).await?;
    let user =
        repository::set_admin_user_active(pool, target_id, input.is_active, identity.user_id)
            .await
            .map_err(map_admin_management_error)?;

    audit::service::record_event(
        pool,
        &identity.username,
        if input.is_active {
            "activate"
        } else {
            "deactivate"
        },
        "admin_user",
        &user.id.to_string(),
        &user.username,
    )
    .await;

    Ok(user)
}

pub async fn admin_reset_password(
    pool: &PgPool,
    identity: &AdminIdentity,
    target_id: i32,
    input: &AdminResetPasswordInput,
) -> Result<(), HttpError> {
    ensure_permission(pool, identity, PermissionAction::Update).await?;
    if target_id == identity.user_id {
        return Err((
            StatusCode::FORBIDDEN,
            "Use your account password form to change your own password.".to_string(),
        ));
    }
    validate_admin_password(&input.new_password)?;
    let password_hash = hash_admin_password_async(input.new_password.clone())
        .await
        .map_err(error::map_admin_error)?;

    repository::reset_admin_user_password(pool, target_id, &password_hash, identity.user_id)
        .await
        .map_err(map_admin_management_error)?;

    audit::service::record_event(
        pool,
        &identity.username,
        "reset_password",
        "admin_user",
        &target_id.to_string(),
        "",
    )
    .await;

    Ok(())
}

pub async fn change_own_password(
    pool: &PgPool,
    identity: &AdminIdentity,
    input: &ChangeOwnPasswordInput,
) -> Result<(), HttpError> {
    let lock = self_password_lock(identity.user_id);
    let _guard = lock.lock().await;

    let throttle_key = format!("selfpw:{}", identity.username);
    let (failures, _) = db::count_recent_admin_login_failures(pool, &throttle_key, "self")
        .await
        .map_err(|error| error::map_admin_query_error("password throttle check failed", error))?;
    if failures >= 5 {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            "Too many failed password confirmation attempts. Try again later.".to_string(),
        ));
    }

    let credentials = repository::fetch_admin_user_by_id(pool, identity.user_id)
        .await
        .map_err(|error| error::map_admin_query_error("admin user lookup failed", error))?
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                "Admin session is no longer valid.".to_string(),
            )
        })?;

    let current_ok = input.current_password.len() <= MAX_ADMIN_PASSWORD_LENGTH
        && verify_admin_password_async(
            input.current_password.clone(),
            credentials.password_hash.clone(),
        )
        .await
        .map_err(error::map_admin_error)?;
    if !current_ok {
        let _ = db::record_admin_login_failure(pool, &throttle_key, "self").await;
        return Err((
            StatusCode::BAD_REQUEST,
            "Current password is incorrect.".to_string(),
        ));
    }

    validate_admin_password(&input.new_password)?;
    let password_hash = hash_admin_password_async(input.new_password.clone())
        .await
        .map_err(error::map_admin_error)?;

    repository::change_own_password_tx(pool, identity.user_id, &password_hash)
        .await
        .map_err(error::map_admin_error)?;

    let _ = db::clear_admin_login_failures(pool, &throttle_key, "self").await;

    audit::service::record_event(
        pool,
        &identity.username,
        "change_own_password",
        "admin_user",
        &identity.user_id.to_string(),
        "",
    )
    .await;

    Ok(())
}

async fn ensure_permission(
    pool: &PgPool,
    identity: &AdminIdentity,
    action: PermissionAction,
) -> Result<(), HttpError> {
    crate::modules::permissions::service::ensure_permission(
        pool,
        identity,
        ADMIN_PERMISSIONS_PAGE,
        action,
        "admin user",
    )
    .await
}

async fn ensure_can_manage_super_admin(
    pool: &PgPool,
    identity: &AdminIdentity,
    target_id: Option<i32>,
    requested_role_id: Option<i32>,
) -> Result<(), HttpError> {
    if identity.is_super_admin {
        return Ok(());
    }

    if let Some(target_id) = target_id {
        let target = repository::fetch_admin_user_by_id(pool, target_id)
            .await
            .map_err(|error| error::map_admin_query_error("admin user lookup failed", error))?;

        if target.is_some_and(|target| target.is_super_admin) {
            return Err((
                StatusCode::FORBIDDEN,
                "Only a Super Admin can manage a Super Admin account.".to_string(),
            ));
        }
    }

    if let Some(role_id) = requested_role_id {
        let role = repository::fetch_role(pool, role_id)
            .await
            .map_err(error::map_admin_error)?;

        if role.is_super_admin {
            return Err((
                StatusCode::FORBIDDEN,
                "Only a Super Admin can assign the Super Admin role.".to_string(),
            ));
        }
    }

    Ok(())
}

fn map_admin_management_error(error: anyhow::Error) -> HttpError {
    let message = error.to_string();
    if message == "Admin session is no longer valid." {
        return (StatusCode::UNAUTHORIZED, message);
    }
    if matches!(
        message.as_str(),
        "Only a Super Admin can manage a Super Admin account."
            | "Only a Super Admin can assign the Super Admin role."
            | "Administrators cannot manage accounts or roles with permissions they do not hold."
            | "This admin role does not have enough admin user privileges."
    ) {
        return (StatusCode::FORBIDDEN, message);
    }

    error::map_admin_error(error)
}
