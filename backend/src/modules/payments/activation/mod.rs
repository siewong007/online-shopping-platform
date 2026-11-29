use std::{env, fmt::Write as _};

use anyhow::{Result, bail};
use axum::http::{HeaderMap, StatusCode};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::{
    app_state::AppState,
    db,
    error::HttpError,
    modules::{audit, auth::model::AdminIdentity},
    security::generate_session_token,
};

use super::{
    dto::{CreateActivationGrantInput, IssuedActivationGrant},
    gateway::PaymentGateway,
};

/// Header carrying a controlled-mode authorization secret. Deliberately separate from the
/// customer and admin session headers: signing in must never grant payment activation.
pub const ACTIVATION_HEADER: &str = "x-payment-activation";

/// One message for every gate rejection, so a caller cannot tell an unknown secret from an
/// expired or already-spent one, nor `controlled` mode from `disabled`.
pub(crate) const GATE_REJECTION_MESSAGE: &str =
    "Online payment is not available right now. Please contact Ekoway Hardware.";

const AUDIT_ENTITY: &str = "payment_activation_grant";
const AUDIT_ACTOR: &str = "payment-activation";
const DEFAULT_GRANT_MINUTES: i32 = 15;
const MAX_GRANT_MINUTES: i32 = 60;
const MAX_LABEL_LENGTH: usize = 120;

/// How the deployment answers a new payment initiation. Resolved once at startup and carried in
/// [`AppState`], so the mode a request is judged by cannot be influenced by that request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PaymentActivationMode {
    /// Reject every new payment initiation.
    Disabled,
    /// Reject ordinary customers; admit a single valid short-lived UAT authorization.
    Controlled,
    /// Normal secure checkout for everyone.
    Public,
}

impl PaymentActivationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Controlled => "controlled",
            Self::Public => "public",
        }
    }

    /// Strict: only the three exact spellings are accepted. Anything else — including the
    /// plausible-looking `enabled`, `live`, `on` or `true` — is a configuration error rather than
    /// a value that gets rounded to the nearest mode.
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "disabled" => Ok(Self::Disabled),
            "controlled" => Ok(Self::Controlled),
            "public" => Ok(Self::Public),
            _ => bail!("PAYMENT_ACTIVATION_MODE must be `disabled`, `controlled` or `public`."),
        }
    }

    /// Fails closed twice over: an unset or blank setting resolves to `disabled`, and a set but
    /// unrecognised setting is an error the caller must surface — never `public`.
    pub fn resolve(value: Option<&str>) -> Result<Self> {
        match value.map(str::trim) {
            None | Some("") => Ok(Self::Disabled),
            Some(value) => Self::parse(value),
        }
    }

    /// Read at startup so an invalid value stops the process instead of surfacing as a runtime
    /// rejection nobody notices.
    pub fn from_environment() -> Result<Self> {
        Self::resolve(env::var("PAYMENT_ACTIVATION_MODE").ok().as_deref())
    }
}

/// Proof that the activation gate admitted this request. The fields are private and
/// [`authorize_checkout`] is the only constructor, so no code path can reach order creation, the
/// payment ledger, the stock hold or the gateway without having passed the gate first.
#[derive(Debug)]
pub struct PaymentInitiationApproval {
    mode: PaymentActivationMode,
    grant_id: Option<i64>,
}

impl PaymentInitiationApproval {
    pub fn mode(&self) -> PaymentActivationMode {
        self.mode
    }

    pub fn grant_id(&self) -> Option<i64> {
        self.grant_id
    }
}

/// The single entry point to a new gateway payment. The ordering is the security property:
///
/// 1. a closed gate is refused before any configuration or database work;
/// 2. the provider is resolved next — it is a pure configuration read, so failing closed here
///    cannot spend a single-use authorization on a checkout that could never have started;
/// 3. only then is the authorization atomically consumed, still ahead of every commerce mutation.
pub async fn authorize_checkout(
    state: &AppState,
    headers: &HeaderMap,
    configured_gateway: Result<Option<Box<dyn PaymentGateway>>>,
) -> Result<(Box<dyn PaymentGateway>, PaymentInitiationApproval), HttpError> {
    let mode = state.payment_activation_mode;
    if mode == PaymentActivationMode::Disabled {
        return Err(reject("payment activation mode is disabled"));
    }

    let gateway = match configured_gateway {
        Ok(Some(gateway)) => gateway,
        Ok(None) => {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Online payment is not configured yet. Please contact Ekoway Hardware.".to_string(),
            ));
        }
        Err(config_error) => {
            tracing::error!(%config_error, "payment gateway configuration is invalid");
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Online payment is temporarily unavailable. Please contact Ekoway Hardware."
                    .to_string(),
            ));
        }
    };

    let approval = match mode {
        // A stale authorization is neither honoured nor spent here: public checkout is already
        // the normal secure path, and consuming the secret would let anyone burn a live grant.
        PaymentActivationMode::Public => PaymentInitiationApproval {
            mode,
            grant_id: None,
        },
        PaymentActivationMode::Controlled => {
            let Some(secret) = presented_secret(headers) else {
                return Err(reject(
                    "controlled mode requires an activation authorization",
                ));
            };
            match db::consume_payment_activation_grant(&state.pool, &digest(&secret)).await {
                Ok(Some(grant_id)) => {
                    audit::service::record_event(
                        &state.pool,
                        AUDIT_ACTOR,
                        "consume",
                        AUDIT_ENTITY,
                        &grant_id.to_string(),
                        "controlled payment initiation authorized",
                    )
                    .await;
                    PaymentInitiationApproval {
                        mode,
                        grant_id: Some(grant_id),
                    }
                }
                Ok(None) => {
                    return Err(reject(
                        "activation authorization is unknown, expired or already used",
                    ));
                }
                Err(error) => {
                    tracing::error!(%error, "activation authorization lookup failed");
                    return Err(reject("activation authorization could not be verified"));
                }
            }
        }
        // Already refused above. Repeated rather than made `unreachable!` so that reordering this
        // function can only ever close the gate, never open it.
        PaymentActivationMode::Disabled => {
            return Err(reject("payment activation mode is disabled"));
        }
    };

    Ok((gateway, approval))
}

/// Links a spent authorization to the order it produced. Recorded after the checkout succeeds so
/// the audit trail answers "which order did this UAT grant create?" without a second lookup.
pub async fn record_authorized_checkout(
    pool: &PgPool,
    approval: &PaymentInitiationApproval,
    order_id: i32,
) {
    let Some(grant_id) = approval.grant_id else {
        return;
    };

    audit::service::record_event(
        pool,
        AUDIT_ACTOR,
        "checkout",
        AUDIT_ENTITY,
        &grant_id.to_string(),
        &format!("order #{order_id}"),
    )
    .await;
}

/// Mints a controlled-mode authorization. The raw secret is returned to the caller exactly once;
/// only its digest reaches the database, and neither the secret nor its digest is logged.
pub async fn issue_grant(
    pool: &PgPool,
    identity: &AdminIdentity,
    input: &CreateActivationGrantInput,
) -> Result<IssuedActivationGrant> {
    let minutes = input.expires_in_minutes.unwrap_or(DEFAULT_GRANT_MINUTES);
    if !(1..=MAX_GRANT_MINUTES).contains(&minutes) {
        bail!("Activation authorization must expire within 1 to {MAX_GRANT_MINUTES} minutes.");
    }

    let label = input.label.as_deref().unwrap_or_default().trim();
    if label.chars().count() > MAX_LABEL_LENGTH {
        bail!("Activation authorization label is too long.");
    }

    let secret = generate_session_token();
    let record = db::create_payment_activation_grant(
        pool,
        &db::NewPaymentActivationGrant {
            token_sha256: &digest(&secret),
            label,
            issued_by: &identity.username,
            expires_in_minutes: minutes,
        },
    )
    .await?;

    audit::service::record_event(
        pool,
        &identity.username,
        "issue",
        AUDIT_ENTITY,
        &record.id.to_string(),
        &format!("expires {} for {minutes} minutes", record.expires_at),
    )
    .await;

    Ok(IssuedActivationGrant {
        id: record.id,
        label: label.to_string(),
        expires_at: record.expires_at,
        authorization: secret,
    })
}

fn presented_secret(headers: &HeaderMap) -> Option<String> {
    headers
        .get(ACTIVATION_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Logs why the gate closed — never what was presented — and returns the uniform client message.
fn reject(reason: &'static str) -> HttpError {
    tracing::warn!(reason, "payment initiation rejected by the activation gate");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        GATE_REJECTION_MESSAGE.to_string(),
    )
}

fn digest(secret: &str) -> String {
    let bytes = Sha256::digest(secret.as_bytes());
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

#[cfg(test)]
mod tests;
