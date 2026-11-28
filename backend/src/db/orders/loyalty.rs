use anyhow::Result;
use sqlx::PgConnection;

pub(super) async fn award_loyalty_for_order_tx(
    conn: &mut PgConnection,
    order_id: i32,
    verified_account_id: Option<i32>,
) -> Result<()> {
    let row = sqlx::query_as::<_, (String, String, i32, i32, String, Option<i32>, bool)>(
        r#"
        SELECT orders.customer_name,
               orders.customer_email,
               orders.subtotal_cents,
               COALESCE(meta.discount_cents, 0),
               orders.created_at::text,
               orders.customer_account_id,
               orders.loyalty_awarded_at IS NOT NULL
        FROM orders
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE orders.id = $1
        FOR UPDATE OF orders
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *conn)
    .await?;

    let Some((
        customer_name,
        customer_email,
        subtotal_cents,
        discount_cents,
        created_at,
        order_account_id,
        already_awarded,
    )) = row
    else {
        return Ok(());
    };
    if already_awarded {
        return Ok(());
    }

    let account_id_to_link = match verified_account_id {
        Some(id) => Some(id),
        None => match order_account_id {
            Some(id) => {
                let matches_email = sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT 1 FROM customer_accounts WHERE id = $1 AND lower(email) = lower($2))",
                )
                .bind(id)
                .bind(&customer_email)
                .fetch_one(&mut *conn)
                .await?;
                matches_email.then_some(id)
            }
            None => None,
        },
    };

    let customer_portal_email = customer_email.to_lowercase();
    // Serialize loyalty updates per customer email so concurrent orders never overwrite each
    // other's tier or compute multipliers against stale balances.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('loyalty:' || $1))")
        .bind(&customer_portal_email)
        .execute(&mut *conn)
        .await?;

    let discounted_merchandise_cents = (subtotal_cents - discount_cents).max(0);
    let earned_points = sqlx::query_scalar::<_, i32>(
        r#"
        SELECT FLOOR(($1::numeric / 100) * COALESCE((
            SELECT membership_tiers.points_multiplier
            FROM customer_portal_profiles
            JOIN membership_tiers ON lower(membership_tiers.name) = lower(customer_portal_profiles.membership_tier)
            WHERE customer_portal_profiles.customer_email = $2
            LIMIT 1
        ), 1.00))::int
        "#,
    )
    .bind(discounted_merchandise_cents)
    .bind(&customer_portal_email)
    .fetch_one(&mut *conn)
    .await?;

    let new_lifetime_cents = sqlx::query_scalar::<_, i64>(
        r#"
        INSERT INTO customer_portal_profiles
            (customer_name, customer_email, membership_tier, points_balance, lifetime_purchase_cents, total_orders, last_purchase_at, customer_account_id)
        VALUES ($1, $2, 'Bronze', $3, $4, 1, $5::timestamptz, $6)
        ON CONFLICT (customer_email) DO UPDATE SET
            customer_name = CASE
                WHEN customer_portal_profiles.customer_account_id IS NOT NULL
                  AND customer_portal_profiles.customer_account_id IS DISTINCT FROM EXCLUDED.customer_account_id
                THEN customer_portal_profiles.customer_name
                WHEN customer_portal_profiles.customer_account_id IS NULL
                  AND EXCLUDED.customer_account_id IS NOT NULL
                THEN customer_portal_profiles.customer_name
                WHEN customer_portal_profiles.customer_name <> ''
                  AND EXCLUDED.customer_account_id IS NULL
                THEN customer_portal_profiles.customer_name
                ELSE EXCLUDED.customer_name
            END,
            points_balance = customer_portal_profiles.points_balance + EXCLUDED.points_balance,
            lifetime_purchase_cents = customer_portal_profiles.lifetime_purchase_cents + EXCLUDED.lifetime_purchase_cents,
            total_orders = customer_portal_profiles.total_orders + 1,
            last_purchase_at = EXCLUDED.last_purchase_at,
            updated_at = now()
        RETURNING lifetime_purchase_cents
        "#,
    )
    .bind(&customer_name)
    .bind(&customer_portal_email)
    .bind(earned_points)
    .bind(discounted_merchandise_cents)
    .bind(&created_at)
    .bind(account_id_to_link)
    .fetch_one(&mut *conn)
    .await?;

    if let Some(qualified_tier) = sqlx::query_scalar::<_, String>(
        r#"
        SELECT name
        FROM membership_tiers
        WHERE min_lifetime_purchase_cents <= $1
        ORDER BY min_lifetime_purchase_cents DESC, rank DESC
        LIMIT 1
        "#,
    )
    .bind(new_lifetime_cents)
    .fetch_optional(&mut *conn)
    .await?
    {
        sqlx::query(
            r#"
            UPDATE customer_portal_profiles
            SET membership_tier = $2, updated_at = now()
            WHERE customer_email = $1
            "#,
        )
        .bind(&customer_portal_email)
        .bind(qualified_tier)
        .execute(&mut *conn)
        .await?;
    }

    sqlx::query(
        r#"
        UPDATE orders
        SET loyalty_awarded_at = now(),
            loyalty_points_awarded = $2,
            loyalty_spend_awarded_cents = $3,
            loyalty_email = $4
        WHERE id = $1
        "#,
    )
    .bind(order_id)
    .bind(earned_points)
    .bind(discounted_merchandise_cents)
    .bind(&customer_portal_email)
    .execute(&mut *conn)
    .await?;

    Ok(())
}

pub(crate) async fn award_order_loyalty_if_needed(
    conn: &mut PgConnection,
    order_id: i32,
) -> Result<()> {
    award_loyalty_for_order_tx(conn, order_id, None).await
}

pub(crate) async fn reverse_order_loyalty_on_full_refund(
    conn: &mut PgConnection,
    order_id: i32,
) -> Result<()> {
    let row = sqlx::query_as::<_, (String, i32, i32, Option<String>, i32, i32, bool)>(
        r#"
        SELECT orders.customer_email,
               orders.subtotal_cents,
               COALESCE(meta.discount_cents, 0),
               orders.loyalty_email,
               orders.loyalty_points_awarded,
               orders.loyalty_spend_awarded_cents,
               orders.loyalty_awarded_at IS NOT NULL
        FROM orders
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE orders.id = $1
        FOR UPDATE OF orders
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *conn)
    .await?;

    let Some((
        customer_email,
        subtotal_cents,
        discount_cents,
        loyalty_email,
        stored_points,
        stored_spend_cents,
        was_awarded,
    )) = row
    else {
        return Ok(());
    };
    if !was_awarded {
        return Ok(());
    }

    let customer_portal_email = loyalty_email.unwrap_or_else(|| customer_email.to_lowercase());
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('loyalty:' || $1))")
        .bind(&customer_portal_email)
        .execute(&mut *conn)
        .await?;

    let (points_to_deduct, spend_to_deduct) = if stored_spend_cents > 0 || stored_points > 0 {
        (stored_points, stored_spend_cents)
    } else {
        let discounted = (subtotal_cents - discount_cents).max(0);
        (discounted / 100, discounted)
    };

    if let Some(new_lifetime_cents) = sqlx::query_scalar::<_, i64>(
        r#"
        UPDATE customer_portal_profiles
        SET points_balance = GREATEST(points_balance - $2, 0),
            lifetime_purchase_cents = GREATEST(lifetime_purchase_cents - $3, 0),
            total_orders = GREATEST(total_orders - 1, 0),
            updated_at = now()
        WHERE customer_email = $1
        RETURNING lifetime_purchase_cents
        "#,
    )
    .bind(&customer_portal_email)
    .bind(points_to_deduct)
    .bind(spend_to_deduct)
    .fetch_optional(&mut *conn)
    .await?
        && let Some(qualified_tier) = sqlx::query_scalar::<_, String>(
            r#"
            SELECT name
            FROM membership_tiers
            WHERE min_lifetime_purchase_cents <= $1
            ORDER BY min_lifetime_purchase_cents DESC, rank DESC
            LIMIT 1
            "#,
        )
        .bind(new_lifetime_cents)
        .fetch_optional(&mut *conn)
        .await?
    {
        sqlx::query(
            r#"
            UPDATE customer_portal_profiles
            SET membership_tier = $2, updated_at = now()
            WHERE customer_email = $1
            "#,
        )
        .bind(&customer_portal_email)
        .bind(qualified_tier)
        .execute(&mut *conn)
        .await?;
    }

    sqlx::query(
        r#"
        UPDATE orders
        SET loyalty_awarded_at = NULL,
            loyalty_points_awarded = 0,
            loyalty_spend_awarded_cents = 0,
            loyalty_email = NULL
        WHERE id = $1
        "#,
    )
    .bind(order_id)
    .execute(&mut *conn)
    .await?;

    Ok(())
}
