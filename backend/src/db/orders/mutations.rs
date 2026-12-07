use super::loyalty::{award_loyalty_for_order_tx, reverse_order_loyalty_on_full_refund};
use super::queries::fetch_order_by_id;
use super::{
    DecrementStock, FULFILLMENT_STATUSES, OfferRule, aggregate_order_items,
    calculate_offer_discount, ensure_fulfillment_status_matches_method,
    ensure_valid_fulfillment_transition, fetch_promotion_rule, insert_order_items_batch,
    normalize_fulfillment_method, normalized_voucher_code, resolve_order_line_items,
    validate_order_input,
};
use crate::db::settings::{compute_tax_and_total, fetch_setting_int, fetch_setting_int_conn};
use crate::db::{
    insert_delivery_details, normalize_shipping_address, quote_delivery,
    sales::advance_sales_status_for_fulfillment,
};
use crate::models::{CreateOrderInput, Order, OrderItem, UpdateOrderFulfillmentInput};
use anyhow::{Result, anyhow, bail};
use sqlx::{PgConnection, PgPool};
use std::collections::{BTreeMap, HashMap};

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

    let current_sales = sqlx::query_as::<_, (String, String, i32, Option<i32>)>(
        r#"
        SELECT
            COALESCE(status, 'confirmed'),
            COALESCE(payment_status, 'unpaid'),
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

    let (sales_status, current_payment_status, manual_discount_cents, snapshot_tax_rate_bps) =
        current_sales.unwrap_or_else(|| ("confirmed".to_string(), "unpaid".to_string(), 0, None));
    if matches!(sales_status.as_str(), "fulfilled" | "cancelled") {
        bail!("Order {order_id} sale is {sales_status} and can no longer be edited.");
    }
    if current_payment_status != "unpaid" {
        bail!("Orders that are already paid or partially paid can no longer be edited.");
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
            ORDER BY id
            "#,
        )
        .bind(order_id)
        .fetch_all(&mut *tx)
        .await?;

        let mut promotion_ids: Vec<i32> = redemptions
            .iter()
            .filter_map(|(promotion_id, _)| *promotion_id)
            .collect();
        promotion_ids.sort_unstable();
        promotion_ids.dedup();

        let mut voucher_ids: Vec<i32> = redemptions
            .iter()
            .filter_map(|(_, voucher_id)| *voucher_id)
            .collect();
        voucher_ids.sort_unstable();
        voucher_ids.dedup();

        for promotion_id in promotion_ids {
            let updated = sqlx::query(
                r#"
                UPDATE promotions
                SET redemption_count = redemption_count + 1,
                    updated_at = now()
                WHERE id = $1
                  AND is_active = TRUE
                  AND (starts_at IS NULL OR starts_at <= now())
                  AND (ends_at IS NULL OR ends_at >= now())
                  AND (max_redemptions IS NULL OR redemption_count < max_redemptions)
                "#,
            )
            .bind(promotion_id)
            .execute(&mut *tx)
            .await?;
            if updated.rows_affected() == 0 {
                bail!(
                    "Promotion {promotion_id} is inactive, expired, or has reached its redemption limit; stock cannot be reacquired."
                );
            }
        }
        for voucher_id in voucher_ids {
            let updated = sqlx::query(
                r#"
                UPDATE vouchers
                SET redemption_count = redemption_count + 1,
                    updated_at = now()
                WHERE id = $1
                  AND is_active = TRUE
                  AND (starts_at IS NULL OR starts_at <= now())
                  AND (ends_at IS NULL OR ends_at >= now())
                  AND (max_redemptions IS NULL OR redemption_count < max_redemptions)
                "#,
            )
            .bind(voucher_id)
            .execute(&mut *tx)
            .await?;
            if updated.rows_affected() == 0 {
                bail!(
                    "Voucher {voucher_id} is inactive, expired, or has reached its redemption limit; stock cannot be reacquired."
                );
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

    let applied_offer_rows = sqlx::query_as::<_, (i32, Option<i32>, Option<i32>, i32)>(
        r#"
        SELECT id, promotion_id, voucher_id, discount_snapshot_cents
        FROM order_offer_redemptions
        WHERE order_id = $1
        ORDER BY id
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut *tx)
    .await?;

    let mut remaining_after_offers = subtotal_cents;
    let mut offer_discount_cents: i64 = 0;
    for (redemption_id, promotion_id, voucher_id, existing_snapshot_cents) in applied_offer_rows {
        let recalculated_discount = if let Some(promotion_id) = promotion_id {
            let rule = fetch_promotion_rule(&mut tx, promotion_id, false).await?;
            if subtotal_cents < rule.minimum_subtotal_cents {
                bail!(
                    "Order items cannot be changed because the subtotal is below the applied promotion minimum of {} cents.",
                    rule.minimum_subtotal_cents
                );
            }
            calculate_offer_discount(&rule, remaining_after_offers)?
        } else if let Some(voucher_id) = voucher_id {
            let rule = sqlx::query_as::<_, OfferRule>(
                r#"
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
                WHERE id = $1
                "#,
            )
            .bind(voucher_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| anyhow!("Applied voucher {voucher_id} no longer exists."))?;
            if subtotal_cents < rule.minimum_subtotal_cents {
                bail!(
                    "Order items cannot be changed because the subtotal is below the applied voucher minimum of {} cents.",
                    rule.minimum_subtotal_cents
                );
            }
            calculate_offer_discount(&rule, remaining_after_offers)?
        } else {
            existing_snapshot_cents.min(remaining_after_offers)
        };

        if recalculated_discount != existing_snapshot_cents {
            sqlx::query(
                "UPDATE order_offer_redemptions SET discount_snapshot_cents = $1 WHERE id = $2",
            )
            .bind(recalculated_discount)
            .bind(redemption_id)
            .execute(&mut *tx)
            .await?;
        }
        remaining_after_offers = (remaining_after_offers - recalculated_discount).max(0);
        offer_discount_cents += i64::from(recalculated_discount);
    }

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

pub(crate) async fn release_order_offers_only(
    conn: &mut PgConnection,
    order_id: i32,
) -> Result<()> {
    let offers_released = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT offers_released_at IS NOT NULL
        FROM orders
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *conn)
    .await?;

    let Some(offers_released) = offers_released else {
        return Ok(());
    };

    if !offers_released {
        let redemptions = sqlx::query_as::<_, (Option<i32>, Option<i32>)>(
            r#"
            SELECT promotion_id, voucher_id
            FROM order_offer_redemptions
            WHERE order_id = $1
            ORDER BY id
            "#,
        )
        .bind(order_id)
        .fetch_all(&mut *conn)
        .await?;

        let mut promotion_ids: Vec<i32> = redemptions
            .iter()
            .filter_map(|(promotion_id, _)| *promotion_id)
            .collect();
        promotion_ids.sort_unstable();
        promotion_ids.dedup();

        let mut voucher_ids: Vec<i32> = redemptions
            .iter()
            .filter_map(|(_, voucher_id)| *voucher_id)
            .collect();
        voucher_ids.sort_unstable();
        voucher_ids.dedup();

        for promotion_id in promotion_ids {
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
        for voucher_id in voucher_ids {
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

        sqlx::query("UPDATE orders SET offers_released_at = now() WHERE id = $1")
            .bind(order_id)
            .execute(&mut *conn)
            .await?;
    }

    Ok(())
}

pub(crate) async fn release_order_offers_and_stock(
    conn: &mut PgConnection,
    order_id: i32,
) -> Result<()> {
    let stock_released = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT stock_released_at IS NOT NULL
        FROM orders
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *conn)
    .await?;

    let Some(stock_released) = stock_released else {
        return Ok(());
    };

    if !stock_released {
        restock_order_items(conn, order_id).await?;
        sqlx::query("UPDATE orders SET stock_released_at = now() WHERE id = $1")
            .bind(order_id)
            .execute(&mut *conn)
            .await?;
    }

    release_order_offers_only(conn, order_id).await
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

    let locked = sqlx::query_scalar::<_, i32>("SELECT id FROM orders WHERE id = $1 FOR UPDATE")
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await?;
    if locked.is_none() {
        return Ok(());
    }

    let has_payment =
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM payments WHERE order_id = $1)")
            .bind(order_id)
            .fetch_one(&mut *tx)
            .await?;
    if has_payment {
        // A concurrent payment row appeared before cleanup ran; keep the order durable.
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
        let candidates = sqlx::query_scalar::<_, i32>(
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
            "#,
        )
        .bind(minutes)
        .bind(SWEEP_BATCH_LIMIT)
        .fetch_all(pool)
        .await?;

        if candidates.is_empty() {
            break;
        }

        let mut batch_released = 0usize;
        // Release each stale order in its own short transaction so product/offer locks from one
        // order can never deadlock against another order in the batch.
        for order_id in &candidates {
            let mut tx = pool.begin().await?;
            let eligible = sqlx::query_scalar::<_, i32>(
                r#"
                SELECT orders.id
                FROM orders
                JOIN order_sales_meta ON order_sales_meta.order_id = orders.id
                WHERE orders.id = $1
                  AND orders.stock_released_at IS NULL
                  AND orders.fulfillment_status = 'received'
                  AND order_sales_meta.payment_status = 'unpaid'
                  AND orders.created_at < now() - (INTERVAL '1 minute' * $2::double precision)
                  AND NOT EXISTS (
                      SELECT 1
                      FROM invoice_payments ip
                      JOIN invoices inv ON inv.id = ip.invoice_id
                      WHERE inv.order_id = orders.id
                        AND inv.voided_at IS NULL
                  )
                FOR UPDATE OF orders SKIP LOCKED
                "#,
            )
            .bind(*order_id)
            .bind(minutes)
            .fetch_optional(&mut *tx)
            .await?;

            if eligible.is_none() {
                tx.rollback().await?;
                continue;
            }

            reverse_order_loyalty_on_full_refund(&mut tx, *order_id).await?;
            release_order_offers_and_stock(&mut tx, *order_id).await?;
            tx.commit().await?;
            batch_released += 1;
        }

        total_released += batch_released;
        if (candidates.len() as i64) < SWEEP_BATCH_LIMIT || batch_released == 0 {
            break;
        }
    }

    Ok(total_released)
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
            // Per docs/refund-restock-policy.md, only orders never picked (`received`) may
            // auto-restock on cancel; post-picking cancellations require an inspected return.
            if current_status == "received" {
                release_order_offers_and_stock(&mut tx, order_id).await?;
            } else {
                release_order_offers_only(&mut tx, order_id).await?;
            }
        }
    }

    tx.commit().await?;

    fetch_order_by_id(pool, order_id)
        .await?
        .ok_or_else(|| anyhow!("Order {order_id} does not exist."))
}
