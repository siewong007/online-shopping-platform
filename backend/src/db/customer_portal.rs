use crate::models::*;
use anyhow::{Result, bail};
use sqlx::PgPool;
use std::collections::HashMap;

fn advisory_lock_key(label: &str, value: &str) -> i64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in label.as_bytes().iter().chain(b":").chain(value.as_bytes()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash as i64
}

/// Atomically checks per-email and per-IP lookup budgets under advisory locks and records one
/// attempt when allowed, preventing parallel lookup bursts from bypassing the rate cap.
pub async fn check_and_record_portal_lookup_attempt(
    pool: &PgPool,
    email: &str,
    source_ip: &str,
    max_per_email: i64,
    max_per_ip: i64,
) -> Result<bool> {
    let email = email.trim().to_ascii_lowercase();
    let k1 = advisory_lock_key("portal_email", &email);
    let k2 = advisory_lock_key("portal_ip", source_ip);
    let (first_key, second_key) = if k1 <= k2 { (k1, k2) } else { (k2, k1) };

    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1), pg_advisory_xact_lock($2)")
        .bind(first_key)
        .bind(second_key)
        .execute(&mut *tx)
        .await?;

    let by_email = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COUNT(*)
        FROM portal_lookup_attempts
        WHERE email = $1
          AND attempted_at > now() - interval '10 minutes'
        "#,
    )
    .bind(&email)
    .fetch_one(&mut *tx)
    .await?;

    let by_ip = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COUNT(*)
        FROM portal_lookup_attempts
        WHERE source_ip = $1
          AND attempted_at > now() - interval '10 minutes'
        "#,
    )
    .bind(source_ip)
    .fetch_one(&mut *tx)
    .await?;

    if by_email >= max_per_email || by_ip >= max_per_ip {
        tx.commit().await?;
        return Ok(false);
    }

    sqlx::query(
        r#"
        INSERT INTO portal_lookup_attempts (email, source_ip)
        VALUES ($1, $2)
        "#,
    )
    .bind(&email)
    .bind(source_ip)
    .execute(&mut *tx)
    .await?;

    sqlx::query("DELETE FROM portal_lookup_attempts WHERE attempted_at < now() - interval '1 day'")
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(true)
}

pub async fn fetch_customer_portal_profiles(
    pool: &PgPool,
    limit: i64,
    before: Option<i32>,
    q: Option<&str>,
) -> Result<Vec<CustomerPortalProfile>> {
    let mut builder = sqlx::QueryBuilder::new(
        "SELECT \
            id, \
            customer_name, \
            customer_email, \
            membership_tier, \
            points_balance, \
            lifetime_purchase_cents, \
            total_orders, \
            (SELECT COUNT(*) FROM orders \
             WHERE lower(orders.customer_email) = lower(customer_portal_profiles.customer_email) \
                OR (customer_portal_profiles.customer_account_id IS NOT NULL \
                    AND orders.customer_account_id = customer_portal_profiles.customer_account_id) \
            ) AS linked_order_count, \
            last_purchase_at::text AS last_purchase_at, \
            created_at::text AS created_at, \
            updated_at::text AS updated_at \
         FROM customer_portal_profiles \
         WHERE TRUE",
    );

    if let Some(before_id) = before {
        builder.push(" AND id < ");
        builder.push_bind(before_id);
    }

    if let Some(pattern) = crate::db::ilike_pattern(q) {
        builder.push(" AND (customer_name ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR customer_email ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR membership_tier ILIKE ");
        builder.push_bind(pattern);
        builder.push(" ESCAPE '\\')");
    }

    builder.push(" ORDER BY id DESC LIMIT ");
    builder.push_bind(limit);

    let rows = builder
        .build_query_as::<CustomerPortalProfile>()
        .fetch_all(pool)
        .await?;

    Ok(rows)
}

pub async fn verify_customer_order_ownership(
    pool: &PgPool,
    email: &str,
    order_id: i32,
) -> Result<bool> {
    let email = email.trim();
    let owns_order = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1 FROM orders
            WHERE id = $1 AND lower(customer_email) = lower($2)
        )
        "#,
    )
    .bind(order_id)
    .bind(email)
    .fetch_one(pool)
    .await?;

    Ok(owns_order)
}

pub async fn lookup_customer_portal(
    pool: &PgPool,
    email: &str,
    order_id: i32,
) -> Result<CustomerLookupPayload> {
    let email = email.trim();

    // Only the ownership-proving order is returned. This endpoint is guest-reachable with
    // knowledge of (email, order id), so handing back the full recent-order history would
    // let a guessed pair harvest far more than the shopper asked for.
    let order_rows = sqlx::query_as::<_, (i32, i32, i32, String, String, String, bool)>(
        r#"
        SELECT
            orders.id,
            orders.subtotal_cents,
            COALESCE(meta.total_cents, orders.subtotal_cents) AS total_cents,
            orders.fulfillment_status,
            orders.created_at::text AS created_at,
            COALESCE(meta.payment_status, 'unpaid') AS payment_status,
            (orders.stock_released_at IS NOT NULL) AS stock_released
        FROM orders
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE lower(orders.customer_email) = lower($1)
          AND orders.id = $2
        ORDER BY orders.created_at DESC, orders.id DESC
        LIMIT 1
        "#,
    )
    .bind(email)
    .bind(order_id)
    .fetch_all(pool)
    .await?;

    let expose_profile = order_rows.first().is_some_and(
        |(_, _, total_cents, _, _, payment_status, stock_released)| {
            payment_status == "paid" && !stock_released && *total_cents > 0
        },
    );

    let profile = if expose_profile {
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
            WHERE lower(customer_email) = lower($1)
              AND customer_account_id IS NULL
            "#,
        )
        .bind(email)
        .fetch_optional(pool)
        .await?
    } else {
        None
    };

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
            |(id, subtotal_cents, total_cents, fulfillment_status, created_at, _, _)| {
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

    Ok(CustomerLookupPayload { profile, orders })
}

async fn resolve_canonical_membership_tier(pool: &PgPool, requested_tier: &str) -> Result<String> {
    sqlx::query_scalar::<_, String>(
        r#"
        SELECT name
        FROM membership_tiers
        WHERE LOWER(name) = LOWER($1)
        "#,
    )
    .bind(requested_tier.trim())
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Select a valid membership tier."))
}

pub async fn create_customer_portal_profile(
    pool: &PgPool,
    input: &CreateCustomerPortalProfileInput,
) -> Result<CustomerPortalProfile> {
    let customer_name = input.customer_name.trim();
    let customer_email = input.customer_email.trim().to_lowercase();
    let membership_tier = input.membership_tier.trim();

    validate_customer_portal_input(
        customer_name,
        &customer_email,
        membership_tier,
        input.points_balance,
        input.lifetime_purchase_cents,
        input.total_orders,
    )?;

    let canonical_tier = resolve_canonical_membership_tier(pool, membership_tier).await?;

    let exists = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(SELECT 1 FROM customer_portal_profiles WHERE customer_email = $1)
        "#,
    )
    .bind(&customer_email)
    .fetch_one(pool)
    .await?;

    if exists {
        bail!("A customer portal profile with that email already exists.");
    }

    sqlx::query_as::<_, CustomerPortalProfile>(
        r#"
        INSERT INTO customer_portal_profiles
            (customer_name, customer_email, membership_tier, points_balance, lifetime_purchase_cents, total_orders)
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING
            id,
            customer_name,
            customer_email,
            membership_tier,
            points_balance,
            lifetime_purchase_cents,
            total_orders,
            (SELECT COUNT(*) FROM orders
             WHERE lower(orders.customer_email) = lower(customer_portal_profiles.customer_email)
                OR (customer_portal_profiles.customer_account_id IS NOT NULL
                    AND orders.customer_account_id = customer_portal_profiles.customer_account_id)
            ) AS linked_order_count,
            last_purchase_at::text AS last_purchase_at,
            created_at::text AS created_at,
            updated_at::text AS updated_at
        "#,
    )
    .bind(customer_name)
    .bind(customer_email)
    .bind(canonical_tier)
    .bind(input.points_balance)
    .bind(input.lifetime_purchase_cents)
    .bind(input.total_orders)
    .fetch_one(pool)
    .await
    .map_err(Into::into)
}

pub async fn update_customer_portal_profile(
    pool: &PgPool,
    profile_id: i32,
    input: &UpdateCustomerPortalProfileInput,
) -> Result<CustomerPortalProfile> {
    let customer_name = input.customer_name.trim();
    let customer_email = input.customer_email.trim().to_lowercase();
    let membership_tier = input.membership_tier.trim();

    validate_customer_portal_input(
        customer_name,
        &customer_email,
        membership_tier,
        input.points_balance,
        input.lifetime_purchase_cents,
        input.total_orders,
    )?;

    let canonical_tier = resolve_canonical_membership_tier(pool, membership_tier).await?;

    let email_exists = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1
            FROM customer_portal_profiles
            WHERE customer_email = $1 AND id <> $2
        )
        "#,
    )
    .bind(&customer_email)
    .bind(profile_id)
    .fetch_one(pool)
    .await?;

    if email_exists {
        bail!("A customer portal profile with that email already exists.");
    }

    let profile = sqlx::query_as::<_, CustomerPortalProfile>(
        r#"
        UPDATE customer_portal_profiles
        SET
            customer_name = $1,
            customer_email = $2,
            customer_account_id = CASE
                WHEN LOWER(customer_email) <> LOWER($2) THEN NULL
                ELSE customer_account_id
            END,
            membership_tier = $3,
            points_balance = $4,
            lifetime_purchase_cents = $5,
            total_orders = $6,
            updated_at = now()
        WHERE id = $7
        RETURNING
            id,
            customer_name,
            customer_email,
            membership_tier,
            points_balance,
            lifetime_purchase_cents,
            total_orders,
            (SELECT COUNT(*) FROM orders
             WHERE lower(orders.customer_email) = lower(customer_portal_profiles.customer_email)
                OR (customer_portal_profiles.customer_account_id IS NOT NULL
                    AND orders.customer_account_id = customer_portal_profiles.customer_account_id)
            ) AS linked_order_count,
            last_purchase_at::text AS last_purchase_at,
            created_at::text AS created_at,
            updated_at::text AS updated_at
        "#,
    )
    .bind(customer_name)
    .bind(customer_email)
    .bind(canonical_tier)
    .bind(input.points_balance)
    .bind(input.lifetime_purchase_cents)
    .bind(input.total_orders)
    .bind(profile_id)
    .fetch_optional(pool)
    .await?;

    profile.ok_or_else(|| anyhow::anyhow!("Customer portal profile does not exist."))
}

pub async fn delete_customer_portal_profile(pool: &PgPool, profile_id: i32) -> Result<()> {
    let result = sqlx::query(
        r#"
        DELETE FROM customer_portal_profiles
        WHERE id = $1
        "#,
    )
    .bind(profile_id)
    .execute(pool)
    .await?;

    if result.rows_affected() == 0 {
        bail!("Customer portal profile does not exist.");
    }

    Ok(())
}

fn validate_customer_portal_input(
    customer_name: &str,
    customer_email: &str,
    membership_tier: &str,
    points_balance: i32,
    lifetime_purchase_cents: i32,
    total_orders: i32,
) -> Result<()> {
    if customer_name.is_empty() || customer_email.is_empty() || membership_tier.is_empty() {
        bail!("Customer name, email and membership tier are required.");
    }

    if !crate::security::is_valid_email(customer_email) {
        bail!("Customer email must be a valid address.");
    }

    if points_balance < 0 {
        bail!("Points balance must be zero or greater.");
    }

    if lifetime_purchase_cents < 0 {
        bail!("Lifetime purchase value must be zero or greater.");
    }

    if total_orders < 0 {
        bail!("Total orders must be zero or greater.");
    }

    Ok(())
}

#[cfg(test)]
mod customer_portal_tests {
    use super::*;

    #[test]
    fn customer_portal_validation_rejects_negative_balances() {
        let result = validate_customer_portal_input(
            "Dana Whitfield",
            "dana.w@example.com",
            "Gold",
            -1,
            64_900,
            1,
        );

        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("Points balance"));
    }

    #[test]
    fn customer_portal_validation_accepts_membership_points_and_purchases() {
        let result = validate_customer_portal_input(
            "Falcon Builders",
            "ap@falconbuilders.com",
            "Pro Xtra",
            1_840,
            184_000,
            3,
        );

        assert!(result.is_ok());
    }
}
