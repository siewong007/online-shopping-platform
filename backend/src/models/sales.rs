use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SalesRecord {
    pub order_id: i32,
    pub customer_name: String,
    pub customer_email: String,
    pub subtotal_cents: i32,
    pub status: String,
    pub payment_status: String,
    pub channel: String,
    pub sales_rep: String,
    pub discount_cents: i32,
    pub offer_discount_cents: i32,
    pub manual_discount_cents: i32,
    pub tax_cents: i32,
    pub total_cents: i32,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSalesDetailsInput {
    pub channel: String,
    pub sales_rep: String,
    pub discount_cents: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSalesStatusInput {
    pub status: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SalesStatusCount {
    pub status: String,
    pub count: i64,
    pub total_cents: i64,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SalesChannelCount {
    pub channel: String,
    pub count: i64,
    pub total_cents: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SalesSummaryPayload {
    pub total_revenue_cents: i64,
    pub order_count: i64,
    pub by_status: Vec<SalesStatusCount>,
    pub by_channel: Vec<SalesChannelCount>,
}
