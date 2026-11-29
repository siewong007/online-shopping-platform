use axum::{
    Router,
    http::{Method, StatusCode},
};
use serde_json::{Value, json};
use sqlx::PgPool;

mod common;

fn app_with_mfa(pool: PgPool) -> Router {
    common::app_with_mfa(pool)
}

/// A six-digit code for `now_step + step_offset`, letting fast tests advance cleanly across
/// distinct 30s windows within the server's `±1` step drift allowance.
fn totp_code_with_offset(secret_base32: &str, step_offset: i64) -> String {
    let secret = totp_rs::Secret::try_from_base32(secret_base32)
        .expect("enrollment returns a valid base32 secret");
    let totp = totp_rs::Builder::new()
        .with_algorithm(totp_rs::Algorithm::SHA1)
        .with_digits(6)
        .with_skew(1)
        .with_step_duration(30)
        .with_secret(secret)
        .with_account_name("mfa-test")
        .build()
        .expect("TOTP parameters are fixed by the server");
    let now_step = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system time is after epoch")
        .as_secs()
        / 30;
    let target_step = (now_step as i64 + step_offset).max(0) as u64;
    totp.generate(target_step * 30).to_string()
}

fn current_totp_code(secret_base32: &str) -> String {
    totp_code_with_offset(secret_base32, 0)
}

async fn post_json(
    app: Router,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    common::request(app, Method::POST, path, token, body).await
}

/// Password phase of login; returns the raw response body.
async fn login_password(app: &Router, username: &str, password: &str) -> (StatusCode, Value) {
    common::request(
        app.clone(),
        Method::POST,
        "/api/admin/login",
        None,
        Some(json!({ "username": username, "password": password })),
    )
    .await
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn enrollment_then_login_requires_and_accepts_the_authenticator_code(pool: PgPool) {
    common::create_admin(&pool, "Super Admin", "mfa-admin", "secret123").await;
    let app = app_with_mfa(pool);

    // Plain login works before any factor is enrolled.
    let (plain_status, plain_body) = login_password(&app, "mfa-admin", "secret123").await;
    assert_eq!(plain_status, StatusCode::OK, "{plain_body}");
    let session_token = plain_body["token"].as_str().expect("token").to_string();

    // Enrollment requires current-password re-auth and hands back an otpauth URL plus base32 fallback...
    let (start_status, start_body) = post_json(
        app.clone(),
        "/api/admin/mfa/enrollment",
        Some(&session_token),
        Some(json!({ "current_password": "secret123" })),
    )
    .await;
    assert_eq!(start_status, StatusCode::OK, "{start_body}");
    assert!(
        start_body["otpauth_url"]
            .as_str()
            .unwrap()
            .starts_with("otpauth://totp/"),
        "{start_body}"
    );
    let secret_base32 = start_body["secret_base32"].as_str().unwrap().to_string();

    // ...and confirming with a live code yields one-time recovery codes.
    let enroll_code = totp_code_with_offset(&secret_base32, -1);
    let (confirm_status, confirm_body) = post_json(
        app.clone(),
        "/api/admin/mfa/enrollment/verify",
        Some(&session_token),
        Some(json!({ "code": enroll_code })),
    )
    .await;
    assert_eq!(confirm_status, StatusCode::OK, "{confirm_body}");
    let recovery_codes = confirm_body["recovery_codes"]
        .as_array()
        .expect("recovery codes array")
        .iter()
        .map(|code| code.as_str().expect("recovery code").to_string())
        .collect::<Vec<_>>();
    assert_eq!(recovery_codes.len(), 10);

    // Replaying the same enrollment TOTP code on login verify must fail; wrong codes also fail.
    let (_, replay_challenge) = login_password(&app, "mfa-admin", "secret123").await;
    assert_eq!(replay_challenge["mfa_required"], true, "{replay_challenge}");
    let (replay_status, _) = post_json(
        app.clone(),
        "/api/admin/login/verify",
        None,
        Some(json!({
            "challenge_token": replay_challenge["challenge_token"],
            "code": enroll_code,
        })),
    )
    .await;
    assert_eq!(replay_status, StatusCode::UNAUTHORIZED);

    // From here on, password alone only reaches the MFA challenge.
    let (_, challenge_body) = login_password(&app, "mfa-admin", "secret123").await;
    assert_eq!(challenge_body["mfa_required"], true, "{challenge_body}");
    let wrong_status;
    {
        let challenge_token = challenge_body["challenge_token"].as_str().unwrap();
        (wrong_status, _) = post_json(
            app.clone(),
            "/api/admin/login/verify",
            None,
            Some(json!({ "challenge_token": challenge_token, "code": "000000" })),
        )
        .await;
    }
    assert_eq!(wrong_status, StatusCode::UNAUTHORIZED);

    // A fresh challenge verified with a live code completes the login.
    let (_, retry_challenge) = login_password(&app, "mfa-admin", "secret123").await;
    let (verify_status, verify_body) = post_json(
        app.clone(),
        "/api/admin/login/verify",
        None,
        Some(json!({
            "challenge_token": retry_challenge["challenge_token"],
            "code": current_totp_code(&secret_base32),
        })),
    )
    .await;
    assert_eq!(verify_status, StatusCode::OK, "{verify_body}");
    let me_token = verify_body["token"].as_str().expect("session token");
    let (me_status, me_body) = common::request(
        app.clone(),
        Method::GET,
        "/api/admin/me",
        Some(me_token),
        None,
    )
    .await;
    assert_eq!(me_status, StatusCode::OK, "{me_body}");

    // A recovery code is accepted exactly once.
    let (_, recovery_challenge) = login_password(&app, "mfa-admin", "secret123").await;
    let (recovery_status, recovery_login) = post_json(
        app.clone(),
        "/api/admin/login/verify",
        None,
        Some(json!({
            "challenge_token": recovery_challenge["challenge_token"],
            "recovery_code": recovery_codes[0],
        })),
    )
    .await;
    assert_eq!(recovery_status, StatusCode::OK, "{recovery_login}");

    let (_, reuse_challenge) = login_password(&app, "mfa-admin", "secret123").await;
    let (reuse_status, _) = post_json(
        app.clone(),
        "/api/admin/login/verify",
        None,
        Some(json!({
            "challenge_token": reuse_challenge["challenge_token"],
            "recovery_code": recovery_codes[0],
        })),
    )
    .await;
    assert_eq!(reuse_status, StatusCode::UNAUTHORIZED);

    // Disabling needs both the password and a live code; afterwards plain login returns.
    let (disable_status, disable_body) = post_json(
        app.clone(),
        "/api/admin/mfa/disable",
        Some(me_token),
        Some(json!({
            "password": "secret123",
            "code": totp_code_with_offset(&secret_base32, 1),
        })),
    )
    .await;
    assert_eq!(disable_status, StatusCode::NO_CONTENT, "{disable_body}");

    let (final_status, final_body) = login_password(&app, "mfa-admin", "secret123").await;
    assert_eq!(final_status, StatusCode::OK, "{final_body}");
    assert!(final_body["token"].is_string(), "{final_body}");
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn five_wrong_codes_exhaust_the_login_challenge(pool: PgPool) {
    common::create_admin(&pool, "Super Admin", "lock-mfa", "secret123").await;
    let app = app_with_mfa(pool.clone());

    let (_, plain) = login_password(&app, "lock-mfa", "secret123").await;
    let session_token = plain["token"].as_str().unwrap();
    let (start_status, start_body) = post_json(
        app.clone(),
        "/api/admin/mfa/enrollment",
        Some(session_token),
        Some(json!({ "current_password": "secret123" })),
    )
    .await;
    assert_eq!(start_status, StatusCode::OK, "{start_body}");
    let secret_base32 = start_body["secret_base32"].as_str().unwrap();
    let (confirm_status, _) = post_json(
        app.clone(),
        "/api/admin/mfa/enrollment/verify",
        Some(session_token),
        Some(json!({ "code": totp_code_with_offset(secret_base32, 0) })),
    )
    .await;
    assert_eq!(confirm_status, StatusCode::OK, "{confirm_status}");

    let (_, challenge) = login_password(&app, "lock-mfa", "secret123").await;
    let challenge_token = challenge["challenge_token"].as_str().unwrap();
    for attempt in 0..5 {
        let (status, _) = post_json(
            app.clone(),
            "/api/admin/login/verify",
            None,
            Some(json!({
                "challenge_token": challenge_token,
                "code": format!("{attempt:06}"),
            })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    // The schema-capped attempt budget is spent, so even the genuine code cannot pass.
    let (dead_status, dead_body) = post_json(
        app.clone(),
        "/api/admin/login/verify",
        None,
        Some(json!({
            "challenge_token": challenge_token,
            "code": current_totp_code(secret_base32),
        })),
    )
    .await;
    assert_eq!(dead_status, StatusCode::UNAUTHORIZED, "{dead_body}");

    // Five wrong authenticator codes also lock out password sign-ins during the 15-minute window.
    let (throttled_status, _) = login_password(&app, "lock-mfa", "secret123").await;
    assert_eq!(throttled_status, StatusCode::TOO_MANY_REQUESTS);

    // After the cooldown window passes, a brand-new challenge with the genuine code still logs in.
    sqlx::query(
        "DELETE FROM admin_login_failures WHERE username IN ('lock-mfa', 'login:lock-mfa')",
    )
    .execute(&pool)
    .await
    .expect("clear login failure cooldown");
    let (_, fresh_challenge) = login_password(&app, "lock-mfa", "secret123").await;
    let (fresh_status, fresh_body) = post_json(
        app,
        "/api/admin/login/verify",
        None,
        Some(json!({
            "challenge_token": fresh_challenge["challenge_token"],
            "code": totp_code_with_offset(secret_base32, 1),
        })),
    )
    .await;
    assert_eq!(fresh_status, StatusCode::OK, "{fresh_body}");
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn mfa_enrollment_rejects_missing_or_wrong_current_password(pool: PgPool) {
    common::create_admin(&pool, "Super Admin", "reauth-mfa", "secret123").await;
    let app = app_with_mfa(pool);

    let (login_status, login_body) = login_password(&app, "reauth-mfa", "secret123").await;
    assert_eq!(login_status, StatusCode::OK, "{login_body}");
    let session_token = login_body["token"].as_str().expect("token").to_string();

    // Missing JSON body / current_password fails validation (4xx) without issuing a secret.
    let (missing_status, missing_body) = post_json(
        app.clone(),
        "/api/admin/mfa/enrollment",
        Some(&session_token),
        Some(json!({})),
    )
    .await;
    assert!(
        missing_status.is_client_error(),
        "expected 4xx on missing current_password, got {missing_status}: {missing_body}"
    );
    assert!(missing_body["secret_base32"].is_null(), "{missing_body}");

    // Wrong current_password is rejected with 401 Unauthorized.
    let (wrong_status, wrong_body) = post_json(
        app,
        "/api/admin/mfa/enrollment",
        Some(&session_token),
        Some(json!({ "current_password": "wrong-password" })),
    )
    .await;
    assert_eq!(wrong_status, StatusCode::UNAUTHORIZED, "{wrong_body}");
}
