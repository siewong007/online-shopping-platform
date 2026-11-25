use anyhow::Result;
use sqlx::PgPool;

use super::{
    dto::{
        AutoCountExportInput, CreateInvoiceFromOrderInput, RecordInvoicePaymentInput,
        UpdateInvoiceBillingInput,
    },
    model::Invoice,
};

pub async fn fetch_invoices(
    pool: &PgPool,
    limit: i64,
    before: Option<i32>,
    q: Option<&str>,
) -> Result<Vec<Invoice>> {
    crate::db::fetch_invoices(pool, limit, before, q).await
}

pub async fn create_invoice_from_order(
    pool: &PgPool,
    order_id: i32,
    input: &CreateInvoiceFromOrderInput,
) -> Result<Invoice> {
    crate::db::create_invoice_from_order(pool, order_id, input).await
}

pub async fn update_invoice_billing(
    pool: &PgPool,
    invoice_id: i32,
    input: &UpdateInvoiceBillingInput,
) -> Result<Invoice> {
    crate::db::update_invoice_billing(pool, invoice_id, input).await
}

pub async fn void_invoice(pool: &PgPool, invoice_id: i32) -> Result<Invoice> {
    crate::db::void_invoice(pool, invoice_id).await
}

pub async fn record_invoice_payment(
    pool: &PgPool,
    invoice_id: i32,
    input: &RecordInvoicePaymentInput,
) -> Result<Invoice> {
    crate::db::record_invoice_payment(pool, invoice_id, input).await
}

pub async fn export_autocount_invoices(
    pool: &PgPool,
    input: &AutoCountExportInput,
) -> Result<String> {
    crate::db::export_autocount_invoices(pool, input).await
}
