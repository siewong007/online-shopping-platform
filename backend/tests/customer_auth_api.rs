mod common;

use axum::http::{Method, StatusCode};
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(fixtures("../db/seed.sql"))]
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

#[sqlx::test(fixtures("../db/seed.sql"))]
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

#[sqlx::test(fixtures("../db/seed.sql"))]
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

#[sqlx::test(fixtures("../db/seed.sql"))]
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

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn checkout_while_signed_in_links_account_and_awards_points(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "points-pay-admin", "secret123").await;
    let app = common::app(pool.clone());
    let admin_token = common::login(app.clone(), "points-pay-admin", "secret123").await;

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
    let order_id = checkout_body["id"].as_i64().expect("order id");
    let total_cents = checkout_body["total_cents"].as_i64().expect("total cents");

    // Loyalty points are deferred until payment settles.
    let (before_me_status, before_me_body) = common::request(
        app.clone(),
        Method::GET,
        "/api/account/me",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(before_me_status, StatusCode::OK, "{before_me_body}");
    assert_eq!(before_me_body["orders"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        before_me_body["profile"]["points_balance"].as_i64(),
        None,
        "points should remain un-awarded before settlement: {before_me_body}"
    );

    let (pay_status, pay_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&admin_token),
        Some(json!({
            "order_id": order_id,
            "idempotency_key": format!("points-pay-{order_id}"),
            "amount_cents": total_cents,
            "method": "Cash",
            "status": "Captured",
            "reference": "PTS-1",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(pay_status, StatusCode::CREATED, "{pay_body}");

    let (me_status, me_body) =
        common::request(app, Method::GET, "/api/account/me", Some(&token), None).await;
    assert_eq!(me_status, StatusCode::OK, "{me_body}");
    assert_eq!(me_body["orders"].as_array().map(Vec::len), Some(1));
    assert!(
        me_body["profile"]["points_balance"]
            .as_i64()
            .is_some_and(|points| points > 0),
        "expected awarded loyalty points after capture: {me_body}"
    );
}

#[sqlx::test(fixtures("../db/seed.sql"))]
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

#[sqlx::test(fixtures("../db/seed.sql"))]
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

    // When transactional emailer is disabled in tests/dev without SMTP, no password reset
    // token rows are minted in the database.
    let token_count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM customer_password_reset_tokens WHERE customer_account_id = $1",
    )
    .bind(account_id)
    .fetch_one(&pool)
    .await
    .expect("count reset tokens");
    assert_eq!(
        token_count, 0,
        "password-reset/request must not mint tokens when emailer is disabled"
    );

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

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn legacy_checkout_fails_closed_by_default_and_mismatched_email_does_not_link(pool: PgPool) {
    common::publish_seed_products(&pool).await;

    // 1. Default AppState (without opt-in allow_legacy_unpaid_checkout, even outside production)
    //    must fail closed on POST /api/checkout with 410 GONE.
    let fail_closed_app = online_shopping_api::routes::build_router(
        online_shopping_api::app_state::AppState::with_payment_activation_mode(
            pool.clone(),
            online_shopping_api::modules::payments::activation::PaymentActivationMode::Public,
        )
        .with_trust_proxy(true),
        axum::http::HeaderValue::from_static("http://localhost:5173"),
    );
    let (gone_status, gone_body) = common::request(
        fail_closed_app,
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Disabled Legacy",
            "customer_email": "disabled-legacy@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(gone_status, StatusCode::GONE, "{gone_body}");

    // 2. Signed-in checkout with a mismatched customer_email must NOT link customer_account_id.
    let app = common::app(pool.clone());
    let (reg_status, reg_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "account-owner@example.com",
            "password": "hunter2pass",
            "display_name": "Account Owner"
        })),
    )
    .await;
    assert_eq!(reg_status, StatusCode::CREATED, "{reg_body}");
    let token = reg_body["token"].as_str().expect("token").to_string();

    let (checkout_status, checkout_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        Some(&token),
        Some(json!({
            "customer_name": "Gift Recipient",
            "customer_email": "gift-recipient@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(checkout_status, StatusCode::CREATED, "{checkout_body}");
    let order_id = checkout_body["id"].as_i64().expect("order id") as i32;

    let linked_account = sqlx::query_scalar::<_, Option<i32>>(
        "SELECT customer_account_id FROM orders WHERE id = $1",
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .expect("order exists");
    assert_eq!(
        linked_account, None,
        "mismatched checkout email must not link order to caller's account"
    );

    let (me_status, me_body) =
        common::request(app, Method::GET, "/api/account/me", Some(&token), None).await;
    assert_eq!(me_status, StatusCode::OK, "{me_body}");
    assert_eq!(me_body["orders"].as_array().map(Vec::len), Some(0));

    let reset_url = online_shopping_api::modules::customer_auth::service::build_password_reset_url(
        "https://ekowayhardware.com/",
        "secret-reset-123",
    );
    assert_eq!(
        reset_url,
        "https://ekowayhardware.com/shop#reset_token=secret-reset-123"
    );
    assert!(!reset_url.contains("?reset_token="));
}
