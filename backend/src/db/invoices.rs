use crate::db::orders::fetch_order_by_id_conn;
use crate::db::settings::{compute_tax_and_total, fetch_setting_int_conn};
use crate::models::*;
use anyhow::{Result, bail};
use sqlx::PgPool;
use std::collections::HashMap;

#[derive(sqlx::FromRow)]
struct InvoiceRow {
    id: i32,
    invoice_number: String,
    order_id: i32,
    billing_name: String,
    billing_email: String,
    billing_address: String,
    buyer_tin: Option<String>,
    buyer_registration_number: Option<String>,
    buyer_sst_registration_number: Option<String>,
    subtotal_cents: i32,
    discount_cents: i32,
    tax_cents: i32,
    shipping_cents: i32,
    total_cents: i32,
    issued_at: String,
    due_at: String,
    voided_at: Option<String>,
    exported_to_autocount_at: Option<String>,
    is_overdue: bool,
}

const INVOICE_ROW_SELECT: &str = r#"
    SELECT id, invoice_number, order_id, billing_name, billing_email, billing_address,
           buyer_tin, buyer_registration_number, buyer_sst_registration_number,
           subtotal_cents, discount_cents, tax_cents, shipping_cents, total_cents,
           issued_at::text AS issued_at, due_at::text AS due_at,
           voided_at::text AS voided_at,
           exported_to_autocount_at::text AS exported_to_autocount_at,
           (voided_at IS NULL AND due_at < now()) AS is_overdue
    FROM invoices
"#;

fn derive_invoice_status(
    voided_at: &Option<String>,
    is_overdue: bool,
    total_cents: i32,
    amount_paid_cents: i32,
) -> String {
    if voided_at.is_some() {
        return "void".to_string();
    }

    if total_cents >= 0 && amount_paid_cents >= total_cents {
        return "paid".to_string();
    }

    if amount_paid_cents > 0 {
        return "partial".to_string();
    }

    if is_overdue {
        return "overdue".to_string();
    }

    "unpaid".to_string()
}

async fn allocate_invoice_number(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Result<String> {
    let prefix = sqlx::query_scalar::<_, String>(
        r#"
        SELECT value
        FROM system_settings
        WHERE key = 'invoicing.number_prefix'
        "#,
    )
    .fetch_optional(&mut **tx)
    .await?
    .unwrap_or_else(|| "INV-".to_string());

    let sequence = sqlx::query_scalar::<_, i32>(
        r#"
        UPDATE system_settings
        SET value = (value::int + 1)::text, updated_at = now()
        WHERE key = 'invoicing.next_sequence'
        RETURNING (value::int - 1)
        "#,
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Invoice sequence setting is missing."))?;

    Ok(format!("{prefix}{sequence:06}"))
}

fn allocate_proportional_cents(weights: &[i64], total_cents: i32) -> Vec<i32> {
    if weights.is_empty() || total_cents <= 0 {
        return vec![0; weights.len()];
    }

    let positive_weights: Vec<i64> = weights.iter().map(|weight| (*weight).max(0)).collect();
    let total_weight: i64 = positive_weights.iter().sum();
    if total_weight <= 0 {
        return vec![0; weights.len()];
    }

    let capped_total = i128::from(i64::from(total_cents).min(total_weight));
    let total_weight_i128 = i128::from(total_weight);
    let mut allocations = vec![0_i32; weights.len()];
    let mut remainders = Vec::with_capacity(weights.len());
    let mut allocated_sum: i128 = 0;

    for (index, weight) in positive_weights.iter().enumerate() {
        let numerator = capped_total * i128::from(*weight);
        let base = (numerator / total_weight_i128) as i32;
        allocations[index] = base;
        allocated_sum += i128::from(base);
        remainders.push((index, numerator % total_weight_i128));
    }

    remainders.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let remaining = (capped_total - allocated_sum).max(0) as usize;
    for (index, _) in remainders.into_iter().take(remaining) {
        allocations[index] += 1;
    }

    allocations
}

fn compute_invoice_line_tax_cents(
    items: &[OrderItem],
    _subtotal_cents: i32,
    discount_cents: i32,
    invoice_tax_cents: i32,
) -> Vec<i32> {
    let line_subtotals: Vec<i64> = items
        .iter()
        .map(|item| (i64::from(item.unit_price_cents) * i64::from(item.quantity)).max(0))
        .collect();
    let line_discounts = allocate_proportional_cents(&line_subtotals, discount_cents);
    let taxable_lines: Vec<i64> = line_subtotals
        .iter()
        .zip(line_discounts.iter())
        .map(|(subtotal, discount)| (subtotal - i64::from(*discount)).max(0))
        .collect();
    allocate_proportional_cents(&taxable_lines, invoice_tax_cents)
}

fn optional_trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn ensure_no_control_characters(label: &str, value: &str) -> Result<()> {
    if value.chars().any(char::is_control) {
        bail!("{label} cannot contain control characters.");
    }

    Ok(())
}

fn normalize_and_validate_multiline(label: &str, value: &str) -> Result<String> {
    let normalized = value.replace("\r\n", "\n").replace('\r', "\n");
    if normalized
        .chars()
        .any(|character| character.is_control() && character != '\n')
    {
        bail!("{label} cannot contain control characters.");
    }

    Ok(normalized)
}

fn ensure_tax_identifier(label: &str, value: &str, min_len: usize, max_len: usize) -> Result<()> {
    ensure_no_control_characters(label, value)?;

    let len = value.chars().count();
    if len < min_len || len > max_len {
        bail!("{label} must be between {min_len} and {max_len} characters.");
    }

    if !value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '/' | '_'))
    {
        bail!("{label} can only contain letters, numbers, hyphens, slashes or underscores.");
    }

    Ok(())
}

pub async fn create_invoice_from_order(
    pool: &PgPool,
    order_id: i32,
    input: &CreateInvoiceFromOrderInput,
) -> Result<Invoice> {
    let mut tx = pool.begin().await?;

    let order_guard = sqlx::query_as::<_, (String, Option<i32>)>(
        r#"
        SELECT orders.fulfillment_status, meta.tax_rate_bps
        FROM orders
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE orders.id = $1
        FOR UPDATE OF orders
        "#,
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((fulfillment_status, meta_tax_rate_bps)) = order_guard else {
        bail!("Order {order_id} does not exist.");
    };

    if matches!(
        fulfillment_status.trim().to_ascii_lowercase().as_str(),
        "canceled" | "cancelled"
    ) {
        bail!("Cannot create an invoice for a canceled order.");
    }

    let already_invoiced = sqlx::query_scalar::<_, i32>(
        r#"
        SELECT id
        FROM invoices
        WHERE order_id = $1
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
        let next_payment_status = if total_cents == 0 { Some("paid") } else { None };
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

pub async fn fetch_invoices(
    pool: &PgPool,
    limit: i64,
    before: Option<i32>,
    q: Option<&str>,
) -> Result<Vec<Invoice>> {
    let mut builder = sqlx::QueryBuilder::new(INVOICE_ROW_SELECT);
    builder.push(" WHERE TRUE");

    if let Some(before_id) = before {
        builder.push(" AND id < ");
        builder.push_bind(before_id);
    }

    if let Some(pattern) = crate::db::ilike_pattern(q) {
        let stripped = q.map(|text| text.trim().trim_start_matches('#'));
        let id_pattern = crate::db::ilike_pattern(stripped).unwrap_or_else(|| pattern.clone());
        builder.push(" AND (invoice_number ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR billing_name ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR billing_email ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR COALESCE(buyer_tin, '') ILIKE ");
        builder.push_bind(pattern);
        builder.push(" ESCAPE '\\' OR order_id::text ILIKE ");
        builder.push_bind(id_pattern);
        builder.push(" ESCAPE '\\')");
    }

    builder.push(" ORDER BY id DESC LIMIT ");
    builder.push_bind(limit);

    let rows = builder
        .build_query_as::<InvoiceRow>()
        .fetch_all(pool)
        .await?;

    let invoice_ids = rows.iter().map(|row| row.id).collect::<Vec<_>>();

    let (line_item_rows, payment_rows) = if invoice_ids.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        let line_items_fut = async {
            sqlx::query_as::<_, (i32, i32, String, i32, i32, Option<String>, Option<i32>, i32)>(
                r#"
                SELECT invoice_id, product_id, product_name, unit_price_cents, quantity,
                       tax_code, tax_rate_bps, tax_cents
                FROM invoice_line_items
                WHERE invoice_id = ANY($1)
                ORDER BY invoice_id, id
                "#,
            )
            .bind(invoice_ids.as_slice())
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)
        };
        let payments_fut = async {
            sqlx::query_as::<_, (i32, i32, i32, String, String, String)>(
                r#"
                SELECT invoice_id, id, amount_cents, method, paid_at::text AS paid_at, note
                FROM invoice_payments
                WHERE invoice_id = ANY($1)
                ORDER BY invoice_id, paid_at
                "#,
            )
            .bind(invoice_ids.as_slice())
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)
        };
        tokio::try_join!(line_items_fut, payments_fut)?
    };

    let mut line_items_by_invoice: HashMap<i32, Vec<InvoiceLineItem>> = HashMap::new();
    for (
        invoice_id,
        product_id,
        product_name,
        unit_price_cents,
        quantity,
        tax_code,
        tax_rate_bps,
        tax_cents,
    ) in line_item_rows
    {
        line_items_by_invoice
            .entry(invoice_id)
            .or_default()
            .push(InvoiceLineItem {
                product_id,
                product_name,
                unit_price_cents,
                quantity,
                tax_code,
                tax_rate_bps,
                tax_cents,
            });
    }

    let mut payments_by_invoice: HashMap<i32, Vec<InvoicePayment>> = HashMap::new();
    for (invoice_id, id, amount_cents, method, paid_at, note) in payment_rows {
        payments_by_invoice
            .entry(invoice_id)
            .or_default()
            .push(InvoicePayment {
                id,
                amount_cents,
                method,
                paid_at,
                note,
            });
    }

    Ok(rows
        .into_iter()
        .map(|row| {
            let line_items = line_items_by_invoice.remove(&row.id).unwrap_or_default();
            let payments = payments_by_invoice.remove(&row.id).unwrap_or_default();
            let amount_paid_cents: i32 = payments.iter().map(|payment| payment.amount_cents).sum();
            let status = derive_invoice_status(
                &row.voided_at,
                row.is_overdue,
                row.total_cents,
                amount_paid_cents,
            );

            Invoice {
                id: row.id,
                invoice_number: row.invoice_number,
                order_id: row.order_id,
                status,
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
                amount_paid_cents,
                issued_at: row.issued_at,
                due_at: row.due_at,
                voided_at: row.voided_at,
                exported_to_autocount_at: row.exported_to_autocount_at,
                line_items,
                payments,
            }
        })
        .collect())
}

async fn fetch_invoice_by_id(pool: &PgPool, invoice_id: i32) -> Result<Invoice> {
    let query = format!("{INVOICE_ROW_SELECT} WHERE id = $1");
    let row = sqlx::query_as::<_, InvoiceRow>(&query)
        .bind(invoice_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Invoice {invoice_id} does not exist."))?;

    let (line_items, payments) = tokio::try_join!(
        async {
            sqlx::query_as::<_, InvoiceLineItem>(
                r#"
                SELECT product_id, product_name, unit_price_cents, quantity,
                       tax_code, tax_rate_bps, tax_cents
                FROM invoice_line_items
                WHERE invoice_id = $1
                ORDER BY id
                "#,
            )
            .bind(invoice_id)
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)
        },
        async {
            sqlx::query_as::<_, InvoicePayment>(
                r#"
                SELECT id, amount_cents, method, paid_at::text AS paid_at, note
                FROM invoice_payments
                WHERE invoice_id = $1
                ORDER BY paid_at
                "#,
            )
            .bind(invoice_id)
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)
        }
    )?;

    let amount_paid_cents: i32 = payments.iter().map(|payment| payment.amount_cents).sum();
    let status = derive_invoice_status(
        &row.voided_at,
        row.is_overdue,
        row.total_cents,
        amount_paid_cents,
    );

    Ok(Invoice {
        id: row.id,
        invoice_number: row.invoice_number,
        order_id: row.order_id,
        status,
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
        amount_paid_cents,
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

#[derive(sqlx::FromRow)]
struct AutoCountExportInvoiceRow {
    id: i32,
    invoice_number: String,
    order_id: i32,
    billing_name: String,
    billing_email: String,
    billing_address: String,
    buyer_tin: Option<String>,
    buyer_registration_number: Option<String>,
    buyer_sst_registration_number: Option<String>,
    subtotal_cents: i32,
    discount_cents: i32,
    tax_cents: i32,
    shipping_cents: i32,
    total_cents: i32,
    issued_date: String,
}

#[derive(sqlx::FromRow)]
struct AutoCountExportLineRow {
    invoice_id: i32,
    product_id: i32,
    item_code: String,
    product_name: String,
    uom: String,
    unit_price_cents: i32,
    quantity: i32,
    tax_code: Option<String>,
    tax_rate_bps: Option<i32>,
    tax_cents: i32,
}

fn debtor_code(invoice: &AutoCountExportInvoiceRow) -> String {
    let code = invoice
        .billing_email
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .take(24)
        .collect::<String>()
        .to_ascii_uppercase();

    if code.is_empty() {
        format!("CUST{}", invoice.order_id)
    } else {
        code
    }
}

fn cents_to_decimal(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let absolute = cents.unsigned_abs();
    format!("{sign}{}.{:02}", absolute / 100, absolute % 100)
}

fn csv_text_cell(value: impl AsRef<str>) -> String {
    let value = value.as_ref();
    if matches!(
        value.chars().next(),
        Some('=' | '+' | '-' | '@' | '\t' | '\r')
    ) {
        format!("'{value}")
    } else {
        value.to_string()
    }
}

fn csv_cell(value: impl AsRef<str>) -> String {
    let value = value.as_ref();
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn push_csv_row(csv: &mut String, values: &[String]) {
    csv.push_str(&values.iter().map(csv_cell).collect::<Vec<_>>().join(","));
    csv.push('\n');
}

fn build_autocount_invoice_csv(
    invoices: &[AutoCountExportInvoiceRow],
    lines_by_invoice: &mut HashMap<i32, Vec<AutoCountExportLineRow>>,
) -> String {
    let mut csv = String::new();
    push_csv_row(
        &mut csv,
        &[
            "DocumentNo".to_string(),
            "DocumentDate".to_string(),
            "DebtorCode".to_string(),
            "DebtorName".to_string(),
            "DebtorEmail".to_string(),
            "BillingAddress".to_string(),
            "BuyerTIN".to_string(),
            "BuyerRegistrationNo".to_string(),
            "BuyerSSTNo".to_string(),
            "ItemCode".to_string(),
            "Description".to_string(),
            "Quantity".to_string(),
            "UOM".to_string(),
            "UnitPrice".to_string(),
            "LineDiscount".to_string(),
            "TaxCode".to_string(),
            "TaxRatePercent".to_string(),
            "TaxAmount".to_string(),
            "LineTotal".to_string(),
            "InvoiceSubtotal".to_string(),
            "InvoiceDiscount".to_string(),
            "InvoiceTax".to_string(),
            "InvoiceShipping".to_string(),
            "InvoiceTotal".to_string(),
            "PlatformInvoiceId".to_string(),
            "PlatformOrderId".to_string(),
        ],
    );

    for invoice in invoices {
        let lines = lines_by_invoice.remove(&invoice.id).unwrap_or_default();
        let discount_weights: Vec<i64> = lines
            .iter()
            .map(|line| {
                if line.product_id == 0 {
                    0
                } else {
                    (i64::from(line.unit_price_cents) * i64::from(line.quantity)).max(0)
                }
            })
            .collect();
        let line_discounts = allocate_proportional_cents(&discount_weights, invoice.discount_cents);

        for (index, line) in lines.iter().enumerate() {
            let line_subtotal_cents = i64::from(line.unit_price_cents) * i64::from(line.quantity);
            let line_discount_cents = line_discounts[index];
            let line_total_cents =
                line_subtotal_cents - i64::from(line_discount_cents) + i64::from(line.tax_cents);
            let tax_rate = line
                .tax_rate_bps
                .map(|rate| format!("{}.{:02}", rate / 100, rate % 100))
                .unwrap_or_default();
            let tax_code = line.tax_code.clone().unwrap_or_else(|| {
                if line.tax_rate_bps.unwrap_or(0) > 0 || line.tax_cents > 0 {
                    "SST".to_string()
                } else {
                    String::new()
                }
            });

            push_csv_row(
                &mut csv,
                &[
                    csv_text_cell(&invoice.invoice_number),
                    invoice.issued_date.clone(),
                    csv_text_cell(debtor_code(invoice)),
                    csv_text_cell(&invoice.billing_name),
                    csv_text_cell(&invoice.billing_email),
                    csv_text_cell(&invoice.billing_address),
                    csv_text_cell(invoice.buyer_tin.as_deref().unwrap_or_default()),
                    csv_text_cell(
                        invoice
                            .buyer_registration_number
                            .as_deref()
                            .unwrap_or_default(),
                    ),
                    csv_text_cell(
                        invoice
                            .buyer_sst_registration_number
                            .as_deref()
                            .unwrap_or_default(),
                    ),
                    csv_text_cell(&line.item_code),
                    csv_text_cell(&line.product_name),
                    line.quantity.to_string(),
                    csv_text_cell(&line.uom),
                    cents_to_decimal(i64::from(line.unit_price_cents)),
                    cents_to_decimal(i64::from(line_discount_cents)),
                    csv_text_cell(tax_code),
                    tax_rate,
                    cents_to_decimal(i64::from(line.tax_cents)),
                    cents_to_decimal(line_total_cents),
                    cents_to_decimal(i64::from(invoice.subtotal_cents)),
                    cents_to_decimal(i64::from(invoice.discount_cents)),
                    cents_to_decimal(i64::from(invoice.tax_cents)),
                    cents_to_decimal(i64::from(invoice.shipping_cents)),
                    cents_to_decimal(i64::from(invoice.total_cents)),
                    invoice.id.to_string(),
                    invoice.order_id.to_string(),
                ],
            );
        }
    }

    csv
}

pub async fn export_autocount_invoices(
    pool: &PgPool,
    input: &AutoCountExportInput,
) -> Result<String> {
    let include_exported = input.include_exported.unwrap_or(false);
    let issued_from = optional_trimmed(input.issued_from.as_deref());
    let issued_to = optional_trimmed(input.issued_to.as_deref());
    let mut tx = pool.begin().await?;

    let invoices = sqlx::query_as::<_, AutoCountExportInvoiceRow>(
        r#"
        SELECT id, invoice_number, order_id, billing_name, billing_email, billing_address,
               buyer_tin, buyer_registration_number, buyer_sst_registration_number,
               subtotal_cents, discount_cents, tax_cents, shipping_cents, total_cents,
               (issued_at AT TIME ZONE 'Asia/Kuala_Lumpur')::date::text AS issued_date
        FROM invoices
        WHERE voided_at IS NULL
          AND ($1::timestamptz IS NULL OR issued_at >= $1::timestamptz)
          AND ($2::timestamptz IS NULL OR issued_at <= $2::timestamptz)
          AND ($3::bool OR exported_to_autocount_at IS NULL)
        ORDER BY id
        FOR UPDATE
        "#,
    )
    .bind(issued_from.as_deref())
    .bind(issued_to.as_deref())
    .bind(include_exported)
    .fetch_all(&mut *tx)
    .await
    .map_err(|err| {
        if err
            .as_database_error()
            .is_some_and(|db_err| matches!(db_err.code().as_deref(), Some("22007" | "22008")))
        {
            anyhow::anyhow!("Export date filters must be valid ISO-8601 timestamps.")
        } else {
            anyhow::Error::from(err)
        }
    })?;

    if invoices.is_empty() {
        bail!("No invoices are ready for AutoCount export.");
    }

    let invoice_ids = invoices
        .iter()
        .map(|invoice| invoice.id)
        .collect::<Vec<_>>();
    let line_rows = sqlx::query_as::<_, AutoCountExportLineRow>(
        r#"
        SELECT invoice_line_items.invoice_id,
               invoice_line_items.product_id,
               CASE
                   WHEN invoice_line_items.product_id = 0 THEN 'SHIPPING'
                   ELSE COALESCE(
                       NULLIF(BTRIM(products.source_item_code), ''),
                       'SKU-' || invoice_line_items.product_id::text
                   )
               END AS item_code,
               invoice_line_items.product_name,
               COALESCE(NULLIF(BTRIM(products.source_uom), ''), 'UNIT') AS uom,
               invoice_line_items.unit_price_cents,
               invoice_line_items.quantity,
               invoice_line_items.tax_code,
               invoice_line_items.tax_rate_bps,
               invoice_line_items.tax_cents
        FROM invoice_line_items
        LEFT JOIN products ON products.id = invoice_line_items.product_id
        WHERE invoice_line_items.invoice_id = ANY($1)
        ORDER BY invoice_line_items.invoice_id, invoice_line_items.id
        "#,
    )
    .bind(invoice_ids.as_slice())
    .fetch_all(&mut *tx)
    .await?;

    let mut lines_by_invoice: HashMap<i32, Vec<AutoCountExportLineRow>> = HashMap::new();
    for line in line_rows {
        lines_by_invoice
            .entry(line.invoice_id)
            .or_default()
            .push(line);
    }

    let csv = build_autocount_invoice_csv(&invoices, &mut lines_by_invoice);

    sqlx::query(
        r#"
        UPDATE invoices
        SET exported_to_autocount_at = COALESCE(exported_to_autocount_at, now()),
            updated_at = now()
        WHERE id = ANY($1)
        "#,
    )
    .bind(invoice_ids.as_slice())
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(csv)
}
