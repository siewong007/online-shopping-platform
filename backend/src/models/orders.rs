use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Deserialize)]
pub struct CreateOrderItemInput {
    pub product_id: i32,
    pub quantity: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateOrderInput {
    pub customer_name: String,
    pub customer_email: String,
    /// Optional so admin-created orders and existing API clients keep working; the
    /// storefront checkout form asks for it on every order.
    #[serde(default)]
    pub customer_phone: Option<String>,
    pub fulfillment_method: Option<String>,
    pub items: Vec<CreateOrderItemInput>,
    #[serde(default)]
    pub promotion_id: Option<i32>,
    #[serde(default)]
    pub voucher_code: Option<String>,
    #[serde(default)]
    pub shipping_address: Option<ShippingAddressInput>,
    #[serde(default)]
    pub shipping_service_code: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CheckoutQuoteInput {
    pub items: Vec<CreateOrderItemInput>,
    #[serde(default)]
    pub fulfillment_method: Option<String>,
    #[serde(default)]
    pub promotion_id: Option<i32>,
    #[serde(default)]
    pub voucher_code: Option<String>,
    #[serde(default)]
    pub shipping_address: Option<ShippingAddressInput>,
    #[serde(default)]
    pub shipping_service_code: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ShippingAddressInput {
    pub recipient_name: String,
    pub phone: String,
    pub address_line1: String,
    #[serde(default)]
    pub address_line2: String,
    pub city: String,
    pub state: String,
    pub postal_code: String,
    pub country_code: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ShippingOption {
    pub code: String,
    pub name: String,
    pub carrier: String,
    pub shipping_cents: i32,
    pub min_delivery_days: i32,
    pub max_delivery_days: i32,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct OrderItem {
    pub product_id: i32,
    pub product_name: String,
    pub unit_price_cents: i32,
    pub quantity: i32,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct OrderFulfillmentHistory {
    pub id: i32,
    pub order_id: i32,
    pub from_status: Option<String>,
    pub to_status: String,
    pub note: String,
    pub changed_by: String,
    pub happened_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppliedOffer {
    pub promotion_id: Option<i32>,
    pub voucher_id: Option<i32>,
    pub discount_cents: i32,
    pub label: String,
    pub code: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckoutQuote {
    pub items: Vec<OrderItem>,
    pub subtotal_cents: i32,
    pub discount_cents: i32,
    pub tax_cents: i32,
    pub shipping_cents: i32,
    pub total_cents: i32,
    pub applied_offers: Vec<AppliedOffer>,
    pub shipping_options: Vec<ShippingOption>,
    pub requires_shipping_selection: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Order {
    pub id: i32,
    pub customer_name: String,
    pub customer_email: String,
    pub customer_phone: String,
    pub subtotal_cents: i32,
    pub discount_cents: i32,
    pub tax_cents: i32,
    pub shipping_cents: i32,
    pub total_cents: i32,
    pub fulfillment_status: String,
    pub fulfillment_method: String,
    pub channel: String,
    pub created_at: String,
    pub items: Vec<OrderItem>,
    pub fulfillment_history: Vec<OrderFulfillmentHistory>,
    pub applied_offers: Vec<AppliedOffer>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateOrderFulfillmentInput {
    pub to_status: String,
    pub note: String,
}
