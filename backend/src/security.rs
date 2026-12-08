use std::fmt::Write;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use argon2::{Algorithm, Argon2, Params, PasswordHasher, PasswordVerifier, Version};
use rand::{TryRng, rngs::SysRng};
use tokio::sync::Semaphore;

const MAX_ADMIN_ARGON2: usize = 2;
const MAX_PUBLIC_ARGON2: usize = 2;
#[cfg(debug_assertions)]
const ARGON2_WAIT_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(not(debug_assertions))]
const ARGON2_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

pub const ARGON2_BUSY_MESSAGE: &str = "authentication service busy; please retry shortly";

pub fn is_argon2_busy_error(error: &anyhow::Error) -> bool {
    error.to_string().contains(ARGON2_BUSY_MESSAGE)
}

fn admin_argon2_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(MAX_ADMIN_ARGON2))
}

fn public_argon2_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(MAX_PUBLIC_ARGON2))
}

fn argon2_instance() -> Argon2<'static> {
    let params = Params::new(19_456, 2, 1, None).expect("fixed Argon2id parameters are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub fn contains_control_chars(value: &str) -> bool {
    value.chars().any(char::is_control)
}

pub fn is_valid_email(email: &str) -> bool {
    let trimmed = email.trim();
    if trimmed.is_empty() || trimmed.len() > 254 {
        return false;
    }
    if trimmed.bytes().any(|b| {
        b.is_ascii_control()
            || b.is_ascii_whitespace()
            || matches!(b, b'<' | b'>' | b',' | b'"' | b'\'' | b';' | b'\\')
    }) {
        return false;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    if local.is_empty() || local.len() > 64 || domain.contains('@') {
        return false;
    }
    if !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.') {
        return false;
    }
    domain.split('.').all(|label| !label.is_empty())
}

pub fn hash_password(password: &str) -> Result<String> {
    if password.trim().is_empty() {
        bail!("Password cannot be empty.");
    }

    // Argon2 0.6 draws the salt itself and keeps this instance's params.
    let password_hash = argon2_instance()
        .hash_password(password.as_bytes())
        .map_err(|error| anyhow!("failed to hash password: {error}"))?
        .to_string();

    Ok(password_hash)
}

pub fn verify_password(password: &str, password_hash: &str) -> bool {
    argon2_instance()
        .verify_password(password.as_bytes(), password_hash)
        .is_ok()
}

/// A precomputed hash with no matching password, used to keep `verify_password_or_dummy`'s
/// runtime constant whether or not the account exists — otherwise a missing-account lookup
/// returns before the (comparatively expensive) Argon2 verify, letting an attacker time their
/// way into enumerating valid emails.
fn dummy_password_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        hash_password("timing-attack-mitigation-dummy-password")
            .expect("hashing a fixed dummy password should never fail")
    })
}

/// Pre-computes the dummy Argon2id hash during server startup so the first missed login does not
/// pay an unexpected hash generation cost on the request path.
pub fn prewarm_dummy_password_hash() {
    let _ = dummy_password_hash();
}

/// Always runs an Argon2 verify, even when `password_hash` is `None`, so login can't be used
/// to distinguish "no such account" from "wrong password" by response latency.
pub fn verify_password_or_dummy(password: &str, password_hash: Option<&str>) -> bool {
    match password_hash {
        Some(hash) => verify_password(password, hash),
        None => {
            verify_password(password, dummy_password_hash());
            false
        }
    }
}

async fn acquire_argon2_permit(
    semaphore: &'static Semaphore,
) -> Result<tokio::sync::SemaphorePermit<'static>> {
    match tokio::time::timeout(ARGON2_WAIT_TIMEOUT, semaphore.acquire()).await {
        Ok(Ok(permit)) => Ok(permit),
        Ok(Err(_)) => Err(anyhow!("password hashing service unavailable")),
        Err(_) => Err(anyhow!(ARGON2_BUSY_MESSAGE)),
    }
}

pub async fn hash_password_async(password: String) -> Result<String> {
    let _permit = acquire_argon2_permit(public_argon2_semaphore()).await?;
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|error| anyhow!("password hashing task failed: {error}"))?
}

pub async fn hash_admin_password_async(password: String) -> Result<String> {
    let _permit = acquire_argon2_permit(admin_argon2_semaphore()).await?;
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|error| anyhow!("password hashing task failed: {error}"))?
}

pub async fn verify_password_async(password: String, password_hash: String) -> Result<bool> {
    let _permit = acquire_argon2_permit(public_argon2_semaphore()).await?;
    tokio::task::spawn_blocking(move || verify_password(&password, &password_hash))
        .await
        .map_err(|error| anyhow!("password verification task failed: {error}"))
}

pub async fn verify_admin_password_async(password: String, password_hash: String) -> Result<bool> {
    let _permit = acquire_argon2_permit(admin_argon2_semaphore()).await?;
    tokio::task::spawn_blocking(move || verify_password(&password, &password_hash))
        .await
        .map_err(|error| anyhow!("password verification task failed: {error}"))
}

pub async fn verify_password_or_dummy_async(
    password: String,
    password_hash: Option<String>,
) -> Result<bool> {
    let _permit = acquire_argon2_permit(public_argon2_semaphore()).await?;
    tokio::task::spawn_blocking(move || {
        verify_password_or_dummy(&password, password_hash.as_deref())
    })
    .await
    .map_err(|error| anyhow!("password verification task failed: {error}"))
}

pub async fn verify_admin_password_or_dummy_async(
    password: String,
    password_hash: Option<String>,
) -> Result<bool> {
    let _permit = acquire_argon2_permit(admin_argon2_semaphore()).await?;
    tokio::task::spawn_blocking(move || {
        verify_password_or_dummy(&password, password_hash.as_deref())
    })
    .await
    .map_err(|error| anyhow!("password verification task failed: {error}"))
}

/// Lowercase hex SHA-256 of `bytes` — used wherever a value must be stored hashed but does not
/// need a password-stretching KDF (challenge tokens, webhook payload fingerprints).
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        write!(out, "{byte:02x}").expect("writing to a string cannot fail");
    }
    out
}

fn fill_random(bytes: &mut [u8]) {
    SysRng
        .try_fill_bytes(bytes)
        .expect("system random number generator is available");
}

pub fn generate_session_token() -> String {
    let mut bytes = [0_u8; 32];
    fill_random(&mut bytes);

    let mut token = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut token, "{byte:02x}");
    }

    token
}
