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
