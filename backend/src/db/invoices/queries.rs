use super::{INVOICE_ROW_SELECT, InvoiceRow, derive_invoice_status};
use crate::models::{Invoice, InvoiceLineItem, InvoicePayment};
use anyhow::Result;
use sqlx::PgPool;
use std::collections::HashMap;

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

pub(super) async fn fetch_invoice_by_id(pool: &PgPool, invoice_id: i32) -> Result<Invoice> {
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
