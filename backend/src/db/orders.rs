use crate::db::settings::{compute_tax_and_total, fetch_setting_int, fetch_setting_int_conn};
use crate::db::{
    insert_delivery_details, normalize_shipping_address, quote_delivery,
    sales::advance_sales_status_for_fulfillment,
};
use crate::models::*;
use anyhow::{Result, anyhow, bail};
use sqlx::{PgConnection, PgPool};
use std::collections::{BTreeMap, HashMap};

const FULFILLMENT_METHODS: &[&str] = &["pickup", "delivery"];
const FULFILLMENT_STATUSES: &[&str] = &[
    "received",
    "picking",
    "packed",
    "ready_for_pickup",
    "out_for_delivery",
    "completed",
    "delivered",
    "canceled",
];
const FULFILLMENT_PICKUP_TRANSITIONS: &[(&str, &[&str])] = &[
    ("received", &["picking", "canceled"]),
    ("picking", &["packed", "canceled"]),
    ("packed", &["ready_for_pickup", "canceled"]),
    ("ready_for_pickup", &["completed", "canceled"]),
    ("completed", &[]),
    ("canceled", &[]),
];
const FULFILLMENT_DELIVERY_TRANSITIONS: &[(&str, &[&str])] = &[
    ("received", &["picking", "canceled"]),
    ("picking", &["packed", "canceled"]),
    ("packed", &["out_for_delivery", "canceled"]),
    ("out_for_delivery", &["delivered", "canceled"]),
    ("delivered", &[]),
    ("canceled", &[]),
];

fn normalize_fulfillment_method(method: Option<&str>) -> Result<String> {
    let method = method.unwrap_or("pickup").trim().to_lowercase();

    if !FULFILLMENT_METHODS.contains(&method.as_str()) {
        bail!("Unknown fulfillment method {method}.");
    }

    Ok(method)
}

fn ensure_fulfillment_status_matches_method(status: &str, method: &str) -> Result<()> {
    let valid_for_method = match method {
        "pickup" => !matches!(status, "out_for_delivery" | "delivered"),
        "delivery" => !matches!(status, "ready_for_pickup" | "completed"),
        _ => false,
    };

    if !valid_for_method {
        bail!("Fulfillment status {status} is not valid for {method} orders.");
    }

    Ok(())
}

fn ensure_valid_fulfillment_transition(from: &str, to: &str, method: &str) -> Result<()> {
    let transitions = match method {
        "pickup" => FULFILLMENT_PICKUP_TRANSITIONS,
        "delivery" => FULFILLMENT_DELIVERY_TRANSITIONS,
        _ => &[][..],
    };
    let allowed = transitions
        .iter()
        .find(|(status, _)| *status == from)
        .map(|(_, next)| *next)
        .unwrap_or(&[]);

    if !allowed.contains(&to) {
        bail!("Cannot move from {from} to {to}.");
    }

    Ok(())
}

#[derive(Debug, sqlx::FromRow)]
struct OfferRule {
    id: i32,
    label: String,
    code: Option<String>,
    discount_type: Option<String>,
    discount_value: Option<i32>,
    minimum_subtotal_cents: i32,
    is_active: bool,
    is_stackable: bool,
    max_redemptions: Option<i32>,
    redemption_count: i32,
    has_started: bool,
    has_not_ended: bool,
}

const PROMOTION_RULE_SELECT: &str = r#"
    SELECT
        id,
        label,
        NULL::text AS code,
        discount_type,
        discount_value,
        minimum_subtotal_cents,
        is_active,
        is_stackable,
        max_redemptions,
        redemption_count,
        (starts_at IS NULL OR starts_at <= now()) AS has_started,
        (ends_at IS NULL OR ends_at >= now()) AS has_not_ended
    FROM promotions
    WHERE id = $1
"#;

const VOUCHER_RULE_SELECT: &str = r#"
    SELECT
        id,
        title AS label,
        code,
        discount_type,
        discount_value,
        minimum_subtotal_cents,
        is_active,
        is_stackable,
        max_redemptions,
        redemption_count,
        (starts_at IS NULL OR starts_at <= now()) AS has_started,
        (ends_at IS NULL OR ends_at >= now()) AS has_not_ended
    FROM vouchers
    WHERE lower(code) = lower($1)
"#;

fn normalized_voucher_code(voucher_code: Option<&str>) -> Option<&str> {
    voucher_code.map(str::trim).filter(|code| !code.is_empty())
}

async fn fetch_promotion_rule(
    conn: &mut PgConnection,
    promotion_id: i32,
    lock_rules: bool,
) -> Result<OfferRule> {
    let query = if lock_rules {
        format!("{PROMOTION_RULE_SELECT} FOR UPDATE")
    } else {
        PROMOTION_RULE_SELECT.to_string()
    };
    let rule = sqlx::query_as::<_, OfferRule>(&query)
        .bind(promotion_id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| anyhow!("Promotion {promotion_id} is not available."))?;

    Ok(rule)
}

async fn fetch_voucher_rule(
    conn: &mut PgConnection,
    voucher_code: &str,
    lock_rules: bool,
) -> Result<OfferRule> {
    let query = if lock_rules {
        format!("{VOUCHER_RULE_SELECT} FOR UPDATE")
    } else {
        VOUCHER_RULE_SELECT.to_string()
    };
    let rule = sqlx::query_as::<_, OfferRule>(&query)
        .bind(voucher_code)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| anyhow!("Voucher code is not valid."))?;

    Ok(rule)
}

fn validate_offer_rule(rule: &OfferRule, offer_kind: &str, subtotal_cents: i32) -> Result<()> {
    let Some(discount_type) = rule.discount_type.as_deref() else {
        bail!("{offer_kind} is not configured for checkout.");
    };
    let Some(discount_value) = rule.discount_value else {
        bail!("{offer_kind} is not configured for checkout.");
    };

    if !matches!(discount_type, "fixed_cents" | "percent_bps") || discount_value <= 0 {
        bail!("{offer_kind} is not configured for checkout.");
    }
    if !rule.is_active {
        bail!("{offer_kind} is not active.");
    }
    if !rule.has_started || !rule.has_not_ended {
        bail!("{offer_kind} is outside its redemption window.");
    }
    if subtotal_cents < rule.minimum_subtotal_cents {
        bail!(
            "{offer_kind} requires a minimum subtotal of {} cents.",
            rule.minimum_subtotal_cents
        );
    }
    if let Some(max_redemptions) = rule.max_redemptions
        && rule.redemption_count >= max_redemptions
    {
        bail!("{offer_kind} has reached its redemption limit.");
    }

    Ok(())
}

fn calculate_offer_discount(rule: &OfferRule, remaining_cents: i32) -> Result<i32> {
    let discount_type = rule
        .discount_type
        .as_deref()
        .ok_or_else(|| anyhow!("Offer is not configured for checkout."))?;
    let discount_value = rule
        .discount_value
        .ok_or_else(|| anyhow!("Offer is not configured for checkout."))?;

    let discount_cents = match discount_type {
        "fixed_cents" => i64::from(discount_value).min(i64::from(remaining_cents)),
        "percent_bps" => (i64::from(remaining_cents) * i64::from(discount_value)) / 10_000,
        _ => bail!("Offer is not configured for checkout."),
    };

    let discount_cents = i32::try_from(discount_cents.min(i64::from(remaining_cents)))
        .map_err(|_| anyhow!("Offer discount exceeds the supported maximum."))?;
    if discount_cents <= 0 {
        bail!("Offer does not produce a discount for this cart.");
    }

    Ok(discount_cents)
}

async fn resolve_checkout_offers(
    conn: &mut PgConnection,
    promotion_id: Option<i32>,
    voucher_code: Option<&str>,
    subtotal_cents: i32,
    lock_rules: bool,
) -> Result<Vec<AppliedOffer>> {
    let promotion = match promotion_id {
        Some(promotion_id) => Some(fetch_promotion_rule(conn, promotion_id, lock_rules).await?),
        None => None,
    };
    let voucher = match normalized_voucher_code(voucher_code) {
        Some(voucher_code) => Some(fetch_voucher_rule(conn, voucher_code, lock_rules).await?),
        None => None,
    };

    if let Some(rule) = &promotion {
        validate_offer_rule(rule, "Promotion", subtotal_cents)?;
    }
    if let Some(rule) = &voucher {
        validate_offer_rule(rule, "Voucher", subtotal_cents)?;
    }
    if let (Some(promotion), Some(voucher)) = (&promotion, &voucher)
        && !(promotion.is_stackable && voucher.is_stackable)
    {
        bail!("Promotion and voucher cannot be combined unless both offers are stackable.");
    }

    let mut remaining_cents = subtotal_cents;
    let mut applied_offers =
        Vec::with_capacity(usize::from(promotion.is_some() || voucher.is_some()) + 1);

    if let Some(rule) = promotion {
        let discount_cents = calculate_offer_discount(&rule, remaining_cents)?;
        remaining_cents -= discount_cents;
        applied_offers.push(AppliedOffer {
            promotion_id: Some(rule.id),
            voucher_id: None,
            discount_cents,
            label: rule.label,
            code: None,
        });
    }
    if let Some(rule) = voucher {
        let discount_cents = calculate_offer_discount(&rule, remaining_cents)?;
        applied_offers.push(AppliedOffer {
            promotion_id: None,
            voucher_id: Some(rule.id),
            discount_cents,
            label: rule.label,
            code: rule.code,
        });
    }

    Ok(applied_offers)
}

async fn increment_offer_redemption_counts(
    conn: &mut PgConnection,
    applied_offers: &[AppliedOffer],
) -> Result<()> {
    for offer in applied_offers {
        let rows_affected = if let Some(promotion_id) = offer.promotion_id {
            sqlx::query(
                r#"
                UPDATE promotions
                SET redemption_count = redemption_count + 1,
                    updated_at = now()
                WHERE id = $1
                  AND (max_redemptions IS NULL OR redemption_count < max_redemptions)
                "#,
            )
            .bind(promotion_id)
            .execute(&mut *conn)
            .await?
            .rows_affected()
        } else if let Some(voucher_id) = offer.voucher_id {
            sqlx::query(
                r#"
                UPDATE vouchers
                SET redemption_count = redemption_count + 1,
                    updated_at = now()
                WHERE id = $1
                  AND (max_redemptions IS NULL OR redemption_count < max_redemptions)
                "#,
            )
            .bind(voucher_id)
            .execute(&mut *conn)
            .await?
            .rows_affected()
        } else {
            bail!("Offer redemption is missing its source.");
        };

        if rows_affected == 0 {
            bail!("Offer is no longer available.");
        }
    }

    Ok(())
}

async fn insert_offer_redemptions(
    conn: &mut PgConnection,
    order_id: i32,
    applied_offers: &[AppliedOffer],
) -> Result<()> {
    for offer in applied_offers {
        sqlx::query(
            r#"
            INSERT INTO order_offer_redemptions
                (order_id, promotion_id, voucher_id, discount_snapshot_cents, label_snapshot, code_snapshot)
            VALUES ($1, $2, $3, $4, $5, $6)
            "#,
        )
        .bind(order_id)
        .bind(offer.promotion_id)
        .bind(offer.voucher_id)
        .bind(offer.discount_cents)
        .bind(&offer.label)
        .bind(&offer.code)
        .execute(&mut *conn)
        .await?;
    }

    Ok(())
}

pub async fn quote_checkout(pool: &PgPool, input: &CheckoutQuoteInput) -> Result<CheckoutQuote> {
    validate_order_items(&input.items)?;
    let aggregated_items = aggregate_order_items(&input.items)?;
    let tax_rate_bps = fetch_setting_int(pool, "sales.default_tax_rate_bps", 0).await?;
    let mut conn = pool.acquire().await?;
    let (subtotal_cents, items) =
        resolve_order_line_items(&mut conn, &aggregated_items, DecrementStock::No, true).await?;
    let applied_offers = resolve_checkout_offers(
        &mut conn,
        input.promotion_id,
        input.voucher_code.as_deref(),
        subtotal_cents,
        false,
    )
    .await?;
    let discount_cents = applied_offers
        .iter()
        .map(|offer| offer.discount_cents)
        .sum();
    let (tax_cents, merchandise_total_cents) =
        compute_tax_and_total(subtotal_cents, discount_cents, tax_rate_bps)?;
    let fulfillment_method = normalize_fulfillment_method(input.fulfillment_method.as_deref())?;
    let (shipping_options, shipping_cents, requires_shipping_selection) =
        if fulfillment_method == "delivery" {
            let address = input.shipping_address.as_ref().ok_or_else(|| {
                anyhow!("A delivery address is required to calculate delivery options.")
            })?;
            normalize_shipping_address(address)?;
            let delivery = quote_delivery(
                &mut conn,
                &aggregated_items,
                input.shipping_service_code.as_deref(),
            )
            .await?;
            let shipping_cents = delivery
                .selected
                .as_ref()
                .map(|option| option.shipping_cents)
                .unwrap_or(0);
            (
                delivery.options,
                shipping_cents,
                delivery.selected.is_none(),
            )
        } else {
            (Vec::new(), 0, false)
        };
    let total_cents = merchandise_total_cents
        .checked_add(shipping_cents)
        .ok_or_else(|| anyhow!("Order total exceeds the supported maximum."))?;

    Ok(CheckoutQuote {
        items,
        subtotal_cents,
        discount_cents,
        tax_cents,
        shipping_cents,
        total_cents,
        applied_offers,
        shipping_options,
        requires_shipping_selection,
    })
}

pub async fn create_order(
    pool: &PgPool,
    input: &CreateOrderInput,
    customer_account_id: Option<i32>,
) -> Result<Order> {
    create_order_with_options(pool, input, customer_account_id, None, "web", true, false).await
}

pub async fn create_order_with_channel(
    pool: &PgPool,
    input: &CreateOrderInput,
    customer_account_id: Option<i32>,
    channel: &str,
) -> Result<Order> {
    create_order_with_options(
        pool,
        input,
        customer_account_id,
        None,
        channel,
        channel != "admin",
        false,
    )
    .await
}

pub async fn create_order_with_options(
    pool: &PgPool,
    input: &CreateOrderInput,
    customer_account_id: Option<i32>,
    customer_account_email: Option<&str>,
    channel: &str,
    require_published: bool,
    defer_loyalty: bool,
) -> Result<Order> {
    let normalized_channel = match channel.trim() {
        "" => "web",
        value => value,
    };
    let (customer_name, customer_email, customer_phone) = validate_order_input(input)?;
    let aggregated_items = aggregate_order_items(&input.items)?;
    let fulfillment_method = normalize_fulfillment_method(input.fulfillment_method.as_deref())?;
    let tax_rate_bps = fetch_setting_int(pool, "sales.default_tax_rate_bps", 0).await?;

    let mut tx = pool.begin().await?;

    let (subtotal_cents, line_items) = resolve_order_line_items(
        &mut tx,
        &aggregated_items,
        DecrementStock::Yes,
        require_published,
    )
    .await?;
    let applied_offers = resolve_checkout_offers(
        &mut tx,
        input.promotion_id,
        input.voucher_code.as_deref(),
        subtotal_cents,
        true,
    )
    .await?;
    let discount_cents = applied_offers
        .iter()
        .map(|offer| offer.discount_cents)
        .sum();
    let (tax_cents, merchandise_total_cents) =
        compute_tax_and_total(subtotal_cents, discount_cents, tax_rate_bps)?;
    let (shipping_cents, shipping_address, shipping_option) = if fulfillment_method == "delivery" {
        let address = input
            .shipping_address
            .as_ref()
            .ok_or_else(|| anyhow!("A delivery address is required for delivery orders."))?;
        let address = normalize_shipping_address(address)?;
        let delivery = quote_delivery(
            &mut tx,
            &aggregated_items,
            input.shipping_service_code.as_deref(),
        )
        .await?;
        let option = delivery.selected.ok_or_else(|| {
            anyhow!("Select an available delivery service before placing this order.")
        })?;
        (option.shipping_cents, Some(address), Some(option))
    } else {
        (0, None, None)
    };
    let total_cents = merchandise_total_cents
        .checked_add(shipping_cents)
        .ok_or_else(|| anyhow!("Order total exceeds the supported maximum."))?;

    let verified_account_id = match (customer_account_id, customer_account_email) {
        (Some(id), Some(account_email)) if account_email.eq_ignore_ascii_case(customer_email) => {
            Some(id)
        }
        (Some(id), None) => {
            let matches_account = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM customer_accounts WHERE id = $1 AND lower(email) = lower($2))",
            )
            .bind(id)
            .bind(customer_email)
            .fetch_one(&mut *tx)
            .await?;
            matches_account.then_some(id)
        }
        _ => None,
    };

    let (order_id, fulfillment_status, fulfillment_method, created_at) =
        sqlx::query_as::<_, (i32, String, String, String)>(
            r#"
        INSERT INTO orders (customer_name, customer_email, customer_phone, subtotal_cents, fulfillment_method, customer_account_id)
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING id, fulfillment_status, fulfillment_method, created_at::text
        "#,
        )
        .bind(customer_name)
        .bind(customer_email)
        .bind(customer_phone.unwrap_or(""))
        .bind(subtotal_cents)
        .bind(&fulfillment_method)
        .bind(customer_account_id)
        .fetch_one(&mut *tx)
        .await?;

    insert_order_items_batch(&mut tx, order_id, &line_items).await?;

    if let (Some(address), Some(option)) = (shipping_address.as_ref(), shipping_option.as_ref()) {
        insert_delivery_details(&mut tx, order_id, address, option).await?;
    }

    let initial_payment_status = if total_cents == 0 { "paid" } else { "unpaid" };
    sqlx::query(
        r#"
        INSERT INTO order_sales_meta
            (order_id, status, payment_status, channel, discount_cents, tax_cents, shipping_cents, total_cents, manual_discount_cents, tax_rate_bps)
        VALUES ($1, 'confirmed', $6, $7, $2, $3, $4, $5, 0, $8)
        ON CONFLICT (order_id) DO NOTHING
        "#,
    )
    .bind(order_id)
    .bind(discount_cents)
    .bind(tax_cents)
    .bind(shipping_cents)
    .bind(total_cents)
    .bind(initial_payment_status)
    .bind(normalized_channel)
    .bind(tax_rate_bps)
    .execute(&mut *tx)
    .await?;

    increment_offer_redemption_counts(&mut tx, &applied_offers).await?;
    insert_offer_redemptions(&mut tx, order_id, &applied_offers).await?;

    if !defer_loyalty || total_cents == 0 {
        award_loyalty_for_order_tx(&mut tx, order_id, verified_account_id).await?;
    }

    tx.commit().await?;

    Ok(Order {
        id: order_id,
        customer_name: customer_name.to_string(),
        customer_email: customer_email.to_string(),
        customer_phone: customer_phone.unwrap_or("").to_string(),
        subtotal_cents,
        discount_cents,
        tax_cents,
        shipping_cents,
        total_cents,
        fulfillment_status,
        fulfillment_method,
        channel: normalized_channel.to_string(),
        created_at,
        items: line_items,
        fulfillment_history: Vec::new(),
        applied_offers,
    })
}

async fn award_loyalty_for_order_tx(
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

    let new_lifetime_cents = sqlx::query_scalar::<_, i32>(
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

    if let Some(new_lifetime_cents) = sqlx::query_scalar::<_, i32>(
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

type OrderRow = (
    i32,
    String,
    String,
    String,
    i32,
    i32,
    i32,
    i32,
    i32,
    String,
    String,
    String,
    String,
);

pub async fn fetch_orders(
    pool: &PgPool,
    limit: i64,
    before: Option<i32>,
    q: Option<&str>,
) -> Result<Vec<Order>> {
    let mut builder = sqlx::QueryBuilder::new(
        "SELECT \
            orders.id, \
            orders.customer_name, \
            orders.customer_email, \
            orders.customer_phone, \
            orders.subtotal_cents, \
            COALESCE(meta.discount_cents, 0) AS discount_cents, \
            COALESCE(meta.tax_cents, 0) AS tax_cents, \
            COALESCE(meta.shipping_cents, 0) AS shipping_cents, \
            COALESCE(meta.total_cents, orders.subtotal_cents) AS total_cents, \
            orders.fulfillment_status, \
            orders.fulfillment_method, \
            COALESCE(meta.channel, 'web') AS channel, \
            orders.created_at::text \
         FROM orders \
         LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id \
         WHERE TRUE",
    );

    if let Some(before_id) = before {
        builder.push(" AND orders.id < ");
        builder.push_bind(before_id);
    }

    if let Some(pattern) = crate::db::ilike_pattern(q) {
        let stripped_pattern = q
            .map(str::trim)
            .and_then(|raw| raw.strip_prefix('#'))
            .and_then(|rest| crate::db::ilike_pattern(Some(rest)));
        builder.push(" AND (orders.id::text ILIKE ");
        builder.push_bind(stripped_pattern.unwrap_or_else(|| pattern.clone()));
        builder.push(" ESCAPE '\\' OR orders.customer_name ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR orders.customer_email ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR orders.customer_phone ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(
            " ESCAPE '\\' OR EXISTS (SELECT 1 FROM order_items oi WHERE oi.order_id = orders.id AND oi.product_name ILIKE ",
        );
        builder.push_bind(pattern);
        builder.push(" ESCAPE '\\'))");
    }

    builder.push(" ORDER BY orders.id DESC LIMIT ");
    builder.push_bind(limit);

    let orders = builder.build_query_as::<OrderRow>().fetch_all(pool).await?;

    let order_ids = orders.iter().map(|(id, ..)| *id).collect::<Vec<_>>();
    let (item_rows, mut histories_by_order, mut offers_by_order) = if order_ids.is_empty() {
        (Vec::new(), HashMap::new(), HashMap::new())
    } else {
        let items_fut = async {
            sqlx::query_as::<_, (i32, i32, String, i32, i32)>(
                r#"
                SELECT order_id, product_id, product_name, unit_price_cents, quantity
                FROM order_items
                WHERE order_id = ANY($1)
                ORDER BY order_id, id
                "#,
            )
            .bind(order_ids.as_slice())
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)
        };
        tokio::try_join!(
            items_fut,
            fetch_fulfillment_histories_for_orders(pool, &order_ids),
            fetch_applied_offers_for_orders(pool, &order_ids),
        )?
    };

    let mut items_by_order: HashMap<i32, Vec<OrderItem>> = HashMap::new();
    for (order_id, product_id, product_name, unit_price_cents, quantity) in item_rows {
        items_by_order.entry(order_id).or_default().push(OrderItem {
            product_id,
            product_name,
            unit_price_cents,
            quantity,
        });
    }

    Ok(orders
        .into_iter()
        .map(
            |(
                id,
                customer_name,
                customer_email,
                customer_phone,
                subtotal_cents,
                discount_cents,
                tax_cents,
                shipping_cents,
                total_cents,
                fulfillment_status,
                fulfillment_method,
                channel,
                created_at,
            )| Order {
                id,
                customer_name,
                customer_email,
                customer_phone,
                subtotal_cents,
                discount_cents,
                tax_cents,
                shipping_cents,
                total_cents,
                fulfillment_status,
                fulfillment_method,
                channel,
                created_at,
                items: items_by_order.remove(&id).unwrap_or_default(),
                fulfillment_history: histories_by_order.remove(&id).unwrap_or_default(),
                applied_offers: offers_by_order.remove(&id).unwrap_or_default(),
            },
        )
        .collect())
}

async fn fetch_fulfillment_histories_for_orders_conn(
    conn: &mut PgConnection,
    order_ids: &[i32],
) -> Result<HashMap<i32, Vec<OrderFulfillmentHistory>>> {
    if order_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let rows = sqlx::query_as::<_, OrderFulfillmentHistory>(
        r#"
        SELECT
            id,
            order_id,
            from_status,
            to_status,
            note,
            changed_by,
            happened_at::text AS happened_at
        FROM order_fulfillment_history
        WHERE order_id = ANY($1)
        ORDER BY order_id, happened_at, id
        "#,
    )
    .bind(order_ids)
    .fetch_all(&mut *conn)
    .await?;

    let mut histories_by_order: HashMap<i32, Vec<OrderFulfillmentHistory>> = HashMap::new();
    for row in rows {
        histories_by_order
            .entry(row.order_id)
            .or_default()
            .push(row);
    }

    Ok(histories_by_order)
}

async fn fetch_fulfillment_histories_for_orders(
    pool: &PgPool,
    order_ids: &[i32],
) -> Result<HashMap<i32, Vec<OrderFulfillmentHistory>>> {
    let mut conn = pool.acquire().await?;
    fetch_fulfillment_histories_for_orders_conn(&mut conn, order_ids).await
}

async fn fetch_applied_offers_for_orders_conn(
    conn: &mut PgConnection,
    order_ids: &[i32],
) -> Result<HashMap<i32, Vec<AppliedOffer>>> {
    if order_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let rows = sqlx::query_as::<_, (i32, Option<i32>, Option<i32>, i32, String, Option<String>)>(
        r#"
        SELECT
            order_id,
            promotion_id,
            voucher_id,
            discount_snapshot_cents,
            label_snapshot,
            code_snapshot
        FROM order_offer_redemptions
        WHERE order_id = ANY($1)
        ORDER BY order_id, id
        "#,
    )
    .bind(order_ids)
    .fetch_all(&mut *conn)
    .await?;

    let mut offers_by_order: HashMap<i32, Vec<AppliedOffer>> = HashMap::new();
    for (order_id, promotion_id, voucher_id, discount_cents, label, code) in rows {
        offers_by_order
            .entry(order_id)
            .or_default()
            .push(AppliedOffer {
                promotion_id,
                voucher_id,
                discount_cents,
                label,
                code,
            });
    }

    Ok(offers_by_order)
}

async fn fetch_applied_offers_for_orders(
    pool: &PgPool,
    order_ids: &[i32],
) -> Result<HashMap<i32, Vec<AppliedOffer>>> {
    let mut conn = pool.acquire().await?;
    fetch_applied_offers_for_orders_conn(&mut conn, order_ids).await
}

fn validate_order_input(input: &CreateOrderInput) -> Result<(&str, &str, Option<&str>)> {
    let customer_name = input.customer_name.trim();
    let customer_email = input.customer_email.trim();
    let customer_phone = input.customer_phone.as_deref().map(str::trim);

    if customer_name.is_empty() || customer_email.is_empty() {
        bail!("Customer name and email are required.");
    }

    if !crate::security::is_valid_email(customer_email) {
        bail!("Customer email must be a valid address.");
    }

    validate_order_items(&input.items)?;

    Ok((customer_name, customer_email, customer_phone))
}

fn aggregate_order_items(items: &[CreateOrderItemInput]) -> Result<Vec<CreateOrderItemInput>> {
    let mut aggregated: BTreeMap<i32, i32> = BTreeMap::new();
    for item in items {
        if item.quantity <= 0 {
            bail!("Order item quantity must be greater than zero.");
        }
        let entry = aggregated.entry(item.product_id).or_insert(0);
        *entry = entry.checked_add(item.quantity).ok_or_else(|| {
            anyhow!(
                "Order quantity for product {} is too large.",
                item.product_id
            )
        })?;
    }
    Ok(aggregated
        .into_iter()
        .map(|(product_id, quantity)| CreateOrderItemInput {
            product_id,
            quantity,
        })
        .collect())
}

/// Checkout carts are capped well below any realistic order: the stock-update loop runs one
/// statement per line item inside a single transaction, and unbounded carts would hold it open.
pub const MAX_ORDER_ITEMS: usize = 50;

fn validate_order_items(items: &[CreateOrderItemInput]) -> Result<()> {
    if items.is_empty() {
        bail!("An order must contain at least one item.");
    }

    if items.len() > MAX_ORDER_ITEMS {
        bail!("Too many items in cart.");
    }

    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DecrementStock {
    Yes,
    No,
}

async fn insert_order_items_batch(
    conn: &mut PgConnection,
    order_id: i32,
    line_items: &[OrderItem],
) -> Result<()> {
    if line_items.is_empty() {
        return Ok(());
    }

    let mut product_ids = Vec::with_capacity(line_items.len());
    let mut product_names = Vec::with_capacity(line_items.len());
    let mut unit_prices = Vec::with_capacity(line_items.len());
    let mut quantities = Vec::with_capacity(line_items.len());
    for item in line_items {
        product_ids.push(item.product_id);
        product_names.push(item.product_name.as_str());
        unit_prices.push(item.unit_price_cents);
        quantities.push(item.quantity);
    }

    sqlx::query(
        r#"
        INSERT INTO order_items (order_id, product_id, product_name, unit_price_cents, quantity)
        SELECT $1, *
        FROM UNNEST($2::int[], $3::text[], $4::int[], $5::int[])
        "#,
    )
    .bind(order_id)
    .bind(&product_ids)
    .bind(&product_names)
    .bind(&unit_prices)
    .bind(&quantities)
    .execute(&mut *conn)
    .await?;

    Ok(())
}

/// Resolves order line items against `products`, computing the subtotal. When
/// `DecrementStock::Yes`, the stock check-and-decrement is a single conditional `UPDATE` so
/// concurrent checkouts can never oversell the same unit — the `WHERE stock_quantity >= $qty`
/// clause makes the decrement atomic with the check.
async fn resolve_order_line_items(
    conn: &mut PgConnection,
    items: &[CreateOrderItemInput],
    decrement_stock: DecrementStock,
    require_published: bool,
) -> Result<(i32, Vec<OrderItem>)> {
    let mut subtotal_cents: i64 = 0;
    let mut line_items: Vec<OrderItem> = Vec::with_capacity(items.len());

    if decrement_stock == DecrementStock::No {
        let mut product_ids = Vec::with_capacity(items.len());
        for item in items {
            if item.quantity <= 0 {
                bail!("Order item quantity must be greater than zero.");
            }
            product_ids.push(item.product_id);
        }

        let products = sqlx::query_as::<_, (i32, String, i32, bool)>(
            r#"
            SELECT id, name, price_cents, featured
            FROM products
            WHERE id = ANY($1)
            "#,
        )
        .bind(&product_ids)
        .fetch_all(&mut *conn)
        .await?;

        let product_map: HashMap<i32, (String, i32, bool)> = products
            .into_iter()
            .map(|(id, name, price_cents, featured)| (id, (name, price_cents, featured)))
            .collect();

        for item in items {
            let Some((name, unit_price_cents, featured)) = product_map.get(&item.product_id) else {
                bail!("Product {} does not exist.", item.product_id);
            };
            if !featured && require_published {
                bail!("Product {} is not available.", item.product_id);
            }
            let line_cents = i64::from(*unit_price_cents)
                .checked_mul(i64::from(item.quantity))
                .ok_or_else(|| anyhow!("Order subtotal exceeds the supported maximum."))?;
            subtotal_cents = subtotal_cents
                .checked_add(line_cents)
                .ok_or_else(|| anyhow!("Order subtotal exceeds the supported maximum."))?;
            line_items.push(OrderItem {
                product_id: item.product_id,
                product_name: name.clone(),
                unit_price_cents: *unit_price_cents,
                quantity: item.quantity,
            });
        }

        let subtotal_cents = i32::try_from(subtotal_cents)
            .map_err(|_| anyhow!("Order subtotal exceeds the supported maximum."))?;
        return Ok((subtotal_cents, line_items));
    }

    for item in items {
        if item.quantity <= 0 {
            bail!("Order item quantity must be greater than zero.");
        }

        let decremented = sqlx::query_as::<_, (String, i32)>(
            r#"
            UPDATE products
            SET stock_quantity = stock_quantity - $1
            WHERE id = $2
              AND stock_quantity >= $1
              AND (NOT $3 OR featured = TRUE)
            RETURNING name, price_cents
            "#,
        )
        .bind(item.quantity)
        .bind(item.product_id)
        .bind(require_published)
        .fetch_optional(&mut *conn)
        .await?;

        let (product_name, unit_price_cents) = match decremented {
            Some(row) => row,
            None => {
                let existing = sqlx::query_as::<_, (String, i32, bool)>(
                    r#"
                    SELECT name, stock_quantity, featured
                    FROM products
                    WHERE id = $1
                    "#,
                )
                .bind(item.product_id)
                .fetch_optional(&mut *conn)
                .await?;

                match existing {
                    Some((_, _, false)) if require_published => {
                        bail!("Product {} is not available.", item.product_id);
                    }
                    Some((name, stock_quantity, _)) => {
                        bail!("{name} has only {stock_quantity} left in stock.");
                    }
                    None => bail!("Product {} does not exist.", item.product_id),
                }
            }
        };

        let line_cents = i64::from(unit_price_cents)
            .checked_mul(i64::from(item.quantity))
            .ok_or_else(|| anyhow!("Order subtotal exceeds the supported maximum."))?;
        subtotal_cents = subtotal_cents
            .checked_add(line_cents)
            .ok_or_else(|| anyhow!("Order subtotal exceeds the supported maximum."))?;
        line_items.push(OrderItem {
            product_id: item.product_id,
            product_name,
            unit_price_cents,
            quantity: item.quantity,
        });
    }

    let subtotal_cents = i32::try_from(subtotal_cents)
        .map_err(|_| anyhow!("Order subtotal exceeds the supported maximum."))?;

    Ok((subtotal_cents, line_items))
}

/// Returns every unit an order is currently holding back to `products`.
///
/// Callers are responsible for ensuring this runs at most once per order — `orders`
/// `stock_released_at` is the marker that makes that checkable.
async fn restock_order_items(conn: &mut PgConnection, order_id: i32) -> Result<()> {
    let held = sqlx::query_as::<_, (i32, i64)>(
        r#"
        SELECT product_id, SUM(quantity)
        FROM order_items
        WHERE order_id = $1
        GROUP BY product_id
        ORDER BY product_id
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut *conn)
    .await?;

    for (product_id, quantity) in held {
        let quantity = i32::try_from(quantity).map_err(|_| {
            anyhow!("Order {order_id} holds too many units of product {product_id} to restock.")
        })?;

        sqlx::query(
            r#"
            UPDATE products
            SET stock_quantity = stock_quantity + $1
            WHERE id = $2
            "#,
        )
        .bind(quantity)
        .bind(product_id)
        .execute(&mut *conn)
        .await?;
    }

    Ok(())
}

/// Applies the stock difference between an order's current line items and the set replacing
/// them. Editing an order rewrites `order_items` wholesale, so without this the units taken at
/// checkout are never adjusted and stock drifts on every edit.
///
/// Increases reuse the same conditional `UPDATE` as checkout, so an edit can never oversell;
/// decreases return the units. Deltas are applied in product-id order (hence `BTreeMap`) so
/// concurrent edits touching the same products always take row locks in the same order.
///
/// Must be called before the caller deletes the existing `order_items` rows.
async fn reconcile_stock_for_edit(
    conn: &mut PgConnection,
    order_id: i32,
    next_items: &[OrderItem],
) -> Result<()> {
    let previous = sqlx::query_as::<_, (i32, i64)>(
        r#"
        SELECT product_id, SUM(quantity)
        FROM order_items
        WHERE order_id = $1
        GROUP BY product_id
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut *conn)
    .await?;

    let mut deltas: BTreeMap<i32, i64> = BTreeMap::new();
    for (product_id, quantity) in previous {
        *deltas.entry(product_id).or_default() -= quantity;
    }
    for item in next_items {
        *deltas.entry(item.product_id).or_default() += i64::from(item.quantity);
    }

    for (product_id, delta) in deltas {
        if delta == 0 {
            continue;
        }

        let magnitude = i32::try_from(delta.abs())
            .map_err(|_| anyhow!("Order quantity change for product {product_id} is too large."))?;

        if delta > 0 {
            let taken = sqlx::query_scalar::<_, String>(
                r#"
                UPDATE products
                SET stock_quantity = stock_quantity - $1
                WHERE id = $2 AND stock_quantity >= $1
                RETURNING name
                "#,
            )
            .bind(magnitude)
            .bind(product_id)
            .fetch_optional(&mut *conn)
            .await?;

            if taken.is_none() {
                let existing = sqlx::query_as::<_, (String, i32)>(
                    r#"
                    SELECT name, stock_quantity
                    FROM products
                    WHERE id = $1
                    "#,
                )
                .bind(product_id)
                .fetch_optional(&mut *conn)
                .await?;

                match existing {
                    Some((name, stock_quantity)) => {
                        bail!("{name} has only {stock_quantity} left in stock.");
                    }
                    None => bail!("Product {product_id} does not exist."),
                }
            }
        } else {
            sqlx::query(
                r#"
                UPDATE products
                SET stock_quantity = stock_quantity + $1
                WHERE id = $2
                "#,
            )
            .bind(magnitude)
            .bind(product_id)
            .execute(&mut *conn)
            .await?;
        }
    }

    Ok(())
}

pub async fn update_order(pool: &PgPool, order_id: i32, input: &CreateOrderInput) -> Result<Order> {
    let (customer_name, customer_email, customer_phone) = validate_order_input(input)?;
    if input.promotion_id.is_some()
        || normalized_voucher_code(input.voucher_code.as_deref()).is_some()
    {
        bail!("Promotions and vouchers cannot be changed after checkout.");
    }
    let aggregated_items = aggregate_order_items(&input.items)?;
    let fulfillment_method = input
        .fulfillment_method
        .as_deref()
        .map(|method| normalize_fulfillment_method(Some(method)))
        .transpose()?;
    let mut tx = pool.begin().await?;

    let current_order = sqlx::query_as::<_, (String, String, bool, bool, bool)>(
        r#"
        SELECT
            fulfillment_status,
            fulfillment_method,
            stock_released_at IS NOT NULL,
            offers_released_at IS NOT NULL,
            loyalty_awarded_at IS NOT NULL
        FROM orders
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((
        current_status,
        current_method,
        stock_released,
        offers_released,
        was_loyalty_awarded,
    )) = current_order
    else {
        bail!("Order {order_id} does not exist.");
    };

    if matches!(
        current_status.as_str(),
        "completed" | "delivered" | "canceled"
    ) {
        bail!("Order {order_id} is {current_status} and can no longer be edited.");
    }

    let current_sales = sqlx::query_as::<_, (String, i32, Option<i32>)>(
        r#"
        SELECT
            COALESCE(status, 'confirmed'),
            COALESCE(manual_discount_cents, discount_cents),
            tax_rate_bps
        FROM order_sales_meta
        WHERE order_id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;

    let (sales_status, manual_discount_cents, snapshot_tax_rate_bps) =
        current_sales.unwrap_or_else(|| ("confirmed".to_string(), 0, None));
    if matches!(sales_status.as_str(), "fulfilled" | "cancelled") {
        bail!("Order {order_id} sale is {sales_status} and can no longer be edited.");
    }

    let has_blocking_payment = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1
            FROM payments
            WHERE order_id = $1
              AND status IN ('Pending', 'Captured', 'Refunded')
        )
        "#,
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await?;
    if has_blocking_payment {
        bail!("Orders with active or completed payments cannot be edited.");
    }

    let has_active_invoice = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1
            FROM invoices
            WHERE order_id = $1
              AND voided_at IS NULL
        )
        "#,
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await?;
    if has_active_invoice {
        bail!("Orders with an issued invoice cannot be edited.");
    }

    let tax_rate_bps = match snapshot_tax_rate_bps {
        Some(rate) => rate,
        None => fetch_setting_int_conn(&mut tx, "sales.default_tax_rate_bps", 0).await?,
    };

    let target_method = fulfillment_method
        .as_deref()
        .unwrap_or(current_method.as_str());
    let (shipping_cents, new_delivery_details) = if target_method == "pickup" {
        (0, None)
    } else if current_method == "pickup" {
        let address = input.shipping_address.as_ref().ok_or_else(|| {
            anyhow!("Switching a pickup order to delivery requires a delivery address.")
        })?;
        let normalized_address = normalize_shipping_address(address)?;
        let delivery = quote_delivery(
            &mut tx,
            &aggregated_items,
            input.shipping_service_code.as_deref(),
        )
        .await?;
        let option = delivery.selected.ok_or_else(|| {
            anyhow!("Select an available delivery service before switching to delivery.")
        })?;
        (option.shipping_cents, Some((normalized_address, option)))
    } else {
        let effective_address = if let Some(address) = input.shipping_address.as_ref() {
            Some(normalize_shipping_address(address)?)
        } else {
            sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    String,
                    String,
                    String,
                    String,
                    String,
                    String,
                ),
            >(
                r#"
                SELECT
                    recipient_name,
                    phone,
                    address_line1,
                    address_line2,
                    city,
                    state,
                    postal_code,
                    country_code
                FROM order_shipping_addresses
                WHERE order_id = $1
                "#,
            )
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await?
            .map(
                |(
                    recipient_name,
                    phone,
                    address_line1,
                    address_line2,
                    city,
                    state,
                    postal_code,
                    country_code,
                )| {
                    crate::db::shipping::NormalizedShippingAddress {
                        recipient_name,
                        phone,
                        address_line1,
                        address_line2,
                        city,
                        state,
                        postal_code,
                        country_code,
                    }
                },
            )
        };
        let existing_service_code = sqlx::query_scalar::<_, String>(
            r#"
            SELECT shipping_service_code
            FROM shipments
            WHERE order_id = $1
            ORDER BY CASE WHEN status = 'canceled' THEN 1 ELSE 0 END, id DESC
            LIMIT 1
            "#,
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await?;
        let requested_service_code = input
            .shipping_service_code
            .as_deref()
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .map(str::to_string)
            .or(existing_service_code);
        let delivery = quote_delivery(
            &mut tx,
            &aggregated_items,
            requested_service_code.as_deref(),
        )
        .await?;
        let option = delivery
            .selected
            .or_else(|| delivery.options.into_iter().next())
            .ok_or_else(|| anyhow!("No delivery service is available for this order."))?;
        (
            option.shipping_cents,
            effective_address.map(|address| (address, option)),
        )
    };

    // Priced without decrementing: the stock difference against the order's existing lines is
    // settled below, which must run before the existing lines are deleted.
    let (subtotal_cents, line_items) =
        resolve_order_line_items(&mut tx, &aggregated_items, DecrementStock::No, false).await?;

    let mut reacquired_stock = false;
    if stock_released {
        let previous_rows = sqlx::query_as::<_, (i32, i64)>(
            r#"
            SELECT product_id, SUM(quantity)
            FROM order_items
            WHERE order_id = $1
            GROUP BY product_id
            "#,
        )
        .bind(order_id)
        .fetch_all(&mut *tx)
        .await?;

        let mut previous_map: BTreeMap<i32, i64> = BTreeMap::new();
        for (product_id, qty) in previous_rows {
            *previous_map.entry(product_id).or_default() += qty;
        }

        let mut next_map: BTreeMap<i32, i64> = BTreeMap::new();
        for item in &line_items {
            *next_map.entry(item.product_id).or_default() += i64::from(item.quantity);
        }

        if previous_map != next_map {
            // Once an unpaid/failed order's stock was released, item edits cannot subtract from
            // `order_items` as if units were still held: reserve full next quantities cleanly.
            let product_ids: Vec<i32> = next_map.keys().copied().collect();
            let locked_products = sqlx::query_as::<_, (i32, String, i32)>(
                r#"
                SELECT id, name, stock_quantity
                FROM products
                WHERE id = ANY($1)
                ORDER BY id
                FOR UPDATE
                "#,
            )
            .bind(&product_ids)
            .fetch_all(&mut *tx)
            .await?;

            let by_id: HashMap<i32, (String, i32)> = locked_products
                .into_iter()
                .map(|(id, name, stock)| (id, (name, stock)))
                .collect();

            for (product_id, required) in &next_map {
                let required_i32 = i32::try_from(*required).map_err(|_| {
                    anyhow!("Order quantity for product {product_id} is too large.")
                })?;
                let Some((name, stock_quantity)) = by_id.get(product_id) else {
                    bail!("Product {product_id} does not exist.");
                };
                if *stock_quantity < required_i32 {
                    bail!("{name} has only {stock_quantity} left in stock.");
                }
                sqlx::query(
                    r#"
                    UPDATE products
                    SET stock_quantity = stock_quantity - $1
                    WHERE id = $2
                    "#,
                )
                .bind(required_i32)
                .bind(*product_id)
                .execute(&mut *tx)
                .await?;
            }
            reacquired_stock = true;
        }
    } else {
        reconcile_stock_for_edit(&mut tx, order_id, &line_items).await?;
    }

    if reacquired_stock && offers_released {
        let redemptions = sqlx::query_as::<_, (Option<i32>, Option<i32>)>(
            r#"
            SELECT promotion_id, voucher_id
            FROM order_offer_redemptions
            WHERE order_id = $1
            "#,
        )
        .bind(order_id)
        .fetch_all(&mut *tx)
        .await?;

        for (promotion_id, voucher_id) in redemptions {
            if let Some(promotion_id) = promotion_id {
                let updated = sqlx::query(
                    r#"
                    UPDATE promotions
                    SET redemption_count = redemption_count + 1,
                        updated_at = now()
                    WHERE id = $1
                      AND (max_redemptions IS NULL OR redemption_count < max_redemptions)
                    "#,
                )
                .bind(promotion_id)
                .execute(&mut *tx)
                .await?;
                if updated.rows_affected() == 0 {
                    bail!(
                        "Promotion {promotion_id} has reached its redemption limit; stock cannot be reacquired."
                    );
                }
            }
            if let Some(voucher_id) = voucher_id {
                let updated = sqlx::query(
                    r#"
                    UPDATE vouchers
                    SET redemption_count = redemption_count + 1,
                        updated_at = now()
                    WHERE id = $1
                      AND (max_redemptions IS NULL OR redemption_count < max_redemptions)
                    "#,
                )
                .bind(voucher_id)
                .execute(&mut *tx)
                .await?;
                if updated.rows_affected() == 0 {
                    bail!(
                        "Voucher {voucher_id} has reached its redemption limit; stock cannot be reacquired."
                    );
                }
            }
        }
    }

    if was_loyalty_awarded {
        reverse_order_loyalty_on_full_refund(&mut tx, order_id).await?;
    }

    let reacquire_offers = reacquired_stock && offers_released;
    let order_state = sqlx::query_as::<_, (String, String)>(
        r#"
        UPDATE orders
        SET customer_name = $1,
            customer_email = $2,
            customer_phone = COALESCE($3, customer_phone),
            subtotal_cents = $4,
            fulfillment_method = COALESCE($5, fulfillment_method),
            stock_released_at = CASE WHEN $7 THEN NULL ELSE stock_released_at END,
            offers_released_at = CASE WHEN $8 THEN NULL ELSE offers_released_at END
        WHERE id = $6
        RETURNING fulfillment_status, fulfillment_method
        "#,
    )
    .bind(customer_name)
    .bind(customer_email)
    .bind(customer_phone)
    .bind(subtotal_cents)
    .bind(fulfillment_method.as_deref())
    .bind(order_id)
    .bind(reacquired_stock)
    .bind(reacquire_offers)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((fulfillment_status, fulfillment_method)) = order_state else {
        bail!("Order {order_id} does not exist.");
    };
    ensure_fulfillment_status_matches_method(&fulfillment_status, &fulfillment_method)?;

    if target_method == "pickup" && current_method == "delivery" {
        sqlx::query(
            r#"
            DELETE FROM order_shipping_addresses
            WHERE order_id = $1
            "#,
        )
        .bind(order_id)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            r#"
            UPDATE shipments
            SET status = 'canceled',
                updated_at = now()
            WHERE order_id = $1
              AND status NOT IN ('delivered', 'canceled')
            "#,
        )
        .bind(order_id)
        .execute(&mut *tx)
        .await?;
    } else if let Some((address, option)) = new_delivery_details.as_ref() {
        insert_delivery_details(&mut tx, order_id, address, option).await?;
    }

    sqlx::query(
        r#"
        DELETE FROM order_items
        WHERE order_id = $1
        "#,
    )
    .bind(order_id)
    .execute(&mut *tx)
    .await?;

    insert_order_items_batch(&mut tx, order_id, &line_items).await?;

    let offer_discount_cents = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COALESCE(SUM(discount_snapshot_cents), 0)::bigint
        FROM order_offer_redemptions
        WHERE order_id = $1
        "#,
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await?;
    let discount_cents = i32::try_from(i64::from(manual_discount_cents) + offer_discount_cents)
        .map_err(|_| anyhow!("Order discount exceeds the supported maximum."))?;

    if discount_cents > subtotal_cents {
        bail!(
            "Order items cannot be changed because the applied discounts exceed the new subtotal."
        );
    }

    let (tax_cents, merchandise_total_cents) =
        compute_tax_and_total(subtotal_cents, discount_cents, tax_rate_bps)?;
    let total_cents = merchandise_total_cents
        .checked_add(shipping_cents)
        .ok_or_else(|| anyhow!("Order total exceeds the supported maximum."))?;

    sqlx::query(
        r#"
        INSERT INTO order_sales_meta
            (order_id, discount_cents, tax_cents, shipping_cents, total_cents, manual_discount_cents, tax_rate_bps, payment_status)
        VALUES ($1, $2, $3, $4, $5, $6, $7, CASE WHEN $5 = 0 THEN 'paid' ELSE 'unpaid' END)
        ON CONFLICT (order_id) DO UPDATE SET
            discount_cents = EXCLUDED.discount_cents,
            tax_cents = EXCLUDED.tax_cents,
            shipping_cents = EXCLUDED.shipping_cents,
            total_cents = EXCLUDED.total_cents,
            manual_discount_cents = EXCLUDED.manual_discount_cents,
            tax_rate_bps = EXCLUDED.tax_rate_bps,
            payment_status = EXCLUDED.payment_status,
            updated_at = now()
        "#,
    )
    .bind(order_id)
    .bind(discount_cents)
    .bind(tax_cents)
    .bind(shipping_cents)
    .bind(total_cents)
    .bind(manual_discount_cents)
    .bind(tax_rate_bps)
    .execute(&mut *tx)
    .await?;

    if total_cents == 0 {
        award_loyalty_for_order_tx(&mut tx, order_id, None).await?;
    }

    tx.commit().await?;

    fetch_order_by_id(pool, order_id)
        .await?
        .ok_or_else(|| anyhow!("Order {order_id} does not exist."))
}

pub(crate) async fn release_order_offers_and_stock(
    conn: &mut PgConnection,
    order_id: i32,
) -> Result<()> {
    let row = sqlx::query_as::<_, (bool, bool)>(
        r#"
        SELECT stock_released_at IS NOT NULL,
               offers_released_at IS NOT NULL
        FROM orders
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *conn)
    .await?;

    let Some((stock_released, offers_released)) = row else {
        return Ok(());
    };

    if !stock_released {
        restock_order_items(conn, order_id).await?;
        sqlx::query("UPDATE orders SET stock_released_at = now() WHERE id = $1")
            .bind(order_id)
            .execute(&mut *conn)
            .await?;
    }

    if !offers_released {
        let redemptions = sqlx::query_as::<_, (Option<i32>, Option<i32>)>(
            r#"
            SELECT promotion_id, voucher_id
            FROM order_offer_redemptions
            WHERE order_id = $1
            "#,
        )
        .bind(order_id)
        .fetch_all(&mut *conn)
        .await?;

        for (promotion_id, voucher_id) in redemptions {
            if let Some(promotion_id) = promotion_id {
                sqlx::query(
                    r#"
                    UPDATE promotions
                    SET redemption_count = GREATEST(redemption_count - 1, 0),
                        updated_at = now()
                    WHERE id = $1
                    "#,
                )
                .bind(promotion_id)
                .execute(&mut *conn)
                .await?;
            }
            if let Some(voucher_id) = voucher_id {
                sqlx::query(
                    r#"
                    UPDATE vouchers
                    SET redemption_count = GREATEST(redemption_count - 1, 0),
                        updated_at = now()
                    WHERE id = $1
                    "#,
                )
                .bind(voucher_id)
                .execute(&mut *conn)
                .await?;
            }
        }

        sqlx::query("UPDATE orders SET offers_released_at = now() WHERE id = $1")
            .bind(order_id)
            .execute(&mut *conn)
            .await?;
    }

    Ok(())
}

pub async fn delete_order(pool: &PgPool, order_id: i32) -> Result<()> {
    let mut tx = pool.begin().await?;

    let fulfillment_status = sqlx::query_scalar::<_, String>(
        r#"
        SELECT fulfillment_status
        FROM orders
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(fulfillment_status) = fulfillment_status else {
        bail!("Order {order_id} does not exist.");
    };

    if matches!(fulfillment_status.as_str(), "completed" | "delivered") {
        bail!("Cannot delete a {fulfillment_status} order.");
    }

    let has_blocking_payment = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1
            FROM payments
            WHERE order_id = $1
              AND status IN ('Pending', 'Captured', 'Refunded')
        )
        "#,
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await?;
    if has_blocking_payment {
        bail!("Cannot delete an order that has active or completed payments.");
    }

    let has_invoice =
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM invoices WHERE order_id = $1)")
            .bind(order_id)
            .fetch_one(&mut *tx)
            .await?;
    if has_invoice {
        bail!("Cannot delete an order that has an invoice.");
    }

    reverse_order_loyalty_on_full_refund(&mut tx, order_id).await?;
    release_order_offers_and_stock(&mut tx, order_id).await?;

    sqlx::query(
        r#"
        DELETE FROM orders
        WHERE id = $1
        "#,
    )
    .bind(order_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(())
}

pub(crate) async fn delete_order_for_gateway_cleanup(pool: &PgPool, order_id: i32) -> Result<()> {
    let mut tx = pool.begin().await?;

    let exists = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM orders WHERE id = $1 FOR UPDATE)",
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await?;
    if !exists {
        return Ok(());
    }

    reverse_order_loyalty_on_full_refund(&mut tx, order_id).await?;
    release_order_offers_and_stock(&mut tx, order_id).await?;
    sqlx::query("DELETE FROM orders WHERE id = $1")
        .bind(order_id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(())
}

/// Releases stock held by orders that were never paid for and have gone stale, so an abandoned
/// checkout cannot hold inventory forever. Returns the number of orders released.
///
/// Controlled by `inventory.unpaid_release_minutes`; the seeded and in-code default is 60
/// minutes. Setting it to `0` disables release. Only orders still sitting at the `received`
/// fulfillment stage are eligible, so an order staff have already started working is never
/// swept out from under them.
pub async fn release_abandoned_order_stock(pool: &PgPool) -> Result<usize> {
    const SWEEP_BATCH_LIMIT: i64 = 50;

    let minutes = fetch_setting_int(pool, "inventory.unpaid_release_minutes", 60).await?;
    if minutes <= 0 {
        return Ok(0);
    }

    let mut total_released = 0usize;
    loop {
        let mut tx = pool.begin().await?;

        let stale = sqlx::query_scalar::<_, i32>(
            r#"
            SELECT orders.id
            FROM orders
            JOIN order_sales_meta ON order_sales_meta.order_id = orders.id
            WHERE orders.stock_released_at IS NULL
              AND orders.fulfillment_status = 'received'
              AND order_sales_meta.payment_status = 'unpaid'
              AND orders.created_at < now() - (INTERVAL '1 minute' * $1::double precision)
              AND NOT EXISTS (
                  SELECT 1
                  FROM invoice_payments ip
                  JOIN invoices inv ON inv.id = ip.invoice_id
                  WHERE inv.order_id = orders.id
                    AND inv.voided_at IS NULL
              )
            ORDER BY orders.created_at, orders.id
            LIMIT $2
            FOR UPDATE OF orders SKIP LOCKED
            "#,
        )
        .bind(minutes)
        .bind(SWEEP_BATCH_LIMIT)
        .fetch_all(&mut *tx)
        .await?;

        if stale.is_empty() {
            tx.commit().await?;
            break;
        }

        for order_id in &stale {
            reverse_order_loyalty_on_full_refund(&mut tx, *order_id).await?;
            release_order_offers_and_stock(&mut tx, *order_id).await?;
        }

        tx.commit().await?;
        let batch_len = stale.len();
        total_released += batch_len;
        if (batch_len as i64) < SWEEP_BATCH_LIMIT {
            break;
        }
    }

    Ok(total_released)
}

pub(crate) async fn fetch_order_by_id_conn(
    conn: &mut PgConnection,
    order_id: i32,
) -> Result<Option<Order>> {
    let order = sqlx::query_as::<_, OrderRow>(
        r#"
        SELECT
            orders.id,
            orders.customer_name,
            orders.customer_email,
            orders.customer_phone,
            orders.subtotal_cents,
            COALESCE(meta.discount_cents, 0) AS discount_cents,
            COALESCE(meta.tax_cents, 0) AS tax_cents,
            COALESCE(meta.shipping_cents, 0) AS shipping_cents,
            COALESCE(meta.total_cents, orders.subtotal_cents) AS total_cents,
            orders.fulfillment_status,
            orders.fulfillment_method,
            COALESCE(meta.channel, 'web') AS channel,
            orders.created_at::text
        FROM orders
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE orders.id = $1
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *conn)
    .await?;

    let Some((
        id,
        customer_name,
        customer_email,
        customer_phone,
        subtotal_cents,
        discount_cents,
        tax_cents,
        shipping_cents,
        total_cents,
        fulfillment_status,
        fulfillment_method,
        channel,
        created_at,
    )) = order
    else {
        return Ok(None);
    };

    let items = sqlx::query_as::<_, (i32, String, i32, i32)>(
        r#"
        SELECT product_id, product_name, unit_price_cents, quantity
        FROM order_items
        WHERE order_id = $1
        ORDER BY id
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut *conn)
    .await?;

    Ok(Some(Order {
        id,
        customer_name,
        customer_email,
        customer_phone,
        subtotal_cents,
        discount_cents,
        tax_cents,
        shipping_cents,
        total_cents,
        fulfillment_status,
        fulfillment_method,
        channel,
        created_at,
        items: items
            .into_iter()
            .map(
                |(product_id, product_name, unit_price_cents, quantity)| OrderItem {
                    product_id,
                    product_name,
                    unit_price_cents,
                    quantity,
                },
            )
            .collect(),
        fulfillment_history: fetch_fulfillment_histories_for_orders_conn(&mut *conn, &[order_id])
            .await?
            .remove(&order_id)
            .unwrap_or_default(),
        applied_offers: fetch_applied_offers_for_orders_conn(&mut *conn, &[order_id])
            .await?
            .remove(&order_id)
            .unwrap_or_default(),
    }))
}

pub async fn fetch_order_by_id(pool: &PgPool, order_id: i32) -> Result<Option<Order>> {
    let mut conn = pool.acquire().await?;
    fetch_order_by_id_conn(&mut conn, order_id).await
}

pub async fn update_order_fulfillment(
    pool: &PgPool,
    order_id: i32,
    input: &UpdateOrderFulfillmentInput,
    changed_by: &str,
) -> Result<Order> {
    let to_status = input.to_status.trim().to_lowercase();
    if !FULFILLMENT_STATUSES.contains(&to_status.as_str()) {
        bail!("Unknown fulfillment status {to_status}.");
    }

    let changed_by = match changed_by.trim() {
        "" => "system",
        value => value,
    };
    let note = input.note.trim();
    let mut tx = pool.begin().await?;

    let order_state = sqlx::query_as::<_, (String, String, bool)>(
        r#"
        SELECT fulfillment_status, fulfillment_method, stock_released_at IS NOT NULL
        FROM orders
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((current_status, fulfillment_method, stock_released)) = order_state else {
        bail!("Order {order_id} does not exist.");
    };

    ensure_fulfillment_status_matches_method(&current_status, &fulfillment_method)?;
    ensure_valid_fulfillment_transition(&current_status, &to_status, &fulfillment_method)?;

    if to_status != "canceled" && stock_released {
        bail!("Stock for this order has been released and must be re-reserved before fulfillment.");
    }

    if to_status == "canceled" {
        let has_net_captured_payment = sqlx::query_scalar::<_, bool>(
            r#"
            SELECT EXISTS(
                SELECT 1
                FROM payments
                WHERE order_id = $1
                  AND status = 'Captured'
                  AND amount_cents - amount_refunded_cents > 0
            )
            "#,
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await?;
        if has_net_captured_payment {
            bail!("Cannot cancel an order with captured payments; refund payments first.");
        }

        let has_active_invoice = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM invoices WHERE order_id = $1 AND voided_at IS NULL)",
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await?;
        if has_active_invoice {
            bail!("Cannot cancel an order with an active invoice; void the invoice first.");
        }
    }

    sqlx::query(
        r#"
        UPDATE orders
        SET fulfillment_status = $1
        WHERE id = $2
        "#,
    )
    .bind(&to_status)
    .bind(order_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO order_fulfillment_history
            (order_id, from_status, to_status, note, changed_by)
        VALUES ($1, $2, $3, $4, $5)
        "#,
    )
    .bind(order_id)
    .bind(&current_status)
    .bind(&to_status)
    .bind(note)
    .bind(changed_by)
    .execute(&mut *tx)
    .await?;

    if matches!(to_status.as_str(), "completed" | "delivered" | "canceled") {
        let sales_to_status = if to_status == "canceled" {
            "cancelled"
        } else {
            "fulfilled"
        };

        // payment_status is intentionally left untouched by this path: it should only ever
        // reflect an actual payment record, never be inferred from fulfillment.
        advance_sales_status_for_fulfillment(
            &mut tx,
            order_id,
            sales_to_status,
            &format!("Fulfillment moved to {to_status}."),
        )
        .await?;

        if to_status == "canceled" {
            sqlx::query(
                r#"
                UPDATE shipments
                SET status = 'canceled', updated_at = now()
                WHERE order_id = $1
                  AND status NOT IN ('delivered', 'canceled')
                "#,
            )
            .bind(order_id)
            .execute(&mut *tx)
            .await?;
            reverse_order_loyalty_on_full_refund(&mut tx, order_id).await?;
            release_order_offers_and_stock(&mut tx, order_id).await?;
        }
    }

    tx.commit().await?;

    fetch_order_by_id(pool, order_id)
        .await?
        .ok_or_else(|| anyhow!("Order {order_id} does not exist."))
}

#[cfg(test)]
mod order_tests {
    use super::*;
    use crate::models::CreateOrderItemInput;

    fn order_input(customer_name: &str, customer_email: &str) -> CreateOrderInput {
        CreateOrderInput {
            customer_name: customer_name.to_string(),
            customer_email: customer_email.to_string(),
            customer_phone: None,
            fulfillment_method: None,
            items: vec![CreateOrderItemInput {
                product_id: 1,
                quantity: 2,
            }],
            promotion_id: None,
            voucher_code: None,
            shipping_address: None,
            shipping_service_code: None,
        }
    }

    #[test]
    fn validate_order_input_accepts_trimmed_customer_details() {
        let input = order_input("  Falcon Builders  ", "  ap@falconbuilders.com  ");

        let (customer_name, customer_email, _phone) = validate_order_input(&input).unwrap();

        assert_eq!(customer_name, "Falcon Builders");
        assert_eq!(customer_email, "ap@falconbuilders.com");
    }

    #[test]
    fn validate_order_input_requires_at_least_one_item() {
        let mut input = order_input("Falcon Builders", "ap@falconbuilders.com");
        input.items.clear();

        let error = validate_order_input(&input).unwrap_err();

        assert!(error.to_string().contains("at least one item"));
    }
}
