use super::{allocate_proportional_cents, optional_trimmed};
use crate::models::AutoCountExportInput;
use anyhow::{Result, bail};
use sqlx::PgPool;
use std::collections::HashMap;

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
    let normalized_email = invoice.billing_email.trim().to_ascii_lowercase();
    let prefix = normalized_email
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .take(17)
        .collect::<String>()
        .to_ascii_uppercase();

    if prefix.is_empty() {
        format!("CUST{}", invoice.order_id)
    } else {
        let digest = crate::security::sha256_hex(normalized_email.as_bytes());
        let suffix = digest[..6].to_ascii_uppercase();
        format!("{prefix}-{suffix}")
    }
}

fn cents_to_decimal(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let absolute = cents.unsigned_abs();
    format!("{sign}{}.{:02}", absolute / 100, absolute % 100)
}

fn csv_text_cell(value: impl AsRef<str>) -> String {
    let value = value.as_ref();
    let trimmed_formula_start =
        value.trim_start_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}');
    if matches!(value.chars().next(), Some('\t' | '\r' | '\n'))
        || matches!(
            trimmed_formula_start.chars().next(),
            Some('=' | '+' | '-' | '@')
        )
    {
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
        LIMIT 500
        FOR UPDATE SKIP LOCKED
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
