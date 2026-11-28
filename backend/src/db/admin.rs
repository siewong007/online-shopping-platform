use crate::{models::*, security::sha256_hex};
use anyhow::{Result, anyhow, bail};
use sqlx::{PgPool, Postgres, Transaction};

const LAST_SUPER_ADMIN_MESSAGE: &str = "Cannot deactivate or demote the only active Super Admin.";
pub const ADMIN_MANAGEMENT_LOCK_KEY: i64 = 7_261_001;
const SUPER_ADMIN_MANAGEMENT_DENIED: &str = "Only a Super Admin can manage a Super Admin account.";
const SUPER_ADMIN_ASSIGNMENT_DENIED: &str = "Only a Super Admin can assign the Super Admin role.";
const SUBSET_ROLE_MANAGEMENT_DENIED: &str =
    "Administrators cannot manage accounts or roles with permissions they do not hold.";
const ADMIN_MANAGEMENT_PERMISSION_REVOKED: &str =
    "This admin role does not have enough admin user privileges.";
const MAX_DISPLAY_NAME_CHARS: usize = 80;
const MAX_USERNAME_BYTES: usize = 128;

pub async fn count_admin_users(pool: &PgPool) -> Result<i64> {
    sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COUNT(*)
        FROM admin_users
        "#,
    )
    .fetch_one(pool)
    .await
    .map_err(Into::into)
}

pub async fn create_admin_user(
    pool: &PgPool,
    username: &str,
    display_name: &str,
    password_hash: &str,
    role_id: i32,
) -> Result<AdminUser> {
    let username = username.trim();
    let display_name = display_name.trim();

    if username.is_empty() || display_name.is_empty() {
        bail!("Username and display name are required.");
    }
    if username.len() > MAX_USERNAME_BYTES {
        bail!("Username must be {MAX_USERNAME_BYTES} characters or fewer.");
    }
    if display_name.chars().count() > MAX_DISPLAY_NAME_CHARS {
        bail!("Display name must be 80 characters or fewer.");
    }

    sqlx::query_as::<_, AdminUser>(
        r#"
        INSERT INTO admin_users (username, display_name, password_hash, role_id)
        VALUES ($1, $2, $3, $4)
        RETURNING id,
                  username,
                  display_name,
                  role_id,
                  is_active,
                  created_at::text AS created_at,
                  updated_at::text AS updated_at
        "#,
    )
    .bind(username)
    .bind(display_name)
    .bind(password_hash)
    .bind(role_id)
    .fetch_one(pool)
    .await
    .map_err(Into::into)
}

pub async fn fetch_admin_user_by_username(
    pool: &PgPool,
    username: &str,
) -> Result<Option<AdminUserCredentials>> {
    sqlx::query_as::<_, AdminUserCredentials>(
        r#"
        SELECT admin_users.id,
               admin_users.username,
               admin_users.display_name,
               admin_users.password_hash,
               admin_users.role_id,
               roles.name AS role_name,
               roles.description AS role_description,
               roles.is_super_admin,
               admin_users.is_active,
               admin_users.created_at::text AS created_at,
               admin_users.updated_at::text AS updated_at
        FROM admin_users
        JOIN roles ON roles.id = admin_users.role_id
        WHERE lower(admin_users.username) = lower($1)
        "#,
    )
    .bind(username)
    .fetch_optional(pool)
    .await
    .map_err(Into::into)
}

pub async fn create_admin_user_as_actor(
    pool: &PgPool,
    username: &str,
    display_name: &str,
    password_hash: &str,
    role_id: i32,
    actor_user_id: i32,
) -> Result<AdminUser> {
    let username = username.trim();
    let display_name = display_name.trim();

    if username.is_empty() || display_name.is_empty() {
        bail!("Username and display name are required.");
    }
    if username.len() > MAX_USERNAME_BYTES {
        bail!("Username must be {MAX_USERNAME_BYTES} characters or fewer.");
    }
    if display_name.chars().count() > MAX_DISPLAY_NAME_CHARS {
        bail!("Display name must be 80 characters or fewer.");
    }

    let mut tx = pool.begin().await?;
    acquire_admin_management_lock(&mut tx).await?;
    let (actor_role_id, actor_is_super_admin) = lock_current_actor(&mut tx, actor_user_id).await?;
    ensure_current_actor_has_admin_permission(&mut tx, actor_user_id, "create").await?;
    ensure_super_admin_management_allowed(&mut tx, false, Some(role_id), actor_is_super_admin)
        .await?;
    if !actor_is_super_admin {
        ensure_role_subset_of_actor(&mut tx, actor_role_id, role_id).await?;
    }

    let user = sqlx::query_as::<_, AdminUser>(
        r#"
        INSERT INTO admin_users (username, display_name, password_hash, role_id)
        VALUES ($1, $2, $3, $4)
        RETURNING id,
                  username,
                  display_name,
                  role_id,
                  is_active,
                  created_at::text AS created_at,
                  updated_at::text AS updated_at
        "#,
    )
    .bind(username)
    .bind(display_name)
    .bind(password_hash)
    .bind(role_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|err| {
        if err
            .as_database_error()
            .is_some_and(|db_err| db_err.is_unique_violation())
        {
            anyhow::anyhow!("That username is already in use.")
        } else {
            anyhow::Error::from(err)
        }
    })?;

    tx.commit().await?;
    Ok(user)
}

pub async fn insert_admin_session(pool: &PgPool, admin_user_id: i32, token: &str) -> Result<()> {
    let token_hash = sha256_hex(token.as_bytes());
    sqlx::query(
        r#"
        INSERT INTO admin_sessions (token, admin_user_id, expires_at)
        VALUES ($1, $2, now() + interval '24 hours')
        "#,
    )
    .bind(token_hash)
    .bind(admin_user_id)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn delete_admin_session(pool: &PgPool, token: &str) -> Result<()> {
    let token_hash = sha256_hex(token.as_bytes());
    sqlx::query(
        r#"
        DELETE FROM admin_sessions
        WHERE token = $1
        "#,
    )
    .bind(token_hash)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn authenticate_admin_session(
    pool: &PgPool,
    token: &str,
) -> Result<Option<AdminIdentity>> {
    let token_hash = sha256_hex(token.as_bytes());
    let row = sqlx::query_as::<_, (i32, String, String, i32, String, bool, bool)>(
        r#"
        SELECT admin_users.id AS user_id,
               admin_users.username,
               admin_users.display_name,
               admin_users.role_id,
               roles.name AS role_name,
               roles.is_super_admin,
               (admin_sessions.last_seen_at < now() - interval '5 minutes') AS needs_touch
        FROM admin_sessions
        JOIN admin_users ON admin_users.id = admin_sessions.admin_user_id
        JOIN roles ON roles.id = admin_users.role_id
        LEFT JOIN admin_mfa_factors
               ON admin_mfa_factors.admin_user_id = admin_users.id
              AND admin_mfa_factors.disabled_at IS NULL
        WHERE admin_sessions.token = $1
          AND admin_sessions.expires_at > now()
          AND admin_sessions.last_seen_at > now() - interval '2 hours'
          AND admin_users.is_active = TRUE
          AND (admin_mfa_factors.admin_user_id IS NULL OR admin_sessions.mfa_verified_at IS NOT NULL)
        "#,
    )
    .bind(&token_hash)
    .fetch_optional(pool)
    .await?;

    let Some((user_id, username, display_name, role_id, role_name, is_super_admin, needs_touch)) =
        row
    else {
        return Ok(None);
    };

    if needs_touch
        && let Err(error) = sqlx::query(
            r#"
            UPDATE admin_sessions
            SET last_seen_at = now()
            WHERE token = $1
              AND last_seen_at < now() - interval '5 minutes'
            "#,
        )
        .bind(&token_hash)
        .execute(pool)
        .await
    {
        tracing::warn!(%error, user_id, "failed to update admin session last_seen_at");
    }

    Ok(Some(AdminIdentity {
        user_id,
        username,
        display_name,
        role_id,
        role_name,
        is_super_admin,
    }))
}

pub async fn fetch_admin_users(pool: &PgPool) -> Result<Vec<AdminUser>> {
    sqlx::query_as::<_, AdminUser>(
        r#"
        SELECT id,
               username,
               display_name,
               role_id,
               is_active,
               created_at::text AS created_at,
               updated_at::text AS updated_at
        FROM admin_users
        ORDER BY username
        "#,
    )
    .fetch_all(pool)
    .await
    .map_err(Into::into)
}

pub async fn fetch_admin_user_by_id(
    pool: &PgPool,
    admin_user_id: i32,
) -> Result<Option<AdminUserCredentials>> {
    sqlx::query_as::<_, AdminUserCredentials>(
        r#"
        SELECT admin_users.id,
               admin_users.username,
               admin_users.display_name,
               admin_users.password_hash,
               admin_users.role_id,
               roles.name AS role_name,
               roles.description AS role_description,
               roles.is_super_admin,
               admin_users.is_active,
               admin_users.created_at::text AS created_at,
               admin_users.updated_at::text AS updated_at
        FROM admin_users
        JOIN roles ON roles.id = admin_users.role_id
        WHERE admin_users.id = $1
        "#,
    )
    .bind(admin_user_id)
    .fetch_optional(pool)
    .await
    .map_err(Into::into)
}

pub async fn update_admin_user_profile(
    pool: &PgPool,
    admin_user_id: i32,
    display_name: &str,
    role_id: i32,
    actor_user_id: i32,
) -> Result<AdminUser> {
    let display_name = display_name.trim();

    if display_name.is_empty() {
        bail!("Display name is required.");
    }
    if display_name.chars().count() > MAX_DISPLAY_NAME_CHARS {
        bail!("Display name must be 80 characters or fewer.");
    }

    let mut tx = pool.begin().await?;
    acquire_admin_management_lock(&mut tx).await?;
    let (actor_role_id, actor_is_super_admin) = lock_current_actor(&mut tx, actor_user_id).await?;
    ensure_current_actor_has_admin_permission(&mut tx, actor_user_id, "update").await?;
    let (target_is_active, target_role_id, target_is_super_admin) =
        lock_admin_user_for_management(&mut tx, admin_user_id).await?;
    ensure_super_admin_management_allowed(
        &mut tx,
        target_is_super_admin,
        Some(role_id),
        actor_is_super_admin,
    )
    .await?;
    if !actor_is_super_admin {
        ensure_role_subset_of_actor(&mut tx, actor_role_id, target_role_id).await?;
        ensure_role_subset_of_actor(&mut tx, actor_role_id, role_id).await?;
    }
    ensure_not_sole_active_super_admin(
        &mut tx,
        admin_user_id,
        target_is_active,
        target_is_super_admin,
        Some(role_id),
    )
    .await?;

    let user = sqlx::query_as::<_, AdminUser>(
        r#"
        UPDATE admin_users
        SET display_name = $1,
            role_id = $2,
            updated_at = now()
        WHERE id = $3
        RETURNING id,
                  username,
                  display_name,
                  role_id,
                  is_active,
                  created_at::text AS created_at,
                  updated_at::text AS updated_at
        "#,
    )
    .bind(display_name)
    .bind(role_id)
    .bind(admin_user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow!("Admin user not found."))?;

    if role_id != target_role_id {
        sqlx::query("DELETE FROM admin_sessions WHERE admin_user_id = $1")
            .bind(admin_user_id)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(user)
}

pub async fn set_admin_user_active(
    pool: &PgPool,
    admin_user_id: i32,
    is_active: bool,
    actor_user_id: i32,
) -> Result<AdminUser> {
    let mut tx = pool.begin().await?;
    acquire_admin_management_lock(&mut tx).await?;
    let (actor_role_id, actor_is_super_admin) = lock_current_actor(&mut tx, actor_user_id).await?;
    ensure_current_actor_has_admin_permission(&mut tx, actor_user_id, "update").await?;
    let (target_is_active, target_role_id, target_is_super_admin) =
        lock_admin_user_for_management(&mut tx, admin_user_id).await?;
    ensure_super_admin_management_allowed(
        &mut tx,
        target_is_super_admin,
        None,
        actor_is_super_admin,
    )
    .await?;
    if !actor_is_super_admin {
        ensure_role_subset_of_actor(&mut tx, actor_role_id, target_role_id).await?;
    }

    if !is_active {
        ensure_not_sole_active_super_admin(
            &mut tx,
            admin_user_id,
            target_is_active,
            target_is_super_admin,
            None,
        )
        .await?;
    }

    let user = sqlx::query_as::<_, AdminUser>(
        r#"
        UPDATE admin_users
        SET is_active = $1,
            updated_at = now()
        WHERE id = $2
        RETURNING id,
                  username,
                  display_name,
                  role_id,
                  is_active,
                  created_at::text AS created_at,
                  updated_at::text AS updated_at
        "#,
    )
    .bind(is_active)
    .bind(admin_user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow!("Admin user not found."))?;

    if !is_active {
        sqlx::query(
            r#"
            DELETE FROM admin_sessions
            WHERE admin_user_id = $1
            "#,
        )
        .bind(admin_user_id)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            r#"
            UPDATE admin_mfa_challenges
            SET consumed_at = now()
            WHERE admin_user_id = $1
              AND consumed_at IS NULL
            "#,
        )
        .bind(admin_user_id)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(user)
}

pub async fn reset_admin_user_password(
    pool: &PgPool,
    admin_user_id: i32,
    password_hash: &str,
    actor_user_id: i32,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    acquire_admin_management_lock(&mut tx).await?;
    let (actor_role_id, actor_is_super_admin) = lock_current_actor(&mut tx, actor_user_id).await?;
    ensure_current_actor_has_admin_permission(&mut tx, actor_user_id, "update").await?;
    let (_, target_role_id, target_is_super_admin) =
        lock_admin_user_for_management(&mut tx, admin_user_id).await?;
    ensure_super_admin_management_allowed(
        &mut tx,
        target_is_super_admin,
        None,
        actor_is_super_admin,
    )
    .await?;
    if !actor_is_super_admin {
        ensure_role_subset_of_actor(&mut tx, actor_role_id, target_role_id).await?;
    }

    let result = sqlx::query(
        r#"
        UPDATE admin_users
        SET password_hash = $1,
            updated_at = now()
        WHERE id = $2
        "#,
    )
    .bind(password_hash)
    .bind(admin_user_id)
    .execute(&mut *tx)
    .await?;

    if result.rows_affected() == 0 {
        bail!("Admin user not found.");
    }

    sqlx::query(
        r#"
        DELETE FROM admin_sessions
        WHERE admin_user_id = $1
        "#,
    )
    .bind(admin_user_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        UPDATE admin_mfa_challenges
        SET consumed_at = now()
        WHERE admin_user_id = $1
          AND consumed_at IS NULL
        "#,
    )
    .bind(admin_user_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn change_own_password_tx(
    pool: &PgPool,
    admin_user_id: i32,
    password_hash: &str,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        r#"
        UPDATE admin_users
        SET password_hash = $1,
            updated_at = now()
        WHERE id = $2
        "#,
    )
    .bind(password_hash)
    .bind(admin_user_id)
    .execute(&mut *tx)
    .await?;

    if result.rows_affected() == 0 {
        bail!("Admin user not found.");
    }

    sqlx::query(
        r#"
        DELETE FROM admin_sessions
        WHERE admin_user_id = $1
        "#,
    )
    .bind(admin_user_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        UPDATE admin_mfa_challenges
        SET consumed_at = now()
        WHERE admin_user_id = $1
          AND consumed_at IS NULL
        "#,
    )
    .bind(admin_user_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn update_admin_user_password(
    pool: &PgPool,
    admin_user_id: i32,
    password_hash: &str,
) -> Result<()> {
    let result = sqlx::query(
        r#"
        UPDATE admin_users
        SET password_hash = $1,
            updated_at = now()
        WHERE id = $2
        "#,
    )
    .bind(password_hash)
    .bind(admin_user_id)
    .execute(pool)
    .await?;

    if result.rows_affected() == 0 {
        bail!("Admin user not found.");
    }

    Ok(())
}

pub async fn delete_admin_sessions_for_user(pool: &PgPool, admin_user_id: i32) -> Result<()> {
    sqlx::query(
        r#"
        DELETE FROM admin_sessions
        WHERE admin_user_id = $1
        "#,
    )
    .bind(admin_user_id)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn delete_expired_admin_sessions(pool: &PgPool) -> Result<()> {
    sqlx::query(
        r#"
        DELETE FROM admin_sessions
        WHERE expires_at <= now()
           OR last_seen_at <= now() - interval '2 hours'
        "#,
    )
    .execute(pool)
    .await?;

    Ok(())
}

/// Records one failed sign-in and prunes stale rows, so the throttle ledger stays bounded.
/// Failures are keyed on the submitted (username, source_ip) pair plus overall source IP so
/// targeted brute force is throttled without enabling global account-lockout DoS against admins.
pub async fn record_admin_login_failure(
    pool: &PgPool,
    username: &str,
    source_ip: &str,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        r#"
        INSERT INTO admin_login_failures (username, source_ip)
        VALUES ($1, $2)
        "#,
    )
    .bind(username.trim().to_lowercase())
    .bind(source_ip)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM admin_login_failures WHERE attempted_at < now() - interval '1 day'")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Returns (failures for this (username, source_ip), failures from this source_ip) inside the
/// 15-minute throttle window.
pub async fn count_recent_admin_login_failures(
    pool: &PgPool,
    username: &str,
    source_ip: &str,
) -> Result<(i64, i64)> {
    let normalized_username = username.trim().to_lowercase();
    let by_username_ip_fut = async {
        sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COUNT(*)
            FROM admin_login_failures
            WHERE username = $1
              AND source_ip = $2
              AND attempted_at > now() - interval '15 minutes'
            "#,
        )
        .bind(normalized_username)
        .bind(source_ip)
        .fetch_one(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let by_ip_fut = async {
        sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COUNT(*)
            FROM admin_login_failures
            WHERE source_ip = $1
              AND attempted_at > now() - interval '15 minutes'
            "#,
        )
        .bind(source_ip)
        .fetch_one(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    tokio::try_join!(by_username_ip_fut, by_ip_fut)
}

/// A successful sign-in proves the credentials are back in honest hands from this address, so
/// its failure debt is forgiven rather than left to age out of the window.
pub async fn clear_admin_login_failures(
    pool: &PgPool,
    username: &str,
    source_ip: &str,
) -> Result<()> {
    sqlx::query(
        r#"
        DELETE FROM admin_login_failures
        WHERE username = $1
          AND source_ip = $2
        "#,
    )
    .bind(username.trim().to_lowercase())
    .bind(source_ip)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn acquire_admin_management_lock(tx: &mut Transaction<'_, Postgres>) -> Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(ADMIN_MANAGEMENT_LOCK_KEY)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn lock_admin_user_for_management(
    tx: &mut Transaction<'_, Postgres>,
    admin_user_id: i32,
) -> Result<(bool, i32, bool)> {
    sqlx::query_as::<_, (bool, i32, bool)>(
        r#"
        SELECT admin_users.is_active, admin_users.role_id, roles.is_super_admin
        FROM admin_users
        JOIN roles ON roles.id = admin_users.role_id
        WHERE admin_users.id = $1
        FOR UPDATE OF admin_users
        "#,
    )
    .bind(admin_user_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| anyhow!("Admin user not found."))
}

pub(crate) async fn lock_current_actor(
    tx: &mut Transaction<'_, Postgres>,
    actor_user_id: i32,
) -> Result<(i32, bool)> {
    let (is_active, role_id, is_super_admin) =
        lock_admin_user_for_management(tx, actor_user_id).await?;
    if !is_active {
        bail!("Admin session is no longer valid.");
    }

    Ok((role_id, is_super_admin))
}

pub(crate) async fn ensure_current_actor_has_admin_permission(
    tx: &mut Transaction<'_, Postgres>,
    actor_user_id: i32,
    action: &str,
) -> Result<()> {
    let is_allowed = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1
            FROM admin_users
            JOIN roles ON roles.id = admin_users.role_id
            LEFT JOIN (
                SELECT role_page_permissions.role_id,
                       role_page_permissions.can_create,
                       role_page_permissions.can_update,
                       role_page_permissions.can_delete
                FROM role_page_permissions
                JOIN permission_pages
                    ON permission_pages.id = role_page_permissions.page_id
                WHERE permission_pages.slug = 'admin-permissions'
            ) AS admin_permissions ON admin_permissions.role_id = roles.id
            WHERE admin_users.id = $1
              AND (
                  roles.is_super_admin = TRUE
                  OR ($2 = 'create' AND COALESCE(admin_permissions.can_create, FALSE) = TRUE)
                  OR ($2 = 'update' AND COALESCE(admin_permissions.can_update, FALSE) = TRUE)
                  OR ($2 = 'delete' AND COALESCE(admin_permissions.can_delete, FALSE) = TRUE)
              )
        )
        "#,
    )
    .bind(actor_user_id)
    .bind(action)
    .fetch_one(&mut **tx)
    .await?;

    if !is_allowed {
        bail!(ADMIN_MANAGEMENT_PERMISSION_REVOKED);
    }

    Ok(())
}

pub(crate) async fn ensure_role_subset_of_actor(
    tx: &mut Transaction<'_, Postgres>,
    actor_role_id: i32,
    target_role_id: i32,
) -> Result<()> {
    if actor_role_id == target_role_id {
        return Ok(());
    }

    let exceeds = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1
            FROM role_page_permissions target_perm
            LEFT JOIN role_page_permissions actor_perm
              ON actor_perm.role_id = $1
             AND actor_perm.page_id = target_perm.page_id
            WHERE target_perm.role_id = $2
              AND (
                  (target_perm.can_create AND NOT COALESCE(actor_perm.can_create, FALSE))
                  OR (target_perm.can_read AND NOT COALESCE(actor_perm.can_read, FALSE))
                  OR (target_perm.can_update AND NOT COALESCE(actor_perm.can_update, FALSE))
                  OR (target_perm.can_delete AND NOT COALESCE(actor_perm.can_delete, FALSE))
              )
        )
        "#,
    )
    .bind(actor_role_id)
    .bind(target_role_id)
    .fetch_one(&mut **tx)
    .await?;

    if exceeds {
        bail!(SUBSET_ROLE_MANAGEMENT_DENIED);
    }

    Ok(())
}

async fn ensure_super_admin_management_allowed(
    tx: &mut Transaction<'_, Postgres>,
    target_is_super_admin: bool,
    requested_role_id: Option<i32>,
    actor_is_super_admin: bool,
) -> Result<()> {
    if let Some(role_id) = requested_role_id {
        let role_is_super_admin = sqlx::query_scalar::<_, bool>(
            r#"
            SELECT is_super_admin
            FROM roles
            WHERE id = $1
            "#,
        )
        .bind(role_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| anyhow!("Role not found."))?;

        if !actor_is_super_admin && role_is_super_admin {
            bail!(SUPER_ADMIN_ASSIGNMENT_DENIED);
        }
    }

    if !actor_is_super_admin && target_is_super_admin {
        bail!(SUPER_ADMIN_MANAGEMENT_DENIED);
    }

    Ok(())
}

async fn count_active_super_admins_excluding(
    tx: &mut Transaction<'_, Postgres>,
    exclude_user_id: i32,
) -> Result<i64> {
    sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COUNT(*)
        FROM admin_users
        JOIN roles ON roles.id = admin_users.role_id
        WHERE roles.is_super_admin = TRUE
          AND admin_users.is_active = TRUE
          AND admin_users.id != $1
        "#,
    )
    .bind(exclude_user_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(Into::into)
}

async fn ensure_not_sole_active_super_admin(
    tx: &mut Transaction<'_, Postgres>,
    admin_user_id: i32,
    is_active: bool,
    is_super_admin: bool,
    demote_to_role_id: Option<i32>,
) -> Result<()> {
    if !is_active || !is_super_admin {
        return Ok(());
    }

    if let Some(role_id) = demote_to_role_id {
        let still_super_admin = sqlx::query_scalar::<_, bool>(
            r#"
            SELECT is_super_admin
            FROM roles
            WHERE id = $1
            "#,
        )
        .bind(role_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| anyhow!("Role not found."))?;

        if still_super_admin {
            return Ok(());
        }
    }

    let remaining = count_active_super_admins_excluding(tx, admin_user_id).await?;
    if remaining == 0 {
        bail!(LAST_SUPER_ADMIN_MESSAGE);
    }

    Ok(())
}
