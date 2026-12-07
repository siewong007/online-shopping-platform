use anyhow::{Result, bail};

mod crud;
mod exceptions;
mod gateway;
mod refunds;
mod sync;

pub use crud::{create_payment, delete_payment, fetch_payments, update_payment};
pub use exceptions::{list_payment_stock_exceptions, resolve_payment_stock_exception};
pub struct GatewayRefundSync {
    pub provider_refunded_cents: Option<i32>,
    pub provider_reports_refunded: bool,
}

pub use gateway::{
    apply_gateway_payment_event, apply_verified_gateway_payment_event,
    apply_verified_gateway_payment_event_with_refund, begin_gateway_payment,
    begin_gateway_payment_with_currency, bind_gateway_payment_request,
    cleanup_unbound_gateway_payment, fetch_gateway_payment, fetch_gateway_payment_id_by_request,
};
pub use refunds::{
    complete_gateway_refund, fail_gateway_refund, prepare_gateway_refund,
    settle_reconciled_gateway_refunds, settle_reconciled_gateway_refunds_with_delta,
};

pub(crate) fn is_gateway_provider(provider: &str) -> bool {
    matches!(
        provider.trim().to_ascii_lowercase().as_str(),
        "hitpay" | "senangpay"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayPaymentStatus {
    Pending,
    Captured,
    Failed,
}

#[derive(Debug, Clone)]
pub struct VerifiedGatewayPaymentEvent<'a> {
    pub provider: &'a str,
    pub event_key: &'a str,
    pub provider_order_id: &'a str,
    pub provider_request_id: &'a str,
    pub provider_payment_id: &'a str,
    pub amount_cents: i32,
    pub currency: &'a str,
    pub status: GatewayPaymentStatus,
    pub message: &'a str,
    pub payload_sha256: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayEventOutcome {
    Applied,
    Duplicate,
}

/// `GatewayEventOutcome` plus the one signal the customer-email hook needs: the order whose
/// payment THIS event transitioned to Captured. `None` for duplicates and non-capture events,
/// so exactly-once receipt sending falls out of the webhook's own idempotency.
#[derive(Debug, Clone)]
pub struct VerifiedGatewayEventOutcome {
    pub event: GatewayEventOutcome,
    pub newly_captured_order_id: Option<i32>,
    pub newly_refunded: Option<(i32, i32)>,
}

#[derive(Debug, Clone)]
pub struct GatewayPaymentRecord {
    pub payment_id: i32,
    pub order_id: i32,
    pub provider: String,
    pub provider_order_id: String,
    pub provider_request_id: String,
    pub provider_payment_id: String,
    pub amount_cents: i32,
    pub amount_refunded_cents: i32,
    pub currency: String,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct GatewayRefundPreparation {
    pub refund_id: i64,
    pub payment: GatewayPaymentRecord,
    pub amount_cents: i32,
    pub currency: String,
    pub existing_status: Option<String>,
    pub existing_provider_refund_id: String,
}

pub(super) fn gateway_idempotency_key(provider: &str, provider_order_id: &str) -> Result<String> {
    let provider = provider.trim().to_ascii_lowercase();
    let provider_order_id = provider_order_id.trim();
    if provider.is_empty()
        || provider.len() > 32
        || !provider
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        bail!("Payment provider identifier is invalid.");
    }
    if provider_order_id.is_empty() || provider_order_id.len() > 96 {
        bail!("Provider order reference is invalid.");
    }
    Ok(format!("{provider}:{provider_order_id}"))
}

pub(super) fn normalize_gateway_currency(currency: &str) -> Result<String> {
    let currency = currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
        bail!("Payment currency is invalid.");
    }
    Ok(currency)
}

#[cfg(test)]
mod tests {
    use super::gateway_idempotency_key;

    #[test]
    fn gateway_keys_isolate_provider_namespaces() {
        assert_eq!(
            gateway_idempotency_key("hitpay", "EKW-42").unwrap(),
            "hitpay:EKW-42"
        );
        assert_eq!(
            gateway_idempotency_key("senangpay", "EKW-42").unwrap(),
            "senangpay:EKW-42"
        );
        assert!(gateway_idempotency_key("bad/provider", "EKW-42").is_err());
    }
}
