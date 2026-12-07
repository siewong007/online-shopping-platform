use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Payment {
    pub id: i32,
    pub order_id: i32,
    pub order_customer_name: String,
    pub order_customer_email: String,
    pub order_subtotal_cents: i32,
    pub idempotency_key: String,
    pub amount_cents: i32,
    pub amount_refunded_cents: i32,
    pub provider: String,
    pub method: String,
    pub status: String,
    pub reference: String,
    pub notes: String,
    pub processed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreatePaymentInput {
    pub order_id: i32,
    pub idempotency_key: String,
    pub amount_cents: i32,
    pub method: String,
    pub status: String,
    pub reference: String,
    pub notes: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdatePaymentInput {
    pub amount_cents: i32,
    pub method: String,
    pub status: String,
    pub reference: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct PaymentStockExceptionRecord {
    pub id: i64,
    pub payment_id: i32,
    pub order_id: i32,
    pub customer_name: String,
    pub customer_email: String,
    pub order_fulfillment_status: String,
    pub order_stock_released: bool,
    pub payment_amount_cents: i32,
    pub payment_status: String,
    pub kind: String,
    pub details: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
    pub resolved_by: String,
    pub resolution_action: String,
    pub resolution_note: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ResolvePaymentStockExceptionInput {
    pub action: String,
    #[serde(default)]
    pub note: String,
}
