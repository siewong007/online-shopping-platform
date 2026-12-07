use super::queries::fetch_invoice_by_id;
use super::{
    InvoiceRow, allocate_invoice_number, compute_invoice_line_tax_cents, derive_invoice_status,
    ensure_tax_identifier, normalize_and_validate_multiline, optional_trimmed,
};
use crate::db::orders::fetch_order_by_id_conn;
use crate::db::settings::{compute_tax_and_total, fetch_setting_int_conn};
use crate::models::{
    CreateInvoiceFromOrderInput, Invoice, InvoiceLineItem, InvoicePayment,
    RecordInvoicePaymentInput, UpdateInvoiceBillingInput,
};
use anyhow::{Result, bail};
use sqlx::PgPool;

pub async fn create_invoice_from_order(
    pool: &PgPool,
    order_id: i32,
    input: &CreateInvoiceFromOrderInput,
) -> Result<Invoice> {
    let mut tx = pool.begin().await?;

    let order_guard = sqlx::query_as::<_, (String, Option<String>, Option<i32>, bool)>(
        r#"
        SELECT orders.fulfillment_status, meta.status, meta.tax_rate_bps,
               orders.stock_released_at IS NOT NULL
        FROM orders
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE orders.id = $1
        FOR UPDATE OF orders
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((fulfillment_status, sales_status, meta_tax_rate_bps, stock_released)) = order_guard
    else {
        bail!("Order {order_id} does not exist.");
    };

    if matches!(
        fulfillment_status.trim().to_ascii_lowercase().as_str(),
        "canceled" | "cancelled"
    ) || matches!(
        sales_status.as_deref().map(str::trim),
        Some(status) if status.eq_ignore_ascii_case("cancelled") || status.eq_ignore_ascii_case("canceled")
    ) {
        bail!("Cannot create an invoice for a canceled order.");
    }

    if stock_released {
        bail!(
            "Stock for this order has been released and must be re-reserved before creating an invoice."
        );
    }

    let already_invoiced = sqlx::query_scalar::<_, i32>(
        r#"
        SELECT id
        FROM invoices
        WHERE order_id = $1
          AND voided_at IS NULL
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;

    if already_invoiced.is_some() {
        bail!("Order {order_id} already has an invoice.");
    }

    let order = fetch_order_by_id_conn(&mut tx, order_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Order {order_id} does not exist."))?;

    let discount_cents = input.discount_cents.unwrap_or(order.discount_cents);
    if discount_cents < 0 || discount_cents > order.subtotal_cents {
        bail!("Discount must be between zero and the order subtotal.");
    }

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

    if discount_cents != order.discount_cents {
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
            bail!(
                "Invoice discount cannot be overridden on an order with active or completed payments."
            );
        }
        if i64::from(discount_cents) < offer_discount_cents {
            bail!("Invoice discount cannot be lower than the order's applied offer discounts.");
        }
    }

    let tax_rate_bps = match meta_tax_rate_bps {
        Some(rate) => rate,
        None => fetch_setting_int_conn(&mut tx, "sales.default_tax_rate_bps", 0).await?,
    };
    let (tax_cents, merchandise_total_cents) = if discount_cents == order.discount_cents {
        let merchandise_total = (i64::from(order.subtotal_cents) - i64::from(discount_cents))
            .max(0)
            .checked_add(i64::from(order.tax_cents))
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| anyhow::anyhow!("Invoice total exceeds the supported maximum."))?;
        (order.tax_cents, merchandise_total)
    } else {
        compute_tax_and_total(order.subtotal_cents, discount_cents, tax_rate_bps)?
    };
    let total_cents = merchandise_total_cents
        .checked_add(order.shipping_cents)
        .ok_or_else(|| anyhow::anyhow!("Invoice total exceeds the supported maximum."))?;

    if discount_cents != order.discount_cents {
        let manual_discount_cents =
            i32::try_from((i64::from(discount_cents) - offer_discount_cents).max(0))
                .map_err(|_| anyhow::anyhow!("Discount exceeds the supported maximum."))?;
        let existing_meta = sqlx::query_as::<_, (i32, String)>(
            "SELECT total_cents, payment_status FROM order_sales_meta WHERE order_id = $1 FOR UPDATE",
        )
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await?;
        let transitioned_zero_to_positive =
            existing_meta
                .as_ref()
                .is_some_and(|(prev_total, prev_pay)| {
                    *prev_total == 0 && prev_pay == "paid" && total_cents > 0
                });
        let next_payment_status = if total_cents == 0 {
            Some("paid")
        } else if transitioned_zero_to_positive {
            Some("unpaid")
        } else {
            None
        };
        sqlx::query(
            r#"
            UPDATE order_sales_meta
            SET discount_cents = $2,
                manual_discount_cents = $3,
                tax_cents = $4,
                total_cents = $5,
                payment_status = COALESCE($6, payment_status),
                updated_at = now()
            WHERE order_id = $1
            "#,
        )
        .bind(order_id)
        .bind(discount_cents)
        .bind(manual_discount_cents)
        .bind(tax_cents)
        .bind(total_cents)
        .bind(next_payment_status)
        .execute(&mut *tx)
        .await?;

        if total_cents == 0 {
            crate::db::orders::award_order_loyalty_if_needed(&mut tx, order_id).await?;
        } else if matches!(next_payment_status, Some("unpaid")) {
            crate::db::orders::reverse_order_loyalty_on_full_refund(&mut tx, order_id).await?;
        }
    }
    let payment_terms_days =
        fetch_setting_int_conn(&mut tx, "invoicing.payment_terms_days", 30).await?;

    let invoice_number = allocate_invoice_number(&mut tx).await?;

    let row = sqlx::query_as::<_, InvoiceRow>(
        r#"
        INSERT INTO invoices (
            invoice_number, order_id, billing_name, billing_email, billing_address,
            subtotal_cents, discount_cents, tax_cents, shipping_cents, total_cents, due_at
        )
        VALUES ($1, $2, $3, $4, '', $5, $6, $7, $8, $9, now() + make_interval(days => $10))
        RETURNING id, invoice_number, order_id, billing_name, billing_email, billing_address,
                  buyer_tin, buyer_registration_number, buyer_sst_registration_number,
                  subtotal_cents, discount_cents, tax_cents, shipping_cents, total_cents,
                  issued_at::text AS issued_at, due_at::text AS due_at,
                  voided_at::text AS voided_at,
                  exported_to_autocount_at::text AS exported_to_autocount_at,
                  (voided_at IS NULL AND due_at < now()) AS is_overdue
        "#,
    )
    .bind(&invoice_number)
    .bind(order_id)
    .bind(&order.customer_name)
    .bind(&order.customer_email)
    .bind(order.subtotal_cents)
    .bind(discount_cents)
    .bind(tax_cents)
    .bind(order.shipping_cents)
    .bind(total_cents)
    .bind(payment_terms_days)
    .fetch_one(&mut *tx)
    .await?;

    let line_tax_cents = compute_invoice_line_tax_cents(
        &order.items,
        order.subtotal_cents,
        discount_cents,
        tax_cents,
    );

    let mut line_items =
        Vec::with_capacity(order.items.len() + usize::from(order.shipping_cents > 0));
    let mut product_ids = Vec::with_capacity(order.items.len() + 1);
    let mut product_names = Vec::with_capacity(order.items.len() + 1);
    let mut unit_prices = Vec::with_capacity(order.items.len() + 1);
    let mut quantities = Vec::with_capacity(order.items.len() + 1);
    let mut item_tax_rate_bps_list = Vec::with_capacity(order.items.len() + 1);
    let mut item_tax_cents_list = Vec::with_capacity(order.items.len() + 1);

    for (index, item) in order.items.iter().enumerate() {
        let item_tax_rate_bps = if item.unit_price_cents > 0 {
            Some(tax_rate_bps)
        } else {
            Some(0)
        };
        product_ids.push(item.product_id);
        product_names.push(item.product_name.clone());
        unit_prices.push(item.unit_price_cents);
        quantities.push(item.quantity);
        item_tax_rate_bps_list.push(item_tax_rate_bps.unwrap_or(0));
        item_tax_cents_list.push(line_tax_cents[index]);

        line_items.push(InvoiceLineItem {
            product_id: item.product_id,
            product_name: item.product_name.clone(),
            unit_price_cents: item.unit_price_cents,
            quantity: item.quantity,
            tax_code: None,
            tax_rate_bps: item_tax_rate_bps,
            tax_cents: line_tax_cents[index],
        });
    }

    if order.shipping_cents > 0 {
        product_ids.push(0);
        product_names.push("Delivery charge".to_string());
        unit_prices.push(order.shipping_cents);
        quantities.push(1);
        item_tax_rate_bps_list.push(0);
        item_tax_cents_list.push(0);

        line_items.push(InvoiceLineItem {
            product_id: 0,
            product_name: "Delivery charge".to_string(),
            unit_price_cents: order.shipping_cents,
            quantity: 1,
            tax_code: None,
            tax_rate_bps: Some(0),
            tax_cents: 0,
        });
    }

    if !product_ids.is_empty() {
        sqlx::query(
            r#"
            INSERT INTO invoice_line_items (
                invoice_id, product_id, product_name, unit_price_cents, quantity,
                tax_rate_bps, tax_cents
            )
            SELECT $1, *
            FROM UNNEST($2::int[], $3::text[], $4::int[], $5::int[], $6::int[], $7::int[])
            "#,
        )
        .bind(row.id)
        .bind(&product_ids)
        .bind(&product_names)
        .bind(&unit_prices)
        .bind(&quantities)
        .bind(&item_tax_rate_bps_list)
        .bind(&item_tax_cents_list)
        .execute(&mut *tx)
        .await?;
    }

    let captured_payments = sqlx::query_as::<_, (i32, i32, String)>(
        r#"
        SELECT id, GREATEST(amount_cents - amount_refunded_cents, 0) AS net_cents, method
        FROM payments
        WHERE order_id = $1
          AND status = 'Captured'
          AND amount_cents - amount_refunded_cents > 0
        ORDER BY id
        "#,
    )
    .bind(order_id)
    .fetch_all(&mut *tx)
    .await?;

    let mut remaining_seed = i64::from(row.total_cents.max(0));
    let mut seeded_paid_cents: i32 = 0;
    let mut payments = Vec::new();
    for (payment_id, net_cents, method) in captured_payments {
        let applied = i32::try_from(i64::from(net_cents).min(remaining_seed)).unwrap_or(0);
        if applied <= 0 {
            break;
        }
        remaining_seed -= i64::from(applied);
        seeded_paid_cents += applied;
        let seeded_payment = sqlx::query_as::<_, InvoicePayment>(
            r#"
            INSERT INTO invoice_payments (invoice_id, payment_id, amount_cents, method, note)
            VALUES ($1, $2, $3, $4, 'Synced from recorded order payments')
            RETURNING id, amount_cents, method, paid_at::text AS paid_at, note
            "#,
        )
        .bind(row.id)
        .bind(payment_id)
        .bind(applied)
        .bind(method)
        .fetch_one(&mut *tx)
        .await?;
        payments.push(seeded_payment);
    }

    tx.commit().await?;

    Ok(Invoice {
        id: row.id,
        invoice_number: row.invoice_number,
        order_id: row.order_id,
        status: derive_invoice_status(
            &row.voided_at,
            row.is_overdue,
            row.total_cents,
            seeded_paid_cents,
        ),
        billing_name: row.billing_name,
        billing_email: row.billing_email,
        billing_address: row.billing_address,
        buyer_tin: row.buyer_tin,
        buyer_registration_number: row.buyer_registration_number,
        buyer_sst_registration_number: row.buyer_sst_registration_number,
        subtotal_cents: row.subtotal_cents,
        discount_cents: row.discount_cents,
        tax_cents: row.tax_cents,
        shipping_cents: row.shipping_cents,
        total_cents: row.total_cents,
        amount_paid_cents: seeded_paid_cents,
        issued_at: row.issued_at,
        due_at: row.due_at,
        voided_at: row.voided_at,
        exported_to_autocount_at: row.exported_to_autocount_at,
        line_items,
        payments,
    })
}

pub async fn update_invoice_billing(
    pool: &PgPool,
    invoice_id: i32,
    input: &UpdateInvoiceBillingInput,
) -> Result<Invoice> {
    let billing_address =
        normalize_and_validate_multiline("Billing address", input.billing_address.trim())?;

    let buyer_tin = optional_trimmed(input.buyer_tin.as_deref());
    let buyer_registration_number = optional_trimmed(input.buyer_registration_number.as_deref());
    let buyer_sst_registration_number =
        optional_trimmed(input.buyer_sst_registration_number.as_deref());

    let has_tax_identifier = buyer_tin.is_some()
        || buyer_registration_number.is_some()
        || buyer_sst_registration_number.is_some();
    if has_tax_identifier && billing_address.is_empty() {
        bail!("Billing address is required when tax identifiers are provided.");
    }

    if let Some(value) = &buyer_tin {
        ensure_tax_identifier("Buyer TIN", value, 6, 20)?;
    }
    if let Some(value) = &buyer_registration_number {
        ensure_tax_identifier("Buyer registration number", value, 4, 30)?;
    }
    if let Some(value) = &buyer_sst_registration_number {
        ensure_tax_identifier("Buyer SST registration number", value, 4, 30)?;
    }

    let mut tx = pool.begin().await?;
    let existing = sqlx::query_scalar::<_, Option<String>>(
        r#"
        SELECT voided_at::text
        FROM invoices
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(invoice_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(voided_at) = existing else {
        bail!("Invoice {invoice_id} does not exist.");
    };
    if voided_at.is_some() {
        bail!("Cannot edit billing details of a voided invoice.");
    }

    sqlx::query(
        r#"
        UPDATE invoices
        SET billing_address = $1,
            buyer_tin = NULLIF($2, ''),
            buyer_registration_number = NULLIF($3, ''),
            buyer_sst_registration_number = NULLIF($4, ''),
            updated_at = now()
        WHERE id = $5
        "#,
    )
    .bind(billing_address)
    .bind(buyer_tin.as_deref().unwrap_or(""))
    .bind(buyer_registration_number.as_deref().unwrap_or(""))
    .bind(buyer_sst_registration_number.as_deref().unwrap_or(""))
    .bind(invoice_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    fetch_invoice_by_id(pool, invoice_id).await
}

pub async fn void_invoice(pool: &PgPool, invoice_id: i32) -> Result<Invoice> {
    let mut tx = pool.begin().await?;

    let existing = sqlx::query_scalar::<_, Option<String>>(
        r#"
        SELECT voided_at::text
        FROM invoices
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(invoice_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(voided_at) = existing else {
        bail!("Invoice {invoice_id} does not exist.");
    };
    if voided_at.is_some() {
        bail!("Invoice {invoice_id} is already void.");
    }

    let amount_paid: i64 = sqlx::query_scalar::<_, Option<i64>>(
        r#"
        SELECT SUM(amount_cents)::bigint
        FROM invoice_payments
        WHERE invoice_id = $1
        "#,
    )
    .bind(invoice_id)
    .fetch_one(&mut *tx)
    .await?
    .unwrap_or(0);

    if amount_paid > 0 {
        bail!("Cannot void an invoice that already has payments recorded.");
    }

    sqlx::query(
        r#"
        UPDATE invoices
        SET voided_at = now(), updated_at = now()
        WHERE id = $1
        "#,
    )
    .bind(invoice_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    fetch_invoice_by_id(pool, invoice_id).await
}

pub async fn record_invoice_payment(
    pool: &PgPool,
    invoice_id: i32,
    input: &RecordInvoicePaymentInput,
) -> Result<Invoice> {
    if input.amount_cents <= 0 {
        bail!("Payment amount must be greater than zero.");
    }

    let method = input.method.trim();
    if method.is_empty() {
        bail!("Payment method is required.");
    }

    let mut tx = pool.begin().await?;

    let lookup_order_id =
        sqlx::query_scalar::<_, i32>("SELECT order_id FROM invoices WHERE id = $1")
            .bind(invoice_id)
            .fetch_optional(&mut *tx)
            .await?;

    let Some(order_id) = lookup_order_id else {
        bail!("Invoice {invoice_id} does not exist.");
    };

    // Canonical lock order: orders -> order_sales_meta -> invoices.
    let (fulfillment_status, stock_released) = sqlx::query_as::<_, (String, bool)>(
        "SELECT fulfillment_status, stock_released_at IS NOT NULL FROM orders WHERE id = $1 FOR UPDATE",
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await?;

    let sales_status = sqlx::query_scalar::<_, String>(
        "SELECT status FROM order_sales_meta WHERE order_id = $1 FOR UPDATE",
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;

    if matches!(
        fulfillment_status.trim().to_ascii_lowercase().as_str(),
        "canceled" | "cancelled"
    ) || sales_status.as_deref() == Some("cancelled")
    {
        bail!("Cannot record a payment against an invoice for a canceled order.");
    }
    if stock_released {
        bail!(
            "Stock for this order has been released; re-reserve stock before recording an invoice payment."
        );
    }

    let invoice = sqlx::query_as::<_, (i32, Option<String>)>(
        r#"
        SELECT total_cents, voided_at::text
        FROM invoices
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(invoice_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((total_cents, voided_at)) = invoice else {
        bail!("Invoice {invoice_id} does not exist.");
    };

    if voided_at.is_some() {
        bail!("Cannot record a payment against a voided invoice.");
    }

    let manual_invoice_paid: i64 = sqlx::query_scalar::<_, Option<i64>>(
        r#"
        SELECT SUM(amount_cents)::bigint
        FROM invoice_payments
        WHERE invoice_id = $1
          AND payment_id IS NULL
        "#,
    )
    .bind(invoice_id)
    .fetch_one(&mut *tx)
    .await?
    .unwrap_or(0);

    let order_net_captured: i64 = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COALESCE(SUM(GREATEST(amount_cents - amount_refunded_cents, 0)), 0)::bigint
        FROM payments
        WHERE order_id = $1 AND status = 'Captured'
        "#,
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await?;

    let effective_paid = manual_invoice_paid + order_net_captured;
    let remaining = i64::from(total_cents) - effective_paid;
    if i64::from(input.amount_cents) > remaining {
        bail!("Payment exceeds the remaining balance of {remaining} cents.");
    }

    sqlx::query(
        r#"
        INSERT INTO invoice_payments (invoice_id, amount_cents, method, note)
        VALUES ($1, $2, $3, $4)
        "#,
    )
    .bind(invoice_id)
    .bind(input.amount_cents)
    .bind(method)
    .bind(input.note.trim())
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        UPDATE invoices SET updated_at = now() WHERE id = $1
        "#,
    )
    .bind(invoice_id)
    .execute(&mut *tx)
    .await?;

    let next_effective_paid = effective_paid + i64::from(input.amount_cents);
    if next_effective_paid >= i64::from(total_cents) {
        sqlx::query(
            r#"
            UPDATE order_sales_meta
            SET payment_status = 'paid', updated_at = now()
            WHERE order_id = $1
            "#,
        )
        .bind(order_id)
        .execute(&mut *tx)
        .await?;
        crate::db::orders::award_order_loyalty_if_needed(&mut tx, order_id).await?;
    } else if next_effective_paid > 0 {
        sqlx::query(
            r#"
            UPDATE order_sales_meta
            SET payment_status = 'partial', updated_at = now()
            WHERE order_id = $1
              AND payment_status <> 'paid'
            "#,
        )
        .bind(order_id)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;

    fetch_invoice_by_id(pool, invoice_id).await
}
