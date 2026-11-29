use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{AppliedOffer, OrderFulfillmentHistory};

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct CustomerPortalProfile {
    pub id: i32,
    pub customer_name: String,
    pub customer_email: String,
    pub membership_tier: String,
    pub points_balance: i64,
    pub lifetime_purchase_cents: i64,
    pub total_orders: i32,
    pub linked_order_count: i64,
    pub last_purchase_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CustomerLookupQuery {
    pub email: String,
    /// Required to prove the caller owns this email: an order ID that belongs to it.
    /// Without this, the endpoint would let anyone harvest a customer's order history and
    /// spend just by guessing their email address.
    pub order_id: Option<i32>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct CustomerLookupProfile {
    pub customer_name: String,
    pub customer_email: String,
    pub membership_tier: String,
    pub points_balance: i64,
    pub lifetime_purchase_cents: i64,
    pub total_orders: i32,
    pub last_purchase_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerLookupOrderItem {
    pub product_name: String,
    pub unit_price_cents: i32,
    pub quantity: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerLookupOrder {
    pub id: i32,
    pub subtotal_cents: i32,
    pub total_cents: i32,
    pub fulfillment_status: String,
    pub created_at: String,
    pub items: Vec<CustomerLookupOrderItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerLookupPayload {
    pub profile: Option<CustomerLookupProfile>,
    pub orders: Vec<CustomerLookupOrder>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct CustomerAccount {
    pub id: i32,
    pub email: String,
    pub display_name: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct CustomerAccountCredentials {
    pub id: i32,
    pub email: String,
    pub password_hash: String,
    pub display_name: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct CustomerIdentity {
    pub session_id: i32,
    pub customer_account_id: i32,
    pub email: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CustomerRegisterInput {
    pub email: String,
    pub password: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CustomerLoginInput {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CustomerPasswordResetRequestInput {
    pub email: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerPasswordResetRequestPayload {
    pub accepted: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CustomerPasswordResetConfirmInput {
    pub token: String,
    pub new_password: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerAuthPayload {
    pub token: String,
    pub account: CustomerAccount,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerMePayload {
    pub account: CustomerAccount,
    pub profile: Option<CustomerLookupProfile>,
    pub orders: Vec<CustomerLookupOrder>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct CustomerSession {
    pub id: i32,
    pub user_agent: Option<String>,
    pub created_at: String,
    pub last_seen_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerSessionView {
    pub id: i32,
    pub user_agent: Option<String>,
    pub created_at: String,
    pub last_seen_at: String,
    pub expires_at: String,
    pub is_current: bool,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct MembershipTier {
    pub name: String,
    pub rank: i32,
    pub min_lifetime_purchase_cents: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct NextMembershipTier {
    pub name: String,
    pub min_lifetime_purchase_cents: i32,
    pub remaining_cents: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MembershipPayload {
    pub profile: CustomerLookupProfile,
    pub current_tier: Option<MembershipTier>,
    pub next_tier: Option<NextMembershipTier>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MembershipBenefit {
    pub title: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MembershipTierWithBenefits {
    pub name: String,
    pub rank: i32,
    pub min_lifetime_purchase_cents: i32,
    pub benefits: Vec<MembershipBenefit>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MembershipBenefitsPayload {
    pub current_tier: Option<String>,
    pub tiers: Vec<MembershipTierWithBenefits>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CustomerTransactionsQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerTransactionItem {
    pub product_name: String,
    pub quantity: i32,
    pub unit_price_cents: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerTransactionPayment {
    pub method: String,
    pub status: String,
    pub amount_cents: i32,
    pub reference: String,
    pub processed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerTransaction {
    pub id: i32,
    pub created_at: String,
    pub status: String,
    pub subtotal_cents: i32,
    pub total_cents: i32,
    pub fulfillment_method: String,
    pub items: Vec<CustomerTransactionItem>,
    pub payments: Vec<CustomerTransactionPayment>,
    pub fulfillment_history: Vec<OrderFulfillmentHistory>,
    pub applied_offers: Vec<AppliedOffer>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomerTransactionsPayload {
    pub total: i64,
    pub transactions: Vec<CustomerTransaction>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateCustomerPortalProfileInput {
    pub customer_name: String,
    pub customer_email: String,
    pub membership_tier: String,
    pub points_balance: i64,
    pub lifetime_purchase_cents: i64,
    pub total_orders: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateCustomerPortalProfileInput {
    pub customer_name: String,
    pub customer_email: String,
    pub membership_tier: String,
    pub points_balance: i64,
    pub lifetime_purchase_cents: i64,
    pub total_orders: i32,
}
