use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use axum::{
    Json, Router,
    body::Body,
    http::{Request, StatusCode},
    routing::{get, post},
};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{
    app_state::AppState,
    models::{CreateOrderInput, CreateOrderItemInput},
    routes,
};

use super::*;

async fn mock_server(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("mock listener");
    let address = listener.local_addr().expect("mock address");
    tokio::spawn(async move {
        axum::serve(listener, router).await.expect("mock server");
    });
    format!("http://{address}")
}

async fn create_test_order(pool: &PgPool, stock: i32) -> (Order, i32) {
    let product_id = sqlx::query_scalar::<_, i32>("SELECT id FROM products ORDER BY id LIMIT 1")
        .fetch_one(pool)
        .await
        .expect("seed product");
    sqlx::query(
        "UPDATE products SET price_cents = 1000, stock_quantity = $1, featured = TRUE WHERE id = $2",
    )
        .bind(stock)
        .bind(product_id)
        .execute(pool)
        .await
        .expect("set stock");
    let order = crate::modules::orders::service::create_order(
        pool,
        "test",
        &CreateOrderInput {
            customer_name: "Sandbox Buyer".to_string(),
            customer_email: "buyer@example.com".to_string(),
            customer_phone: Some("0123456789".to_string()),
            fulfillment_method: Some("pickup".to_string()),
            items: vec![CreateOrderItemInput {
                product_id,
                quantity: 1,
            }],
            promotion_id: None,
            voucher_code: None,
            shipping_address: None,
            shipping_service_code: None,
        },
        None,
    )
    .await
    .expect("test order");
    (order, product_id)
}

async fn setup_pending(pool: &PgPool, stock: i32) -> (Order, i32, i32, String) {
    let (order, product_id) = create_test_order(pool, stock).await;
    let reference = provider_order_id(order.id).expect("reference");
    let request_id = format!("request-{}", order.id);
    db::begin_gateway_payment_with_currency(
        pool,
        PROVIDER,
        order.id,
        &reference,
        order.total_cents,
        "MYR",
    )
    .await
    .expect("begin payment");
    db::bind_gateway_payment_request(
        pool,
        PROVIDER,
        &reference,
        &request_id,
        order.total_cents,
        "MYR",
    )
    .await
    .expect("bind request");
    let payment_id = sqlx::query_scalar::<_, i32>(
        "SELECT id FROM payments WHERE provider = 'hitpay' AND provider_request_id = $1",
    )
    .bind(&request_id)
    .fetch_one(pool)
    .await
    .expect("payment id");
    (order, product_id, payment_id, request_id)
}

fn payment_payload(
    order: &Order,
    request_id: &str,
    payment_id: &str,
    status: &str,
    amount: &str,
    currency: &str,
    reference: Option<&str>,
) -> Vec<u8> {
    let child_status = if status == "completed" {
        "succeeded"
    } else {
        "failed"
    };
    serde_json::to_vec(&json!({
        "id": request_id,
        "amount": amount,
        "currency": currency,
        "status": status,
        "reference_number": reference.map(str::to_string).unwrap_or_else(|| format!("EKW-{}", order.id)),
        "payments": [{
            "id": payment_id,
            "status": child_status,
            "amount": amount,
            "currency": currency,
            "status_reason": if status == "failed" { "Card declined" } else { "" }
        }]
    }))
    .expect("payload")
}

fn signature(config: &HitPayConfig, payload: &[u8]) -> String {
    let mut mac = HmacSha256::new_from_slice(config.webhook_salt.as_bytes()).expect("HMAC");
    mac.update(payload);
    let bytes = mac.finalize().into_bytes();
    let mut output = String::new();
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

async fn send_event(
    pool: &PgPool,
    config: &HitPayConfig,
    payload: &[u8],
    event_type: &str,
) -> Result<db::VerifiedGatewayEventOutcome> {
    process_webhook(
        pool,
        config,
        &signature(config, payload),
        event_type,
        "payment_request",
        payload,
    )
    .await
}

async fn captured_payment(pool: &PgPool) -> (Order, i32, i32, String, HitPayConfig) {
    let (order, product_id, payment_id, request_id) = setup_pending(pool, 5).await;
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let payload = payment_payload(
        &order,
        &request_id,
        "payment-success",
        "completed",
        "10.00",
        "MYR",
        None,
    );
    send_event(pool, &config, &payload, "completed")
        .await
        .expect("capture");
    (order, product_id, payment_id, request_id, config)
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn successful_sandbox_hosted_payment_request_is_provider_neutral(pool: PgPool) {
    let (order, _) = create_test_order(&pool, 5).await;
    let body = json!({
        "id": format!("request-{}", order.id),
        "amount": "10.00",
        "currency": "MYR",
        "status": "pending",
        "reference_number": format!("EKW-{}", order.id),
        "url": format!("https://securecheckout.sandbox.hit-pay.com/payment-request/test/{}/checkout", order.id)
    });
    let api_base = mock_server(Router::new().route(
        "/v1/payment-requests",
        post(move || {
            let body = body.clone();
            async move { Json(body) }
        }),
    ))
    .await;
    let checkout = start_checkout(&pool, &HitPayConfig::test_config(api_base), order)
        .await
        .expect("sandbox checkout");
    let serialized = serde_json::to_value(checkout).expect("serialize");
    assert_eq!(serialized["provider"], "hitpay");
    assert!(serialized.get("api_key").is_none());
    assert!(serialized.get("payment_request_id").is_none());
}

#[test]
fn current_and_legacy_official_sandbox_checkout_hosts_are_accepted() {
    for host in SANDBOX_CHECKOUT_HOSTS {
        let response = HitPayPaymentRequest {
            id: "request-host-check".to_string(),
            amount: json!("10.00"),
            currency: "MYR".to_string(),
            status: "pending".to_string(),
            reference_number: "EKW-1".to_string(),
            url: format!(
                "https://{host}/payment-request/@ekoway-hardware/request-host-check/checkout"
            ),
            payments: Vec::new(),
        };
        validate_created_request(&response, "EKW-1", 1000, HitPayMode::Sandbox)
            .expect("official sandbox host");
    }

    let response = HitPayPaymentRequest {
        id: "request-host-check".to_string(),
        amount: json!("10.00"),
        currency: "MYR".to_string(),
        status: "pending".to_string(),
        reference_number: "EKW-1".to_string(),
        url: "https://checkout.hit-pay.example/payment/request-host-check".to_string(),
        payments: Vec::new(),
    };
    assert!(validate_created_request(&response, "EKW-1", 1000, HitPayMode::Sandbox).is_err());
}

#[test]
fn production_checkout_hosts_are_official_and_never_sandbox() {
    assert!(checkout_host_is_allowed(
        HitPayMode::Production,
        "checkout.hit-pay.com"
    ));
    assert!(checkout_host_is_allowed(
        HitPayMode::Production,
        "securecheckout.hit-pay.com"
    ));
    assert!(!checkout_host_is_allowed(
        HitPayMode::Production,
        "checkout.sandbox.hit-pay.com"
    ));
    assert!(!checkout_host_is_allowed(
        HitPayMode::Production,
        "checkout.hit-pay.example"
    ));
}

#[test]
fn mode_specific_credentials_cannot_be_mixed() {
    let resolve = |pairs: &[(&str, &str)]| {
        let values = pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect::<HashMap<_, _>>();
        resolve_environment(|key| values.get(key).cloned())
    };

    let sandbox = resolve(&[
        ("HITPAY_MODE", "sandbox"),
        ("HITPAY_API_KEY", "sandbox-key"),
        ("HITPAY_WEBHOOK_SALT", "sandbox-salt"),
    ])
    .expect("legacy sandbox credentials remain compatible")
    .expect("sandbox config");
    assert_eq!(sandbox.mode, HitPayMode::Sandbox);
    assert_eq!(sandbox.api_base, SANDBOX_API_BASE);

    let production = resolve(&[
        ("HITPAY_MODE", "production"),
        ("HITPAY_PRODUCTION_API_KEY", "production-key"),
        ("HITPAY_PRODUCTION_WEBHOOK_SALT", "production-salt"),
    ])
    .expect("production config")
    .expect("production credentials");
    assert_eq!(production.mode, HitPayMode::Production);
    assert_eq!(production.api_base, PRODUCTION_API_BASE);

    assert!(
        resolve(&[
            ("HITPAY_MODE", "production"),
            ("HITPAY_API_KEY", "ambiguous-key"),
            ("HITPAY_WEBHOOK_SALT", "ambiguous-salt"),
            ("HITPAY_PRODUCTION_API_KEY", "production-key"),
            ("HITPAY_PRODUCTION_WEBHOOK_SALT", "production-salt"),
        ])
        .is_err()
    );
    assert!(
        resolve(&[
            ("HITPAY_MODE", "sandbox"),
            ("HITPAY_SANDBOX_API_KEY", "sandbox-key"),
            ("HITPAY_SANDBOX_WEBHOOK_SALT", "sandbox-salt"),
            ("HITPAY_PRODUCTION_API_KEY", "production-key"),
        ])
        .is_err()
    );
    assert!(
        resolve(&[
            ("HITPAY_MODE", "production"),
            ("HITPAY_PRODUCTION_API_KEY", "production-key"),
            ("HITPAY_PRODUCTION_WEBHOOK_SALT", "production-salt"),
            ("HITPAY_PRODUCTION_API_URL", SANDBOX_API_BASE),
        ])
        .is_err()
    );
    assert!(validate_redirect_url("http://example.com/return", HitPayMode::Production).is_err());
    assert!(validate_redirect_url("https://example.com/return", HitPayMode::Production).is_ok());
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn failed_declined_payment_releases_reserved_stock(pool: PgPool) {
    let (order, product_id, payment_id, request_id) = setup_pending(&pool, 5).await;
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let payload = payment_payload(
        &order,
        &request_id,
        "payment-failed",
        "failed",
        "10.00",
        "MYR",
        None,
    );
    send_event(&pool, &config, &payload, "failed")
        .await
        .expect("failed event");
    assert_eq!(
        db::fetch_gateway_payment(&pool, payment_id)
            .await
            .unwrap()
            .status,
        "Failed"
    );
    let stock = sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock, 5);
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn abandoned_checkout_releases_after_default_sixty_minutes(pool: PgPool) {
    let (order, product_id, _, _) = setup_pending(&pool, 5).await;
    let minutes = sqlx::query_scalar::<_, String>(
        "SELECT value FROM system_settings WHERE key = 'inventory.unpaid_release_minutes'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(minutes, "60");
    sqlx::query("UPDATE orders SET created_at = now() - interval '61 minutes' WHERE id = $1")
        .bind(order.id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(db::release_abandoned_order_stock(&pool).await.unwrap(), 1);
    let stock = sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock, 5);
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn spoofed_manual_return_url_cannot_change_payment(pool: PgPool) {
    let (_, _, payment_id, _) = setup_pending(&pool, 5).await;
    let app = routes::build_router(
        AppState::new(pool.clone()),
        "http://localhost:5173".parse().unwrap(),
    );
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/payments/hitpay/return?status=completed&reference=fake")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        db::fetch_gateway_payment(&pool, payment_id)
            .await
            .unwrap()
            .status,
        "Pending"
    );
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn invalid_webhook_signature_fails_without_mutation(pool: PgPool) {
    let (order, product_id, payment_id, request_id) = setup_pending(&pool, 5).await;
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let payload = payment_payload(
        &order,
        &request_id,
        "payment-success",
        "completed",
        "10.00",
        "MYR",
        None,
    );
    assert!(
        process_webhook(
            &pool,
            &config,
            &"00".repeat(32),
            "completed",
            "payment_request",
            &payload
        )
        .await
        .is_err()
    );
    assert_eq!(
        db::fetch_gateway_payment(&pool, payment_id)
            .await
            .unwrap()
            .status,
        "Pending"
    );
    let stock = sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock, 4);
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn duplicate_webhook_creates_one_capture_and_one_event(pool: PgPool) {
    let (order, _, payment_id, request_id) = setup_pending(&pool, 5).await;
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let payload = payment_payload(
        &order,
        &request_id,
        "payment-success",
        "completed",
        "10.00",
        "MYR",
        None,
    );
    assert!(matches!(
        send_event(&pool, &config, &payload, "completed")
            .await
            .unwrap()
            .event,
        db::GatewayEventOutcome::Applied
    ));
    assert!(matches!(
        send_event(&pool, &config, &payload, "completed")
            .await
            .unwrap()
            .event,
        db::GatewayEventOutcome::Duplicate
    ));
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM payment_gateway_events WHERE payment_id = $1",
    )
    .bind(payment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 1);
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn out_of_order_failed_then_completed_event_recovers_safely(pool: PgPool) {
    let (order, product_id, payment_id, request_id) = setup_pending(&pool, 5).await;
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let failed = payment_payload(
        &order,
        &request_id,
        "payment-failed",
        "failed",
        "10.00",
        "MYR",
        None,
    );
    let completed = payment_payload(
        &order,
        &request_id,
        "payment-success",
        "completed",
        "10.00",
        "MYR",
        None,
    );
    send_event(&pool, &config, &failed, "failed").await.unwrap();
    send_event(&pool, &config, &completed, "completed")
        .await
        .unwrap();
    let stale_failed = payment_payload(
        &order,
        &request_id,
        "another-failed-attempt",
        "failed",
        "10.00",
        "MYR",
        None,
    );
    send_event(&pool, &config, &stale_failed, "failed")
        .await
        .unwrap();
    assert_eq!(
        db::fetch_gateway_payment(&pool, payment_id)
            .await
            .unwrap()
            .status,
        "Captured"
    );
    let stock = sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock, 4);
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn inconsistent_amount_currency_reference_and_unknown_request_fail_closed(pool: PgPool) {
    let (order, product_id, payment_id, request_id) = setup_pending(&pool, 5).await;
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let cases = [
        payment_payload(&order, &request_id, "p1", "completed", "9.99", "MYR", None),
        payment_payload(&order, &request_id, "p2", "completed", "10.00", "SGD", None),
        payment_payload(
            &order,
            &request_id,
            "p3",
            "completed",
            "10.00",
            "MYR",
            Some("EKW-999999"),
        ),
        payment_payload(
            &order,
            "unknown-request",
            "p4",
            "completed",
            "10.00",
            "MYR",
            None,
        ),
    ];
    for payload in cases {
        assert!(
            send_event(&pool, &config, &payload, "completed")
                .await
                .is_err()
        );
    }
    assert_eq!(
        db::fetch_gateway_payment(&pool, payment_id)
            .await
            .unwrap()
            .status,
        "Pending"
    );
    let stock = sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock, 4);
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn unknown_or_changed_provider_payment_id_fails_closed(pool: PgPool) {
    let (order, _, payment_id, request_id) = setup_pending(&pool, 5).await;
    sqlx::query("UPDATE payments SET provider_payment_id = 'known-payment' WHERE id = $1")
        .bind(payment_id)
        .execute(&pool)
        .await
        .unwrap();
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let payload = payment_payload(
        &order,
        &request_id,
        "different-payment",
        "completed",
        "10.00",
        "MYR",
        None,
    );
    assert!(
        send_event(&pool, &config, &payload, "completed")
            .await
            .is_err()
    );
    assert_eq!(
        db::fetch_gateway_payment(&pool, payment_id)
            .await
            .unwrap()
            .status,
        "Pending"
    );
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn valid_late_payment_after_stock_release_reacquires_inventory(pool: PgPool) {
    let (order, product_id, payment_id, request_id) = setup_pending(&pool, 5).await;
    sqlx::query("UPDATE orders SET created_at = now() - interval '61 minutes' WHERE id = $1")
        .bind(order.id)
        .execute(&pool)
        .await
        .unwrap();
    db::release_abandoned_order_stock(&pool).await.unwrap();
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let payload = payment_payload(
        &order,
        &request_id,
        "payment-late",
        "completed",
        "10.00",
        "MYR",
        None,
    );
    send_event(&pool, &config, &payload, "completed")
        .await
        .unwrap();
    let payment = db::fetch_gateway_payment(&pool, payment_id).await.unwrap();
    assert_eq!(payment.status, "Captured");
    assert!(payment.provider_payment_id == "payment-late");
    let stock = sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock, 4);
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn late_payment_stock_shortfall_is_paid_audited_and_never_negative(pool: PgPool) {
    let (order, product_id, payment_id, request_id) = setup_pending(&pool, 1).await;
    sqlx::query("UPDATE orders SET created_at = now() - interval '61 minutes' WHERE id = $1")
        .bind(order.id)
        .execute(&pool)
        .await
        .unwrap();
    db::release_abandoned_order_stock(&pool).await.unwrap();
    let _other = create_test_order(&pool, 1).await;
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let payload = payment_payload(
        &order,
        &request_id,
        "payment-late",
        "completed",
        "10.00",
        "MYR",
        None,
    );
    send_event(&pool, &config, &payload, "completed")
        .await
        .unwrap();
    assert_eq!(
        db::fetch_gateway_payment(&pool, payment_id)
            .await
            .unwrap()
            .status,
        "Captured"
    );
    let stock = sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock, 0);
    let exceptions = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM payment_stock_exceptions WHERE payment_id = $1",
    )
    .bind(payment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(exceptions, 1);
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn reconciliation_is_explicit_fallback_and_captures_verified_status(pool: PgPool) {
    let (order, _, payment_id, request_id) = setup_pending(&pool, 5).await;
    let body = json!({
        "id": request_id,
        "amount": "10.00",
        "currency": "MYR",
        "status": "completed",
        "reference_number": format!("EKW-{}", order.id),
        "payments": [{
            "id":"reconciled-payment",
            "status":"succeeded",
            "amount":"10.00",
            "currency":"MYR",
            "status_reason": "",
            "status_reason_code": null
        }]
    });
    let api_base = mock_server(Router::new().route(
        "/v1/payment-requests/{id}",
        get(move || {
            let body = body.clone();
            async move { Json(body) }
        }),
    ))
    .await;
    let result = reconcile_payment(&pool, &HitPayConfig::test_config(api_base), payment_id)
        .await
        .expect("reconcile");
    assert!(result.changed);
    assert_eq!(result.status, "Captured");
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn successful_full_and_duplicate_refund_are_idempotent(pool: PgPool) {
    let (_, _, payment_id, _, _) = captured_payment(&pool).await;
    let calls = Arc::new(AtomicUsize::new(0));
    let response_calls = calls.clone();
    let api_base = mock_server(Router::new().route(
        "/v1/refund",
        post(move || { let calls = response_calls.clone(); async move {
            calls.fetch_add(1, Ordering::SeqCst);
            Json(json!({"id":"refund-1","payment_id":"payment-success","amount_refunded":"10.00","currency":"MYR","status":"succeeded"}))
        }}),
    )).await;
    let config = HitPayConfig::test_config(api_base);
    let input = GatewayRefundInput {
        payment_id,
        amount_cents: None,
        idempotency_key: "refund-key-1".to_string(),
        requested_by: "admin".to_string(),
    };
    let first = refund_payment(&pool, &config, input.clone())
        .await
        .expect("refund");
    let second = refund_payment(&pool, &config, input)
        .await
        .expect("duplicate");
    assert!(!first.duplicate && second.duplicate);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        db::fetch_gateway_payment(&pool, payment_id)
            .await
            .unwrap()
            .status,
        "Refunded"
    );
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn partial_refund_keeps_capture_and_is_auditable(pool: PgPool) {
    let (_, _, payment_id, _, _) = captured_payment(&pool).await;
    let api_base = mock_server(Router::new().route(
        "/v1/refund",
        post(|| async { Json(json!({"id":"refund-partial","payment_id":"payment-success","amount_refunded":"4.00","currency":"MYR","status":"succeeded"})) }),
    )).await;
    refund_payment(
        &pool,
        &HitPayConfig::test_config(api_base),
        GatewayRefundInput {
            payment_id,
            amount_cents: Some(400),
            idempotency_key: "partial-1".to_string(),
            requested_by: "admin".to_string(),
        },
    )
    .await
    .expect("partial refund");
    let payment = db::fetch_gateway_payment(&pool, payment_id).await.unwrap();
    assert_eq!(payment.status, "Captured");
    assert_eq!(payment.amount_refunded_cents, 400);
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn failed_refund_does_not_change_captured_payment_state(pool: PgPool) {
    let (_, _, payment_id, _, _) = captured_payment(&pool).await;
    let api_base = mock_server(Router::new().route(
        "/v1/refund",
        post(|| async {
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"message":"declined"})),
            )
        }),
    ))
    .await;
    let result = refund_payment(
        &pool,
        &HitPayConfig::test_config(api_base),
        GatewayRefundInput {
            payment_id,
            amount_cents: None,
            idempotency_key: "failed-1".to_string(),
            requested_by: "admin".to_string(),
        },
    )
    .await;
    assert!(result.is_err());
    let payment = db::fetch_gateway_payment(&pool, payment_id).await.unwrap();
    assert_eq!(payment.status, "Captured");
    assert_eq!(payment.amount_refunded_cents, 0);
}

#[sqlx::test(fixtures("../../../../db/seed.sql"))]
async fn concurrent_duplicate_capture_is_race_safe(pool: PgPool) {
    let (order, product_id, payment_id, request_id) = setup_pending(&pool, 5).await;
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let payload = payment_payload(
        &order,
        &request_id,
        "payment-race",
        "completed",
        "10.00",
        "MYR",
        None,
    );
    let (left, right) = tokio::join!(
        send_event(&pool, &config, &payload, "completed"),
        send_event(&pool, &config, &payload, "completed")
    );
    assert!(left.is_ok() && right.is_ok());
    assert_eq!(
        db::fetch_gateway_payment(&pool, payment_id)
            .await
            .unwrap()
            .status,
        "Captured"
    );
    let stock = sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock, 4);
}

#[test]
fn raw_body_signature_and_money_parser_are_strict() {
    let config = HitPayConfig::test_config("http://127.0.0.1:1".to_string());
    let raw = br#"{"amount":"10.00"}"#;
    let signed = signature(&config, raw);
    config
        .verify_webhook_signature(raw, &signed)
        .expect("exact body");
    assert!(
        config
            .verify_webhook_signature(br#"{ "amount":"10.00"}"#, &signed)
            .is_err()
    );
    assert_eq!(
        money_to_cents(&Value::String("10.00".to_string())).unwrap(),
        1000
    );
    assert!(money_to_cents(&Value::String("10.001".to_string())).is_err());
}
