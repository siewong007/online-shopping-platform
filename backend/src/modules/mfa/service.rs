use std::{
    collections::HashMap,
    sync::{Arc, Mutex as StdMutex, OnceLock},
};

use anyhow::{Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};
use rand::{TryRng, rngs::SysRng};

fn fill_random(bytes: &mut [u8]) {
    SysRng
        .try_fill_bytes(bytes)
        .expect("system random number generator is available");
}
use sqlx::PgPool;
use tokio::sync::Mutex as AsyncMutex;

use crate::{
    db,
    error::HttpError,
    models::{AdminAuthPayload, AdminIdentity},
    modules::mfa::dto,
    security,
};

fn challenge_verify_lock(token_hash: &str) -> Arc<AsyncMutex<()>> {
    static LOCKS: OnceLock<StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| StdMutex::new(HashMap::new()));
    let mut guard = map
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() > 2048 {
        guard.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    guard
        .entry(token_hash.to_string())
        .or_insert_with(|| Arc::new(AsyncMutex::new(())))
        .clone()
}

fn mfa_disable_lock(user_id: i32) -> Arc<AsyncMutex<()>> {
    static LOCKS: OnceLock<StdMutex<HashMap<i32, Arc<AsyncMutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| StdMutex::new(HashMap::new()));
    let mut guard = map
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() > 2048 {
        guard.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    guard
        .entry(user_id)
        .or_insert_with(|| Arc::new(AsyncMutex::new(())))
        .clone()
}

fn mfa_enrollment_lock(user_id: i32) -> Arc<AsyncMutex<()>> {
    static LOCKS: OnceLock<StdMutex<HashMap<i32, Arc<AsyncMutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| StdMutex::new(HashMap::new()));
    let mut guard = map
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() > 2048 {
        guard.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    guard
        .entry(user_id)
        .or_insert_with(|| Arc::new(AsyncMutex::new(())))
        .clone()
}

const CHALLENGE_TOKEN_BYTES: usize = 32;
const LOGIN_CHALLENGE_SECONDS: i64 = 300;
const ENROLLMENT_CHALLENGE_SECONDS: i64 = 900;
const RECOVERY_CODE_COUNT: usize = 10;
const TOTP_STEP_SECONDS: u64 = 30;
const TOTP_ALLOWED_STEP_DRIFT: u64 = 1;
const SECRET_BYTES: usize = 20;

/// Master key for encrypting TOTP secrets at rest. Fail-closed: without it enrollment is
/// unavailable and an already-enrolled admin cannot complete login — the operator restores the
/// key; the factor is never bypassed.
#[derive(Clone)]
pub struct MfaConfig {
    key: Option<[u8; 32]>,
}

impl MfaConfig {
    pub fn from_environment() -> Result<Self> {
        let raw = std::env::var("MFA_ENCRYPTION_KEY")
            .unwrap_or_default()
            .trim()
            .to_string();
        if raw.is_empty() {
            return Ok(Self { key: None });
        }
        // Hex is tried first because many hex strings are also valid (wrong-length) base64.
        // A standard-base64 key that contains characters outside the hex alphabet still takes
        // the base64 path; a key made purely of hex characters is read as hex by definition.
        let decoded = decode_hex_str(&raw)
            .or_else(|_| {
                BASE64
                    .decode(&raw)
                    .map_err(|_| anyhow::anyhow!("not base64 either"))
            })
            .map_err(|_| anyhow::anyhow!("MFA_ENCRYPTION_KEY must be base64 or hex"))?;
        let key: [u8; 32] = decoded
            .try_into()
            .map_err(|_| anyhow::anyhow!("MFA_ENCRYPTION_KEY must decode to exactly 32 bytes"))?;
        Ok(Self { key: Some(key) })
    }

    pub fn disabled() -> Self {
        Self { key: None }
    }

    /// Explicit-key constructor used by deployments that inject configuration programmatically
    /// and by the integration suite's fixed test key.
    pub fn from_raw_key(key: [u8; 32]) -> Self {
        Self { key: Some(key) }
    }

    fn encryption_key(&self) -> Result<&[u8; 32]> {
        self.key.as_ref().ok_or_else(|| {
            anyhow::anyhow!(
                "MFA is enrolled but MFA_ENCRYPTION_KEY is not configured; refusing to weaken authentication"
            )
        })
    }

    pub fn is_enabled(&self) -> bool {
        self.key.is_some()
    }
}

fn decode_hex_str(raw: &str) -> Result<Vec<u8>> {
    if !raw.len().is_multiple_of(2) || !raw.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("not hex");
    }
    (0..raw.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&raw[index..index + 2], 16).map_err(|_| anyhow::anyhow!("not hex"))
        })
        .collect()
}

fn mfa_v2_aad(admin_user_id: i32) -> Vec<u8> {
    format!("admin_mfa_v2:{admin_user_id}").into_bytes()
}

fn encrypt_secret_v2(
    key: &[u8; 32],
    plaintext: &[u8],
    admin_user_id: i32,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let cipher = XChaCha20Poly1305::new_from_slice(key)
        .map_err(|_| anyhow::anyhow!("MFA encryption key has the wrong length"))?;
    let mut nonce_bytes = [0_u8; 24];
    fill_random(&mut nonce_bytes);
    let aad = mfa_v2_aad(admin_user_id);
    let ciphertext = cipher
        .encrypt(
            (&nonce_bytes).into(),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| anyhow::anyhow!("MFA secret encryption failed"))?;
    Ok((ciphertext, nonce_bytes.to_vec()))
}

fn decrypt_secret_with_version(
    key: &[u8; 32],
    ciphertext: &[u8],
    nonce: &[u8],
    key_version: i16,
    admin_user_id: i32,
) -> Result<Vec<u8>> {
    let cipher = XChaCha20Poly1305::new_from_slice(key)
        .map_err(|_| anyhow::anyhow!("MFA encryption key has the wrong length"))?;
    let nonce: [u8; 24] = nonce
        .try_into()
        .map_err(|_| anyhow::anyhow!("stored MFA nonce is malformed"))?;
    let aad_storage;
    let aad: &[u8] = if key_version >= 2 {
        aad_storage = mfa_v2_aad(admin_user_id);
        &aad_storage
    } else {
        &[]
    };
    cipher
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| anyhow::anyhow!("stored MFA secret could not be decrypted with this key"))
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn random_token() -> String {
    let mut bytes = vec![0_u8; CHALLENGE_TOKEN_BYTES];
    fill_random(&mut bytes);
    hex_encode(&bytes)
}

fn token_hash(token: &str) -> String {
    security::sha256_hex(token.as_bytes())
}

/// Unambiguous alphabet (no 0/O/1/I/L), grouped xxxxx-xxxxx.
const RECOVERY_ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";

fn generate_recovery_code() -> String {
    const ALPHABET: &[u8] = RECOVERY_ALPHABET;
    let limit = 256 - (256 % ALPHABET.len());
    let mut chars = [0_u8; 10];
    let mut random_bytes = [0_u8; 16];
    let mut filled = 0;
    while filled < chars.len() {
        fill_random(&mut random_bytes);
        for &byte in &random_bytes {
            if (byte as usize) < limit {
                chars[filled] = ALPHABET[(byte as usize) % ALPHABET.len()];
                filled += 1;
                if filled == chars.len() {
                    break;
                }
            }
        }
    }
    format!(
        "{}-{}",
        std::str::from_utf8(&chars[..5]).expect("alphabet is ascii"),
        std::str::from_utf8(&chars[5..]).expect("alphabet is ascii"),
    )
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn build_totp(
    secret: &[u8],
    issuer: Option<String>,
    account_name: String,
) -> Result<totp_rs::Totp> {
    totp_rs::Builder::new()
        .with_algorithm(totp_rs::Algorithm::SHA1)
        .with_digits(6)
        .with_skew(TOTP_ALLOWED_STEP_DRIFT as u16)
        .with_step_duration(TOTP_STEP_SECONDS)
        .with_secret(secret.to_vec())
        .with_issuer(issuer)
        .with_account_name(account_name)
        .build()
        .map_err(|error| anyhow::anyhow!("TOTP parameters are invalid: {error}"))
}

/// Verifies `code` against the current and adjacent time steps using constant-time byte
/// comparisons across all drift steps, returning the matched step index so replays can be rejected.
fn verify_totp_code(totp: &totp_rs::Totp, code: &str) -> Option<i64> {
    let now_step = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs()
        / TOTP_STEP_SECONDS;
    let normalized = code.trim().replace(' ', "");
    let mut matched = None;
    for offset in 0..=TOTP_ALLOWED_STEP_DRIFT * 2 {
        let step = (now_step + offset).saturating_sub(TOTP_ALLOWED_STEP_DRIFT);
        let candidate = totp.generate(step * TOTP_STEP_SECONDS).to_string();
        if constant_time_eq(normalized.as_bytes(), candidate.as_bytes()) && matched.is_none() {
            matched = Some(step as i64);
        }
    }
    matched
}

fn map_mfa_error(context: &'static str) -> impl Fn(anyhow::Error) -> HttpError {
    move |error| {
        if crate::security::is_argon2_busy_error(&error) {
            tracing::warn!(%error, context, "admin MFA throttled by Argon2 concurrency guard");
            return (
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                "Authentication service is temporarily busy. Please try again shortly.".to_string(),
            );
        }
        tracing::error!(%error, context, "admin MFA operation failed");
        (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "Multi-factor authentication is unavailable.".to_string(),
        )
    }
}

pub async fn begin_enrollment(
    pool: &PgPool,
    identity: &AdminIdentity,
    config: &MfaConfig,
    current_password: &str,
    source_ip: &str,
) -> Result<dto::AdminMfaEnrollmentStart, HttpError> {
    let lock = mfa_enrollment_lock(identity.user_id);
    let _guard = lock.lock().await;

    let throttle_key = format!("mfaenroll:{}", identity.username);
    let (failures_for_user, failures_from_ip) =
        db::count_recent_admin_login_failures(pool, &throttle_key, source_ip)
            .await
            .map_err(map_mfa_error("enrollment start"))?;
    if failures_for_user >= 5 || failures_from_ip >= 20 {
        return Err((
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "Too many failed multi-factor confirmation attempts. Try again later.".to_string(),
        ));
    }

    let key = config
        .encryption_key()
        .map_err(map_mfa_error("enrollment start"))?;

    let admin_user = db::fetch_admin_user_by_username(pool, &identity.username)
        .await
        .map_err(map_mfa_error("enrollment start"))?
        .filter(|user| user.is_active);
    let active_hash = admin_user.map(|user| user.password_hash);
    let password_ok = !current_password.is_empty()
        && current_password.len() <= 128
        && security::verify_admin_password_or_dummy_async(
            current_password.to_string(),
            active_hash,
        )
        .await
        .map_err(map_mfa_error("enrollment start"))?;
    if !password_ok {
        let _ = db::record_admin_login_failure(pool, &throttle_key, source_ip).await;
        return Err((
            axum::http::StatusCode::UNAUTHORIZED,
            "Current password is incorrect.".to_string(),
        ));
    }
    let _ = db::clear_admin_login_failures(pool, &throttle_key, source_ip).await;

    if db::fetch_active_admin_factor(pool, identity.user_id)
        .await
        .map_err(map_mfa_error("enrollment start"))?
        .is_some()
    {
        return Err((
            axum::http::StatusCode::CONFLICT,
            "Multi-factor authentication is already enabled. Disable it first to enroll a new authenticator.".to_string(),
        ));
    }
    // At most one live QR at a time.
    db::expire_admin_mfa_enrollment_challenges(pool, identity.user_id)
        .await
        .map_err(map_mfa_error("enrollment start"))?;

    let mut secret = vec![0_u8; SECRET_BYTES];
    fill_random(&mut secret);
    let totp = build_totp(
        &secret,
        Some("Ekoway Hardware".to_string()),
        identity.username.clone(),
    )
    .map_err(map_mfa_error("enrollment start"))?;
    let otpauth_url = totp
        .to_url()
        .map_err(|error| anyhow::anyhow!("TOTP otpauth URL generation failed: {error}"))
        .map_err(map_mfa_error("enrollment start"))?;
    let secret_base32 = totp.secret().to_base32();

    let (ciphertext, nonce) = encrypt_secret_v2(key, &secret, identity.user_id)
        .map_err(map_mfa_error("enrollment start"))?;
    // The pending secret lives server-side in an enrollment challenge; the client confirms by
    // typing a code, so the challenge token never leaves the server.
    db::insert_admin_mfa_challenge(
        pool,
        db::NewAdminMfaChallenge {
            admin_user_id: identity.user_id,
            purpose: "enrollment",
            token_hash: &token_hash(&random_token()),
            secret_ciphertext: Some(&ciphertext),
            nonce: Some(&nonce),
            expires_in_seconds: ENROLLMENT_CHALLENGE_SECONDS,
        },
    )
    .await
    .map_err(map_mfa_error("enrollment start"))?;

    Ok(dto::AdminMfaEnrollmentStart {
        otpauth_url,
        secret_base32,
    })
}

pub async fn confirm_enrollment(
    pool: &PgPool,
    identity: &AdminIdentity,
    config: &MfaConfig,
    bearer_token: &str,
    code: &str,
) -> Result<dto::AdminMfaRecoveryCodes, HttpError> {
    let lock = mfa_enrollment_lock(identity.user_id);
    let _guard = lock.lock().await;

    let key = config
        .encryption_key()
        .map_err(map_mfa_error("enrollment confirm"))?;
    if db::fetch_active_admin_factor(pool, identity.user_id)
        .await
        .map_err(map_mfa_error("enrollment confirm"))?
        .is_some()
    {
        return Err((
            axum::http::StatusCode::CONFLICT,
            "Multi-factor authentication is already enabled. Disable it first to enroll a new authenticator.".to_string(),
        ));
    }

    let Some((challenge_id, attempts, Some(ciphertext), Some(nonce))) =
        sqlx::query_as::<_, (uuid::Uuid, i16, Option<Vec<u8>>, Option<Vec<u8>>)>(
            r#"
            SELECT id, attempts, secret_ciphertext, nonce
            FROM admin_mfa_challenges
            WHERE admin_user_id = $1
              AND purpose = 'enrollment'
              AND consumed_at IS NULL
              AND expires_at > now()
            ORDER BY created_at DESC
            LIMIT 1
            "#,
        )
        .bind(identity.user_id)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::from)
        .map_err(map_mfa_error("enrollment confirm"))?
    else {
        return Err((
            axum::http::StatusCode::BAD_REQUEST,
            "No pending multi-factor enrollment. Start enrollment again.".to_string(),
        ));
    };

    if attempts >= 5 {
        return Err((
            axum::http::StatusCode::BAD_REQUEST,
            "Too many incorrect codes. Start enrollment again.".to_string(),
        ));
    }

    let secret = decrypt_secret_with_version(key, &ciphertext, &nonce, 2, identity.user_id)
        .or_else(|_| decrypt_secret_with_version(key, &ciphertext, &nonce, 1, identity.user_id))
        .map_err(map_mfa_error("enrollment confirm"))?;
    let totp = build_totp(&secret, None, "enrollment".to_string())
        .map_err(map_mfa_error("enrollment confirm"))?;
    let Some(matched_step) = verify_totp_code(&totp, code) else {
        let exhausted = db::record_admin_mfa_challenge_attempt(pool, challenge_id)
            .await
            .map_err(map_mfa_error("enrollment confirm"))?;
        return Err((
            axum::http::StatusCode::BAD_REQUEST,
            if exhausted {
                "Too many incorrect codes. Start enrollment again.".to_string()
            } else {
                "That code did not match. Check your authenticator and try again.".to_string()
            },
        ));
    };

    let (factor_ciphertext, factor_nonce) = encrypt_secret_v2(key, &secret, identity.user_id)
        .map_err(map_mfa_error("enrollment confirm"))?;

    let recovery_codes = (0..RECOVERY_CODE_COUNT)
        .map(|_| generate_recovery_code())
        .collect::<Vec<_>>();
    let mut hashes = Vec::with_capacity(RECOVERY_CODE_COUNT);
    for recovery_code in &recovery_codes {
        let hash = security::hash_admin_password_async(recovery_code.clone())
            .await
            .map_err(map_mfa_error("enrollment confirm"))?;
        hashes.push(hash);
    }

    let bearer_token_hash = security::sha256_hex(bearer_token.as_bytes());
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| map_mfa_error("enrollment confirm")(e.into()))?;

    let consumed = sqlx::query(
        r#"
        UPDATE admin_mfa_challenges
        SET consumed_at = now()
        WHERE id = $1
          AND consumed_at IS NULL
          AND expires_at > now()
          AND attempts < 5
        "#,
    )
    .bind(challenge_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_mfa_error("enrollment confirm")(e.into()))?;

    if consumed.rows_affected() != 1 {
        return Err((
            axum::http::StatusCode::BAD_REQUEST,
            "No pending multi-factor enrollment. Start enrollment again.".to_string(),
        ));
    }

    sqlx::query(
        r#"
        INSERT INTO admin_mfa_factors
            (admin_user_id, secret_ciphertext, nonce, key_version, last_accepted_step)
        VALUES ($1, $2, $3, 2, $4)
        ON CONFLICT (admin_user_id) DO UPDATE
        SET secret_ciphertext = EXCLUDED.secret_ciphertext,
            nonce = EXCLUDED.nonce,
            key_version = EXCLUDED.key_version,
            last_accepted_step = EXCLUDED.last_accepted_step,
            enrolled_at = now(),
            disabled_at = NULL
        "#,
    )
    .bind(identity.user_id)
    .bind(&factor_ciphertext)
    .bind(&factor_nonce)
    .bind(matched_step)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_mfa_error("enrollment confirm")(e.into()))?;

    // The session that proved possession during enrollment counts as verified; revoke any other
    // pre-MFA sessions so they cannot bypass the newly enabled factor.
    sqlx::query("UPDATE admin_sessions SET mfa_verified_at = now() WHERE token = $1")
        .bind(&bearer_token_hash)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_mfa_error("enrollment confirm")(e.into()))?;
    sqlx::query("DELETE FROM admin_sessions WHERE admin_user_id = $1 AND token <> $2")
        .bind(identity.user_id)
        .bind(&bearer_token_hash)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_mfa_error("enrollment confirm")(e.into()))?;

    sqlx::query(
        "DELETE FROM admin_mfa_recovery_codes WHERE admin_user_id = $1 AND used_at IS NULL",
    )
    .bind(identity.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_mfa_error("enrollment confirm")(e.into()))?;

    for code_hash in &hashes {
        sqlx::query(
            "INSERT INTO admin_mfa_recovery_codes (admin_user_id, code_hash) VALUES ($1, $2)",
        )
        .bind(identity.user_id)
        .bind(code_hash)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_mfa_error("enrollment confirm")(e.into()))?;
    }

    tx.commit()
        .await
        .map_err(|e| map_mfa_error("enrollment confirm")(e.into()))?;

    audit_event(pool, &identity.username, "enrolled").await;
    Ok(dto::AdminMfaRecoveryCodes { recovery_codes })
}

pub async fn disable_factor(
    pool: &PgPool,
    identity: &AdminIdentity,
    config: &MfaConfig,
    bearer_token: &str,
    input: &dto::AdminMfaDisableInput,
) -> Result<(), HttpError> {
    let lock = mfa_disable_lock(identity.user_id);
    let _guard = lock.lock().await;

    let throttle_key = format!("mfadisable:{}", identity.username);
    let (failures, _) = db::count_recent_admin_login_failures(pool, &throttle_key, "self")
        .await
        .map_err(map_mfa_error("disable"))?;
    if failures >= 5 {
        return Err((
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "Too many failed multi-factor confirmation attempts. Try again later.".to_string(),
        ));
    }

    let key = config.encryption_key().map_err(map_mfa_error("disable"))?;
    let factor = db::fetch_active_admin_factor(pool, identity.user_id)
        .await
        .map_err(map_mfa_error("disable"))?
        .ok_or_else(|| {
            (
                axum::http::StatusCode::BAD_REQUEST,
                "Multi-factor authentication is not enabled on this account.".to_string(),
            )
        })?;
    let secret = decrypt_secret_with_version(
        key,
        &factor.secret_ciphertext,
        &factor.nonce,
        factor.key_version,
        identity.user_id,
    )
    .map_err(map_mfa_error("disable"))?;
    let totp =
        build_totp(&secret, None, "disable".to_string()).map_err(map_mfa_error("disable"))?;

    let mut code_ok = false;
    let mut matched_recovery_id: Option<i32> = None;
    if let Some(code) = input
        .code
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty())
    {
        code_ok = verify_totp_code(&totp, code).is_some_and(|step| {
            factor
                .last_accepted_step
                .is_none_or(|accepted| step > accepted)
        });
    } else if let Some(recovery) = input
        .recovery_code
        .as_deref()
        .map(str::trim)
        .filter(|recovery| !recovery.is_empty() && recovery.len() <= 64)
    {
        let normalized_recovery = recovery.to_ascii_uppercase();
        let candidates = db::fetch_unused_admin_recovery_hashes(pool, identity.user_id)
            .await
            .map_err(map_mfa_error("disable"))?;
        for (row_id, hash) in candidates {
            if security::verify_admin_password_async(normalized_recovery.clone(), hash)
                .await
                .map_err(map_mfa_error("disable"))?
            {
                matched_recovery_id = Some(row_id);
                code_ok = true;
                break;
            }
        }
    }

    // Re-authentication before disable, checking both factors before returning a uniform error
    // so an attacker cannot probe TOTP/recovery code and password independently.
    let admin_user = db::fetch_admin_user_by_username(pool, &identity.username)
        .await
        .map_err(map_mfa_error("disable"))?
        .filter(|user| user.is_active);
    let active_hash = admin_user.map(|user| user.password_hash);
    let password_ok = input.password.len() <= 128
        && security::verify_admin_password_or_dummy_async(input.password.clone(), active_hash)
            .await
            .map_err(map_mfa_error("disable"))?;

    if !code_ok || !password_ok {
        let _ = db::record_admin_login_failure(pool, &throttle_key, "self").await;
        return Err((
            axum::http::StatusCode::BAD_REQUEST,
            "Password or authenticator code did not match. Multi-factor authentication stays enabled."
                .to_string(),
        ));
    }

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| map_mfa_error("disable")(e.into()))?;

    if let Some(row_id) = matched_recovery_id {
        let consumed = sqlx::query(
            "UPDATE admin_mfa_recovery_codes SET used_at = now() WHERE id = $1 AND used_at IS NULL",
        )
        .bind(row_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_mfa_error("disable")(e.into()))?;
        if consumed.rows_affected() != 1 {
            return Err((
                axum::http::StatusCode::BAD_REQUEST,
                "Password or authenticator code did not match. Multi-factor authentication stays enabled."
                    .to_string(),
            ));
        }
    }

    sqlx::query(
        r#"
        UPDATE admin_mfa_factors
        SET disabled_at = now()
        WHERE admin_user_id = $1
          AND disabled_at IS NULL
        "#,
    )
    .bind(identity.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_mfa_error("disable")(e.into()))?;

    sqlx::query("DELETE FROM admin_mfa_recovery_codes WHERE admin_user_id = $1")
        .bind(identity.user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_mfa_error("disable")(e.into()))?;

    sqlx::query(
        r#"
        UPDATE admin_mfa_challenges
        SET consumed_at = now()
        WHERE admin_user_id = $1
          AND consumed_at IS NULL
        "#,
    )
    .bind(identity.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_mfa_error("disable")(e.into()))?;

    let bearer_token_hash = security::sha256_hex(bearer_token.as_bytes());
    sqlx::query("DELETE FROM admin_sessions WHERE admin_user_id = $1 AND token <> $2")
        .bind(identity.user_id)
        .bind(&bearer_token_hash)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_mfa_error("disable")(e.into()))?;

    tx.commit()
        .await
        .map_err(|e| map_mfa_error("disable")(e.into()))?;

    let _ = db::clear_admin_login_failures(pool, &throttle_key, "self").await;
    audit_event(pool, &identity.username, "disabled").await;
    Ok(())
}

pub async fn admin_reset_mfa(
    pool: &PgPool,
    actor: &AdminIdentity,
    target_user_id: i32,
) -> Result<(), HttpError> {
    if !actor.is_super_admin {
        return Err((
            axum::http::StatusCode::FORBIDDEN,
            "Only a Super Admin can reset another administrator's multi-factor authentication."
                .to_string(),
        ));
    }
    if target_user_id == actor.user_id {
        return Err((
            axum::http::StatusCode::FORBIDDEN,
            "Use your account MFA settings to disable your own authenticator.".to_string(),
        ));
    }

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| map_mfa_error("admin reset")(e.into()))?;
    db::acquire_admin_management_lock(&mut tx)
        .await
        .map_err(map_mfa_error("admin reset"))?;
    let (_, actor_is_super_admin) = db::lock_current_actor(&mut tx, actor.user_id)
        .await
        .map_err(|err| {
            let msg = err.to_string();
            if msg == "Admin session is no longer valid." {
                (axum::http::StatusCode::UNAUTHORIZED, msg)
            } else {
                map_mfa_error("admin reset")(err)
            }
        })?;
    if !actor_is_super_admin {
        return Err((
            axum::http::StatusCode::FORBIDDEN,
            "Only a Super Admin can reset another administrator's multi-factor authentication."
                .to_string(),
        ));
    }

    let target_username = sqlx::query_scalar::<_, String>(
        "SELECT username FROM admin_users WHERE id = $1 FOR UPDATE",
    )
    .bind(target_user_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| map_mfa_error("admin reset")(e.into()))?
    .ok_or_else(|| {
        (
            axum::http::StatusCode::BAD_REQUEST,
            "Admin user not found.".to_string(),
        )
    })?;

    sqlx::query(
        "UPDATE admin_mfa_factors SET disabled_at = now() WHERE admin_user_id = $1 AND disabled_at IS NULL",
    )
    .bind(target_user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_mfa_error("admin reset")(e.into()))?;

    sqlx::query("DELETE FROM admin_mfa_recovery_codes WHERE admin_user_id = $1")
        .bind(target_user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_mfa_error("admin reset")(e.into()))?;

    sqlx::query(
        "UPDATE admin_mfa_challenges SET consumed_at = now() WHERE admin_user_id = $1 AND consumed_at IS NULL",
    )
    .bind(target_user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_mfa_error("admin reset")(e.into()))?;

    sqlx::query("DELETE FROM admin_sessions WHERE admin_user_id = $1")
        .bind(target_user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_mfa_error("admin reset")(e.into()))?;

    tx.commit()
        .await
        .map_err(|e| map_mfa_error("admin reset")(e.into()))?;

    crate::modules::audit::service::record_event(
        pool,
        &actor.username,
        "admin_reset",
        "admin_mfa",
        &target_user_id.to_string(),
        &target_username,
    )
    .await;
    Ok(())
}

/// Phase one of login: credentials are already proven. Returns the short-lived challenge token
/// that stands in for the session until the authenticator code arrives.
pub async fn create_login_challenge(pool: &PgPool, admin_user_id: i32) -> Result<String> {
    let token = random_token();
    // Housekeeping must never block a login.
    if let Err(error) = db::delete_expired_admin_mfa_challenges(pool).await {
        tracing::warn!(%error, "expired MFA challenge sweep failed");
    }
    db::expire_admin_mfa_login_challenges(pool, admin_user_id).await?;
    db::insert_admin_mfa_challenge(
        pool,
        db::NewAdminMfaChallenge {
            admin_user_id,
            purpose: "login",
            token_hash: &token_hash(&token),
            secret_ciphertext: None,
            nonce: None,
            expires_in_seconds: LOGIN_CHALLENGE_SECONDS,
        },
    )
    .await?;
    Ok(token)
}

pub async fn complete_login(
    pool: &PgPool,
    config: &MfaConfig,
    input: &dto::AdminMfaLoginVerifyInput,
    source_ip: &str,
) -> Result<AdminAuthPayload, HttpError> {
    let key = config
        .encryption_key()
        .map_err(map_mfa_error("login verify"))?;
    let challenge_token = input.challenge_token.trim();
    if challenge_token.is_empty() {
        return Err(mfa_login_rejection());
    }
    let hashed_challenge = token_hash(challenge_token);
    let challenge_lock = challenge_verify_lock(&hashed_challenge);
    let _challenge_guard = challenge_lock.lock().await;

    let Some((challenge_id, admin_user_id, attempts, ..)) =
        db::fetch_live_admin_mfa_challenge(pool, "login", &hashed_challenge)
            .await
            .map_err(map_mfa_error("login verify"))?
    else {
        return Err((
            axum::http::StatusCode::UNAUTHORIZED,
            "Verification challenge expired or is invalid. Start again with your username and password."
                .to_string(),
        ));
    };
    if attempts >= 5 {
        return Err((
            axum::http::StatusCode::UNAUTHORIZED,
            "Too many incorrect codes. Start again with your username and password.".to_string(),
        ));
    }

    let admin_user_for_throttle = db::fetch_admin_user_by_id(pool, admin_user_id)
        .await
        .map_err(map_auth_lookup_error)?
        .filter(|user| user.is_active)
        .ok_or_else(mfa_login_rejection)?;

    let login_throttle_key =
        crate::modules::auth::service::admin_login_throttle_key(&admin_user_for_throttle.username);
    let mfa_global_throttle_key = format!("mfaverify:{}", admin_user_for_throttle.username);
    let (failures_for_user, failures_from_ip) =
        db::count_recent_admin_login_failures(pool, &login_throttle_key, source_ip)
            .await
            .map_err(map_auth_lookup_error)?;
    let (global_mfa_failures, _) =
        db::count_recent_admin_login_failures(pool, &mfa_global_throttle_key, "any")
            .await
            .map_err(map_auth_lookup_error)?;
    if failures_for_user >= 5 || failures_from_ip >= 20 || global_mfa_failures >= 15 {
        return Err((
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "Too many failed sign-in attempts. Try again later.".to_string(),
        ));
    }

    let factor = db::fetch_active_admin_factor(pool, admin_user_id)
        .await
        .map_err(map_mfa_error("login verify"))?
        .ok_or_else(mfa_login_rejection)?;
    let secret = decrypt_secret_with_version(
        key,
        &factor.secret_ciphertext,
        &factor.nonce,
        factor.key_version,
        admin_user_id,
    )
    .map_err(map_mfa_error("login verify"))?;

    let mut verified_step = None;
    let mut matched_recovery_id: Option<i32> = None;
    if let Some(code) = input
        .code
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty())
    {
        let totp = build_totp(&secret, None, "login".to_string())
            .map_err(map_mfa_error("login verify"))?;
        verified_step = verify_totp_code(&totp, code).filter(|&step| {
            factor
                .last_accepted_step
                .is_none_or(|accepted| step > accepted)
        });
    } else if let Some(recovery) = input
        .recovery_code
        .as_deref()
        .map(str::trim)
        .filter(|recovery| !recovery.is_empty() && recovery.len() <= 64)
    {
        let normalized_recovery = recovery.to_ascii_uppercase();
        // Recovery codes are stored under salted Argon2 hashes, so candidate verification runs
        // off the async worker pool and the matched row is consumed inside the final transaction.
        let candidates = db::fetch_unused_admin_recovery_hashes(pool, admin_user_id)
            .await
            .map_err(map_mfa_error("login verify"))?;
        for (row_id, hash) in candidates {
            if security::verify_admin_password_async(normalized_recovery.clone(), hash)
                .await
                .map_err(map_mfa_error("login verify"))?
            {
                matched_recovery_id = Some(row_id);
                break;
            }
        }
    }

    if verified_step.is_none() && matched_recovery_id.is_none() {
        let _ = db::record_admin_login_failure(pool, &login_throttle_key, source_ip).await;
        let _ = db::record_admin_login_failure(pool, &mfa_global_throttle_key, "any").await;
        // One wrong code burns an attempt; five exhaust the challenge entirely.
        let exhausted = db::record_admin_mfa_challenge_attempt(pool, challenge_id)
            .await
            .map_err(map_mfa_error("login verify"))?;
        return Err(if exhausted {
            (
                axum::http::StatusCode::UNAUTHORIZED,
                "Too many incorrect codes. Start again with your username and password."
                    .to_string(),
            )
        } else {
            mfa_login_rejection()
        });
    }

    let token = security::generate_session_token();
    let hashed_session_token = security::sha256_hex(token.as_bytes());
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| map_mfa_error("login verify")(e.into()))?;

    // Lock admin_users before admin_mfa_challenges to match admin user mutation lock order.
    let is_still_active =
        sqlx::query_scalar::<_, bool>("SELECT is_active FROM admin_users WHERE id = $1 FOR UPDATE")
            .bind(admin_user_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| map_auth_lookup_error(e.into()))?
            .unwrap_or(false);
    if !is_still_active {
        return Err(mfa_login_rejection());
    }

    let challenge_consumed = sqlx::query(
        r#"
        UPDATE admin_mfa_challenges
        SET consumed_at = now()
        WHERE id = $1
          AND consumed_at IS NULL
          AND expires_at > now()
          AND attempts < 5
        "#,
    )
    .bind(challenge_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_mfa_error("login verify")(e.into()))?;
    if challenge_consumed.rows_affected() != 1 {
        return Err(mfa_login_rejection());
    }

    if let Some(row_id) = matched_recovery_id {
        let code_consumed = sqlx::query(
            "UPDATE admin_mfa_recovery_codes SET used_at = now() WHERE id = $1 AND used_at IS NULL",
        )
        .bind(row_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_mfa_error("login verify")(e.into()))?;
        if code_consumed.rows_affected() != 1 {
            return Err(mfa_login_rejection());
        }
    }

    if let Some(step) = verified_step {
        let updated = sqlx::query(
            r#"
            UPDATE admin_mfa_factors
            SET last_accepted_step = $1
            WHERE admin_user_id = $2
              AND disabled_at IS NULL
              AND (last_accepted_step IS NULL OR last_accepted_step < $1)
            "#,
        )
        .bind(step)
        .bind(admin_user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_mfa_error("login verify")(e.into()))?;
        if updated.rows_affected() == 0 {
            return Err(mfa_login_rejection());
        }
    }

    sqlx::query(
        r#"
        INSERT INTO admin_sessions (token, admin_user_id, expires_at, mfa_verified_at)
        VALUES ($1, $2, now() + interval '24 hours', now())
        "#,
    )
    .bind(&hashed_session_token)
    .bind(admin_user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_auth_lookup_error(e.into()))?;

    tx.commit()
        .await
        .map_err(|e| map_auth_lookup_error(e.into()))?;

    if let Err(error) = db::delete_expired_admin_sessions(pool).await {
        tracing::warn!("failed to purge expired admin sessions: {error:?}");
    }
    if let Err(error) = db::clear_admin_login_failures(pool, &login_throttle_key, source_ip).await {
        tracing::warn!("failed to clear admin login failures: {error:?}");
    }
    if let Err(error) = db::clear_admin_login_failures(pool, &mfa_global_throttle_key, "any").await
    {
        tracing::warn!("failed to clear cross-IP admin MFA failures: {error:?}");
    }

    let admin_user = db::fetch_admin_user_by_id(pool, admin_user_id)
        .await
        .map_err(map_auth_lookup_error)?
        .filter(|user| user.is_active)
        .ok_or_else(mfa_login_rejection)?;
    let username = admin_user.username.clone();
    let payload =
        crate::modules::auth::service::build_auth_payload(pool, admin_user, token).await?;

    audit_event(
        pool,
        &username,
        if matched_recovery_id.is_some() {
            "login_recovery"
        } else {
            "login"
        },
    )
    .await;

    Ok(payload)
}
fn mfa_login_rejection() -> HttpError {
    (
        axum::http::StatusCode::UNAUTHORIZED,
        "Multi-factor verification failed.".to_string(),
    )
}

async fn audit_event(pool: &PgPool, actor: &str, action: &str) {
    crate::modules::audit::service::record_event(pool, actor, action, "admin_mfa", actor, "").await;
}

fn map_auth_lookup_error(error: anyhow::Error) -> HttpError {
    tracing::error!(%error, "admin auth lookup failed");
    (
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        "Unable to verify admin credentials.".to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_encryption_roundtrips_and_rejects_other_keys_and_users() {
        let key = [7_u8; 32];
        let (ciphertext, nonce) = encrypt_secret_v2(&key, b"totp-secret-bytes", 11).unwrap();
        assert_ne!(ciphertext, b"totp-secret-bytes");
        assert_eq!(
            decrypt_secret_with_version(&key, &ciphertext, &nonce, 2, 11).unwrap(),
            b"totp-secret-bytes"
        );

        let other_key = [8_u8; 32];
        assert!(decrypt_secret_with_version(&other_key, &ciphertext, &nonce, 2, 11).is_err());
        assert!(decrypt_secret_with_version(&key, &ciphertext, &nonce, 2, 12).is_err());
        assert!(decrypt_secret_with_version(&key, &ciphertext, &nonce, 1, 11).is_err());
    }

    #[test]
    fn config_accepts_exactly_32_bytes_in_base64_or_hex() {
        let base64_key = BASE64.encode([9_u8; 32]);
        unsafe { std::env::set_var("MFA_ENCRYPTION_KEY", &base64_key) };
        assert!(MfaConfig::from_environment().expect("base64").is_enabled());

        let hex_key = hex_encode(&[10_u8; 32]);
        unsafe { std::env::set_var("MFA_ENCRYPTION_KEY", &hex_key) };
        assert!(MfaConfig::from_environment().expect("hex").is_enabled());

        unsafe { std::env::set_var("MFA_ENCRYPTION_KEY", BASE64.encode([11_u8; 31])) };
        assert!(MfaConfig::from_environment().is_err());
        unsafe { std::env::remove_var("MFA_ENCRYPTION_KEY") };
        assert!(!MfaConfig::from_environment().expect("unset").is_enabled());
    }

    #[test]
    fn recovery_codes_use_the_grouped_unambiguous_format() {
        for _ in 0..32 {
            let code = generate_recovery_code();
            assert_eq!(code.len(), 11);
            assert_eq!(code.as_bytes()[5], b'-');
            assert!(
                code.bytes()
                    .all(|byte| byte == b'-' || RECOVERY_ALPHABET.contains(&byte))
            );
        }
    }

    #[test]
    fn totp_verification_matches_adjacent_steps_only() {
        let mut secret = vec![0_u8; SECRET_BYTES];
        fill_random(&mut secret);
        let totp = build_totp(&secret, None, "test".to_string()).unwrap();
        let now_step = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            / 30;
        let current = totp.generate(now_step * 30).to_string();
        let previous = totp.generate((now_step - 1) * 30).to_string();
        assert!(verify_totp_code(&totp, &current).is_some());
        assert!(verify_totp_code(&totp, &previous).is_some());
        // A malformed code never matches.
        assert!(verify_totp_code(&totp, "not-a-code").is_none());
    }
}
