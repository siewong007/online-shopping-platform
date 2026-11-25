use anyhow::Result;
use sqlx::PgPool;

use super::model::{CustomerAccount, CustomerAccountCredentials, CustomerIdentity};
use crate::models::{CustomerMePayload, CustomerSession};

pub async fn create_customer_account(
    pool: &PgPool,
    email: &str,
    password_hash: &str,
    display_name: &str,
) -> Result<CustomerAccount> {
    crate::db::create_customer_account(pool, email, password_hash, display_name).await
}

pub async fn fetch_customer_account_by_email(
    pool: &PgPool,
    email: &str,
) -> Result<Option<CustomerAccountCredentials>> {
    crate::db::fetch_customer_account_by_email(pool, email).await
}

pub async fn insert_customer_session(
    pool: &PgPool,
    customer_account_id: i32,
    token: &str,
    user_agent: Option<&str>,
) -> Result<()> {
    crate::db::insert_customer_session(pool, customer_account_id, token, user_agent).await
}

pub async fn touch_customer_session(pool: &PgPool, session_id: i32) -> Result<()> {
    crate::db::touch_customer_session(pool, session_id).await
}

pub async fn fetch_customer_sessions(
    pool: &PgPool,
    customer_account_id: i32,
) -> Result<Vec<CustomerSession>> {
    crate::db::fetch_customer_sessions(pool, customer_account_id).await
}

pub async fn delete_customer_session_for_account(
    pool: &PgPool,
    customer_account_id: i32,
    session_id: i32,
) -> Result<bool> {
    crate::db::delete_customer_session_for_account(pool, customer_account_id, session_id).await
}

pub async fn delete_other_customer_sessions(
    pool: &PgPool,
    customer_account_id: i32,
    current_session_id: i32,
) -> Result<()> {
    crate::db::delete_other_customer_sessions(pool, customer_account_id, current_session_id).await
}

pub async fn delete_customer_session(pool: &PgPool, token: &str) -> Result<()> {
    crate::db::delete_customer_session(pool, token).await
}

pub async fn authenticate_customer_session(
    pool: &PgPool,
    token: &str,
) -> Result<Option<(CustomerIdentity, bool)>> {
    crate::db::authenticate_customer_session(pool, token).await
}

pub async fn link_portal_profile_to_account(
    pool: &PgPool,
    customer_account_id: i32,
    email: &str,
) -> Result<()> {
    crate::db::link_portal_profile_to_account(pool, customer_account_id, email).await
}

pub async fn fetch_customer_me(
    pool: &PgPool,
    customer_account_id: i32,
) -> Result<CustomerMePayload> {
    crate::db::fetch_customer_me(pool, customer_account_id).await
}

pub async fn create_password_reset_token(
    pool: &PgPool,
    customer_account_id: i32,
    token_hash: &str,
) -> Result<()> {
    crate::db::create_password_reset_token(pool, customer_account_id, token_hash).await
}

pub async fn has_live_password_reset_token(pool: &PgPool, token_hash: &str) -> Result<bool> {
    crate::db::has_live_password_reset_token(pool, token_hash).await
}

pub async fn record_customer_auth_throttle(pool: &PgPool, bucket_key: &str) -> Result<()> {
    crate::db::record_customer_auth_throttle(pool, bucket_key).await
}

pub async fn count_recent_customer_auth_throttles(
    pool: &PgPool,
    bucket_key: &str,
    window_minutes: i32,
) -> Result<i64> {
    crate::db::count_recent_customer_auth_throttles(pool, bucket_key, window_minutes).await
}

pub async fn clear_customer_auth_throttles(pool: &PgPool, bucket_key: &str) -> Result<()> {
    crate::db::clear_customer_auth_throttles(pool, bucket_key).await
}

pub async fn delete_expired_customer_sessions_and_resets(pool: &PgPool) -> Result<()> {
    crate::db::delete_expired_customer_sessions_and_resets(pool).await
}

pub async fn consume_password_reset_token_and_update_password(
    pool: &PgPool,
    token_hash: &str,
    new_password_hash: &str,
) -> Result<Option<CustomerAccount>> {
    crate::db::consume_password_reset_token_and_update_password(pool, token_hash, new_password_hash)
        .await
}
