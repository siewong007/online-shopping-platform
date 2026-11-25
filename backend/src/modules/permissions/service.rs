use anyhow::Result;
use axum::http::StatusCode;
use sqlx::PgPool;

use crate::{
    error::{self, HttpError},
    modules::{audit, auth::model::AdminIdentity},
};

use super::{
    dto::{CreateRoleInput, PermissionsPayload, UpdateRoleInput, UpdateRolePagePermissionInput},
    model::{PermissionAction, Role, RolePagePermission},
    repository,
};

pub async fn fetch_permissions(pool: &PgPool) -> Result<PermissionsPayload> {
    repository::fetch_permissions(pool).await
}

pub async fn role_has_page_permission(
    pool: &PgPool,
    role_id: i32,
    page_slug: &str,
    action: PermissionAction,
) -> Result<bool> {
    repository::role_has_page_permission(pool, role_id, page_slug, action).await
}

pub async fn ensure_permission(
    pool: &PgPool,
    identity: &AdminIdentity,
    page_slug: &str,
    action: PermissionAction,
    resource_name: &str,
) -> Result<(), HttpError> {
    ensure_any_permission(pool, identity, &[(page_slug, action)], resource_name).await
}

pub async fn ensure_any_permission(
    pool: &PgPool,
    identity: &AdminIdentity,
    checks: &[(&str, PermissionAction)],
    resource_name: &str,
) -> Result<(), HttpError> {
    if identity.is_super_admin {
        return Ok(());
    }

    let is_allowed = repository::role_has_any_page_permission(pool, identity.role_id, checks)
        .await
        .map_err(|error| {
            tracing::error!("permission lookup failed: {error:?}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to verify admin permissions.".to_string(),
            )
        })?;
    if is_allowed {
        return Ok(());
    }

    Err((
        StatusCode::FORBIDDEN,
        format!("This admin role does not have enough {resource_name} privileges."),
    ))
}

fn map_permission_mutation_error(err: anyhow::Error) -> HttpError {
    let msg = err.to_string();
    if msg == "Admin session is no longer valid." {
        return (StatusCode::UNAUTHORIZED, msg);
    }
    if matches!(
        msg.as_str(),
        "Administrators cannot grant permissions they do not hold."
            | "Administrators cannot change their own role permissions."
            | "Administrators cannot modify their own role."
            | "Administrators cannot delete their own role."
            | "Administrators cannot manage accounts or roles with permissions they do not hold."
            | "This admin role does not have enough permission privileges."
            | "This admin role does not have enough admin user privileges."
    ) {
        return (StatusCode::FORBIDDEN, msg);
    }
    error::map_admin_error(err)
}

pub async fn create_role(
    pool: &PgPool,
    identity: &AdminIdentity,
    input: &CreateRoleInput,
) -> Result<Role, HttpError> {
    let role = repository::create_role(pool, identity.user_id, input)
        .await
        .map_err(map_permission_mutation_error)?;
    audit::service::record_event(
        pool,
        &identity.username,
        "create",
        "role",
        &role.id.to_string(),
        &role.name,
    )
    .await;
    Ok(role)
}

pub async fn update_role(
    pool: &PgPool,
    identity: &AdminIdentity,
    role_id: i32,
    input: &UpdateRoleInput,
) -> Result<Role, HttpError> {
    let role = repository::update_role(pool, identity.user_id, role_id, input)
        .await
        .map_err(map_permission_mutation_error)?;
    audit::service::record_event(
        pool,
        &identity.username,
        "update",
        "role",
        &role.id.to_string(),
        &role.name,
    )
    .await;
    Ok(role)
}

pub async fn delete_role(
    pool: &PgPool,
    identity: &AdminIdentity,
    role_id: i32,
) -> Result<(), HttpError> {
    repository::delete_role(pool, identity.user_id, role_id)
        .await
        .map_err(map_permission_mutation_error)?;
    audit::service::record_event(
        pool,
        &identity.username,
        "delete",
        "role",
        &role_id.to_string(),
        "",
    )
    .await;
    Ok(())
}

pub async fn update_role_page_permission(
    pool: &PgPool,
    identity: &AdminIdentity,
    input: &UpdateRolePagePermissionInput,
) -> Result<RolePagePermission, HttpError> {
    if !identity.is_super_admin && input.role_id == identity.role_id {
        return Err((
            StatusCode::FORBIDDEN,
            "Administrators cannot change their own role permissions.".to_string(),
        ));
    }

    let permission = repository::update_role_page_permission(pool, identity.user_id, input)
        .await
        .map_err(map_permission_mutation_error)?;
    audit::service::record_event(
        pool,
        &identity.username,
        "update",
        "role_permission",
        &permission.role_id.to_string(),
        &format!("page {}", permission.page_id),
    )
    .await;
    Ok(permission)
}
