mod common;

use axum::http::{Method, StatusCode};
use online_shopping_api::{db, models::CreateProductInput};
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn partial_invoice_payment_sets_partial_status_blocks_stock_release_and_enforces_payment_cap(
    pool: PgPool,
) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "invoice-pay-admin", "secret123").await;
    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "invoice-pay-admin", "secret123").await;

    let (order_status, order_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Invoice Partial Buyer",
            "customer_email": "invoice-partial@example.com",
            "items": [{ "product_id": 1, "quantity": 2 }]
        })),
    )
    .await;
    assert_eq!(order_status, StatusCode::CREATED, "{order_body}");
    let order_id = order_body["id"].as_i64().expect("order id") as i32;
    let order_total = order_body["total_cents"].as_i64().expect("total cents") as i32;
    assert!(
        order_total > 1000,
        "expected order total > 1000, got {order_total}"
    );

    let (inv_status, inv_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/from-order/{order_id}"),
        Some(&token),
        Some(json!({ "discount_cents": 0 })),
    )
    .await;
    assert_eq!(inv_status, StatusCode::CREATED, "{inv_body}");
    let invoice_id = inv_body["id"].as_i64().expect("invoice id");

    // Partial manual invoice payment sets order_sales_meta.payment_status = 'partial'.
    let partial_amount = 500_i32;
    let (partial_status, partial_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/{invoice_id}/payments"),
        Some(&token),
        Some(json!({
            "amount_cents": partial_amount,
            "method": "Cash",
            "note": "Deposit at counter"
        })),
    )
    .await;
    assert_eq!(partial_status, StatusCode::CREATED, "{partial_body}");

    let payment_status = sqlx::query_scalar::<_, String>(
        "SELECT payment_status FROM order_sales_meta WHERE order_id = $1",
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .expect("order_sales_meta row");
    assert_eq!(payment_status, "partial");

    // Backdate order past abandoned-stock TTL; partial invoice payment must protect its stock.
    sqlx::query("UPDATE orders SET created_at = NOW() - INTERVAL '48 hours' WHERE id = $1")
        .bind(order_id)
        .execute(&pool)
        .await
        .expect("backdate order");
    let released = db::release_abandoned_order_stock(&pool)
        .await
        .expect("release abandoned stock should run");
    assert_eq!(
        released, 0,
        "orders with manual invoice payments must not have stock released"
    );

    // Recording a gateway/manual payment for the full order total must fail the cross-ledger cap.
    let (overpay_status, overpay_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order_id,
            "idempotency_key": format!("overpay-{order_id}"),
            "amount_cents": order_total,
            "method": "Cash",
            "status": "Captured",
            "reference": "OVER-1",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(overpay_status, StatusCode::BAD_REQUEST, "{overpay_body}");

    // Paying the exact remaining balance succeeds and promotes order_sales_meta to 'paid'.
    let remaining = order_total - partial_amount;
    let (final_pay_status, final_pay_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order_id,
            "idempotency_key": format!("final-{order_id}"),
            "amount_cents": remaining,
            "method": "Cash",
            "status": "Captured",
            "reference": "BAL-1",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(final_pay_status, StatusCode::CREATED, "{final_pay_body}");

    let (paid_status, points_after_paid): (String, i64) = sqlx::query_as(
        r#"
        SELECT m.payment_status, p.points_balance
        FROM order_sales_meta m
        JOIN orders o ON o.id = m.order_id
        JOIN customer_portal_profiles p ON LOWER(p.customer_email) = LOWER(o.customer_email)
        WHERE m.order_id = $1
        "#,
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .expect("paid meta and profile");
    assert_eq!(paid_status, "paid");
    assert!(points_after_paid > 0, "expected awarded loyalty points");

    // Recording a subsequent Failed attempt must not reverse loyalty points on a paid order.
    let (failed_pay_status, failed_pay_body) = common::request(
        app,
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order_id,
            "idempotency_key": format!("failed-{order_id}"),
            "amount_cents": 100,
            "method": "Card",
            "status": "Failed",
            "reference": "ERR-1",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(failed_pay_status, StatusCode::CREATED, "{failed_pay_body}");

    let points_after_failed = sqlx::query_scalar::<_, i64>(
        "SELECT points_balance FROM customer_portal_profiles WHERE LOWER(customer_email) = 'invoice-partial@example.com'",
    )
    .fetch_one(&pool)
    .await
    .expect("profile points");
    assert_eq!(points_after_failed, points_after_paid);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn partial_refund_preserves_loyalty_while_full_refund_reverses_it(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "refund-loyalty-admin", "secret123").await;
    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "refund-loyalty-admin", "secret123").await;

    let (order_status, order_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Refund Loyalty Buyer",
            "customer_email": "refund-loyalty@example.com",
            "items": [{ "product_id": 1, "quantity": 2 }]
        })),
    )
    .await;
    assert_eq!(order_status, StatusCode::CREATED, "{order_body}");
    let order_id = order_body["id"].as_i64().expect("order id") as i32;
    let order_total = order_body["total_cents"].as_i64().expect("total cents") as i32;

    let (pay_status, pay_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order_id,
            "idempotency_key": format!("cap-{order_id}"),
            "amount_cents": order_total,
            "method": "Cash",
            "status": "Captured",
            "reference": "CAP-1",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(pay_status, StatusCode::CREATED, "{pay_body}");
    let payment_id = pay_body["id"].as_i64().expect("payment id");

    let (points_initial, spend_initial, count_initial): (i64, i64, i32) = sqlx::query_as(
        "SELECT points_balance, lifetime_purchase_cents, total_orders FROM customer_portal_profiles WHERE LOWER(customer_email) = 'refund-loyalty@example.com'",
    )
    .fetch_one(&pool)
    .await
    .expect("initial profile");
    assert!(points_initial > 0);
    assert_eq!(spend_initial, i64::from(order_total));
    assert_eq!(count_initial, 1);

    // Prepare gateway identity on the captured payment to exercise partial + full gateway refunds.
    sqlx::query(
        "UPDATE payments SET provider = 'hitpay', provider_payment_id = 'hp_pay_partial_1', currency = 'MYR' WHERE id = $1",
    )
    .bind(payment_id as i32)
    .execute(&pool)
    .await
    .expect("set gateway payment metadata");

    // Partial refund keeps payment_status = 'partial' and preserves earned loyalty.
    let prep1 = db::prepare_gateway_refund(
        &pool,
        payment_id as i32,
        "hitpay",
        Some(200),
        "partial-ref-1",
        "refund-loyalty-admin",
    )
    .await
    .expect("prepare partial refund");
    db::complete_gateway_refund(
        &pool,
        prep1.refund_id,
        "hp_ref_1",
        "hp_pay_partial_1",
        200,
        "MYR",
    )
    .await
    .expect("complete partial refund");

    let (meta_status_after_partial, points_after_partial, spend_after_partial, count_after_partial): (
        String,
        i64,
        i64,
        i32,
    ) = sqlx::query_as(
        r#"
        SELECT m.payment_status, p.points_balance, p.lifetime_purchase_cents, p.total_orders
        FROM order_sales_meta m
        JOIN customer_portal_profiles p ON LOWER(p.customer_email) = 'refund-loyalty@example.com'
        WHERE m.order_id = $1
        "#,
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .expect("after partial refund");
    assert_eq!(meta_status_after_partial, "partial");
    assert_eq!(points_after_partial, points_initial);
    assert_eq!(spend_after_partial, spend_initial);
    assert_eq!(count_after_partial, 1);

    // Full refund reverses loyalty points, total spend, and order count.
    let remaining_refund = order_total - 200;
    let prep2 = db::prepare_gateway_refund(
        &pool,
        payment_id as i32,
        "hitpay",
        Some(remaining_refund),
        "partial-ref-2",
        "refund-loyalty-admin",
    )
    .await
    .expect("prepare full refund");
    db::complete_gateway_refund(
        &pool,
        prep2.refund_id,
        "hp_ref_2",
        "hp_pay_partial_1",
        remaining_refund,
        "MYR",
    )
    .await
    .expect("complete full refund");

    let (meta_status_after_full, points_after_full, spend_after_full, count_after_full): (
        String,
        i64,
        i64,
        i32,
    ) = sqlx::query_as(
        r#"
        SELECT m.payment_status, p.points_balance, p.lifetime_purchase_cents, p.total_orders
        FROM order_sales_meta m
        JOIN customer_portal_profiles p ON LOWER(p.customer_email) = 'refund-loyalty@example.com'
        WHERE m.order_id = $1
        "#,
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .expect("after full refund");
    assert_eq!(meta_status_after_full, "refunded");
    assert_eq!(points_after_full, 0);
    assert_eq!(spend_after_full, 0);
    assert_eq!(count_after_full, 0);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn invoice_override_syncs_sales_meta_guards_paid_orders_and_exports_myt_date(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "inv-myt-admin", "secret123").await;
    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "inv-myt-admin", "secret123").await;

    // Order 1: already has a Captured payment -> invoice creation with discount override must be rejected.
    let (o1_status, o1_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Paid Invoice Guard",
            "customer_email": "paid-inv-guard@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(o1_status, StatusCode::CREATED, "{o1_body}");
    let order1_id = o1_body["id"].as_i64().expect("order1 id") as i32;
    let order1_total = o1_body["total_cents"].as_i64().expect("order1 total") as i32;

    let (pay_status, _) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order1_id,
            "idempotency_key": format!("paid-guard-{order1_id}"),
            "amount_cents": order1_total,
            "method": "Cash",
            "status": "Captured",
            "reference": "PG-1",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(pay_status, StatusCode::CREATED);

    let (override_rejected_status, _) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/from-order/{order1_id}"),
        Some(&token),
        Some(json!({ "discount_cents": 100 })),
    )
    .await;
    assert_eq!(override_rejected_status, StatusCode::BAD_REQUEST);

    // Order 2: unpaid -> full discount brings total to 0 -> invoice creation marks order paid,
    // and AutoCount CSV converts UTC 18:00 to MYT next calendar day (+08:00).
    let (o2_status, o2_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Free Invoice MYT",
            "customer_email": "free-myt@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(o2_status, StatusCode::CREATED, "{o2_body}");
    let order2_id = o2_body["id"].as_i64().expect("order2 id") as i32;
    let order2_subtotal = o2_body["subtotal_cents"].as_i64().expect("subtotal") as i32;

    let (inv2_status, inv2_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/from-order/{order2_id}"),
        Some(&token),
        Some(json!({ "discount_cents": order2_subtotal })),
    )
    .await;
    assert_eq!(inv2_status, StatusCode::CREATED, "{inv2_body}");
    let inv2_id = inv2_body["id"].as_i64().expect("inv2 id") as i32;
    assert_eq!(inv2_body["total_cents"].as_i64(), Some(0));

    let (meta_total, meta_pay_status): (i32, String) = sqlx::query_as(
        "SELECT total_cents, payment_status FROM order_sales_meta WHERE order_id = $1",
    )
    .bind(order2_id)
    .fetch_one(&pool)
    .await
    .expect("meta synced");
    assert_eq!(meta_total, 0);
    assert_eq!(meta_pay_status, "paid");

    sqlx::query("UPDATE invoices SET issued_at = '2026-11-25T18:00:00Z' WHERE id = $1")
        .bind(inv2_id)
        .execute(&pool)
        .await
        .expect("set UTC evening issued_at");

    let (csv_status, csv_body) = common::request(
        app,
        Method::POST,
        "/api/admin/invoices/autocount-export",
        Some(&token),
        Some(json!({ "include_exported": true })),
    )
    .await;
    assert_eq!(csv_status, StatusCode::OK, "{csv_body}");
    let csv_text = csv_body.as_str().expect("csv string");
    assert!(
        csv_text.contains("2026-11-26"),
        "expected UTC 18:00 to format as MYT 2026-11-26 in AutoCount export: {csv_text}"
    );
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn sales_details_status_guards_and_summary_consistency(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "sales-guard-admin", "secret123").await;
    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "sales-guard-admin", "secret123").await;

    let (o1_status, o1_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Sales Detail Buyer",
            "customer_email": "sales-detail@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(o1_status, StatusCode::CREATED, "{o1_body}");
    let order1_id = o1_body["id"].as_i64().expect("order1 id");

    // Create invoice on order1.
    let (inv_status, _) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/from-order/{order1_id}"),
        Some(&token),
        Some(json!({ "discount_cents": 0 })),
    )
    .await;
    assert_eq!(inv_status, StatusCode::CREATED);

    // Updating channel/sales_rep WITHOUT changing discount on invoiced order must succeed.
    let (meta_ok_status, meta_ok_body) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/sales/{order1_id}"),
        Some(&token),
        Some(json!({
            "channel": "whatsapp",
            "sales_rep": "Ah Seng",
            "discount_cents": 0
        })),
    )
    .await;
    assert_eq!(meta_ok_status, StatusCode::OK, "{meta_ok_body}");
    assert_eq!(meta_ok_body["channel"], "whatsapp");

    // Changing discount on an invoiced order must fail cleanly.
    let (disc_err_status, _) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/sales/{order1_id}"),
        Some(&token),
        Some(json!({
            "channel": "whatsapp",
            "sales_rep": "Ah Seng",
            "discount_cents": 250
        })),
    )
    .await;
    assert_eq!(disc_err_status, StatusCode::BAD_REQUEST);

    // Cancel an order in fulfillment, then verify update_sales_status('fulfilled') rejects it,
    // and verify sales summary excludes cancelled revenue across total and by_status.
    let (o2_status, o2_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Cancelled Summary Buyer",
            "customer_email": "cancel-summary@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(o2_status, StatusCode::CREATED, "{o2_body}");
    let order2_id = o2_body["id"].as_i64().expect("order2 id");

    let (cancel_status, _) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/orders/{order2_id}/fulfillment"),
        Some(&token),
        Some(json!({ "to_status": "canceled", "note": "cancelled before fulfill" })),
    )
    .await;
    assert_eq!(cancel_status, StatusCode::OK);

    let (fulfill_rejected_status, _) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/sales/{order2_id}/status"),
        Some(&token),
        Some(json!({ "status": "fulfilled", "note": "should fail" })),
    )
    .await;
    assert_eq!(fulfill_rejected_status, StatusCode::BAD_REQUEST);

    let (sum_status, sum_body) = common::request(
        app,
        Method::GET,
        "/api/admin/sales/summary",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(sum_status, StatusCode::OK, "{sum_body}");
    let total_revenue = sum_body["total_revenue_cents"]
        .as_i64()
        .expect("total revenue");
    let status_sum: i64 = sum_body["by_status"]
        .as_array()
        .expect("by_status array")
        .iter()
        .map(|entry| entry["total_cents"].as_i64().unwrap_or(0))
        .sum();
    let channel_sum: i64 = sum_body["by_channel"]
        .as_array()
        .expect("by_channel array")
        .iter()
        .map(|entry| entry["total_cents"].as_i64().unwrap_or(0))
        .sum();
    assert_eq!(status_sum, total_revenue);
    assert_eq!(channel_sum, total_revenue);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn rbac_role_matrix_split_updates_cross_domain_reads_and_zero_permission(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Fulfillment Lead", "lead-actor", "secret123").await;

    // Minimal cross-domain and zero-permission custom roles.
    sqlx::query(
        r#"
        INSERT INTO roles (name, description, is_super_admin) VALUES
            ('Fulfillment Only', 'Only admin-fulfillment update', FALSE),
            ('Order Creator Only', 'Only admin-orders create', FALSE),
            ('Invoice Creator Only', 'Only admin-invoices create + read', FALSE),
            ('Customer Reader Only', 'Only admin-customers read', FALSE),
            ('Zero Permissions', 'No page grants at all', FALSE)
        "#,
    )
    .execute(&pool)
    .await
    .expect("custom roles insert");

    sqlx::query(
        r#"
        INSERT INTO role_page_permissions (role_id, page_id, can_create, can_read, can_update, can_delete)
        SELECT r.id, p.id, FALSE, TRUE, TRUE, FALSE
        FROM roles r
        JOIN permission_pages p ON p.slug = 'admin-fulfillment'
        WHERE r.name = 'Fulfillment Only'
        UNION ALL
        SELECT r.id, p.id, FALSE, TRUE, FALSE, FALSE
        FROM roles r
        JOIN permission_pages p ON p.slug = 'admin-orders'
        WHERE r.name = 'Fulfillment Only'
        UNION ALL
        SELECT r.id, p.id, TRUE, FALSE, FALSE, FALSE
        FROM roles r
        JOIN permission_pages p ON p.slug = 'admin-orders'
        WHERE r.name = 'Order Creator Only'
        UNION ALL
        SELECT r.id, p.id, TRUE, TRUE, FALSE, FALSE
        FROM roles r
        JOIN permission_pages p ON p.slug = 'admin-invoices'
        WHERE r.name = 'Invoice Creator Only'
        UNION ALL
        SELECT r.id, p.id, FALSE, TRUE, FALSE, FALSE
        FROM roles r
        JOIN permission_pages p ON p.slug = 'admin-customers'
        WHERE r.name = 'Customer Reader Only'
        "#,
    )
    .execute(&pool)
    .await
    .expect("grant minimal permissions");

    common::create_admin(&pool, "Fulfillment Only", "fulfill-only", "secret123").await;
    common::create_admin(&pool, "Order Creator Only", "order-creator", "secret123").await;
    common::create_admin(
        &pool,
        "Invoice Creator Only",
        "invoice-creator",
        "secret123",
    )
    .await;
    common::create_admin(
        &pool,
        "Customer Reader Only",
        "customer-reader",
        "secret123",
    )
    .await;
    common::create_admin(&pool, "Zero Permissions", "zero-actor", "secret123").await;
    common::create_admin(&pool, "Super Admin", "matrix-pay-admin", "secret123").await;

    let app = common::app(pool.clone());
    let pay_admin_token = common::login(app.clone(), "matrix-pay-admin", "secret123").await;
    let (o_status, o_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "RBAC Matrix Buyer",
            "customer_email": "rbac-matrix@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(o_status, StatusCode::CREATED, "{o_body}");
    let order_id = o_body["id"].as_i64().expect("order id");
    let order_total = o_body["total_cents"].as_i64().expect("order total");

    // Settle payment so loyalty profile creation is triggered for customer-portal verification.
    let (pay_status, pay_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&pay_admin_token),
        Some(json!({
            "order_id": order_id,
            "idempotency_key": format!("rbac-matrix-pay-{order_id}"),
            "amount_cents": order_total,
            "method": "Cash",
            "status": "Captured",
            "reference": "RBAC-1",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(pay_status, StatusCode::CREATED, "{pay_body}");

    // 1. Fulfillment Lead & Fulfillment Only: stock & fulfillment allowed, catalog metadata & unpermitted order editing blocked.
    let lead_token = common::login(app.clone(), "lead-actor", "secret123").await;
    let (stock_ok, _) = common::request(
        app.clone(),
        Method::PUT,
        "/api/admin/products/1/stock",
        Some(&lead_token),
        Some(json!({ "stock_quantity": 25, "low_stock_threshold": 3 })),
    )
    .await;
    assert_eq!(stock_ok, StatusCode::OK);

    let (fulfill_ok, _) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/orders/{order_id}/fulfillment"),
        Some(&lead_token),
        Some(json!({ "to_status": "picking", "note": "Lead picked" })),
    )
    .await;
    assert_eq!(fulfill_ok, StatusCode::OK);

    let (prod_edit_forbidden, _) = common::request(
        app.clone(),
        Method::PUT,
        "/api/admin/products/1",
        Some(&lead_token),
        Some(json!({
            "name": "Hack",
            "category_slug": "tools",
            "price_cents": 100,
            "badge": "New",
            "description": "x",
            "tone": "Brand",
            "featured": true,
            "stock_quantity": 1,
            "low_stock_threshold": 1
        })),
    )
    .await;
    assert_eq!(prod_edit_forbidden, StatusCode::FORBIDDEN);

    let fulfill_only_token = common::login(app.clone(), "fulfill-only", "secret123").await;
    let (fo_fulfill_ok, _) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/orders/{order_id}/fulfillment"),
        Some(&fulfill_only_token),
        Some(json!({ "to_status": "packed", "note": "Fulfillment-only packed" })),
    )
    .await;
    assert_eq!(fo_fulfill_ok, StatusCode::OK);

    let (order_edit_forbidden, _) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/orders/{order_id}"),
        Some(&fulfill_only_token),
        Some(json!({
            "customer_name": "Tampered",
            "customer_email": "rbac-matrix@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(order_edit_forbidden, StatusCode::FORBIDDEN);

    // 2. Order Creator Only: allowed GET /api/admin/catalog for item lookup.
    let oc_token = common::login(app.clone(), "order-creator", "secret123").await;
    let (oc_catalog_status, _) = common::request(
        app.clone(),
        Method::GET,
        "/api/admin/catalog",
        Some(&oc_token),
        None,
    )
    .await;
    assert_eq!(oc_catalog_status, StatusCode::OK);

    // 3. Invoice Creator Only: allowed GET /api/admin/orders & GET /api/admin/settings.
    let ic_token = common::login(app.clone(), "invoice-creator", "secret123").await;
    let (ic_orders_status, _) = common::request(
        app.clone(),
        Method::GET,
        "/api/admin/orders",
        Some(&ic_token),
        None,
    )
    .await;
    assert_eq!(ic_orders_status, StatusCode::OK);
    let (ic_settings_status, _) = common::request(
        app.clone(),
        Method::GET,
        "/api/admin/settings",
        Some(&ic_token),
        None,
    )
    .await;
    assert_eq!(ic_settings_status, StatusCode::OK);

    // 4. Customer Reader Only: receives accurate linked_order_count on portal profiles.
    let cr_token = common::login(app.clone(), "customer-reader", "secret123").await;
    let (cr_status, cr_body) = common::request(
        app.clone(),
        Method::GET,
        "/api/admin/customer-portal",
        Some(&cr_token),
        None,
    )
    .await;
    assert_eq!(cr_status, StatusCode::OK, "{cr_body}");
    let profiles = cr_body["items"].as_array().expect("profiles items array");
    let matched = profiles
        .iter()
        .find(|p| p["customer_email"] == "rbac-matrix@example.com")
        .expect("buyer portal profile present");
    assert_eq!(matched["linked_order_count"].as_i64(), Some(1));

    // 5. Zero Permissions: denied across admin routes.
    let zero_token = common::login(app.clone(), "zero-actor", "secret123").await;
    for path in [
        "/api/admin/catalog",
        "/api/admin/orders",
        "/api/admin/settings",
        "/api/admin/audit-events",
        "/api/admin/permissions",
    ] {
        let (denied, _) =
            common::request(app.clone(), Method::GET, path, Some(&zero_token), None).await;
        assert_eq!(denied, StatusCode::FORBIDDEN, "expected 403 for {path}");
    }
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn customer_optional_routes_support_revocation_and_validation_messages(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "misc-admin", "secret123").await;
    let app = common::app(pool.clone());
    let admin_token = common::login(app.clone(), "misc-admin", "secret123").await;

    // 1. Optional customer routes succeed anonymously even when an invalid/revoked Bearer token is attached.
    let (pdp_status, pdp_body) = common::request(
        app.clone(),
        Method::GET,
        "/api/storefront/products/1",
        Some("expired-or-revoked-customer-token"),
        None,
    )
    .await;
    assert_eq!(pdp_status, StatusCode::OK, "{pdp_body}");

    let (quote_status, quote_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout/quote",
        Some("expired-or-revoked-customer-token"),
        Some(json!({
            "items": [{ "product_id": 1, "quantity": 1 }],
            "fulfillment_method": "pickup"
        })),
    )
    .await;
    assert_eq!(quote_status, StatusCode::OK, "{quote_body}");

    // 2. Revoking customer sessions / logging out invalidates linked support_sessions.
    let (reg_status, reg_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "support-revoke@example.com",
            "password": "StrongPassword123!",
            "display_name": "Support Owner"
        })),
    )
    .await;
    assert_eq!(reg_status, StatusCode::CREATED, "{reg_body}");
    let customer_token = reg_body["token"]
        .as_str()
        .expect("customer token")
        .to_string();

    let (conv_status, conv_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/support/conversations",
        Some(&customer_token),
        Some(json!({
            "guest_name": "Support Owner",
            "guest_email": "support-revoke@example.com",
            "message": "Need help with my order"
        })),
    )
    .await;
    assert_eq!(conv_status, StatusCode::CREATED, "{conv_body}");
    let support_token = conv_body["token"]
        .as_str()
        .expect("support token")
        .to_string();

    let (logout_status, _) = common::request(
        app.clone(),
        Method::POST,
        "/api/account/logout",
        Some(&customer_token),
        None,
    )
    .await;
    assert_eq!(logout_status, StatusCode::NO_CONTENT);

    let (support_after_logout, _) = common::request(
        app.clone(),
        Method::GET,
        "/api/support/conversation",
        Some(&support_token),
        None,
    )
    .await;
    assert_eq!(support_after_logout, StatusCode::UNAUTHORIZED);

    // 3. Duplicate voucher code maps to explicit 400 error message.
    let voucher_payload = json!({
        "code": "DUPE10",
        "title": "RM10 Off",
        "description": "Test voucher",
        "discount_type": "fixed_cents",
        "discount_value": 1000,
        "minimum_subtotal_cents": 0,
        "is_active": true,
        "is_stackable": false,
        "is_public": false
    });
    let (v1_status, _) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/vouchers",
        Some(&admin_token),
        Some(voucher_payload.clone()),
    )
    .await;
    assert_eq!(v1_status, StatusCode::CREATED);

    let (v2_status, v2_body) = common::request(
        app,
        Method::POST,
        "/api/admin/vouchers",
        Some(&admin_token),
        Some(voucher_payload),
    )
    .await;
    assert_eq!(v2_status, StatusCode::BAD_REQUEST, "{v2_body}");
    assert_eq!(v2_body, "A voucher with that code already exists.");

    // 4. create_product rejects 'all' category with 'creating' phrasing.
    let err = db::create_product(
        &pool,
        &CreateProductInput {
            name: "Invalid All Cat".to_string(),
            category_slug: "all".to_string(),
            price_cents: 100,
            badge: "New".to_string(),
            description: "Desc".to_string(),
            tone: "Brand".to_string(),
            featured: true,
            stock_quantity: 5,
            low_stock_threshold: 1,
            image_url: None,
        },
    )
    .await
    .expect_err("all category should fail");
    assert_eq!(
        err.to_string(),
        "Select a specific category before creating a product."
    );
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn gateway_refund_unknown_lock_reconcile_capture_guard_and_net_revenue(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "reconcile-admin", "secret123").await;
    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "reconcile-admin", "secret123").await;

    // Order 1: gateway payment -> partial refund #1 -> Unknown #2 blocks #3 -> webhook/sync
    // reconciles #2 -> full out-of-band refund -> re-delivered Captured webhook does not re-capture.
    let (o1_status, o1_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Gateway Reconcile",
            "customer_email": "gateway-reconcile@example.com",
            "items": [{ "product_id": 1, "quantity": 2 }]
        })),
    )
    .await;
    assert_eq!(o1_status, StatusCode::CREATED, "{o1_body}");
    let order1_id = o1_body["id"].as_i64().expect("order1 id") as i32;
    let order1_total = o1_body["total_cents"].as_i64().expect("order1 total") as i32;

    let (p1_status, p1_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order1_id,
            "idempotency_key": format!("gw-cap-{order1_id}"),
            "amount_cents": order1_total,
            "method": "Card",
            "status": "Captured",
            "reference": "hp_pay_reconcile_1",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(p1_status, StatusCode::CREATED, "{p1_body}");
    let p1_id = p1_body["id"].as_i64().expect("p1 id") as i32;

    sqlx::query(
        "UPDATE payments SET provider = 'hitpay', provider_order_id = $2, provider_request_id = 'hp_req_reconcile_1', provider_payment_id = 'hp_pay_reconcile_1', currency = 'MYR' WHERE id = $1",
    )
    .bind(p1_id)
    .bind(format!("order-{order1_id}"))
    .execute(&pool)
    .await
    .expect("mark p1 as hitpay");

    // Partial refund #1 (400 cents)
    let prep1 = db::prepare_gateway_refund(
        &pool,
        p1_id,
        "hitpay",
        Some(400),
        "ref-1",
        "reconcile-admin",
    )
    .await
    .expect("prepare partial #1");
    db::complete_gateway_refund(
        &pool,
        prep1.refund_id,
        "hp_ref_1",
        "hp_pay_reconcile_1",
        400,
        "MYR",
    )
    .await
    .expect("complete partial #1");

    // Re-applying Captured event on an already-Captured / partially-refunded payment must NOT
    // emit a new capture notification (`newly_captured_order_id == None`).
    let dup_capture = db::apply_verified_gateway_payment_event(
        &pool,
        &db::VerifiedGatewayPaymentEvent {
            provider: "hitpay",
            event_key: "reconcile:hp_req_reconcile_1:partial_refund",
            provider_order_id: &format!("order-{order1_id}"),
            provider_request_id: "hp_req_reconcile_1",
            provider_payment_id: "hp_pay_reconcile_1",
            amount_cents: order1_total,
            currency: "MYR",
            status: db::GatewayPaymentStatus::Captured,
            message: "reconcile check",
            payload_sha256: "abc123",
        },
    )
    .await
    .expect("apply terminal captured event");
    assert_eq!(dup_capture.newly_captured_order_id, None);

    // Partial refund #2 (300 cents) transitions to Unknown on uncertain gateway failure.
    let prep2 = db::prepare_gateway_refund(
        &pool,
        p1_id,
        "hitpay",
        Some(300),
        "ref-2",
        "reconcile-admin",
    )
    .await
    .expect("prepare partial #2");
    db::fail_gateway_refund(&pool, prep2.refund_id, "gateway timeout", true)
        .await
        .expect("mark #2 Unknown");

    // Further refunds must fail closed until Unknown #2 is reconciled.
    let blocked_err = db::prepare_gateway_refund(
        &pool,
        p1_id,
        "hitpay",
        Some(100),
        "ref-3",
        "reconcile-admin",
    )
    .await
    .expect_err("Unknown refund must block #3");
    assert!(
        blocked_err.to_string().contains("uncertain outcome"),
        "unexpected error: {blocked_err}"
    );

    // Reconcile/sync with provider reporting 700 cents total refunded -> resolves #2 to Succeeded.
    let delta = db::settle_reconciled_gateway_refunds_with_delta(&pool, p1_id, Some(700), false)
        .await
        .expect("settle #2 via reconcile");
    assert_eq!(delta, 300);

    let ref2_status =
        sqlx::query_scalar::<_, String>("SELECT status FROM payment_refunds WHERE id = $1")
            .bind(prep2.refund_id)
            .fetch_one(&pool)
            .await
            .expect("ref2 status");
    assert_eq!(ref2_status, "Succeeded");

    // Out-of-band/webhook full refund sync completes the remainder.
    let oob_delta =
        db::settle_reconciled_gateway_refunds_with_delta(&pool, p1_id, Some(order1_total), true)
            .await
            .expect("oob refund sync");
    assert_eq!(oob_delta, order1_total - 700);

    let order1_pay_status = sqlx::query_scalar::<_, String>(
        "SELECT payment_status FROM order_sales_meta WHERE order_id = $1",
    )
    .bind(order1_id)
    .fetch_one(&pool)
    .await
    .expect("order1 payment status");
    assert_eq!(order1_pay_status, "refunded");

    // Order 2: split payment with mixed Refunded + Captured payments -> net revenue in dashboard & sales summary
    // subtracts both the fully Refunded split and the partial refund on the Captured split.
    let (o2_status, o2_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Split Revenue",
            "customer_email": "split-revenue@example.com",
            "items": [{ "product_id": 1, "quantity": 2 }]
        })),
    )
    .await;
    assert_eq!(o2_status, StatusCode::CREATED, "{o2_body}");
    let order2_id = o2_body["id"].as_i64().expect("order2 id") as i32;
    let order2_total = o2_body["total_cents"].as_i64().expect("order2 total") as i32;
    let split_a = order2_total / 2;
    let split_b = order2_total - split_a;

    let (pa_status, pa_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order2_id,
            "idempotency_key": format!("split-a-{order2_id}"),
            "amount_cents": split_a,
            "method": "Card",
            "status": "Captured",
            "reference": "SPLIT-A",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(pa_status, StatusCode::CREATED, "{pa_body}");
    let pa_id = pa_body["id"].as_i64().expect("pa id") as i32;

    let (pb_status, pb_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order2_id,
            "idempotency_key": format!("split-b-{order2_id}"),
            "amount_cents": split_b,
            "method": "Cash",
            "status": "Captured",
            "reference": "SPLIT-B",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(pb_status, StatusCode::CREATED, "{pb_body}");
    let pb_id = pb_body["id"].as_i64().expect("pb id") as i32;

    // Fully refund split A (`Refunded`) and record partial refund of 150 cents on split B (`Captured`).
    sqlx::query(
        "UPDATE payments SET provider = 'hitpay', provider_payment_id = 'hp_split_a', currency = 'MYR' WHERE id = $1",
    )
    .bind(pa_id)
    .execute(&pool)
    .await
    .expect("prepare split a gateway");
    let prepa = db::prepare_gateway_refund(
        &pool,
        pa_id,
        "hitpay",
        Some(split_a),
        "ref-split-a",
        "reconcile-admin",
    )
    .await
    .expect("prep split a");
    db::complete_gateway_refund(
        &pool,
        prepa.refund_id,
        "hp_ref_sa",
        "hp_split_a",
        split_a,
        "MYR",
    )
    .await
    .expect("complete split a");

    sqlx::query(
        "UPDATE payments SET provider = 'hitpay', provider_payment_id = 'hp_split_b', currency = 'MYR' WHERE id = $1",
    )
    .bind(pb_id)
    .execute(&pool)
    .await
    .expect("prepare split b gateway");
    let prepb = db::prepare_gateway_refund(
        &pool,
        pb_id,
        "hitpay",
        Some(150),
        "ref-split-b",
        "reconcile-admin",
    )
    .await
    .expect("prep split b");
    db::complete_gateway_refund(
        &pool,
        prepb.refund_id,
        "hp_ref_sb",
        "hp_split_b",
        150,
        "MYR",
    )
    .await
    .expect("complete split b");

    let expected_net_cents = i64::from(order2_total) - i64::from(split_a) - 150;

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
        Some(expected_net_cents)
    );

    let (sum_status, sum_body) = common::request(
        app,
        Method::GET,
        "/api/admin/sales/summary",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(sum_status, StatusCode::OK, "{sum_body}");
    assert_eq!(
        sum_body["total_revenue_cents"].as_i64(),
        Some(expected_net_cents)
    );
}
