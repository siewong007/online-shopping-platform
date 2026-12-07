use crate::models::{AppliedOffer, CreateOrderInput, CreateOrderItemInput, OrderItem};
use anyhow::{Result, anyhow, bail};
use sqlx::PgConnection;
use std::collections::{BTreeMap, HashMap};

mod create;
mod loyalty;
mod mutations;
mod queries;
mod returns;

pub use create::{
    create_order, create_order_with_channel, create_order_with_options, quote_checkout,
};
pub(crate) use loyalty::{award_order_loyalty_if_needed, reverse_order_loyalty_on_full_refund};
pub use mutations::{
    delete_order, release_abandoned_order_stock, update_order, update_order_fulfillment,
};
pub(crate) use mutations::{
    delete_order_for_gateway_cleanup, release_order_offers_and_stock, release_order_offers_only,
};
pub(crate) use queries::fetch_order_by_id_conn;
pub use queries::{fetch_order_by_id, fetch_orders};
pub use returns::{create_order_return, inspect_order_return, list_order_returns};

const FULFILLMENT_METHODS: &[&str] = &["pickup", "delivery"];
pub(super) const FULFILLMENT_STATUSES: &[&str] = &[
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

pub(super) fn normalize_fulfillment_method(method: Option<&str>) -> Result<String> {
    let method = method.unwrap_or("pickup").trim().to_lowercase();

    if !FULFILLMENT_METHODS.contains(&method.as_str()) {
        bail!("Unknown fulfillment method {method}.");
    }

    Ok(method)
}

pub(super) fn ensure_fulfillment_status_matches_method(status: &str, method: &str) -> Result<()> {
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

pub(super) fn ensure_valid_fulfillment_transition(
    from: &str,
    to: &str,
    method: &str,
) -> Result<()> {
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
pub(super) struct OfferRule {
    pub(super) id: i32,
    pub(super) label: String,
    pub(super) code: Option<String>,
    pub(super) discount_type: Option<String>,
    pub(super) discount_value: Option<i32>,
    pub(super) minimum_subtotal_cents: i32,
    pub(super) is_active: bool,
    pub(super) is_stackable: bool,
    pub(super) max_redemptions: Option<i32>,
    pub(super) redemption_count: i32,
    pub(super) has_started: bool,
    pub(super) has_not_ended: bool,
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

pub(super) fn normalized_voucher_code(voucher_code: Option<&str>) -> Option<&str> {
    voucher_code.map(str::trim).filter(|code| !code.is_empty())
}

pub(super) async fn fetch_promotion_rule(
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

pub(super) fn calculate_offer_discount(rule: &OfferRule, remaining_cents: i32) -> Result<i32> {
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

pub(super) async fn resolve_checkout_offers(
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

pub(super) async fn increment_offer_redemption_counts(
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

pub(super) async fn insert_offer_redemptions(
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

pub(super) fn validate_order_input(input: &CreateOrderInput) -> Result<(&str, &str, Option<&str>)> {
    let customer_name = input.customer_name.trim();
    let customer_email = input.customer_email.trim();
    let customer_phone = input.customer_phone.as_deref().map(str::trim);

    if customer_name.is_empty() || customer_email.is_empty() {
        bail!("Customer name and email are required.");
    }

    if crate::security::contains_control_chars(customer_name)
        || customer_phone.is_some_and(crate::security::contains_control_chars)
    {
        bail!("Customer name and phone must not contain control characters.");
    }

    if customer_name.len() > 120 {
        bail!("Customer name must be 120 characters or fewer.");
    }

    if customer_phone.is_some_and(|phone| phone.len() > 32) {
        bail!("Customer phone number must be 32 characters or fewer.");
    }

    if !crate::security::is_valid_email(customer_email) {
        bail!("Customer email must be a valid address.");
    }

    validate_order_items(&input.items)?;

    Ok((customer_name, customer_email, customer_phone))
}

pub(super) fn aggregate_order_items(
    items: &[CreateOrderItemInput],
) -> Result<Vec<CreateOrderItemInput>> {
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

pub(super) fn validate_order_items(items: &[CreateOrderItemInput]) -> Result<()> {
    if items.is_empty() {
        bail!("An order must contain at least one item.");
    }

    if items.len() > MAX_ORDER_ITEMS {
        bail!("Too many items in cart.");
    }

    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DecrementStock {
    Yes,
    No,
}

pub(super) async fn insert_order_items_batch(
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
pub(super) async fn resolve_order_line_items(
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

#[cfg(test)]
mod order_tests {
    use super::*;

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
