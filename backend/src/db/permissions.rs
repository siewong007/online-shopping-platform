use crate::models::*;
use anyhow::{Result, anyhow, bail};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy)]
pub enum PermissionAction {
    Create,
    Read,
    Update,
    Delete,
}

pub async fn fetch_permission_pages(pool: &PgPool) -> Result<Vec<PermissionPage>> {
    sqlx::query_as::<_, PermissionPage>(
        r#"
        SELECT id, slug, name, description
        FROM permission_pages
        ORDER BY sort_order
        "#,
    )
    .fetch_all(pool)
    .await
    .map_err(Into::into)
}

pub async fn fetch_permissions(pool: &PgPool) -> Result<PermissionsPayload> {
    let roles_fut = async {
        sqlx::query_as::<_, Role>(
            r#"
            SELECT id, name, description, is_super_admin, created_at::text AS created_at
            FROM roles
            ORDER BY is_super_admin DESC, name
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let pages_fut = async {
        sqlx::query_as::<_, PermissionPage>(
            r#"
            SELECT id, slug, name, description
            FROM permission_pages
            ORDER BY sort_order
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let permission_rows_fut = async {
        sqlx::query_as::<_, RolePagePermission>(
            r#"
            SELECT role_id, page_id, can_create, can_read, can_update, can_delete
            FROM role_page_permissions
            "#,
        )
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let (roles, pages, permission_rows) =
        tokio::try_join!(roles_fut, pages_fut, permission_rows_fut)?;

    let mut permission_map: HashMap<(i32, i32), RolePagePermission> = permission_rows
        .into_iter()
        .map(|permission| ((permission.role_id, permission.page_id), permission))
        .collect();

    let mut permissions = Vec::with_capacity(roles.len() * pages.len());
    for role in &roles {
        for page in &pages {
            if role.is_super_admin {
                permissions.push(RolePagePermission {
                    role_id: role.id,
                    page_id: page.id,
                    can_create: true,
                    can_read: true,
                    can_update: true,
                    can_delete: true,
                });
                continue;
            }

            permissions.push(permission_map.remove(&(role.id, page.id)).unwrap_or(
                RolePagePermission {
                    role_id: role.id,
                    page_id: page.id,
                    can_create: false,
                    can_read: false,
                    can_update: false,
                    can_delete: false,
                },
            ));
        }
    }

    Ok(PermissionsPayload {
        roles,
        pages,
        permissions,
    })
}

fn permission_allows(permission: &RolePagePermission, action: PermissionAction) -> bool {
    match action {
        PermissionAction::Create => permission.can_create,
        PermissionAction::Read => permission.can_read,
        PermissionAction::Update => permission.can_update,
        PermissionAction::Delete => permission.can_delete,
    }
}

pub async fn role_has_any_page_permission(
    pool: &PgPool,
    role_id: i32,
    checks: &[(&str, PermissionAction)],
) -> Result<bool> {
    if checks.is_empty() {
        return Ok(false);
    }

    let slugs: Vec<&str> = checks.iter().map(|&(slug, _)| slug).collect();
    let rows = sqlx::query_as::<_, (String, i32, i32, bool, bool, bool, bool)>(
        r#"
        SELECT permission_pages.slug,
               role_page_permissions.role_id,
               role_page_permissions.page_id,
               role_page_permissions.can_create,
               role_page_permissions.can_read,
               role_page_permissions.can_update,
               role_page_permissions.can_delete
        FROM role_page_permissions
        JOIN permission_pages ON permission_pages.id = role_page_permissions.page_id
        WHERE role_page_permissions.role_id = $1
          AND permission_pages.slug = ANY($2)
        "#,
    )
    .bind(role_id)
    .bind(&slugs)
    .fetch_all(pool)
    .await?;

    Ok(rows.into_iter().any(
        |(slug, row_role_id, page_id, can_create, can_read, can_update, can_delete)| {
            let perm = RolePagePermission {
                role_id: row_role_id,
                page_id,
                can_create,
                can_read,
                can_update,
                can_delete,
            };
            checks
                .iter()
                .any(|&(check_slug, action)| check_slug == slug && permission_allows(&perm, action))
        },
    ))
}

pub async fn role_has_page_permission(
    pool: &PgPool,
    role_id: i32,
    page_slug: &str,
    action: PermissionAction,
) -> Result<bool> {
    let role_is_super_admin = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT is_super_admin
        FROM roles
        WHERE id = $1
        "#,
    )
    .bind(role_id)
    .fetch_optional(pool)
    .await?;

    if role_is_super_admin.unwrap_or(false) {
        return Ok(true);
    }

    role_has_any_page_permission(pool, role_id, &[(page_slug, action)]).await
}

pub async fn fetch_role(pool: &PgPool, role_id: i32) -> Result<Role> {
    sqlx::query_as::<_, Role>(
        r#"
        SELECT id, name, description, is_super_admin, created_at::text AS created_at
        FROM roles
        WHERE id = $1
        "#,
    )
    .bind(role_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| anyhow!("Role not found."))
}

pub async fn fetch_super_admin_role(pool: &PgPool) -> Result<Role> {
    sqlx::query_as::<_, Role>(
        r#"
        SELECT id, name, description, is_super_admin, created_at::text AS created_at
        FROM roles
        WHERE is_super_admin = TRUE
        ORDER BY id
        LIMIT 1
        "#,
    )
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| anyhow!("Super Admin role not found."))
}

pub async fn fetch_role_page_permission_rows(
    pool: &PgPool,
    role_id: i32,
) -> Result<Vec<RolePagePermission>> {
    sqlx::query_as::<_, RolePagePermission>(
        r#"
        SELECT role_id, page_id, can_create, can_read, can_update, can_delete
        FROM role_page_permissions
        WHERE role_id = $1
        "#,
    )
    .bind(role_id)
    .fetch_all(pool)
    .await
    .map_err(Into::into)
}

pub fn expand_role_page_permissions(
    role_id: i32,
    is_super_admin: bool,
    pages: &[PermissionPage],
    permission_rows: Vec<RolePagePermission>,
) -> Vec<RolePagePermission> {
    if is_super_admin {
        return pages
            .iter()
            .map(|page| RolePagePermission {
                role_id,
                page_id: page.id,
                can_create: true,
                can_read: true,
                can_update: true,
                can_delete: true,
            })
            .collect();
    }

    let mut permission_map: HashMap<i32, RolePagePermission> = permission_rows
        .into_iter()
        .map(|permission| (permission.page_id, permission))
        .collect();

    pages
        .iter()
        .map(|page| {
            permission_map
                .remove(&page.id)
                .unwrap_or(RolePagePermission {
                    role_id,
                    page_id: page.id,
                    can_create: false,
                    can_read: false,
                    can_update: false,
                    can_delete: false,
                })
        })
        .collect()
}

pub async fn fetch_role_page_permissions(
    pool: &PgPool,
    role_id: i32,
) -> Result<Vec<RolePagePermission>> {
    let (role, pages) = tokio::try_join!(fetch_role(pool, role_id), fetch_permission_pages(pool))?;
    if role.is_super_admin {
        return Ok(expand_role_page_permissions(
            role_id,
            true,
            &pages,
            Vec::new(),
        ));
    }
    let permission_rows = fetch_role_page_permission_rows(pool, role_id).await?;
    Ok(expand_role_page_permissions(
        role_id,
        false,
        &pages,
        permission_rows,
    ))
}

pub async fn create_role(
    pool: &PgPool,
    actor_user_id: i32,
    input: &CreateRoleInput,
) -> Result<Role> {
    let name = input.name.trim();
    let description = input.description.trim();

    validate_role_input(name)?;

    let mut tx = pool.begin().await?;
    crate::db::acquire_admin_management_lock(&mut tx).await?;
    let (_actor_role_id, _actor_is_super_admin) =
        crate::db::admin::lock_current_actor(&mut tx, actor_user_id).await?;
    crate::db::admin::ensure_current_actor_has_admin_permission(&mut tx, actor_user_id, "create")
        .await?;

    let role = sqlx::query_as::<_, Role>(
        r#"
        INSERT INTO roles (name, description, is_super_admin)
        VALUES ($1, $2, FALSE)
        RETURNING id, name, description, is_super_admin, created_at::text AS created_at
        "#,
    )
    .bind(name)
    .bind(description)
    .fetch_one(&mut *tx)
    .await
    .map_err(|err| {
        if err
            .as_database_error()
            .is_some_and(|db_err| db_err.is_unique_violation())
        {
            anyhow::anyhow!("A role with that name already exists.")
        } else {
            anyhow::Error::from(err)
        }
    })?;

    sqlx::query(
        r#"
        INSERT INTO role_page_permissions (role_id, page_id)
        SELECT $1, id
        FROM permission_pages
        ON CONFLICT (role_id, page_id) DO NOTHING
        "#,
    )
    .bind(role.id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(role)
}

pub async fn update_role(
    pool: &PgPool,
    actor_user_id: i32,
    role_id: i32,
    input: &UpdateRoleInput,
) -> Result<Role> {
    let name = input.name.trim();
    let description = input.description.trim();

    validate_role_input(name)?;

    let mut tx = pool.begin().await?;
    crate::db::acquire_admin_management_lock(&mut tx).await?;
    let (actor_role_id, actor_is_super_admin) =
        crate::db::admin::lock_current_actor(&mut tx, actor_user_id).await?;
    crate::db::admin::ensure_current_actor_has_admin_permission(&mut tx, actor_user_id, "update")
        .await?;
    if !actor_is_super_admin && role_id == actor_role_id {
        bail!("Administrators cannot modify their own role.");
    }
    ensure_role_is_editable_in_transaction(&mut tx, role_id).await?;
    if !actor_is_super_admin {
        crate::db::admin::ensure_role_subset_of_actor(&mut tx, actor_role_id, role_id).await?;
    }

    let role = sqlx::query_as::<_, Role>(
        r#"
        UPDATE roles
        SET name = $1, description = $2
        WHERE id = $3
        RETURNING id, name, description, is_super_admin, created_at::text AS created_at
        "#,
    )
    .bind(name)
    .bind(description)
    .bind(role_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|err| {
        if err
            .as_database_error()
            .is_some_and(|db_err| db_err.is_unique_violation())
        {
            anyhow::anyhow!("A role with that name already exists.")
        } else {
            anyhow::Error::from(err)
        }
    })?;

    tx.commit().await?;
    Ok(role)
}

pub async fn delete_role(pool: &PgPool, actor_user_id: i32, role_id: i32) -> Result<()> {
    let mut tx = pool.begin().await?;
    crate::db::acquire_admin_management_lock(&mut tx).await?;
    let (actor_role_id, actor_is_super_admin) =
        crate::db::admin::lock_current_actor(&mut tx, actor_user_id).await?;
    crate::db::admin::ensure_current_actor_has_admin_permission(&mut tx, actor_user_id, "delete")
        .await?;
    if !actor_is_super_admin && role_id == actor_role_id {
        bail!("Administrators cannot delete their own role.");
    }
    ensure_role_is_editable_in_transaction(&mut tx, role_id).await?;
    if !actor_is_super_admin {
        crate::db::admin::ensure_role_subset_of_actor(&mut tx, actor_role_id, role_id).await?;
    }

    sqlx::query(
        r#"
        DELETE FROM roles
        WHERE id = $1
        "#,
    )
    .bind(role_id)
    .execute(&mut *tx)
    .await
    .map_err(|err| {
        if err
            .as_database_error()
            .is_some_and(|db_err| db_err.code().as_deref() == Some("23503"))
        {
            anyhow::anyhow!("Cannot delete a role that is currently assigned to admin users.")
        } else {
            anyhow::Error::from(err)
        }
    })?;

    tx.commit().await?;
    Ok(())
}

pub async fn update_role_page_permission(
    pool: &PgPool,
    actor_user_id: i32,
    input: &UpdateRolePagePermissionInput,
) -> Result<RolePagePermission> {
    let mut tx = pool.begin().await?;
    crate::db::acquire_admin_management_lock(&mut tx).await?;

    let (actor_role_id, actor_is_super_admin) =
        crate::db::admin::lock_current_actor(&mut tx, actor_user_id).await?;

    if !actor_is_super_admin {
        crate::db::admin::ensure_current_actor_has_admin_permission(
            &mut tx,
            actor_user_id,
            "update",
        )
        .await?;
        if input.role_id == actor_role_id {
            bail!("Administrators cannot change their own role permissions.");
        }
    }

    ensure_role_is_editable_in_transaction(&mut tx, input.role_id).await?;

    if !actor_is_super_admin {
        crate::db::admin::ensure_role_subset_of_actor(&mut tx, actor_role_id, input.role_id)
            .await?;
    }

    let page_exists = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(SELECT 1 FROM permission_pages WHERE id = $1)
        "#,
    )
    .bind(input.page_id)
    .fetch_one(&mut *tx)
    .await?;

    if !page_exists {
        bail!("Permission page does not exist.");
    }

    let (can_create, can_read, can_update, can_delete) = normalize_permission_flags(input);

    if !actor_is_super_admin {
        let actor_flags = sqlx::query_as::<_, (bool, bool, bool, bool)>(
            r#"
            SELECT can_create, can_read, can_update, can_delete
            FROM role_page_permissions
            WHERE role_id = $1 AND page_id = $2
            "#,
        )
        .bind(actor_role_id)
        .bind(input.page_id)
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or((false, false, false, false));

        if (can_create && !actor_flags.0)
            || (can_read && !actor_flags.1)
            || (can_update && !actor_flags.2)
            || (can_delete && !actor_flags.3)
        {
            bail!("Administrators cannot grant permissions they do not hold.");
        }
    }

    let permission = sqlx::query_as::<_, RolePagePermission>(
        r#"
        INSERT INTO role_page_permissions
            (role_id, page_id, can_create, can_read, can_update, can_delete)
        VALUES ($1, $2, $3, $4, $5, $6)
        ON CONFLICT (role_id, page_id) DO UPDATE SET
            can_create = EXCLUDED.can_create,
            can_read = EXCLUDED.can_read,
            can_update = EXCLUDED.can_update,
            can_delete = EXCLUDED.can_delete
        RETURNING role_id, page_id, can_create, can_read, can_update, can_delete
        "#,
    )
    .bind(input.role_id)
    .bind(input.page_id)
    .bind(can_create)
    .bind(can_read)
    .bind(can_update)
    .bind(can_delete)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(permission)
}

fn validate_role_input(name: &str) -> Result<()> {
    if name.is_empty() {
        bail!("Role name is required.");
    }

    if name.eq_ignore_ascii_case("Super Admin") {
        bail!("Super Admin is reserved and cannot be recreated.");
    }

    Ok(())
}

async fn ensure_role_is_editable_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    role_id: i32,
) -> Result<()> {
    let role = sqlx::query_as::<_, (bool,)>(
        r#"
        SELECT is_super_admin
        FROM roles
        WHERE id = $1
        "#,
    )
    .bind(role_id)
    .fetch_optional(&mut **tx)
    .await?;

    let Some((is_super_admin,)) = role else {
        bail!("Role does not exist.");
    };

    if is_super_admin {
        bail!("Super Admin is reserved and always has full access.");
    }

    Ok(())
}

fn normalize_permission_flags(input: &UpdateRolePagePermissionInput) -> (bool, bool, bool, bool) {
    let can_read = input.can_read || input.can_create || input.can_update || input.can_delete;

    (
        can_read && input.can_create,
        can_read,
        can_read && input.can_update,
        can_read && input.can_delete,
    )
}

#[cfg(test)]
mod permission_tests {
    use super::*;

    fn permission_input(
        can_create: bool,
        can_read: bool,
        can_update: bool,
        can_delete: bool,
    ) -> UpdateRolePagePermissionInput {
        UpdateRolePagePermissionInput {
            role_id: 2,
            page_id: 7,
            can_create,
            can_read,
            can_update,
            can_delete,
        }
    }

    #[test]
    fn permission_write_grants_force_read_access() {
        let input = permission_input(true, false, true, true);

        assert_eq!(normalize_permission_flags(&input), (true, true, true, true));
    }

    #[test]
    fn permission_without_read_or_writes_blocks_page_access() {
        let input = permission_input(false, false, false, false);

        assert_eq!(
            normalize_permission_flags(&input),
            (false, false, false, false)
        );
    }
}
