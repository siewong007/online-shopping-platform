mod common;

use axum::http::{Method, StatusCode};
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test]
async fn register_login_and_me_roundtrip(pool: PgPool) {
    let app = common::app(pool);

    let (register_status, register_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "shopper@example.com",
            "password": "hunter2pass",
            "display_name": "Shopper Jones"
        })),
    )
    .await;
    assert_eq!(register_status, StatusCode::CREATED, "{register_body}");
    let token = register_body["token"]
        .as_str()
        .expect("register response should include token")
        .to_string();
    assert_eq!(register_body["account"]["email"], "shopper@example.com");

    let (login_status, login_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/login",
        None,
        Some(json!({ "email": "shopper@example.com", "password": "hunter2pass" })),
    )
    .await;
    assert_eq!(login_status, StatusCode::OK, "{login_body}");

    let (me_status, me_body) =
        common::request(app, Method::GET, "/api/account/me", Some(&token), None).await;
    assert_eq!(me_status, StatusCode::OK, "{me_body}");
    assert_eq!(me_body["account"]["email"], "shopper@example.com");
    assert_eq!(me_body["account"]["display_name"], "Shopper Jones");
}

#[sqlx::test]
async fn customer_can_log_out_another_device_without_losing_current_session(pool: PgPool) {
    let app = common::app(pool);

    let (register_status, register_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "sessions@example.com",
            "password": "hunter2pass",
            "display_name": "Session Tester"
        })),
    )
    .await;
    assert_eq!(register_status, StatusCode::CREATED, "{register_body}");
    let first_token = register_body["token"].as_str().expect("token").to_string();

    let (login_status, login_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/login",
        None,
        Some(json!({ "email": "sessions@example.com", "password": "hunter2pass" })),
    )
    .await;
    assert_eq!(login_status, StatusCode::OK, "{login_body}");
    let second_token = login_body["token"].as_str().expect("token").to_string();

    let (sessions_status, sessions_body) = common::request(
        app.clone(),
        Method::GET,
        "/api/account/sessions",
        Some(&second_token),
        None,
    )
    .await;
    assert_eq!(sessions_status, StatusCode::OK, "{sessions_body}");
    let sessions = sessions_body
        .as_array()
        .expect("sessions should be an array");
    assert_eq!(sessions.len(), 2);
    assert_eq!(
        sessions
            .iter()
            .filter(|session| session["is_current"] == true)
            .count(),
        1
    );
    assert!(
        sessions
            .iter()
            .all(|session| session.get("token").is_none())
    );

    let other_session_id = sessions
        .iter()
        .find(|session| session["is_current"] == false)
        .and_then(|session| session["id"].as_i64())
        .expect("other session should be listed");

    let (logout_status, logout_body) = common::request(
        app.clone(),
        Method::DELETE,
        &format!("/api/account/sessions/{other_session_id}"),
        Some(&second_token),
        None,
    )
    .await;
    assert_eq!(logout_status, StatusCode::NO_CONTENT, "{logout_body}");

    let (revoked_status, _) = common::request(
        app.clone(),
        Method::GET,
        "/api/account/me",
        Some(&first_token),
        None,
    )
    .await;
    assert_eq!(revoked_status, StatusCode::UNAUTHORIZED);

    let (current_status, current_body) = common::request(
        app,
        Method::GET,
        "/api/account/me",
        Some(&second_token),
        None,
    )
    .await;
    assert_eq!(current_status, StatusCode::OK, "{current_body}");
}

#[sqlx::test]
async fn duplicate_registration_and_bad_login_are_generic(pool: PgPool) {
    let app = common::app(pool);

    let (first_status, first_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "dupe@example.com",
            "password": "hunter2pass",
            "display_name": "Dupe One"
        })),
    )
    .await;
    assert_eq!(first_status, StatusCode::CREATED, "{first_body}");

    let (second_status, second_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "DUPE@example.com",
            "password": "anotherpass1",
            "display_name": "Dupe Two"
        })),
    )
    .await;
    assert_eq!(second_status, StatusCode::BAD_REQUEST, "{second_body}");

    let (short_password_status, short_password_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "short@example.com",
            "password": "short1",
            "display_name": "Short Pass"
        })),
    )
    .await;
    assert_eq!(
        short_password_status,
        StatusCode::BAD_REQUEST,
        "{short_password_body}"
    );

    let (bad_login_status, bad_login_body) = common::request(
        app,
        Method::POST,
        "/api/account/login",
        None,
        Some(json!({ "email": "dupe@example.com", "password": "wrong-password" })),
    )
    .await;
    assert_eq!(
        bad_login_status,
        StatusCode::UNAUTHORIZED,
        "{bad_login_body}"
    );
}

#[sqlx::test]
async fn customer_token_cannot_access_admin_routes(pool: PgPool) {
    let app = common::app(pool);

    let (register_status, register_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "boundary@example.com",
            "password": "hunter2pass",
            "display_name": "Boundary Tester"
        })),
    )
    .await;
    assert_eq!(register_status, StatusCode::CREATED, "{register_body}");
    let customer_token = register_body["token"].as_str().expect("token").to_string();

    let (admin_status, _) = common::request(
        app,
        Method::GET,
        "/api/admin/settings",
        Some(&customer_token),
        None,
    )
    .await;
    assert_eq!(admin_status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn checkout_while_signed_in_links_account_and_awards_points(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    let app = common::app(pool);

    let (register_status, register_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "points@example.com",
            "password": "hunter2pass",
            "display_name": "Points Earner"
        })),
    )
    .await;
    assert_eq!(register_status, StatusCode::CREATED, "{register_body}");
    let token = register_body["token"].as_str().expect("token").to_string();

    let (checkout_status, checkout_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        Some(&token),
        Some(json!({
            "customer_name": "Points Earner",
            "customer_email": "points@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(checkout_status, StatusCode::CREATED, "{checkout_body}");

    let (me_status, me_body) =
        common::request(app, Method::GET, "/api/account/me", Some(&token), None).await;
    assert_eq!(me_status, StatusCode::OK, "{me_body}");
    assert_eq!(me_body["orders"].as_array().map(Vec::len), Some(1));
    assert!(
        me_body["profile"]["points_balance"]
            .as_i64()
            .is_some_and(|points| points > 0)
    );
}

#[sqlx::test]
async fn transactions_do_not_match_unverified_email_claims(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    let app = common::app(pool.clone());

    let (checkout_status, checkout_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Victim Buyer",
            "customer_email": "victim-transactions@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(checkout_status, StatusCode::CREATED, "{checkout_body}");
    let victim_order_id = checkout_body["id"].as_i64().expect("order id") as i32;

    sqlx::query(
        r#"
        INSERT INTO payments
            (order_id, idempotency_key, amount_cents, method, status, reference, notes, processed_at)
        VALUES
            ($1, 'victim-payment-reference', 1000, 'Card', 'Captured', 'card-ref-4242', '', now())
        "#,
    )
    .bind(victim_order_id)
    .execute(&pool)
    .await
    .expect("victim payment should be created");

    let (register_status, register_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "victim-transactions@example.com",
            "password": "hunter2pass",
            "display_name": "Email Claimer"
        })),
    )
    .await;
    assert_eq!(register_status, StatusCode::CREATED, "{register_body}");
    let attacker_token = register_body["token"].as_str().expect("token").to_string();

    let (transactions_status, transactions_body) = common::request(
        app,
        Method::GET,
        "/api/customer-portal/me/transactions",
        Some(&attacker_token),
        None,
    )
    .await;
    assert_eq!(transactions_status, StatusCode::OK, "{transactions_body}");
    assert_eq!(transactions_body["total"], 0);
    assert_eq!(
        transactions_body["transactions"].as_array().map(Vec::len),
        Some(0)
    );
}

#[sqlx::test]
async fn customer_password_reset_updates_password_revokes_prior_sessions_and_rejects_reuse(
    pool: PgPool,
) {
    let app = common::app(pool.clone());

    let (register_status, register_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "resetme@example.com",
            "password": "oldpassword1",
            "display_name": "Reset Tester"
        })),
    )
    .await;
    assert_eq!(register_status, StatusCode::CREATED, "{register_body}");
    let old_token = register_body["token"].as_str().expect("token").to_string();
    let account_id = register_body["account"]["id"].as_i64().expect("account id") as i32;

    // Unknown and known emails both return 202 Accepted without leaking membership.
    let (unknown_status, unknown_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/password-reset/request",
        None,
        Some(json!({ "email": "nobody@example.com" })),
    )
    .await;
    assert_eq!(unknown_status, StatusCode::ACCEPTED, "{unknown_body}");
    assert_eq!(unknown_body["accepted"], true);

    let (known_status, known_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/password-reset/request",
        None,
        Some(json!({ "email": "resetme@example.com" })),
    )
    .await;
    assert_eq!(known_status, StatusCode::ACCEPTED, "{known_body}");
    assert_eq!(known_body["accepted"], true);

    let stored_hash = sqlx::query_scalar::<_, String>(
        "SELECT token_hash FROM customer_password_reset_tokens WHERE customer_account_id = $1",
    )
    .bind(account_id)
    .fetch_one(&pool)
    .await
    .expect("reset token row should be created");
    assert!(!stored_hash.is_empty());

    // Issue a known raw token to test full /confirm flow end-to-end.
    let raw_token = "test-reset-token-1234567890";
    let token_hash = online_shopping_api::security::sha256_hex(raw_token.as_bytes());
    online_shopping_api::db::create_password_reset_token(&pool, account_id, &token_hash)
        .await
        .expect("create reset token");

    let (confirm_status, confirm_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/password-reset/confirm",
        None,
        Some(json!({
            "token": raw_token,
            "new_password": "newpassword2"
        })),
    )
    .await;
    assert_eq!(confirm_status, StatusCode::OK, "{confirm_body}");
    let new_token = confirm_body["token"]
        .as_str()
        .expect("new session token")
        .to_string();

    // Prior session must be revoked.
    let (old_me_status, _) = common::request(
        app.clone(),
        Method::GET,
        "/api/account/me",
        Some(&old_token),
        None,
    )
    .await;
    assert_eq!(old_me_status, StatusCode::UNAUTHORIZED);

    // New session must work.
    let (new_me_status, _) = common::request(
        app.clone(),
        Method::GET,
        "/api/account/me",
        Some(&new_token),
        None,
    )
    .await;
    assert_eq!(new_me_status, StatusCode::OK);

    // Token reuse must be rejected.
    let (reuse_status, _) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/password-reset/confirm",
        None,
        Some(json!({
            "token": raw_token,
            "new_password": "anotherpassword3"
        })),
    )
    .await;
    assert_eq!(reuse_status, StatusCode::BAD_REQUEST);

    // Login works with the new password.
    let (login_status, _) = common::request(
        app,
        Method::POST,
        "/api/account/login",
        None,
        Some(json!({ "email": "resetme@example.com", "password": "newpassword2" })),
    )
    .await;
    assert_eq!(login_status, StatusCode::OK);
}
