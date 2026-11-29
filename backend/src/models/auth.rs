use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Role {
    pub id: i32,
    pub name: String,
    pub description: String,
    pub is_super_admin: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateRoleInput {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateRoleInput {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct PermissionPage {
    pub id: i32,
    pub slug: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct RolePagePermission {
    pub role_id: i32,
    pub page_id: i32,
    pub can_create: bool,
    pub can_read: bool,
    pub can_update: bool,
    pub can_delete: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateRolePagePermissionInput {
    pub role_id: i32,
    pub page_id: i32,
    pub can_create: bool,
    pub can_read: bool,
    pub can_update: bool,
    pub can_delete: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PermissionsPayload {
    pub roles: Vec<Role>,
    pub pages: Vec<PermissionPage>,
    pub permissions: Vec<RolePagePermission>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct AdminUser {
    pub id: i32,
    pub username: String,
    pub display_name: String,
    pub role_id: i32,
    pub is_active: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct AdminUserCredentials {
    pub id: i32,
    pub username: String,
    pub display_name: String,
    pub password_hash: String,
    pub role_id: i32,
    pub role_name: String,
    pub role_description: String,
    pub is_super_admin: bool,
    pub is_active: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct AdminIdentity {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub role_id: i32,
    pub role_name: String,
    pub is_super_admin: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdminLoginInput {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminAuthPayload {
    pub token: String,
    pub user: AdminUser,
    pub role: Role,
    pub pages: Vec<PermissionPage>,
    pub permissions: Vec<RolePagePermission>,
}

/// Untagged so the frontend distinguishes outcomes by shape: a full payload on plain logins,
/// `mfa_required` plus a short-lived challenge token when an enrolled factor must be verified.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum AdminLoginResponse {
    Authenticated(Box<AdminAuthPayload>),
    MfaRequired {
        mfa_required: bool,
        challenge_token: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminMePayload {
    pub user: AdminUser,
    pub role: Role,
    pub pages: Vec<PermissionPage>,
    pub permissions: Vec<RolePagePermission>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateAdminUserInput {
    pub username: String,
    pub display_name: String,
    pub password: String,
    pub role_id: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateAdminUserProfileInput {
    pub display_name: String,
    pub role_id: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SetAdminUserActiveInput {
    pub is_active: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdminResetPasswordInput {
    pub new_password: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChangeOwnPasswordInput {
    pub current_password: String,
    pub new_password: String,
}
