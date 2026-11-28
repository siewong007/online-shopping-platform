use crate::models::OrderItem;
use anyhow::{Result, bail};

mod export;
mod mutations;
mod queries;

pub use export::export_autocount_invoices;
pub use mutations::{
    create_invoice_from_order, record_invoice_payment, update_invoice_billing, void_invoice,
};
pub use queries::fetch_invoices;

#[derive(sqlx::FromRow)]
pub(super) struct InvoiceRow {
    pub(super) id: i32,
    pub(super) invoice_number: String,
    pub(super) order_id: i32,
    pub(super) billing_name: String,
    pub(super) billing_email: String,
    pub(super) billing_address: String,
    pub(super) buyer_tin: Option<String>,
    pub(super) buyer_registration_number: Option<String>,
    pub(super) buyer_sst_registration_number: Option<String>,
    pub(super) subtotal_cents: i32,
    pub(super) discount_cents: i32,
    pub(super) tax_cents: i32,
    pub(super) shipping_cents: i32,
    pub(super) total_cents: i32,
    pub(super) issued_at: String,
    pub(super) due_at: String,
    pub(super) voided_at: Option<String>,
    pub(super) exported_to_autocount_at: Option<String>,
    pub(super) is_overdue: bool,
}

pub(super) const INVOICE_ROW_SELECT: &str = r#"
    SELECT id, invoice_number, order_id, billing_name, billing_email, billing_address,
           buyer_tin, buyer_registration_number, buyer_sst_registration_number,
           subtotal_cents, discount_cents, tax_cents, shipping_cents, total_cents,
           issued_at::text AS issued_at, due_at::text AS due_at,
           voided_at::text AS voided_at,
           exported_to_autocount_at::text AS exported_to_autocount_at,
           (voided_at IS NULL AND due_at < now()) AS is_overdue
    FROM invoices
"#;

pub(super) fn derive_invoice_status(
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

pub(super) async fn allocate_invoice_number(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<String> {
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

pub(super) fn allocate_proportional_cents(weights: &[i64], total_cents: i32) -> Vec<i32> {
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

pub(super) fn compute_invoice_line_tax_cents(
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

pub(super) fn optional_trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

pub(super) fn ensure_no_control_characters(label: &str, value: &str) -> Result<()> {
    if value.chars().any(char::is_control) {
        bail!("{label} cannot contain control characters.");
    }

    Ok(())
}

pub(super) fn normalize_and_validate_multiline(label: &str, value: &str) -> Result<String> {
    let normalized = value.replace("\r\n", "\n").replace('\r', "\n");
    if normalized
        .chars()
        .any(|character| character.is_control() && character != '\n')
    {
        bail!("{label} cannot contain control characters.");
    }

    Ok(normalized)
}

pub(super) fn ensure_tax_identifier(
    label: &str,
    value: &str,
    min_len: usize,
    max_len: usize,
) -> Result<()> {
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
