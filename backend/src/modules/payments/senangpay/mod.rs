use std::{env, fmt::Write};

use anyhow::{Result, anyhow, bail};
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use sha2::Sha256;
use sqlx::PgPool;

use crate::{db, models::Order};

use super::gateway::{GatewayFuture, PaymentCheckout, PaymentGateway};

type HmacSha256 = Hmac<Sha256>;

const PROVIDER_ORDER_PREFIX: &str = "EKW-";

#[derive(Clone)]
pub struct SenangPayConfig {
    merchant_id: String,
    secret_key: String,
    sandbox: bool,
}

impl SenangPayConfig {
    /// No credentials means no payment collection. Sandbox is the safe default whenever the
    /// gateway is configured but a live mode has not been explicitly selected.
    pub fn from_environment() -> Result<Option<Self>> {
        let merchant_id = env::var("SENANGPAY_MERCHANT_ID")
            .ok()
            .filter(|value| !value.trim().is_empty());
        let secret_key = env::var("SENANGPAY_SECRET_KEY")
            .ok()
            .filter(|value| !value.trim().is_empty());

        let (Some(merchant_id), Some(secret_key)) = (merchant_id, secret_key) else {
            return Ok(None);
        };

        let sandbox = match env::var("SENANGPAY_MODE")
            .unwrap_or_else(|_| "sandbox".to_string())
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "sandbox" => true,
            "live" => false,
            _ => bail!("SENANGPAY_MODE must be `sandbox` or `live`."),
        };

        Ok(Some(Self {
            merchant_id: merchant_id.trim().to_string(),
            secret_key: secret_key.trim().to_string(),
            sandbox,
        }))
    }

    #[cfg(test)]
    fn test_config() -> Self {
        Self {
            merchant_id: "12345".to_string(),
            secret_key: "test-secret".to_string(),
            sandbox: true,
        }
    }

    fn payment_endpoint(&self) -> String {
        let base = if self.sandbox {
            "https://sandbox.senangpay.my/payment"
        } else {
            "https://app.senangpay.my/payment"
        };
        format!("{base}/{}", self.merchant_id)
    }

    fn sign(&self, value: &str) -> String {
        let mut mac = HmacSha256::new_from_slice(self.secret_key.as_bytes())
            .expect("HMAC accepts keys of every size");
        mac.update(value.as_bytes());
        let bytes = mac.finalize().into_bytes();
        let mut output = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(output, "{byte:02x}");
        }
        output
    }

    fn verify_callback(&self, callback: &SenangPayCallback) -> Result<()> {
        let received = decode_hex(callback.hash.trim())?;
        let signed = format!(
            "{}{}{}{}{}",
            self.secret_key,
            callback.status_id.trim(),
            callback.order_id.trim(),
            callback.transaction_id.trim(),
            callback.message.trim(),
        );
        let mut mac = HmacSha256::new_from_slice(self.secret_key.as_bytes())
            .expect("HMAC accepts keys of every size");
        mac.update(signed.as_bytes());
        mac.verify_slice(&received)
            .map_err(|_| anyhow!("Invalid senangPay callback signature."))
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SenangPayCallback {
    pub status_id: String,
    pub order_id: String,
    #[serde(default)]
    pub transaction_id: String,
    #[serde(default, rename = "msg")]
    pub message: String,
    pub hash: String,
}

pub async fn start_checkout(
    pool: &PgPool,
    config: &SenangPayConfig,
    order: Order,
) -> Result<PaymentCheckout> {
    let provider_order_id = provider_order_id(order.id)?;
    let amount_cents = order.total_cents;
    if amount_cents <= 0 {
        bail!("The checkout total must be greater than zero.");
    }

    db::begin_gateway_payment(
        pool,
        "senangpay",
        order.id,
        &provider_order_id,
        amount_cents,
    )
    .await?;
    let payment_url = build_payment_url(config, &order, &provider_order_id)?;

    Ok(PaymentCheckout {
        order,
        payment_url,
        provider: "senangpay".to_string(),
    })
}

pub async fn process_callback(
    pool: &PgPool,
    config: &SenangPayConfig,
    callback: &SenangPayCallback,
) -> Result<Option<i32>> {
    config.verify_callback(callback)?;
    let provider_order_id = callback.order_id.trim();
    let _ = parse_provider_order_id(provider_order_id)?;

    let status = match callback.status_id.trim() {
        "1" => db::GatewayPaymentStatus::Captured,
        "0" => db::GatewayPaymentStatus::Failed,
        "2" => db::GatewayPaymentStatus::Pending,
        _ => bail!("Unknown senangPay payment status."),
    };
    let transaction_id = callback.transaction_id.trim();
    validate_transaction_fields(status, transaction_id, callback.message.trim())?;

    db::apply_gateway_payment_event(
        pool,
        "senangpay",
        provider_order_id,
        status,
        transaction_id,
        callback.message.trim(),
        callback.hash.trim(),
    )
    .await
}

/// Bounds the free-form callback fields before they reach the payments row: the transaction
/// identifier must look like a gateway reference (and be present when money actually moved),
/// and the stored message stays a short note rather than unbounded attacker-supplied text.
fn validate_transaction_fields(
    status: db::GatewayPaymentStatus,
    transaction_id: &str,
    message: &str,
) -> Result<()> {
    if transaction_id.len() > 64
        || !transaction_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        bail!("Invalid senangPay transaction identifier.");
    }
    if status == db::GatewayPaymentStatus::Captured && transaction_id.is_empty() {
        bail!("A senangPay transaction identifier is required to confirm capture.");
    }
    if message.len() > 256 {
        bail!("senangPay callback message is too long.");
    }
    Ok(())
}

impl PaymentGateway for SenangPayConfig {
    fn provider(&self) -> &'static str {
        "senangpay"
    }

    fn start_checkout<'a>(
        &'a self,
        pool: &'a PgPool,
        order: Order,
    ) -> GatewayFuture<'a, PaymentCheckout> {
        Box::pin(async move { start_checkout(pool, self, order).await })
    }
}

fn provider_order_id(order_id: i32) -> Result<String> {
    if order_id <= 0 {
        bail!("A valid order is required for payment.");
    }
    Ok(format!("{PROVIDER_ORDER_PREFIX}{order_id:010}"))
}

fn parse_provider_order_id(value: &str) -> Result<i32> {
    let Some(digits) = value.strip_prefix(PROVIDER_ORDER_PREFIX) else {
        bail!("Unknown senangPay order reference.");
    };
    if digits.len() != 10 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        bail!("Unknown senangPay order reference.");
    }
    let order_id = digits
        .parse::<i32>()
        .map_err(|_| anyhow!("Unknown senangPay order reference."))?;
    if order_id <= 0 || provider_order_id(order_id)? != value {
        bail!("Unknown senangPay order reference.");
    }
    Ok(order_id)
}

fn build_payment_url(
    config: &SenangPayConfig,
    order: &Order,
    provider_order_id: &str,
) -> Result<String> {
    let detail = format!("Ekoway_Order_{provider_order_id}");
    let amount = format!("{}.{:02}", order.total_cents / 100, order.total_cents % 100);
    let hash = config.sign(&format!(
        "{}{}{}{}",
        config.secret_key, detail, amount, provider_order_id
    ));

    let params = [
        ("detail", detail),
        ("amount", amount),
        ("order_id", provider_order_id.to_string()),
        ("hash", hash),
        ("name", order.customer_name.trim().to_string()),
        ("email", order.customer_email.trim().to_string()),
        ("phone", order.customer_phone.trim().to_string()),
    ];
    let query = params
        .iter()
        .map(|(key, value)| format!("{key}={}", form_encode(value)))
        .collect::<Vec<_>>()
        .join("&");

    Ok(format!("{}?{query}", config.payment_endpoint()))
}

fn form_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(char::from(byte));
            }
            b' ' => encoded.push('+'),
            _ => {
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }
    encoded
}

fn decode_hex(input: &str) -> Result<Vec<u8>> {
    if input.len() != 64 || !input.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("Invalid senangPay callback signature.");
    }
    (0..input.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&input[index..index + 2], 16))
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| anyhow!("Invalid senangPay callback signature."))
}

#[cfg(test)]
mod tests;
