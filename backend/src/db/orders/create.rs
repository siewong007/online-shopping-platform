use super::loyalty::award_loyalty_for_order_tx;
use super::{
    DecrementStock, aggregate_order_items, increment_offer_redemption_counts,
    insert_offer_redemptions, insert_order_items_batch, normalize_fulfillment_method,
    resolve_checkout_offers, resolve_order_line_items, validate_order_input, validate_order_items,
};
use crate::db::settings::{compute_tax_and_total, fetch_setting_int};
use crate::db::{insert_delivery_details, normalize_shipping_address, quote_delivery};
use crate::models::{CheckoutQuote, CheckoutQuoteInput, CreateOrderInput, Order};
use anyhow::{Result, anyhow};
use sqlx::PgPool;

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
        .bind(verified_account_id)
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
