use std::fmt::Write;
use std::sync::OnceLock;

use anyhow::{Result, anyhow, bail};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use rand::{RngCore, rngs::OsRng};
use tokio::sync::Semaphore;

const MAX_CONCURRENT_ARGON2: usize = 4;

fn argon2_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(MAX_CONCURRENT_ARGON2))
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

    let salt = SaltString::generate(&mut OsRng);
    let password_hash = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|error| anyhow!("failed to hash password: {error}"))?
        .to_string();

    Ok(password_hash)
}

pub fn verify_password(password: &str, password_hash: &str) -> bool {
    let Ok(parsed_hash) = PasswordHash::new(password_hash) else {
        return false;
    };

    Argon2::default()
        .verify_password(password.as_bytes(), &parsed_hash)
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

pub async fn hash_password_async(password: String) -> Result<String> {
    let _permit = argon2_semaphore()
        .acquire()
        .await
        .map_err(|_| anyhow!("password hashing service unavailable"))?;
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|error| anyhow!("password hashing task failed: {error}"))?
}

pub async fn verify_password_async(password: String, password_hash: String) -> Result<bool> {
    let _permit = argon2_semaphore()
        .acquire()
        .await
        .map_err(|_| anyhow!("password verification service unavailable"))?;
    tokio::task::spawn_blocking(move || verify_password(&password, &password_hash))
        .await
        .map_err(|error| anyhow!("password verification task failed: {error}"))
}

pub async fn verify_password_or_dummy_async(
    password: String,
    password_hash: Option<String>,
) -> Result<bool> {
    let _permit = argon2_semaphore()
        .acquire()
        .await
        .map_err(|_| anyhow!("password verification service unavailable"))?;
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

pub fn generate_session_token() -> String {
    let mut bytes = [0_u8; 32];
    OsRng.fill_bytes(&mut bytes);

    let mut token = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut token, "{byte:02x}");
    }

    token
}
