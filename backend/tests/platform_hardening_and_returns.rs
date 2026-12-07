mod common;

use axum::{
    Router,
    http::{Method, StatusCode},
};
use online_shopping_api::{
    app_state::AppState,
    db::{
        self, GatewayEventOutcome, GatewayPaymentStatus, GatewayRefundSync,
        VerifiedGatewayPaymentEvent,
    },
    models::{
        CreateOrderReturnInput, CreateOrderReturnItemInput, InspectOrderReturnInput,
        InspectOrderReturnItemInput,
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn create_checkout_order(
    app: &Router,
    customer_name: &str,
    customer_email: &str,
    product_id: i32,
    quantity: i32,
    voucher_code: Option<&str>,
) -> Value {
    let mut payload = json!({
        "customer_name": customer_name,
        "customer_email": customer_email,
        "items": [{ "product_id": product_id, "quantity": quantity }]
    });
    if let Some(code) = voucher_code {
        payload["voucher_code"] = json!(code);
    }
    let (status, body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(payload),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn hitpay_refund_concurrency_backfill_and_zero_delta_reconcile(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    sqlx::query("UPDATE products SET price_cents = 5000, stock_quantity = 20 WHERE id = 1")
        .execute(&pool)
        .await
        .expect("set product 1");

    let app = common::app(pool.clone());
    let order =
        create_checkout_order(&app, "Refund Tester", "refund@example.com", 1, 2, None).await;
    let order_id = order["id"].as_i64().expect("order id") as i32;
    let total_cents = order["total_cents"].as_i64().expect("total_cents") as i32;
    assert_eq!(total_cents, 10_000);

    let provider_order_id = format!("EKW-{order_id}-r1");
    let provider_request_id = "hp-req-refund-1";
    db::begin_gateway_payment(&pool, "hitpay", order_id, &provider_order_id, total_cents)
        .await
        .expect("begin gateway payment");
    db::bind_gateway_payment_request(
        &pool,
        "hitpay",
        &provider_order_id,
        provider_request_id,
        total_cents,
        "MYR",
    )
    .await
    .expect("bind gateway request");
    db::apply_verified_gateway_payment_event(
        &pool,
        &VerifiedGatewayPaymentEvent {
            provider: "hitpay",
            event_key: "capture-refund-test-1",
            provider_order_id: &provider_order_id,
            provider_request_id,
            provider_payment_id: "hp-pay-1",
            amount_cents: total_cents,
            currency: "MYR",
            status: GatewayPaymentStatus::Captured,
            message: "Captured payment",
            payload_sha256: "sha-capture-1",
        },
    )
    .await
    .expect("capture payment");

    let payment_id =
        sqlx::query_scalar::<_, i32>("SELECT id FROM payments WHERE provider_request_id = $1")
            .bind(provider_request_id)
            .fetch_one(&pool)
            .await
            .expect("fetch payment id");

    // Start first partial refund -> stays Pending.
    let prep1 = db::prepare_gateway_refund(
        &pool,
        payment_id,
        "hitpay",
        Some(4_000),
        "refund-key-1",
        "admin",
    )
    .await
    .expect("prepare partial refund 1");
    assert!(prep1.existing_status.is_none());

    // Concurrent second partial refund with a different key must be rejected while key-1 is Pending.
    let concurrent_err = db::prepare_gateway_refund(
        &pool,
        payment_id,
        "hitpay",
        Some(3_000),
        "refund-key-2",
        "admin",
    )
    .await
    .expect_err("concurrent pending refund must fail");
    assert!(
        concurrent_err.to_string().contains("currently in progress")
            || concurrent_err.to_string().contains("reconcile"),
        "{concurrent_err}"
    );

    // Reconciliation learns the provider refunded 4000 BEFORE HTTP completion fills provider_refund_id.
    let delta =
        db::settle_reconciled_gateway_refunds_with_delta(&pool, payment_id, Some(4_000), false)
            .await
            .expect("reconcile settles partial refund");
    assert_eq!(delta, 4_000);

    let (status_after_reconcile, refund_id_after_reconcile) =
        sqlx::query_as::<_, (String, String)>(
            "SELECT status, provider_refund_id FROM payment_refunds WHERE id = $1",
        )
        .bind(prep1.refund_id)
        .fetch_one(&pool)
        .await
        .expect("refund row after reconcile");
    assert_eq!(status_after_reconcile, "Succeeded");
    assert_eq!(refund_id_after_reconcile, "");

    // Delayed HTTP response now calls complete_gateway_refund -> backfills provider_refund_id
    // WITHOUT double-counting payments.amount_refunded_cents.
    db::complete_gateway_refund(&pool, prep1.refund_id, "hp-ref-1", "hp-pay-1", 4_000, "MYR")
        .await
        .expect("complete_gateway_refund backfills provider_refund_id");

    let backfilled_id = sqlx::query_scalar::<_, String>(
        "SELECT provider_refund_id FROM payment_refunds WHERE id = $1",
    )
    .bind(prep1.refund_id)
    .fetch_one(&pool)
    .await
    .expect("backfilled refund id");
    assert_eq!(backfilled_id, "hp-ref-1");

    let payment_refunded_cents =
        sqlx::query_scalar::<_, i32>("SELECT amount_refunded_cents FROM payments WHERE id = $1")
            .bind(payment_id)
            .fetch_one(&pool)
            .await
            .expect("payment refunded total");
    assert_eq!(payment_refunded_cents, 4_000);

    // Prepare another refund, mark it Unknown (timeout), then reconcile with provider reporting 4000
    // (delta == 0 -> Unknown moves to Failed, unblocking a fresh retry key).
    let prep2 = db::prepare_gateway_refund(
        &pool,
        payment_id,
        "hitpay",
        Some(2_000),
        "refund-key-2",
        "admin",
    )
    .await
    .expect("prepare refund 2");
    db::fail_gateway_refund(&pool, prep2.refund_id, "Timeout", true)
        .await
        .expect("mark unknown");

    let zero_delta =
        db::settle_reconciled_gateway_refunds_with_delta(&pool, payment_id, Some(4_000), false)
            .await
            .expect("zero-delta reconcile clears Unknown");
    assert_eq!(zero_delta, 0);

    let prep2_status =
        sqlx::query_scalar::<_, String>("SELECT status FROM payment_refunds WHERE id = $1")
            .bind(prep2.refund_id)
            .fetch_one(&pool)
            .await
            .expect("prep2 status");
    assert_eq!(prep2_status, "Failed");

    let prep3 = db::prepare_gateway_refund(
        &pool,
        payment_id,
        "hitpay",
        Some(2_000),
        "refund-key-3",
        "admin",
    )
    .await
    .expect("fresh retry key succeeds once Unknown is cleared");
    assert!(prep3.refund_id > prep2.refund_id);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn atomic_gateway_webhook_with_refund_and_replay_idempotency(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    sqlx::query("UPDATE products SET price_cents = 5000, stock_quantity = 20 WHERE id = 1")
        .execute(&pool)
        .await
        .expect("set product 1");

    let app = common::app(pool.clone());
    let order =
        create_checkout_order(&app, "Webhook Buyer", "webhook@example.com", 1, 2, None).await;
    let order_id = order["id"].as_i64().expect("order id") as i32;
    let total_cents = order["total_cents"].as_i64().expect("total") as i32;
    let provider_order_id = format!("EKW-{order_id}-wh");
    let provider_request_id = "hp-req-wh-1";

    db::begin_gateway_payment(&pool, "hitpay", order_id, &provider_order_id, total_cents)
        .await
        .expect("begin");
    db::bind_gateway_payment_request(
        &pool,
        "hitpay",
        &provider_order_id,
        provider_request_id,
        total_cents,
        "MYR",
    )
    .await
    .expect("bind");
    db::apply_verified_gateway_payment_event(
        &pool,
        &VerifiedGatewayPaymentEvent {
            provider: "hitpay",
            event_key: "wh-capture-1",
            provider_order_id: &provider_order_id,
            provider_request_id,
            provider_payment_id: "hp-pay-wh-1",
            amount_cents: total_cents,
            currency: "MYR",
            status: GatewayPaymentStatus::Captured,
            message: "Captured",
            payload_sha256: "sha-cap",
        },
    )
    .await
    .expect("capture");

    let event = VerifiedGatewayPaymentEvent {
        provider: "hitpay",
        event_key: "wh-refund-1",
        provider_order_id: &provider_order_id,
        provider_request_id,
        provider_payment_id: "hp-pay-wh-1",
        amount_cents: total_cents,
        currency: "MYR",
        status: GatewayPaymentStatus::Captured,
        message: "Partially refunded",
        payload_sha256: "sha-ref-1",
    };

    let outcome = db::apply_verified_gateway_payment_event_with_refund(
        &pool,
        &event,
        Some(GatewayRefundSync {
            provider_refunded_cents: Some(3_500),
            provider_reports_refunded: false,
        }),
    )
    .await
    .expect("apply refund event");
    assert_eq!(outcome.event, GatewayEventOutcome::Applied);
    assert_eq!(outcome.newly_refunded, Some((order_id, 3_500)));

    // Replaying exact same event_key is a Duplicate with zero further refund mutation.
    let replay = db::apply_verified_gateway_payment_event_with_refund(
        &pool,
        &event,
        Some(GatewayRefundSync {
            provider_refunded_cents: Some(3_500),
            provider_reports_refunded: false,
        }),
    )
    .await
    .expect("replay refund event");
    assert_eq!(replay.event, GatewayEventOutcome::Duplicate);
    assert_eq!(replay.newly_refunded, None);

    let refunded_cents = sqlx::query_scalar::<_, i32>(
        "SELECT amount_refunded_cents FROM payments WHERE provider_request_id = $1",
    )
    .bind(provider_request_id)
    .fetch_one(&pool)
    .await
    .expect("refunded cents");
    assert_eq!(refunded_cents, 3_500);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn catalogue_import_preserves_unexported_delivered_sales_and_inspected_returns(pool: PgPool) {
    common::create_admin(&pool, "Super Admin", "cat-admin", "secret123").await;
    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "cat-admin", "secret123").await;

    let csv_initial = "\
item_code,display_name,category,uom,stock_qty,price_myr
SKU-IMP-A,Test Hammer A,hand-tools,UNIT,20,25.00
SKU-IMP-B,Test Wrench B,hand-tools,UNIT,20,30.00
";
    let report1 = db::import_catalogue(&pool, csv_initial)
        .await
        .expect("initial import");
    assert_eq!(report1.products_created, 2);

    let prod_a = sqlx::query_scalar::<_, i32>(
        "SELECT id FROM products WHERE source_item_code = 'SKU-IMP-A'",
    )
    .fetch_one(&pool)
    .await
    .expect("prod_a id");
    let prod_b = sqlx::query_scalar::<_, i32>(
        "SELECT id FROM products WHERE source_item_code = 'SKU-IMP-B'",
    )
    .fetch_one(&pool)
    .await
    .expect("prod_b id");

    // Order 1 (un-exported, completed): 5x SKU-A, 3x SKU-B
    let (ord1_status, ord1_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Completed Unexported Buyer",
            "customer_email": "unexported@example.com",
            "items": [
                { "product_id": prod_a, "quantity": 5 },
                { "product_id": prod_b, "quantity": 3 }
            ]
        })),
    )
    .await;
    assert_eq!(ord1_status, StatusCode::CREATED, "{ord1_body}");
    let ord1_id = ord1_body["id"].as_i64().expect("ord1 id") as i32;

    // Move order 1 to completed (pickup: received -> picking -> packed -> ready_for_pickup -> completed).
    for to_status in ["picking", "packed", "ready_for_pickup", "completed"] {
        let (step_status, step_body) = common::request(
            app.clone(),
            Method::PUT,
            &format!("/api/admin/orders/{ord1_id}/fulfillment"),
            Some(&token),
            Some(json!({ "to_status": to_status, "note": "step" })),
        )
        .await;
        assert_eq!(step_status, StatusCode::OK, "{to_status}: {step_body}");
    }

    // Order 2 (exported to AutoCount): 4x SKU-A
    let ord2_body = create_checkout_order(
        &app,
        "Exported Buyer",
        "exported@example.com",
        prod_a,
        4,
        None,
    )
    .await;
    let ord2_id = ord2_body["id"].as_i64().expect("ord2 id") as i32;
    let (inv_status, inv_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/from-order/{ord2_id}"),
        Some(&token),
        Some(json!({ "discount_cents": 0 })),
    )
    .await;
    assert_eq!(inv_status, StatusCode::CREATED, "{inv_body}");
    let inv_id = inv_body["id"].as_i64().expect("inv_id") as i32;
    sqlx::query("UPDATE invoices SET exported_to_autocount_at = now() WHERE id = $1")
        .bind(inv_id)
        .execute(&pool)
        .await
        .expect("mark exported");

    // Log and inspect a return on un-exported order 1 accepting 2x SKU-A.
    let (ret, _) = db::create_order_return(
        &pool,
        ord1_id,
        &CreateOrderReturnInput {
            idempotency_key: Some("imp-ret-1".to_string()),
            reason: "Excess units returned".to_string(),
            items: vec![CreateOrderReturnItemInput {
                product_id: prod_a,
                requested_quantity: 2,
            }],
        },
        "cat-admin",
    )
    .await
    .expect("create return");

    db::inspect_order_return(
        &pool,
        ret.id,
        &InspectOrderReturnInput {
            inspection_note: Some("Resaleable".to_string()),
            items: vec![InspectOrderReturnItemInput {
                product_id: prod_a,
                received_quantity: 2,
                accepted_quantity: 2,
                rejected_quantity: 0,
                condition_note: Some("Sealed".to_string()),
            }],
        },
        "cat-admin",
    )
    .await
    .expect("inspect return");

    // Re-import CSV in reverse order (B then A) with raw AutoCount stock 20 each.
    let csv_reimport = "\
item_code,display_name,category,uom,stock_qty,price_myr
SKU-IMP-B,Test Wrench B,hand-tools,UNIT,20,30.00
SKU-IMP-A,Test Hammer A,hand-tools,UNIT,20,25.00
";
    let report2 = db::import_catalogue(&pool, csv_reimport)
        .await
        .expect("reimport");
    assert_eq!(report2.products_updated, 2);

    // SKU-B: 20 - 3 (completed un-exported) = 17.
    // SKU-A: 20 - (5 completed un-exported - 2 inspected restocked) = 17 (4 exported NOT subtracted).
    let stock_a = sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = $1")
        .bind(prod_a)
        .fetch_one(&pool)
        .await
        .expect("stock a");
    let stock_b = sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = $1")
        .bind(prod_b)
        .fetch_one(&pool)
        .await
        .expect("stock b");
    assert_eq!(stock_b, 17);
    assert_eq!(stock_a, 17);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn post_picking_cancel_skips_auto_restock_and_released_order_blocks_invoice(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "cancel-admin", "secret123").await;
    sqlx::query("UPDATE products SET stock_quantity = 20 WHERE id = 1")
        .execute(&pool)
        .await
        .expect("set stock");

    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "cancel-admin", "secret123").await;

    // Order 1: cancel directly from `received` -> auto-restocks + sets stock_released_at + blocks invoice.
    let ord1 = create_checkout_order(&app, "Early Cancel", "early@example.com", 1, 3, None).await;
    let ord1_id = ord1["id"].as_i64().unwrap() as i32;
    let stock_after_ord1 =
        sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stock_after_ord1, 17);

    let (c1_status, c1_body) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/orders/{ord1_id}/fulfillment"),
        Some(&token),
        Some(json!({ "to_status": "canceled", "note": "Canceled before picking" })),
    )
    .await;
    assert_eq!(c1_status, StatusCode::OK, "{c1_body}");
    let stock_after_c1 =
        sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stock_after_c1, 20);

    let ord1_released = sqlx::query_scalar::<_, bool>(
        "SELECT stock_released_at IS NOT NULL FROM orders WHERE id = $1",
    )
    .bind(ord1_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(ord1_released);

    // Released-stock order must block invoice creation.
    let (inv_blocked_status, inv_blocked_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/from-order/{ord1_id}"),
        Some(&token),
        Some(json!({ "discount_cents": 0 })),
    )
    .await;
    assert_eq!(
        inv_blocked_status,
        StatusCode::BAD_REQUEST,
        "{inv_blocked_body}"
    );

    // Order 2: move to `picking`, then cancel via fulfillment -> does NOT auto-restock.
    let ord2 =
        create_checkout_order(&app, "Picked Cancel Ful", "picked1@example.com", 1, 4, None).await;
    let ord2_id = ord2["id"].as_i64().unwrap() as i32;
    let (p2_status, _) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/orders/{ord2_id}/fulfillment"),
        Some(&token),
        Some(json!({ "to_status": "picking", "note": "Started picking" })),
    )
    .await;
    assert_eq!(p2_status, StatusCode::OK);

    let (c2_status, c2_body) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/orders/{ord2_id}/fulfillment"),
        Some(&token),
        Some(json!({ "to_status": "canceled", "note": "Canceled mid-pick" })),
    )
    .await;
    assert_eq!(c2_status, StatusCode::OK, "{c2_body}");

    let (ord2_stock_released, ord2_offers_released) = sqlx::query_as::<_, (bool, bool)>(
        "SELECT stock_released_at IS NOT NULL, offers_released_at IS NOT NULL FROM orders WHERE id = $1",
    )
    .bind(ord2_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!ord2_stock_released);
    assert!(ord2_offers_released);
    let stock_after_c2 =
        sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stock_after_c2, 16);

    // Order 3: move to `picking`, then cancel via sales status -> does NOT auto-restock either.
    let ord3 = create_checkout_order(
        &app,
        "Picked Cancel Sales",
        "picked2@example.com",
        1,
        2,
        None,
    )
    .await;
    let ord3_id = ord3["id"].as_i64().unwrap() as i32;
    let (p3_status, _) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/orders/{ord3_id}/fulfillment"),
        Some(&token),
        Some(json!({ "to_status": "picking", "note": "Started picking" })),
    )
    .await;
    assert_eq!(p3_status, StatusCode::OK);

    let (c3_status, c3_body) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/sales/{ord3_id}/status"),
        Some(&token),
        Some(json!({ "status": "cancelled", "note": "Sales canceled after pick" })),
    )
    .await;
    assert_eq!(c3_status, StatusCode::OK, "{c3_body}");

    let ord3_stock_released = sqlx::query_scalar::<_, bool>(
        "SELECT stock_released_at IS NOT NULL FROM orders WHERE id = $1",
    )
    .bind(ord3_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!ord3_stock_released);
    let stock_after_c3 =
        sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stock_after_c3, 14);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn refunded_then_repaid_revenue_and_zero_total_voucher_sync(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "rev-admin", "secret123").await;
    sqlx::query("UPDATE products SET price_cents = 5000, stock_quantity = 20 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();

    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "rev-admin", "secret123").await;

    let order = create_checkout_order(&app, "Repay Buyer", "repay@example.com", 1, 2, None).await;
    let order_id = order["id"].as_i64().unwrap() as i32;
    assert_eq!(order["total_cents"].as_i64(), Some(10_000));

    // Payment 1: captured 10000 then refunded 10000.
    let (p1_status, p1_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order_id,
            "idempotency_key": "repay-1",
            "amount_cents": 10000,
            "method": "FPX",
            "status": "Captured",
            "reference": "FPX-1",
            "notes": "First payment"
        })),
    )
    .await;
    assert_eq!(p1_status, StatusCode::CREATED, "{p1_body}");
    let p1_id = p1_body["id"].as_i64().unwrap() as i32;

    let (r1_status, r1_body) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/payments/{p1_id}"),
        Some(&token),
        Some(json!({
            "amount_cents": 10000,
            "method": "FPX",
            "status": "Refunded",
            "reference": "FPX-1",
            "notes": "Refunded first attempt"
        })),
    )
    .await;
    assert_eq!(r1_status, StatusCode::OK, "{r1_body}");

    // Payment 2: customer pays again (Captured 10000).
    let (p2_status, p2_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order_id,
            "idempotency_key": "repay-2",
            "amount_cents": 10000,
            "method": "DuitNow",
            "status": "Captured",
            "reference": "DN-2",
            "notes": "Replacement payment"
        })),
    )
    .await;
    assert_eq!(p2_status, StatusCode::CREATED, "{p2_body}");

    let (sum_status, sum_body) = common::request(
        app.clone(),
        Method::GET,
        "/api/admin/sales/summary",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(sum_status, StatusCode::OK, "{sum_body}");
    assert_eq!(sum_body["total_revenue_cents"].as_i64(), Some(10_000));

    let (dash_status, dash_body) = common::request(
        app.clone(),
        Method::GET,
        "/api/admin/dashboard",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(dash_status, StatusCode::OK, "{dash_body}");
    assert_eq!(
        dash_body["live_metrics"]["revenue_today_cents"].as_i64(),
        Some(10_000)
    );

    // RM 0 (100% voucher) order must remain `paid` when a non-refund payment sync runs.
    let (v_status, v_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/vouchers",
        Some(&token),
        Some(json!({
            "code": "FREE100",
            "title": "100% Free",
            "description": "Zero-total voucher test",
            "discount_type": "fixed_cents",
            "discount_value": 10000,
            "minimum_subtotal_cents": 0,
            "starts_at": null,
            "ends_at": null,
            "is_active": true,
            "is_stackable": false,
            "max_redemptions": 5
        })),
    )
    .await;
    assert_eq!(v_status, StatusCode::CREATED, "{v_body}");

    let zero_order = create_checkout_order(
        &app,
        "Free Voucher Buyer",
        "free@example.com",
        1,
        1,
        Some("FREE100"),
    )
    .await;
    let zero_order_id = zero_order["id"].as_i64().unwrap() as i32;
    assert_eq!(zero_order["total_cents"].as_i64(), Some(0));

    // Create invoice and mark a 0-impact failed/pending payment record or sync payment; verify payment_status stays `paid`.
    let (zp_status, zp_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": zero_order_id,
            "idempotency_key": "zero-sync-check",
            "amount_cents": 1,
            "method": "Cash",
            "status": "Pending",
            "reference": "ZERO-1",
            "notes": "Verify sync keeps 0-total order paid"
        })),
    )
    .await;
    assert_eq!(zp_status, StatusCode::CREATED, "{zp_body}");

    let zero_pay_status = sqlx::query_scalar::<_, String>(
        "SELECT payment_status FROM order_sales_meta WHERE order_id = $1",
    )
    .bind(zero_order_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(zero_pay_status, "paid");
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn showcase_mode_fail_closes_public_shop_and_auth_throttles_isolate_correctly(pool: PgPool) {
    common::publish_seed_products(&pool).await;

    // 1. Fail-closed showcase router (AppState::new sets public_storefront_enabled = false).
    let showcase_app = online_shopping_api::routes::build_router(
        AppState::new(pool.clone()),
        axum::http::HeaderValue::from_static("http://localhost:5173"),
    );

    for (method, path, body) in [
        (Method::GET, "/api/storefront", None),
        (Method::GET, "/api/storefront/products/1", None),
        (Method::GET, "/api/offers", None),
        (
            Method::POST,
            "/api/checkout/quote",
            Some(json!({ "items": [{ "product_id": 1, "quantity": 1 }] })),
        ),
        (
            Method::POST,
            "/api/account/login",
            Some(json!({ "email": "x@example.com", "password": "pass" })),
        ),
        (
            Method::GET,
            "/api/customer-portal/lookup?email=x@example.com",
            None,
        ),
        (
            Method::POST,
            "/api/support/conversations",
            Some(json!({ "customer_name": "X", "customer_email": "x@example.com" })),
        ),
    ] {
        let (status, resp) =
            common::request(showcase_app.clone(), method.clone(), path, None, body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}: {resp}");
    }

    let (health_status, _) =
        common::request(showcase_app.clone(), Method::GET, "/api/health", None, None).await;
    assert_eq!(health_status, StatusCode::OK);
    let (sitemap_status, _) = common::request(
        showcase_app,
        Method::GET,
        "/api/storefront/sitemap.xml",
        None,
        None,
    )
    .await;
    assert_eq!(sitemap_status, StatusCode::OK);

    // 2. Customer login throttle isolates per (email, source_ip).
    let shop_app = common::app(pool.clone());
    let (reg_status, reg_body) = common::request(
        shop_app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "victim@example.com",
            "password": "goodpassword123",
            "display_name": "Victim Buyer"
        })),
    )
    .await;
    assert_eq!(reg_status, StatusCode::CREATED, "{reg_body}");

    for _ in 0..10 {
        let (bad_status, _) = common::request_with_headers(
            shop_app.clone(),
            Method::POST,
            "/api/account/login",
            None,
            Some(json!({ "email": "victim@example.com", "password": "wrongpassword" })),
            &[("X-Forwarded-For", "203.0.113.10".to_string())],
        )
        .await;
        assert_eq!(bad_status, StatusCode::UNAUTHORIZED);
    }

    let (blocked_attacker, _) = common::request_with_headers(
        shop_app.clone(),
        Method::POST,
        "/api/account/login",
        None,
        Some(json!({ "email": "victim@example.com", "password": "goodpassword123" })),
        &[("X-Forwarded-For", "203.0.113.10".to_string())],
    )
    .await;
    assert_eq!(blocked_attacker, StatusCode::TOO_MANY_REQUESTS);

    let (clean_ip_ok, _) = common::request_with_headers(
        shop_app,
        Method::POST,
        "/api/account/login",
        None,
        Some(json!({ "email": "victim@example.com", "password": "goodpassword123" })),
        &[("X-Forwarded-For", "198.51.100.20".to_string())],
    )
    .await;
    assert_eq!(clean_ip_ok, StatusCode::OK);

    // 3. Cross-IP admin MFA verify failure cap triggers after 15 bad codes across different IPs.
    common::create_admin(&pool, "Super Admin", "mfa-cap-admin", "secret123").await;
    let mfa_app = common::app_with_mfa(pool);

    let (plain_status, plain_body) = common::request(
        mfa_app.clone(),
        Method::POST,
        "/api/admin/login",
        None,
        Some(json!({ "username": "mfa-cap-admin", "password": "secret123" })),
    )
    .await;
    assert_eq!(plain_status, StatusCode::OK, "{plain_body}");
    let session_token = plain_body["token"].as_str().unwrap().to_string();

    let (start_status, start_body) = common::request(
        mfa_app.clone(),
        Method::POST,
        "/api/admin/mfa/enrollment",
        Some(&session_token),
        Some(json!({ "current_password": "secret123" })),
    )
    .await;
    assert_eq!(start_status, StatusCode::OK, "{start_body}");
    let secret_base32 = start_body["secret_base32"].as_str().unwrap().to_string();

    let secret = totp_rs::Secret::try_from_base32(&secret_base32).unwrap();
    let totp = totp_rs::Builder::new()
        .with_algorithm(totp_rs::Algorithm::SHA1)
        .with_digits(6)
        .with_skew(1)
        .with_step_duration(30)
        .with_secret(secret)
        .with_account_name("mfa-cap-admin")
        .build()
        .unwrap();
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let enroll_code = totp.generate(now_secs).to_string();

    let (confirm_status, _) = common::request(
        mfa_app.clone(),
        Method::POST,
        "/api/admin/mfa/enrollment/verify",
        Some(&session_token),
        Some(json!({ "code": enroll_code })),
    )
    .await;
    assert_eq!(confirm_status, StatusCode::OK);

    // Exhaust cross-IP verification cap (15 failures across 3 challenges × 5 attempts from distinct IPs).
    for batch in 0..3 {
        let login_ip = format!("198.51.100.{}", 200 + batch);
        let (chal_status, chal_body) = common::request_with_headers(
            mfa_app.clone(),
            Method::POST,
            "/api/admin/login",
            None,
            Some(json!({ "username": "mfa-cap-admin", "password": "secret123" })),
            &[("X-Forwarded-For", login_ip)],
        )
        .await;
        assert_eq!(chal_status, StatusCode::OK, "{chal_body}");
        let challenge_token = chal_body["challenge_token"].as_str().unwrap().to_string();

        for attempt in 1..=5 {
            let ip = format!("198.51.100.{}", batch * 5 + attempt);
            let (v_status, _) = common::request_with_headers(
                mfa_app.clone(),
                Method::POST,
                "/api/admin/login/verify",
                None,
                Some(json!({ "challenge_token": challenge_token, "code": "000000" })),
                &[("X-Forwarded-For", ip)],
            )
            .await;
            assert_eq!(v_status, StatusCode::UNAUTHORIZED);
        }
    }

    let (final_chal_status, final_chal_body) = common::request_with_headers(
        mfa_app.clone(),
        Method::POST,
        "/api/admin/login",
        None,
        Some(json!({ "username": "mfa-cap-admin", "password": "secret123" })),
        &[("X-Forwarded-For", "198.51.100.210".to_string())],
    )
    .await;
    assert_eq!(final_chal_status, StatusCode::OK, "{final_chal_body}");
    let final_challenge_token = final_chal_body["challenge_token"]
        .as_str()
        .unwrap()
        .to_string();

    let (capped_status, _) = common::request_with_headers(
        mfa_app,
        Method::POST,
        "/api/admin/login/verify",
        None,
        Some(json!({ "challenge_token": final_challenge_token, "code": "000000" })),
        &[("X-Forwarded-For", "198.51.100.99".to_string())],
    )
    .await;
    assert_eq!(capped_status, StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn autocount_debtor_code_is_collision_safe_and_within_24_chars(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "export-admin", "secret123").await;
    let app = common::app(pool);
    let token = common::login(app.clone(), "export-admin", "secret123").await;

    let o1 = create_checkout_order(
        &app,
        "Purchasing Dept A",
        "purchasing.department@ekowayhardware.com",
        1,
        1,
        None,
    )
    .await;
    let o2 = create_checkout_order(
        &app,
        "Purchasing Dept B",
        "purchasing.department@ekowaybuilders.com",
        1,
        1,
        None,
    )
    .await;
    let o1_id = o1["id"].as_i64().unwrap() as i32;
    let o2_id = o2["id"].as_i64().unwrap() as i32;

    for oid in [o1_id, o2_id] {
        let (s, b) = common::request(
            app.clone(),
            Method::POST,
            &format!("/api/admin/invoices/from-order/{oid}"),
            Some(&token),
            Some(json!({ "discount_cents": 0 })),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
    }

    let (exp_status, exp_csv) = common::request(
        app,
        Method::POST,
        "/api/admin/invoices/autocount-export",
        Some(&token),
        Some(json!({})),
    )
    .await;
    assert_eq!(exp_status, StatusCode::OK, "{exp_csv}");
    let csv = exp_csv.as_str().expect("csv output");

    let debtor_codes: Vec<&str> = csv
        .lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.split(',').nth(2).expect("DebtorCode column"))
        .collect();
    assert_eq!(debtor_codes.len(), 2, "{csv}");
    assert_ne!(debtor_codes[0], debtor_codes[1]);
    for code in debtor_codes {
        assert!(code.len() <= 24, "code too long: {code}");
        assert!(
            code.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-'),
            "invalid debtor_code chars: {code}"
        );
    }
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn payment_stock_exceptions_api_reacquire_and_acknowledge_lifecycle(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "exc-admin", "secret123").await;
    sqlx::query("UPDATE products SET price_cents = 2500, stock_quantity = 10 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();

    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "exc-admin", "secret123").await;

    // Order 1 -> simulate expired stock release + low warehouse stock -> late payment creates shortfall exception.
    let ord1 = create_checkout_order(&app, "Late Pay 1", "late1@example.com", 1, 4, None).await;
    let ord1_id = ord1["id"].as_i64().unwrap() as i32;
    sqlx::query("UPDATE orders SET stock_released_at = now() WHERE id = $1")
        .bind(ord1_id)
        .execute(&pool)
        .await
        .unwrap();
    // Warehouse stock only has 2 units remaining (needs 4).
    sqlx::query("UPDATE products SET stock_quantity = 2 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();

    let req1 = "hp-exc-req-1";
    db::begin_gateway_payment(&pool, "hitpay", ord1_id, "EKW-EXC-1", 10_000)
        .await
        .unwrap();
    db::bind_gateway_payment_request(&pool, "hitpay", "EKW-EXC-1", req1, 10_000, "MYR")
        .await
        .unwrap();
    db::apply_verified_gateway_payment_event(
        &pool,
        &VerifiedGatewayPaymentEvent {
            provider: "hitpay",
            event_key: "exc-cap-1",
            provider_order_id: "EKW-EXC-1",
            provider_request_id: req1,
            provider_payment_id: "hp-exc-pay-1",
            amount_cents: 10_000,
            currency: "MYR",
            status: GatewayPaymentStatus::Captured,
            message: "Late capture",
            payload_sha256: "sha-exc-1",
        },
    )
    .await
    .unwrap();

    let (list_status, list_body) = common::request(
        app.clone(),
        Method::GET,
        "/api/admin/payments/stock-exceptions?status=open",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(list_status, StatusCode::OK, "{list_body}");
    let items = list_body.as_array().expect("items");
    assert_eq!(items.len(), 1);
    let exc_id = items[0]["id"].as_i64().unwrap();
    assert_eq!(items[0]["order_stock_released"], true);

    // Attempt reacquire_stock while stock is 2 -> fails 400.
    let (short_status, _) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/payments/stock-exceptions/{exc_id}/resolve"),
        Some(&token),
        Some(json!({ "action": "reacquire_stock", "note": "" })),
    )
    .await;
    assert_eq!(short_status, StatusCode::BAD_REQUEST);

    // Restock to 10, then reacquire_stock -> 200 OK, stock becomes 6, resolved_by populated.
    sqlx::query("UPDATE products SET stock_quantity = 10 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    let (res_status, res_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/payments/stock-exceptions/{exc_id}/resolve"),
        Some(&token),
        Some(json!({ "action": "reacquire_stock", "note": "Restocked shelf B" })),
    )
    .await;
    assert_eq!(res_status, StatusCode::OK, "{res_body}");
    assert_eq!(res_body["resolved_by"], "exc-admin");
    assert_eq!(res_body["resolution_action"], "reacquire_stock");
    assert_eq!(res_body["order_stock_released"], false);

    let stock_now =
        sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stock_now, 6);

    // Double resolve rejected.
    let (double_status, _) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/payments/stock-exceptions/{exc_id}/resolve"),
        Some(&token),
        Some(json!({ "action": "acknowledge", "note": "Retry" })),
    )
    .await;
    assert_eq!(double_status, StatusCode::BAD_REQUEST);

    // Second exception for acknowledge flow (empty note fails, non-empty note succeeds without stock change).
    let ord2 = create_checkout_order(&app, "Late Pay 2", "late2@example.com", 1, 5, None).await;
    let ord2_id = ord2["id"].as_i64().unwrap() as i32;
    sqlx::query("UPDATE orders SET stock_released_at = now() WHERE id = $1")
        .bind(ord2_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE products SET stock_quantity = 0 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();

    let req2 = "hp-exc-req-2";
    db::begin_gateway_payment(&pool, "hitpay", ord2_id, "EKW-EXC-2", 12_500)
        .await
        .unwrap();
    db::bind_gateway_payment_request(&pool, "hitpay", "EKW-EXC-2", req2, 12_500, "MYR")
        .await
        .unwrap();
    db::apply_verified_gateway_payment_event(
        &pool,
        &VerifiedGatewayPaymentEvent {
            provider: "hitpay",
            event_key: "exc-cap-2",
            provider_order_id: "EKW-EXC-2",
            provider_request_id: req2,
            provider_payment_id: "hp-exc-pay-2",
            amount_cents: 12_500,
            currency: "MYR",
            status: GatewayPaymentStatus::Captured,
            message: "Late capture 2",
            payload_sha256: "sha-exc-2",
        },
    )
    .await
    .unwrap();

    let exc2_id =
        sqlx::query_scalar::<_, i64>("SELECT id FROM payment_stock_exceptions WHERE order_id = $1")
            .bind(ord2_id)
            .fetch_one(&pool)
            .await
            .unwrap();

    let (empty_note_status, _) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/payments/stock-exceptions/{exc2_id}/resolve"),
        Some(&token),
        Some(json!({ "action": "acknowledge", "note": "   " })),
    )
    .await;
    assert_eq!(empty_note_status, StatusCode::BAD_REQUEST);

    let (ack_status, ack_body) = common::request(
        app,
        Method::POST,
        &format!("/api/admin/payments/stock-exceptions/{exc2_id}/resolve"),
        Some(&token),
        Some(json!({ "action": "acknowledge", "note": "Refunded customer via HitPay" })),
    )
    .await;
    assert_eq!(ack_status, StatusCode::OK, "{ack_body}");
    assert_eq!(ack_body["resolution_action"], "acknowledge");
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn order_returns_api_idempotency_and_inspected_restock_ledger(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "ret-admin", "secret123").await;
    sqlx::query("UPDATE products SET stock_quantity = 20 WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();

    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "ret-admin", "secret123").await;

    let order = create_checkout_order(&app, "Return Buyer", "return@example.com", 1, 4, None).await;
    let order_id = order["id"].as_i64().unwrap() as i32;
    let stock_after_order =
        sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stock_after_order, 16);

    // Cannot create return while still at `received`.
    let (early_ret_status, _) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/orders/{order_id}/returns"),
        Some(&token),
        Some(json!({
            "idempotency_key": "ret-early",
            "reason": "Too early",
            "items": [{ "product_id": 1, "requested_quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(early_ret_status, StatusCode::BAD_REQUEST);

    // Advance order to completed.
    for to_status in ["picking", "packed", "ready_for_pickup", "completed"] {
        let (s, b) = common::request(
            app.clone(),
            Method::PUT,
            &format!("/api/admin/orders/{order_id}/fulfillment"),
            Some(&token),
            Some(json!({ "to_status": to_status, "note": "step" })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{to_status}: {b}");
    }

    // Create return for 3 units with idempotency key.
    let (ret1_status, ret1_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/orders/{order_id}/returns"),
        Some(&token),
        Some(json!({
            "idempotency_key": "ret-key-1",
            "reason": "Wrong voltage ordered",
            "items": [{ "product_id": 1, "requested_quantity": 3 }]
        })),
    )
    .await;
    assert_eq!(ret1_status, StatusCode::CREATED, "{ret1_body}");
    let return_id = ret1_body["id"].as_i64().unwrap() as i32;
    assert_eq!(ret1_body["status"], "requested");

    // Replaying exact idempotency key returns same record without duplicate insert.
    let (ret1_replay_status, ret1_replay_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/orders/{order_id}/returns"),
        Some(&token),
        Some(json!({
            "idempotency_key": "ret-key-1",
            "reason": "Wrong voltage ordered",
            "items": [{ "product_id": 1, "requested_quantity": 3 }]
        })),
    )
    .await;
    assert_eq!(ret1_replay_status, StatusCode::OK, "{ret1_replay_body}");
    assert_eq!(ret1_replay_body["id"].as_i64(), Some(i64::from(return_id)));

    // Second return exceeding remaining returnable (4 - 3 = 1) must fail.
    let (over_status, _) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/orders/{order_id}/returns"),
        Some(&token),
        Some(json!({
            "idempotency_key": "ret-key-2",
            "reason": "Too many",
            "items": [{ "product_id": 1, "requested_quantity": 2 }]
        })),
    )
    .await;
    assert_eq!(over_status, StatusCode::BAD_REQUEST);

    // Inspect return: received 3, accepted 2 (resaleable), rejected 1 (damaged).
    let (insp_status, insp_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/returns/{return_id}/inspect"),
        Some(&token),
        Some(json!({
            "inspection_note": "2 sealed boxes, 1 crushed",
            "items": [{
                "product_id": 1,
                "received_quantity": 3,
                "accepted_quantity": 2,
                "rejected_quantity": 1,
                "condition_note": "1 unit outer packaging torn"
            }]
        })),
    )
    .await;
    assert_eq!(insp_status, StatusCode::OK, "{insp_body}");
    assert_eq!(insp_body["status"], "inspected");
    assert!(insp_body["restocked_at"].is_string());

    let stock_after_inspect =
        sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stock_after_inspect, 18);

    // Double inspect must fail and leave stock at 18.
    let (reinsp_status, _) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/returns/{return_id}/inspect"),
        Some(&token),
        Some(json!({
            "inspection_note": "Retry",
            "items": [{
                "product_id": 1,
                "received_quantity": 3,
                "accepted_quantity": 2,
                "rejected_quantity": 1
            }]
        })),
    )
    .await;
    assert_eq!(reinsp_status, StatusCode::BAD_REQUEST);

    let stock_still =
        sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stock_still, 18);

    let (list_status, list_body) =
        common::request(app, Method::GET, "/api/admin/returns", Some(&token), None).await;
    assert_eq!(list_status, StatusCode::OK, "{list_body}");
    assert_eq!(list_body[0]["items"][0]["accepted_quantity"], 2);
    assert_eq!(list_body[0]["items"][0]["rejected_quantity"], 1);
}
