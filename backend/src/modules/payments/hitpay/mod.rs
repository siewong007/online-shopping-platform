use std::{env, fmt::Write, sync::OnceLock, time::Duration};

use anyhow::{Context, Result, anyhow, bail};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::{db, models::Order};

use super::gateway::{
    GatewayFuture, GatewayReconciliationResult, GatewayRefundInput, GatewayRefundResult,
    PaymentCheckout, PaymentGateway,
};

type HmacSha256 = Hmac<Sha256>;

const PROVIDER: &str = "hitpay";
const SANDBOX_API_BASE: &str = "https://api.sandbox.hit-pay.com";
const PRODUCTION_API_BASE: &str = "https://api.hit-pay.com";
const SANDBOX_CHECKOUT_HOSTS: &[&str] = &[
    "securecheckout.sandbox.hit-pay.com",
    "checkout.sandbox.hit-pay.com",
];
const PROVIDER_ORDER_PREFIX: &str = "EKW-";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HitPayMode {
    Sandbox,
    Production,
}

impl HitPayMode {
    fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "sandbox" => Ok(Self::Sandbox),
            "production" => Ok(Self::Production),
            _ => bail!("HITPAY_MODE must be `sandbox` or `production`."),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Sandbox => "sandbox",
            Self::Production => "production",
        }
    }
}

struct ResolvedHitPayEnvironment {
    mode: HitPayMode,
    api_key: String,
    webhook_salt: String,
    api_base: &'static str,
}

#[derive(Clone)]
pub struct HitPayConfig {
    mode: HitPayMode,
    api_key: String,
    webhook_salt: String,
    redirect_url: String,
    api_base: String,
    client: Client,
}

fn shared_http_client() -> Result<Client> {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .context("failed to build the HitPay HTTP client")?;
    let _ = CLIENT.set(client.clone());
    Ok(CLIENT.get().cloned().unwrap_or(client))
}

impl HitPayConfig {
    /// Mode-specific credentials are deliberately separate. Production mode refuses generic or
    /// sandbox credentials, so changing only `HITPAY_MODE` can never activate live payments.
    pub fn from_environment() -> Result<Option<Self>> {
        let Some(resolved) = resolve_environment(env_value)? else {
            return Ok(None);
        };

        let redirect_url = match env_value("HITPAY_REDIRECT_URL") {
            Some(value) => value,
            None => {
                let frontend = env::var("FRONTEND_ORIGIN")
                    .unwrap_or_else(|_| "http://localhost:5173".to_string());
                format!(
                    "{}/shop?payment_return=hitpay",
                    frontend.trim_end_matches('/')
                )
            }
        };
        validate_redirect_url(&redirect_url, resolved.mode)?;

        Ok(Some(Self {
            mode: resolved.mode,
            api_key: resolved.api_key,
            webhook_salt: resolved.webhook_salt,
            redirect_url,
            api_base: resolved.api_base.to_string(),
            client: shared_http_client().with_context(|| {
                format!(
                    "failed to build the HitPay {} HTTP client",
                    resolved.mode.label()
                )
            })?,
        }))
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{path}", self.api_base.trim_end_matches('/'))
    }

    fn verify_webhook_signature(&self, raw_body: &[u8], signature: &str) -> Result<()> {
        let received = decode_hex(signature.trim())?;
        let mut mac = HmacSha256::new_from_slice(self.webhook_salt.as_bytes())
            .expect("HMAC accepts keys of every size");
        mac.update(raw_body);
        mac.verify_slice(&received)
            .map_err(|_| anyhow!("Invalid HitPay webhook signature."))
    }

    #[cfg(test)]
    fn test_config(api_base: String) -> Self {
        Self {
            mode: HitPayMode::Sandbox,
            api_key: "test-api-key".to_string(),
            webhook_salt: "test-webhook-salt".to_string(),
            redirect_url: "http://localhost:5173/shop?payment_return=hitpay".to_string(),
            api_base,
            client: Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .expect("test client"),
        }
    }
}

#[derive(Debug, Deserialize)]
struct HitPayPaymentRequest {
    id: String,
    amount: Value,
    currency: String,
    status: String,
    reference_number: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    payments: Vec<HitPayPayment>,
}

#[derive(Debug, Deserialize)]
struct HitPayPayment {
    id: String,
    status: String,
    amount: Value,
    currency: String,
    #[serde(default)]
    status_reason: Option<String>,
    #[serde(default)]
    status_reason_code: Option<String>,
    #[serde(default)]
    refunded_amount: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct HitPayRefundResponse {
    id: String,
    payment_id: String,
    amount_refunded: Value,
    currency: String,
    status: String,
}

struct NormalizedEvent {
    provider_request_id: String,
    provider_payment_id: String,
    provider_order_id: String,
    amount_cents: i32,
    currency: String,
    status: db::GatewayPaymentStatus,
    message: String,
}

pub async fn start_checkout(
    pool: &PgPool,
    config: &HitPayConfig,
    order: Order,
) -> Result<PaymentCheckout> {
    if order.total_cents <= 0 {
        bail!("The checkout total must be greater than zero.");
    }
    let provider_order_id = provider_order_id(order.id)?;
    db::begin_gateway_payment_with_currency(
        pool,
        PROVIDER,
        order.id,
        &provider_order_id,
        order.total_cents,
        "MYR",
    )
    .await?;

    let amount = format_money(order.total_cents)?;
    let response = config
        .client
        .post(config.endpoint("/v1/payment-requests"))
        .header("X-BUSINESS-API-KEY", &config.api_key)
        .header("X-Requested-With", "XMLHttpRequest")
        .form(&[
            ("amount", amount.as_str()),
            ("currency", "MYR"),
            ("email", order.customer_email.as_str()),
            ("name", order.customer_name.as_str()),
            ("phone", order.customer_phone.as_str()),
            ("purpose", "Ekoway Hardware online order"),
            ("reference_number", provider_order_id.as_str()),
            ("redirect_url", config.redirect_url.as_str()),
            ("allow_repeated_payments", "false"),
            // HitPay's current parser accepts the documented `mins`, `hours` and `days`
            // units. Keep this aligned with the local 60-minute stock reservation.
            ("expires_after", "60 mins"),
        ])
        .send()
        .await
        .with_context(|| {
            format!(
                "HitPay {} payment-request connection failed",
                config.mode.label()
            )
        })?;
    if !response.status().is_success() {
        let status = response.status();
        if !status.is_server_error()
            && !matches!(
                status,
                reqwest::StatusCode::REQUEST_TIMEOUT | reqwest::StatusCode::TOO_MANY_REQUESTS
            )
        {
            let _ = db::cleanup_unbound_gateway_payment(pool, PROVIDER, order.id).await;
        }
        bail!("HitPay rejected the payment request (HTTP {status}).");
    }
    let response: HitPayPaymentRequest = response
        .json()
        .await
        .context("HitPay returned an invalid payment-request response")?;
    validate_created_request(
        &response,
        &provider_order_id,
        order.total_cents,
        config.mode,
    )?;

    db::bind_gateway_payment_request(
        pool,
        PROVIDER,
        &provider_order_id,
        &response.id,
        order.total_cents,
        "MYR",
    )
    .await?;

    Ok(PaymentCheckout {
        order,
        payment_url: response.url,
        provider: PROVIDER.to_string(),
    })
}

fn extract_provider_refunded(request: &HitPayPaymentRequest) -> (Option<i32>, bool) {
    let mut provider_refunded_total: i64 = 0;
    let mut has_refunded_amount = false;
    for payment in &request.payments {
        if let Some(refunded_val) = payment.refunded_amount.as_ref()
            && let Ok(cents) = money_to_cents(refunded_val)
        {
            provider_refunded_total += i64::from(cents.max(0));
            has_refunded_amount = true;
        }
    }
    let provider_refunded_cents =
        has_refunded_amount.then(|| i32::try_from(provider_refunded_total).unwrap_or(i32::MAX));
    let provider_reports_refunded = request.status.trim().eq_ignore_ascii_case("refunded");
    (provider_refunded_cents, provider_reports_refunded)
}

pub async fn process_webhook(
    pool: &PgPool,
    config: &HitPayConfig,
    signature: &str,
    event_type: &str,
    event_object: &str,
    raw_body: &[u8],
) -> Result<db::VerifiedGatewayEventOutcome> {
    config.verify_webhook_signature(raw_body, signature)?;
    if event_object.trim() != "payment_request" {
        bail!("Unsupported HitPay webhook object.");
    }
    let request: HitPayPaymentRequest =
        serde_json::from_slice(raw_body).context("HitPay webhook body is not valid JSON")?;
    let normalized = normalize_payment_request(&request, Some(event_type))?;
    let payload_sha256 = sha256_hex(raw_body);
    let event_key = format!(
        "{}:{}:{}:{}",
        normalized.provider_request_id,
        event_type.trim().to_ascii_lowercase(),
        normalized.provider_payment_id,
        payload_sha256
    );
    let mut outcome = db::apply_verified_gateway_payment_event(
        pool,
        &db::VerifiedGatewayPaymentEvent {
            provider: PROVIDER,
            event_key: &event_key,
            provider_order_id: &normalized.provider_order_id,
            provider_request_id: &normalized.provider_request_id,
            provider_payment_id: &normalized.provider_payment_id,
            amount_cents: normalized.amount_cents,
            currency: &normalized.currency,
            status: normalized.status,
            message: &normalized.message,
            payload_sha256: &payload_sha256,
        },
    )
    .await?;

    if outcome.event == db::GatewayEventOutcome::Applied {
        let (provider_refunded_cents, provider_reports_refunded) =
            extract_provider_refunded(&request);
        let top_status = request.status.trim().to_ascii_lowercase();
        if (provider_refunded_cents.is_some_and(|cents| cents > 0)
            || provider_reports_refunded
            || matches!(top_status.as_str(), "refunded" | "partially_refunded"))
            && let Some((payment_id, order_id)) = db::fetch_gateway_payment_id_by_request(
                pool,
                PROVIDER,
                &normalized.provider_request_id,
            )
            .await?
        {
            let newly_refunded = db::settle_reconciled_gateway_refunds_with_delta(
                pool,
                payment_id,
                provider_refunded_cents,
                provider_reports_refunded,
            )
            .await?;
            if newly_refunded > 0 {
                outcome.newly_refunded = Some((order_id, newly_refunded));
            }
        }
    }

    Ok(outcome)
}

async fn reconcile_payment(
    pool: &PgPool,
    config: &HitPayConfig,
    payment_id: i32,
) -> Result<GatewayReconciliationResult> {
    let before = db::fetch_gateway_payment(pool, payment_id).await?;
    if before.provider != PROVIDER || before.provider_request_id.is_empty() {
        bail!("Payment is not a bound HitPay payment.");
    }
    let response = config
        .client
        .get(config.endpoint(&format!(
            "/v1/payment-requests/{}",
            before.provider_request_id
        )))
        .header("X-BUSINESS-API-KEY", &config.api_key)
        .send()
        .await
        .with_context(|| {
            format!(
                "HitPay {} reconciliation connection failed",
                config.mode.label()
            )
        })?;
    if !response.status().is_success() {
        bail!("HitPay reconciliation failed (HTTP {}).", response.status());
    }
    let raw = response
        .bytes()
        .await
        .context("HitPay reconciliation response could not be read")?;
    let request: HitPayPaymentRequest =
        serde_json::from_slice(&raw).context("HitPay reconciliation returned invalid JSON")?;
    let normalized = normalize_payment_request(&request, None)?;
    let payload_sha256 = sha256_hex(&raw);
    let event_key = format!(
        "reconcile:{}:{}:{}:{}",
        normalized.provider_request_id,
        request.status.trim().to_ascii_lowercase(),
        normalized.provider_payment_id,
        payload_sha256
    );
    let outcome = db::apply_verified_gateway_payment_event(
        pool,
        &db::VerifiedGatewayPaymentEvent {
            provider: PROVIDER,
            event_key: &event_key,
            provider_order_id: &normalized.provider_order_id,
            provider_request_id: &normalized.provider_request_id,
            provider_payment_id: &normalized.provider_payment_id,
            amount_cents: normalized.amount_cents,
            currency: &normalized.currency,
            status: normalized.status,
            message: &normalized.message,
            payload_sha256: &payload_sha256,
        },
    )
    .await?;
    let (provider_refunded_cents, provider_reports_refunded) = extract_provider_refunded(&request);
    db::settle_reconciled_gateway_refunds(
        pool,
        payment_id,
        provider_refunded_cents,
        provider_reports_refunded,
    )
    .await?;
    let after = db::fetch_gateway_payment(pool, payment_id).await?;
    let newly_captured = outcome.newly_captured_order_id.is_some();
    let newly_refunded_cents = (after.amount_refunded_cents - before.amount_refunded_cents).max(0);
    let changed = newly_captured
        || newly_refunded_cents > 0
        || (before.status != after.status && after.status != "Captured");
    Ok(GatewayReconciliationResult {
        payment_id,
        provider: PROVIDER.to_string(),
        changed,
        status: after.status,
        newly_captured,
        newly_refunded_cents,
    })
}

async fn refund_payment(
    pool: &PgPool,
    config: &HitPayConfig,
    input: GatewayRefundInput,
) -> Result<GatewayRefundResult> {
    let prepared = db::prepare_gateway_refund(
        pool,
        input.payment_id,
        PROVIDER,
        input.amount_cents,
        &input.idempotency_key,
        &input.requested_by,
    )
    .await?;

    if let Some(existing_status) = prepared.existing_status.as_deref() {
        return match existing_status {
            "Succeeded" => Ok(GatewayRefundResult {
                payment_id: input.payment_id,
                provider: PROVIDER.to_string(),
                provider_refund_id: prepared.existing_provider_refund_id,
                amount_cents: prepared.amount_cents,
                currency: prepared.currency,
                status: "Succeeded".to_string(),
                duplicate: true,
            }),
            "Pending" | "Unknown" => bail!(
                "This refund has an unresolved provider result and must be reconciled before retrying."
            ),
            "Failed" => {
                bail!("This refund attempt already failed; use a new idempotency key after review.")
            }
            _ => bail!("Refund ledger contains an unsupported status."),
        };
    }

    let amount = format_money(prepared.amount_cents)?;
    let response = match config
        .client
        .post(config.endpoint("/v1/refund"))
        .header("X-BUSINESS-API-KEY", &config.api_key)
        .header("X-Requested-With", "XMLHttpRequest")
        .form(&[
            ("amount", amount.as_str()),
            ("payment_id", prepared.payment.provider_payment_id.as_str()),
        ])
        .send()
        .await
    {
        Ok(response) => response,
        Err(_) => {
            db::fail_gateway_refund(
                pool,
                prepared.refund_id,
                "Provider outcome is unknown after a connection failure.",
                true,
            )
            .await?;
            bail!("HitPay refund outcome is unknown; reconcile it before retrying.");
        }
    };
    if !response.status().is_success() {
        let status = response.status();
        let uncertain = status.is_server_error()
            || matches!(
                status,
                reqwest::StatusCode::REQUEST_TIMEOUT | reqwest::StatusCode::TOO_MANY_REQUESTS
            );
        db::fail_gateway_refund(
            pool,
            prepared.refund_id,
            &format!("HitPay rejected the refund (HTTP {status})."),
            uncertain,
        )
        .await?;
        bail!("HitPay rejected the refund (HTTP {status}).");
    }
    let response: HitPayRefundResponse = match response.json().await {
        Ok(parsed) => parsed,
        Err(err) => {
            let reason = format!("HitPay returned an invalid refund response: {err}");
            let _ = db::fail_gateway_refund(pool, prepared.refund_id, &reason, true).await;
            return Err(err).context("HitPay returned an invalid refund response");
        }
    };
    let response_amount = match money_to_cents(&response.amount_refunded) {
        Ok(amount) => amount,
        Err(err) => {
            let reason = format!("HitPay returned an invalid refund amount: {err}");
            let _ = db::fail_gateway_refund(pool, prepared.refund_id, &reason, true).await;
            return Err(err);
        }
    };
    let refund_status_lower = response.status.trim().to_ascii_lowercase();
    if refund_status_lower != "succeeded" {
        let uncertain = !matches!(
            refund_status_lower.as_str(),
            "failed" | "rejected" | "cancelled" | "canceled"
        );
        db::fail_gateway_refund(
            pool,
            prepared.refund_id,
            &format!("HitPay returned refund status '{refund_status_lower}'."),
            uncertain,
        )
        .await?;
        if uncertain {
            bail!("HitPay refund is still processing or uncertain; reconcile before retrying.");
        }
        bail!("HitPay did not complete the refund.");
    }
    if let Err(err) = db::complete_gateway_refund(
        pool,
        prepared.refund_id,
        &response.id,
        &response.payment_id,
        response_amount,
        &response.currency,
    )
    .await
    {
        let reason = format!("Failed to persist completed HitPay refund: {err}");
        let _ = db::fail_gateway_refund(pool, prepared.refund_id, &reason, true).await;
        return Err(err);
    }
    Ok(GatewayRefundResult {
        payment_id: input.payment_id,
        provider: PROVIDER.to_string(),
        provider_refund_id: response.id,
        amount_cents: response_amount,
        currency: response.currency.to_ascii_uppercase(),
        status: "Succeeded".to_string(),
        duplicate: false,
    })
}

impl PaymentGateway for HitPayConfig {
    fn provider(&self) -> &'static str {
        PROVIDER
    }

    fn start_checkout<'a>(
        &'a self,
        pool: &'a PgPool,
        order: Order,
    ) -> GatewayFuture<'a, PaymentCheckout> {
        Box::pin(async move { start_checkout(pool, self, order).await })
    }

    fn reconcile<'a>(
        &'a self,
        pool: &'a PgPool,
        payment_id: i32,
    ) -> GatewayFuture<'a, GatewayReconciliationResult> {
        Box::pin(async move { reconcile_payment(pool, self, payment_id).await })
    }

    fn refund<'a>(
        &'a self,
        pool: &'a PgPool,
        input: GatewayRefundInput,
    ) -> GatewayFuture<'a, GatewayRefundResult> {
        Box::pin(async move { refund_payment(pool, self, input).await })
    }
}

fn validate_created_request(
    response: &HitPayPaymentRequest,
    provider_order_id: &str,
    amount_cents: i32,
    mode: HitPayMode,
) -> Result<()> {
    if response.id.trim().is_empty()
        || response.reference_number.trim() != provider_order_id
        || money_to_cents(&response.amount)? != amount_cents
        || !response.currency.trim().eq_ignore_ascii_case("MYR")
        || !response.status.trim().eq_ignore_ascii_case("pending")
    {
        bail!("HitPay payment-request response does not match the order.");
    }
    let url = Url::parse(response.url.trim()).context("HitPay returned an invalid checkout URL")?;
    let valid_host = url
        .host_str()
        .is_some_and(|host| checkout_host_is_allowed(mode, host));
    if url.scheme() != "https" || !valid_host {
        bail!("HitPay returned a checkout URL outside the selected environment.");
    }
    Ok(())
}

fn checkout_host_is_allowed(mode: HitPayMode, host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    match mode {
        HitPayMode::Sandbox => SANDBOX_CHECKOUT_HOSTS.contains(&host.as_str()),
        HitPayMode::Production => {
            (host == "hit-pay.com" || host.ends_with(".hit-pay.com"))
                && host != "sandbox.hit-pay.com"
                && !host.contains(".sandbox.hit-pay.com")
        }
    }
}

fn normalize_payment_request(
    request: &HitPayPaymentRequest,
    webhook_event_type: Option<&str>,
) -> Result<NormalizedEvent> {
    let provider_request_id = request.id.trim();
    let provider_order_id = request.reference_number.trim();
    parse_provider_order_id(provider_order_id)?;
    if provider_request_id.is_empty() {
        bail!("HitPay event is missing its payment request identifier.");
    }
    let amount_cents = money_to_cents(&request.amount)?;
    let currency = request.currency.trim().to_ascii_uppercase();
    let top_status = request.status.trim().to_ascii_lowercase();
    if let Some(event_type) = webhook_event_type
        && event_type.trim().to_ascii_lowercase() != top_status
    {
        bail!("HitPay webhook headers and body status do not match.");
    }

    let (status, payment_id, message) = match top_status.as_str() {
        "completed" | "refunded" | "partially_refunded" => {
            let succeeded: Vec<&HitPayPayment> = request
                .payments
                .iter()
                .filter(|payment| {
                    matches!(
                        payment.status.trim().to_ascii_lowercase().as_str(),
                        "succeeded" | "refunded" | "partially_refunded"
                    )
                })
                .collect();
            if succeeded.len() != 1 {
                bail!("Completed HitPay event does not contain exactly one successful payment.");
            }
            validate_child_payment(succeeded[0], amount_cents, &currency)?;
            (
                db::GatewayPaymentStatus::Captured,
                succeeded[0].id.trim().to_string(),
                "HitPay payment completed.".to_string(),
            )
        }
        "failed" => {
            let failed = request
                .payments
                .iter()
                .find(|payment| payment.status.trim().eq_ignore_ascii_case("failed"));
            if let Some(payment) = failed {
                validate_child_payment(payment, amount_cents, &currency)?;
            }
            let message = failed
                .map(|payment| {
                    payment
                        .status_reason
                        .as_deref()
                        .map(str::trim)
                        .filter(|reason| !reason.is_empty())
                        .or_else(|| {
                            payment
                                .status_reason_code
                                .as_deref()
                                .map(str::trim)
                                .filter(|reason| !reason.is_empty())
                        })
                        .unwrap_or("HitPay payment failed.")
                })
                .unwrap_or("HitPay payment failed.")
                .to_string();
            (
                db::GatewayPaymentStatus::Failed,
                failed
                    .map(|payment| payment.id.trim().to_string())
                    .unwrap_or_default(),
                message,
            )
        }
        "pending" => (
            db::GatewayPaymentStatus::Pending,
            String::new(),
            "HitPay payment remains pending.".to_string(),
        ),
        "expired" | "canceled" | "inactive" => (
            db::GatewayPaymentStatus::Failed,
            String::new(),
            format!("HitPay payment request is {top_status}."),
        ),
        _ => bail!("Unknown HitPay payment request status."),
    };
    Ok(NormalizedEvent {
        provider_request_id: provider_request_id.to_string(),
        provider_payment_id: payment_id,
        provider_order_id: provider_order_id.to_string(),
        amount_cents,
        currency,
        status,
        message,
    })
}

fn validate_child_payment(
    payment: &HitPayPayment,
    expected_amount_cents: i32,
    expected_currency: &str,
) -> Result<()> {
    if payment.id.trim().is_empty()
        || money_to_cents(&payment.amount)? != expected_amount_cents
        || !payment
            .currency
            .trim()
            .eq_ignore_ascii_case(expected_currency)
    {
        bail!("HitPay payment identifier, amount or currency is inconsistent.");
    }
    Ok(())
}

fn money_to_cents(value: &Value) -> Result<i32> {
    let raw = match value {
        Value::String(value) => value.trim().to_string(),
        Value::Number(value) => value.to_string(),
        _ => bail!("Payment amount is invalid."),
    };
    let (whole, fraction) = raw.split_once('.').unwrap_or((&raw, ""));
    if whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || fraction.len() > 2
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        bail!("Payment amount is invalid.");
    }
    let whole = whole
        .parse::<i64>()
        .map_err(|_| anyhow!("Payment amount is invalid."))?;
    let fraction = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<i64>()? * 10,
        2 => fraction.parse::<i64>()?,
        _ => unreachable!(),
    };
    let cents = whole
        .checked_mul(100)
        .and_then(|value| value.checked_add(fraction))
        .ok_or_else(|| anyhow!("Payment amount exceeds the supported maximum."))?;
    i32::try_from(cents).map_err(|_| anyhow!("Payment amount exceeds the supported maximum."))
}

fn format_money(cents: i32) -> Result<String> {
    if cents <= 0 {
        bail!("Payment amount must be greater than zero.");
    }
    Ok(format!("{}.{:02}", cents / 100, cents % 100))
}

fn provider_order_id(order_id: i32) -> Result<String> {
    if order_id <= 0 {
        bail!("A valid order is required for payment.");
    }
    Ok(format!("{PROVIDER_ORDER_PREFIX}{order_id}"))
}

fn parse_provider_order_id(value: &str) -> Result<i32> {
    let Some(order_id) = value.strip_prefix(PROVIDER_ORDER_PREFIX) else {
        bail!("Unknown HitPay order reference.");
    };
    let order_id = order_id
        .parse::<i32>()
        .map_err(|_| anyhow!("Unknown HitPay order reference."))?;
    if order_id <= 0 || provider_order_id(order_id)? != value {
        bail!("Unknown HitPay order reference.");
    }
    Ok(order_id)
}

fn env_value(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn resolve_environment(
    get: impl Fn(&str) -> Option<String>,
) -> Result<Option<ResolvedHitPayEnvironment>> {
    let mode = HitPayMode::parse(get("HITPAY_MODE").as_deref().unwrap_or("sandbox"))?;
    let generic_api_key = get("HITPAY_API_KEY");
    let generic_salt = get("HITPAY_WEBHOOK_SALT").or_else(|| get("HITPAY_SALT"));
    let sandbox_api_key = get("HITPAY_SANDBOX_API_KEY");
    let sandbox_salt = get("HITPAY_SANDBOX_WEBHOOK_SALT");
    let production_api_key = get("HITPAY_PRODUCTION_API_KEY");
    let production_salt = get("HITPAY_PRODUCTION_WEBHOOK_SALT");

    let (api_key, webhook_salt, api_base, configured_url) = match mode {
        HitPayMode::Sandbox => {
            if production_api_key.is_some() || production_salt.is_some() {
                bail!("Production HitPay credentials cannot be loaded in sandbox mode.");
            }
            (
                sandbox_api_key.or(generic_api_key),
                sandbox_salt.or(generic_salt),
                SANDBOX_API_BASE,
                get("HITPAY_SANDBOX_API_URL").or_else(|| get("HITPAY_API_URL")),
            )
        }
        HitPayMode::Production => {
            if generic_api_key.is_some()
                || generic_salt.is_some()
                || sandbox_api_key.is_some()
                || sandbox_salt.is_some()
                || get("HITPAY_SANDBOX_API_URL").is_some()
            {
                bail!("Sandbox or generic HitPay credentials cannot be loaded in production mode.");
            }
            (
                production_api_key,
                production_salt,
                PRODUCTION_API_BASE,
                get("HITPAY_PRODUCTION_API_URL").or_else(|| get("HITPAY_API_URL")),
            )
        }
    };

    if let Some(configured_url) = configured_url
        && configured_url.trim_end_matches('/') != api_base
    {
        bail!("HITPAY API URL does not match HITPAY_MODE.");
    }
    match (api_key, webhook_salt) {
        (None, None) => Ok(None),
        (Some(api_key), Some(webhook_salt)) => Ok(Some(ResolvedHitPayEnvironment {
            mode,
            api_key,
            webhook_salt,
            api_base,
        })),
        _ => bail!("HitPay API key and webhook salt must be configured together."),
    }
}

fn validate_redirect_url(value: &str, mode: HitPayMode) -> Result<()> {
    let url = Url::parse(value).context("HITPAY_REDIRECT_URL is not a valid URL")?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        bail!("HITPAY_REDIRECT_URL must be an absolute HTTP or HTTPS URL.");
    }
    if mode == HitPayMode::Production && url.scheme() != "https" {
        bail!("HITPAY_REDIRECT_URL must use HTTPS in production mode.");
    }
    Ok(())
}

fn decode_hex(value: &str) -> Result<Vec<u8>> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("Invalid HitPay webhook signature.");
    }
    value
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let text = std::str::from_utf8(pair).expect("hex is ASCII");
            u8::from_str_radix(text, 16).map_err(|_| anyhow!("Invalid HitPay webhook signature."))
        })
        .collect()
}

fn sha256_hex(value: &[u8]) -> String {
    let bytes = Sha256::digest(value);
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

#[cfg(test)]
mod tests;
