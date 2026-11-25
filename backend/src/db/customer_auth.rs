use crate::{models::*, security::sha256_hex};
use anyhow::{Result, bail};
use sqlx::PgPool;
use std::collections::HashMap;

pub async fn create_customer_account(
    pool: &PgPool,
    email: &str,
    password_hash: &str,
    display_name: &str,
) -> Result<CustomerAccount> {
    let email = email.trim();
    let display_name = display_name.trim();

    if email.is_empty() || display_name.is_empty() {
        bail!("Email and display name are required.");
    }

    let exists = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(SELECT 1 FROM customer_accounts WHERE lower(email) = lower($1))
        "#,
    )
    .bind(email)
    .fetch_one(pool)
    .await?;

    if exists {
        bail!("Unable to register.");
    }

    sqlx::query_as::<_, CustomerAccount>(
        r#"
        INSERT INTO customer_accounts (email, password_hash, display_name)
        VALUES ($1, $2, $3)
        RETURNING id, email, display_name, created_at::text AS created_at, updated_at::text AS updated_at
        "#,
    )
    .bind(email)
    .bind(password_hash)
    .bind(display_name)
    .fetch_one(pool)
    .await
    .map_err(Into::into)
}

pub async fn fetch_customer_account_by_email(
    pool: &PgPool,
    email: &str,
) -> Result<Option<CustomerAccountCredentials>> {
    sqlx::query_as::<_, CustomerAccountCredentials>(
        r#"
        SELECT id, email, password_hash, display_name,
               created_at::text AS created_at, updated_at::text AS updated_at
        FROM customer_accounts
        WHERE lower(email) = lower($1)
        "#,
    )
    .bind(email)
    .fetch_optional(pool)
    .await
    .map_err(Into::into)
}

pub async fn insert_customer_session(
    pool: &PgPool,
    customer_account_id: i32,
    token: &str,
    user_agent: Option<&str>,
) -> Result<()> {
    let token_hash = sha256_hex(token.as_bytes());
    sqlx::query(
        r#"
        INSERT INTO customer_sessions (token, customer_account_id, user_agent, expires_at)
        VALUES ($1, $2, $3, now() + interval '30 days')
        "#,
    )
    .bind(token_hash)
    .bind(customer_account_id)
    .bind(user_agent)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn delete_customer_session(pool: &PgPool, token: &str) -> Result<()> {
    let token_hash = sha256_hex(token.as_bytes());
    let mut tx = pool.begin().await?;
    let account_id = sqlx::query_scalar::<_, i32>(
        r#"
        DELETE FROM customer_sessions
        WHERE token = $1
        RETURNING customer_account_id
        "#,
    )
    .bind(token_hash)
    .fetch_optional(&mut *tx)
    .await?;

    if let Some(customer_account_id) = account_id {
        let has_remaining_session = sqlx::query_scalar::<_, bool>(
            r#"
            SELECT EXISTS(
                SELECT 1
                FROM customer_sessions
                WHERE customer_account_id = $1
                  AND expires_at > now()
            )
            "#,
        )
        .bind(customer_account_id)
        .fetch_one(&mut *tx)
        .await?;

        if !has_remaining_session {
            sqlx::query(
                r#"
                DELETE FROM support_sessions
                WHERE conversation_id IN (
                    SELECT id
                    FROM support_conversations
                    WHERE customer_account_id = $1
                )
                "#,
            )
            .bind(customer_account_id)
            .execute(&mut *tx)
            .await?;
        }
    }

    tx.commit().await?;
    Ok(())
}

pub async fn authenticate_customer_session(
    pool: &PgPool,
    token: &str,
) -> Result<Option<(CustomerIdentity, bool)>> {
    let token_hash = sha256_hex(token.as_bytes());
    let row = sqlx::query_as::<_, (i32, i32, String, String, bool)>(
        r#"
        SELECT customer_sessions.id AS session_id,
               customer_accounts.id AS customer_account_id,
               customer_accounts.email,
               customer_accounts.display_name,
               (customer_sessions.last_seen_at < now() - interval '5 minutes') AS needs_touch
        FROM customer_sessions
        JOIN customer_accounts ON customer_accounts.id = customer_sessions.customer_account_id
        WHERE customer_sessions.token = $1
          AND customer_sessions.expires_at > now()
        "#,
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(
        |(session_id, customer_account_id, email, display_name, needs_touch)| {
            (
                CustomerIdentity {
                    session_id,
                    customer_account_id,
                    email,
                    display_name,
                },
                needs_touch,
            )
        },
    ))
}

pub async fn touch_customer_session(pool: &PgPool, session_id: i32) -> Result<()> {
    sqlx::query(
        r#"
        UPDATE customer_sessions
        SET last_seen_at = now()
        WHERE id = $1
          AND last_seen_at < now() - interval '5 minutes'
        "#,
    )
    .bind(session_id)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn fetch_customer_sessions(
    pool: &PgPool,
    customer_account_id: i32,
) -> Result<Vec<CustomerSession>> {
    sqlx::query_as::<_, CustomerSession>(
        r#"
        SELECT id,
               user_agent,
               created_at::text AS created_at,
               last_seen_at::text AS last_seen_at,
               expires_at::text AS expires_at
        FROM customer_sessions
        WHERE customer_account_id = $1
          AND expires_at > now()
        ORDER BY last_seen_at DESC, id DESC
        "#,
    )
    .bind(customer_account_id)
    .fetch_all(pool)
    .await
    .map_err(Into::into)
}

pub async fn delete_customer_session_for_account(
    pool: &PgPool,
    customer_account_id: i32,
    session_id: i32,
) -> Result<bool> {
    let result = sqlx::query(
        r#"
        DELETE FROM customer_sessions
        WHERE id = $1
          AND customer_account_id = $2
        "#,
    )
    .bind(session_id)
    .bind(customer_account_id)
    .execute(pool)
    .await?;

    Ok(result.rows_affected() == 1)
}

pub async fn delete_other_customer_sessions(
    pool: &PgPool,
    customer_account_id: i32,
    current_session_id: i32,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        r#"
        DELETE FROM customer_sessions
        WHERE customer_account_id = $1
          AND id <> $2
        "#,
    )
    .bind(customer_account_id)
    .bind(current_session_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        DELETE FROM support_sessions
        WHERE conversation_id IN (
            SELECT id
            FROM support_conversations
            WHERE customer_account_id = $1
        )
        "#,
    )
    .bind(customer_account_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn link_portal_profile_to_account(
    pool: &PgPool,
    customer_account_id: i32,
    email: &str,
) -> Result<()> {
    sqlx::query(
        r#"
        UPDATE customer_portal_profiles
        SET customer_account_id = $1
        WHERE lower(customer_email) = lower($2)
          AND customer_account_id IS NULL
        "#,
    )
    .bind(customer_account_id)
    .bind(email)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn fetch_customer_me(
    pool: &PgPool,
    customer_account_id: i32,
) -> Result<CustomerMePayload> {
    let account_fut = async {
        sqlx::query_as::<_, CustomerAccount>(
            r#"
            SELECT id, email, display_name, created_at::text AS created_at, updated_at::text AS updated_at
            FROM customer_accounts
            WHERE id = $1
            "#,
        )
        .bind(customer_account_id)
        .fetch_one(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let profile_fut = async {
        sqlx::query_as::<_, CustomerLookupProfile>(
            r#"
            SELECT
                customer_name,
                customer_email,
                membership_tier,
                points_balance,
                lifetime_purchase_cents,
                total_orders,
                last_purchase_at::text AS last_purchase_at
            FROM customer_portal_profiles
            WHERE customer_account_id = $1
            "#,
        )
        .bind(customer_account_id)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let orders_fut = async {
        sqlx::query_as::<_, (i32, i32, i32, String, String)>(
            r#"
            SELECT orders.id,
                   orders.subtotal_cents,
                   COALESCE(meta.total_cents, orders.subtotal_cents) AS total_cents,
                   orders.fulfillment_status,
                   orders.created_at::text AS created_at
            FROM orders
            LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
            WHERE orders.customer_account_id = $1
            ORDER BY orders.created_at DESC, orders.id DESC
            LIMIT 20
            "#,
        )
        .bind(customer_account_id)
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)
    };

    let (account, profile, order_rows) = tokio::try_join!(account_fut, profile_fut, orders_fut)?;

    let order_ids = order_rows.iter().map(|(id, ..)| *id).collect::<Vec<_>>();
    let item_rows = if order_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as::<_, (i32, String, i32, i32)>(
            r#"
            SELECT order_id, product_name, unit_price_cents, quantity
            FROM order_items
            WHERE order_id = ANY($1)
            ORDER BY order_id, id
            "#,
        )
        .bind(order_ids.as_slice())
        .fetch_all(pool)
        .await?
    };

    let mut items_by_order: HashMap<i32, Vec<CustomerLookupOrderItem>> = HashMap::new();
    for (order_id, product_name, unit_price_cents, quantity) in item_rows {
        items_by_order
            .entry(order_id)
            .or_default()
            .push(CustomerLookupOrderItem {
                product_name,
                unit_price_cents,
                quantity,
            });
    }

    let orders = order_rows
        .into_iter()
        .map(
            |(id, subtotal_cents, total_cents, fulfillment_status, created_at)| {
                CustomerLookupOrder {
                    id,
                    subtotal_cents,
                    total_cents,
                    fulfillment_status,
                    created_at,
                    items: items_by_order.remove(&id).unwrap_or_default(),
                }
            },
        )
        .collect();

    Ok(CustomerMePayload {
        account,
        profile,
        orders,
    })
}

pub async fn create_password_reset_token(
    pool: &PgPool,
    customer_account_id: i32,
    token_hash: &str,
) -> Result<()> {
    let mut tx = pool.begin().await?;

    sqlx::query("SELECT id FROM customer_accounts WHERE id = $1 FOR UPDATE")
        .bind(customer_account_id)
        .fetch_one(&mut *tx)
        .await?;

    // Invalidate any prior active or expired reset token so only the latest link works.
    sqlx::query(
        r#"
        DELETE FROM customer_password_reset_tokens
        WHERE customer_account_id = $1
        "#,
    )
    .bind(customer_account_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO customer_password_reset_tokens (customer_account_id, token_hash, expires_at)
        VALUES ($1, $2, now() + interval '1 hour')
        "#,
    )
    .bind(customer_account_id)
    .bind(token_hash)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn has_live_password_reset_token(pool: &PgPool, token_hash: &str) -> Result<bool> {
    sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1
            FROM customer_password_reset_tokens
            WHERE token_hash = $1
              AND used_at IS NULL
              AND expires_at > now()
        )
        "#,
    )
    .bind(token_hash)
    .fetch_one(pool)
    .await
    .map_err(Into::into)
}

pub async fn record_customer_auth_throttle(pool: &PgPool, bucket_key: &str) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        r#"
        INSERT INTO customer_auth_throttles (bucket_key)
        VALUES ($1)
        "#,
    )
    .bind(bucket_key)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM customer_auth_throttles WHERE recorded_at < now() - interval '1 day'")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn count_recent_customer_auth_throttles(
    pool: &PgPool,
    bucket_key: &str,
    window_minutes: i32,
) -> Result<i64> {
    sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COUNT(*)
        FROM customer_auth_throttles
        WHERE bucket_key = $1
          AND recorded_at > now() - make_interval(mins => $2)
        "#,
    )
    .bind(bucket_key)
    .bind(window_minutes)
    .fetch_one(pool)
    .await
    .map_err(Into::into)
}

pub async fn clear_customer_auth_throttles(pool: &PgPool, bucket_key: &str) -> Result<()> {
    sqlx::query("DELETE FROM customer_auth_throttles WHERE bucket_key = $1")
        .bind(bucket_key)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_expired_customer_sessions_and_resets(pool: &PgPool) -> Result<()> {
    sqlx::query("DELETE FROM customer_sessions WHERE expires_at <= now()")
        .execute(pool)
        .await?;
    sqlx::query(
        "DELETE FROM customer_password_reset_tokens WHERE expires_at <= now() - interval '1 day'",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn consume_password_reset_token_and_update_password(
    pool: &PgPool,
    token_hash: &str,
    new_password_hash: &str,
) -> Result<Option<CustomerAccount>> {
    let mut tx = pool.begin().await?;

    let account_id = sqlx::query_scalar::<_, i32>(
        r#"
        UPDATE customer_password_reset_tokens
        SET used_at = now()
        WHERE token_hash = $1
          AND used_at IS NULL
          AND expires_at > now()
        RETURNING customer_account_id
        "#,
    )
    .bind(token_hash)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(customer_account_id) = account_id else {
        tx.rollback().await?;
        return Ok(None);
    };

    let account = sqlx::query_as::<_, CustomerAccount>(
        r#"
        UPDATE customer_accounts
        SET password_hash = $2,
            updated_at = now()
        WHERE id = $1
        RETURNING id, email, display_name, created_at::text AS created_at, updated_at::text AS updated_at
        "#,
    )
    .bind(customer_account_id)
    .bind(new_password_hash)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        DELETE FROM customer_sessions
        WHERE customer_account_id = $1
        "#,
    )
    .bind(customer_account_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        DELETE FROM support_sessions
        WHERE conversation_id IN (
            SELECT id
            FROM support_conversations
            WHERE customer_account_id = $1
        )
        "#,
    )
    .bind(customer_account_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(Some(account))
}
