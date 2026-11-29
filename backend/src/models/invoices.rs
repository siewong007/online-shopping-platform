use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct InvoiceLineItem {
    pub product_id: i32,
    pub product_name: String,
    pub unit_price_cents: i32,
    pub quantity: i32,
    pub tax_code: Option<String>,
    pub tax_rate_bps: Option<i32>,
    pub tax_cents: i32,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct InvoicePayment {
    pub id: i32,
    pub amount_cents: i32,
    pub method: String,
    pub paid_at: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Invoice {
    pub id: i32,
    pub invoice_number: String,
    pub order_id: i32,
    pub status: String,
    pub billing_name: String,
    pub billing_email: String,
    pub billing_address: String,
    pub buyer_tin: Option<String>,
    pub buyer_registration_number: Option<String>,
    pub buyer_sst_registration_number: Option<String>,
    pub subtotal_cents: i32,
    pub discount_cents: i32,
    pub tax_cents: i32,
    pub shipping_cents: i32,
    pub total_cents: i32,
    pub amount_paid_cents: i32,
    pub issued_at: String,
    pub due_at: String,
    pub voided_at: Option<String>,
    pub exported_to_autocount_at: Option<String>,
    pub line_items: Vec<InvoiceLineItem>,
    pub payments: Vec<InvoicePayment>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateInvoiceFromOrderInput {
    pub discount_cents: Option<i32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateInvoiceBillingInput {
    pub billing_address: String,
    pub buyer_tin: Option<String>,
    pub buyer_registration_number: Option<String>,
    pub buyer_sst_registration_number: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordInvoicePaymentInput {
    pub amount_cents: i32,
    pub method: String,
    pub note: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AutoCountExportInput {
    pub issued_from: Option<String>,
    pub issued_to: Option<String>,
    pub include_exported: Option<bool>,
}
