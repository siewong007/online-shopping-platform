mod common;

use axum::http::{Method, StatusCode};
use online_shopping_api::models::AdminLoginResponse;
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn non_super_admin_rbac_escalation_and_self_password_reset_blocked(pool: PgPool) {
    common::create_admin(&pool, "Store Manager", "manager-actor", "manager-pass-1").await;
    let app = common::app(pool.clone());

    let (login_status, login_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/login",
        None,
        Some(json!({ "username": "manager-actor", "password": "manager-pass-1" })),
    )
    .await;
    assert_eq!(login_status, StatusCode::OK, "{login_body}");
    let token = login_body["token"].as_str().expect("token").to_string();
    let actor_id = login_body["user"]["id"].as_i64().expect("actor id");
    let actor_role_id = login_body["role"]["id"].as_i64().expect("actor role id");

    // Seed Store Manager with admin-permissions create/read/update in DB (still without delete,
    // and without admin-overview delete) so we directly exercise the subset-grant guard.
    let perms_page_id = sqlx::query_scalar::<_, i32>(
        "SELECT id FROM permission_pages WHERE slug = 'admin-permissions'",
    )
    .fetch_one(&pool)
    .await
    .expect("permissions page id");
    let orders_page_id =
        sqlx::query_scalar::<_, i32>("SELECT id FROM permission_pages WHERE slug = 'admin-orders'")
            .fetch_one(&pool)
            .await
            .expect("orders page id");
    let target_role_id =
        sqlx::query_scalar::<_, i32>("SELECT id FROM roles WHERE name = 'Catalog Specialist'")
            .fetch_one(&pool)
            .await
            .expect("target role id");

    sqlx::query(
        r#"
        INSERT INTO role_page_permissions (role_id, page_id, can_create, can_read, can_update, can_delete)
        VALUES ($1, $2, TRUE, TRUE, TRUE, FALSE)
        ON CONFLICT (role_id, page_id) DO UPDATE
        SET can_create = TRUE, can_read = TRUE, can_update = TRUE, can_delete = FALSE
        "#,
    )
    .bind(actor_role_id as i32)
    .bind(perms_page_id)
    .execute(&pool)
    .await
    .expect("grant permissions edit to manager");

    // Granting a flag (can_delete on admin-orders) that the actor does NOT hold must return 403.
    let (escalate_status, escalate_body) = common::request(
        app.clone(),
        Method::PUT,
        "/api/admin/role-permissions",
        Some(&token),
        Some(json!({
            "role_id": target_role_id,
            "page_id": orders_page_id,
            "can_create": false,
            "can_read": true,
            "can_update": false,
            "can_delete": true
        })),
    )
    .await;
    assert_eq!(escalate_status, StatusCode::FORBIDDEN, "{escalate_body}");

    // Non-Super-Admin cannot escalate via role_page_permissions even to Super Admin role.
    let (self_reset_status, self_reset_body) = common::request(
        app,
        Method::PUT,
        &format!("/api/admin/users/{actor_id}/password"),
        Some(&token),
        Some(json!({ "new_password": "new-secret-password" })),
    )
    .await;
    assert_eq!(
        self_reset_status,
        StatusCode::FORBIDDEN,
        "{self_reset_body}"
    );
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn admin_login_and_me_include_db_permission_pages(pool: PgPool) {
    let _variant_check = std::marker::PhantomData::<AdminLoginResponse>;
    common::create_admin(&pool, "Catalog Specialist", "cat-spec", "catalog-pass-1").await;
    let app = common::app(pool);

    let (login_status, login_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/login",
        None,
        Some(json!({ "username": "cat-spec", "password": "catalog-pass-1" })),
    )
    .await;
    assert_eq!(login_status, StatusCode::OK, "{login_body}");
    let pages = login_body["pages"].as_array().expect("login pages array");
    assert!(
        pages
            .iter()
            .any(|p| p["id"] == 7 && p["slug"] == "admin-permissions"),
        "expected id 7 = admin-permissions, got {pages:?}"
    );
    assert!(
        pages
            .iter()
            .any(|p| p["id"] == 9 && p["slug"] == "admin-customers"),
        "expected id 9 = admin-customers, got {pages:?}"
    );
    assert!(
        pages
            .iter()
            .any(|p| p["id"] == 10 && p["slug"] == "admin-payments"),
        "expected id 10 = admin-payments, got {pages:?}"
    );
    assert!(
        pages
            .iter()
            .any(|p| p["id"] == 13 && p["slug"] == "admin-invoices"),
        "expected id 13 = admin-invoices, got {pages:?}"
    );

    let token = login_body["token"].as_str().expect("token");
    let (me_status, me_body) =
        common::request(app, Method::GET, "/api/admin/me", Some(token), None).await;
    assert_eq!(me_status, StatusCode::OK, "{me_body}");
    assert_eq!(me_body["pages"], login_body["pages"]);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn sales_status_paid_requires_payment_and_cancel_restores_stock_and_offers(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "sales-guard-admin", "secret123").await;
    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "sales-guard-admin", "secret123").await;

    let (voucher_status, voucher_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/vouchers",
        Some(&token),
        Some(json!({
            "code": "SAVE10AUDIT",
            "title": "Audit Save 10",
            "description": "Audit regression voucher",
            "discount_type": "fixed_cents",
            "discount_value": 1000,
            "minimum_subtotal_cents": 0,
            "starts_at": null,
            "ends_at": null,
            "is_active": true,
            "is_stackable": false,
            "max_redemptions": 5
        })),
    )
    .await;
    assert_eq!(voucher_status, StatusCode::CREATED, "{voucher_body}");
    let voucher_id = voucher_body["id"].as_i64().expect("voucher id") as i32;

    sqlx::query("UPDATE products SET stock_quantity = 10 WHERE id = 1")
        .execute(&pool)
        .await
        .expect("set product 1 stock");

    let (order_status, order_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Offer Guard Buyer",
            "customer_email": "offer-guard@example.com",
            "items": [{ "product_id": 1, "quantity": 2 }],
            "voucher_code": "SAVE10AUDIT"
        })),
    )
    .await;
    assert_eq!(order_status, StatusCode::CREATED, "{order_body}");
    let order_id = order_body["id"].as_i64().expect("order id");

    let stock_after_checkout =
        sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .expect("stock after checkout");
    assert_eq!(stock_after_checkout, 8);

    // Move to processing first, then attempt paid without any captured payment -> 400.
    let (proc_status, proc_body) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/sales/{order_id}/status"),
        Some(&token),
        Some(json!({ "status": "processing", "note": "step 1" })),
    )
    .await;
    assert_eq!(proc_status, StatusCode::OK, "{proc_body}");

    let (paid_status, paid_body) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/sales/{order_id}/status"),
        Some(&token),
        Some(json!({ "status": "paid", "note": "should fail unpaid" })),
    )
    .await;
    assert_eq!(paid_status, StatusCode::BAD_REQUEST, "{paid_body}");

    // Cancel sale -> stock and voucher redemption count must be restored.
    let (cancel_status, cancel_body) = common::request(
        app,
        Method::PUT,
        &format!("/api/admin/sales/{order_id}/status"),
        Some(&token),
        Some(json!({ "status": "cancelled", "note": "buyer cancelled" })),
    )
    .await;
    assert_eq!(cancel_status, StatusCode::OK, "{cancel_body}");

    let restored_stock =
        sqlx::query_scalar::<_, i32>("SELECT stock_quantity FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .expect("restored stock");
    assert_eq!(restored_stock, 10);

    let redemption_count =
        sqlx::query_scalar::<_, i32>("SELECT redemption_count FROM vouchers WHERE id = $1")
            .bind(voucher_id)
            .fetch_one(&pool)
            .await
            .expect("voucher redemption count");
    assert_eq!(redemption_count, 0);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn sales_details_update_does_not_double_count_offer_discounts(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "sales-disc-admin", "secret123").await;
    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "sales-disc-admin", "secret123").await;

    let (voucher_status, _) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/vouchers",
        Some(&token),
        Some(json!({
            "code": "NO2XCOUNT",
            "title": "No double count",
            "description": "Fixed RM 10 discount",
            "discount_type": "fixed_cents",
            "discount_value": 1000,
            "minimum_subtotal_cents": 0,
            "starts_at": null,
            "ends_at": null,
            "is_active": true,
            "is_stackable": false,
            "max_redemptions": null
        })),
    )
    .await;
    assert_eq!(voucher_status, StatusCode::CREATED);

    let (order_status, order_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Discount Check",
            "customer_email": "discount-check@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }],
            "voucher_code": "NO2XCOUNT"
        })),
    )
    .await;
    assert_eq!(order_status, StatusCode::CREATED, "{order_body}");
    let order_id = order_body["id"].as_i64().expect("order id");

    // Fetch sales list and verify offer_discount_cents = 1000, manual_discount_cents = 0.
    let (list_status, list_body) = common::request(
        app.clone(),
        Method::GET,
        "/api/admin/sales",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(list_status, StatusCode::OK, "{list_body}");
    let sale = list_body["items"]
        .as_array()
        .expect("sales array")
        .iter()
        .find(|item| item["order_id"] == order_id)
        .expect("created sale in list");
    assert_eq!(sale["offer_discount_cents"], 1000);
    assert_eq!(sale["manual_discount_cents"], 0);
    assert_eq!(sale["discount_cents"], 1000);

    // Updating rep/channel with manual_discount = 0 must NOT double-count offer discount.
    let (save1_status, save1_body) = common::request(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/sales/{order_id}"),
        Some(&token),
        Some(json!({
            "channel": "pro-desk",
            "sales_rep": "Alex Tan",
            "discount_cents": 0
        })),
    )
    .await;
    assert_eq!(save1_status, StatusCode::OK, "{save1_body}");
    assert_eq!(save1_body["offer_discount_cents"], 1000);
    assert_eq!(save1_body["manual_discount_cents"], 0);
    assert_eq!(save1_body["discount_cents"], 1000);

    // Adding RM 5.00 manual discount yields 1000 + 500 = 1500 total discount.
    let (save2_status, save2_body) = common::request(
        app,
        Method::PUT,
        &format!("/api/admin/sales/{order_id}"),
        Some(&token),
        Some(json!({
            "channel": "pro-desk",
            "sales_rep": "Alex Tan",
            "discount_cents": 500
        })),
    )
    .await;
    assert_eq!(save2_status, StatusCode::OK, "{save2_body}");
    assert_eq!(save2_body["offer_discount_cents"], 1000);
    assert_eq!(save2_body["manual_discount_cents"], 500);
    assert_eq!(save2_body["discount_cents"], 1500);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn checkout_rejects_unpublished_product(pool: PgPool) {
    sqlx::query("UPDATE products SET featured = FALSE, stock_quantity = 10 WHERE id = 1")
        .execute(&pool)
        .await
        .expect("unpublish product 1");
    let app = common::app(pool);

    let (status, body) = common::request(
        app,
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Unpublished Buyer",
            "customer_email": "unpub@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn delivery_invoice_persists_shipping_adds_delivery_line_seeds_payments_and_escapes_csv(
    pool: PgPool,
) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "inv-audit-admin", "secret123").await;
    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "inv-audit-admin", "secret123").await;

    let (enable_status, enable_body) = common::request(
        app.clone(),
        Method::PUT,
        "/api/admin/settings/shipping.standard.enabled",
        Some(&token),
        Some(json!({ "value": "true" })),
    )
    .await;
    assert_eq!(enable_status, StatusCode::OK, "{enable_body}");

    let (order_status, order_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "=CMD|'/C calc'!A0",
            "customer_email": "delivery-inv@example.com",
            "customer_phone": "0123456789",
            "fulfillment_method": "delivery",
            "items": [{ "product_id": 1, "quantity": 1 }],
            "shipping_service_code": "standard",
            "shipping_address": {
                "recipient_name": "Formula Buyer",
                "phone": "0123456789",
                "address_line1": "12 Jalan Bukit",
                "address_line2": "",
                "city": "Kuala Lumpur",
                "state": "WP Kuala Lumpur",
                "postal_code": "50000",
                "country_code": "MY"
            }
        })),
    )
    .await;
    assert_eq!(order_status, StatusCode::CREATED, "{order_body}");
    let order_id = order_body["id"].as_i64().expect("order id");
    let shipping_cents = order_body["shipping_cents"]
        .as_i64()
        .expect("shipping_cents");
    let total_cents = order_body["total_cents"].as_i64().expect("total_cents");
    assert!(shipping_cents > 0, "delivery order should charge shipping");

    // Record a captured payment before invoicing.
    let (pay_status, pay_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&token),
        Some(json!({
            "order_id": order_id,
            "idempotency_key": format!("inv-seed-{order_id}"),
            "amount_cents": total_cents,
            "method": "Cash",
            "status": "Captured",
            "reference": "RCPT-100",
            "notes": "Full payment"
        })),
    )
    .await;
    assert_eq!(pay_status, StatusCode::CREATED, "{pay_body}");

    let (inv_status, inv_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/from-order/{order_id}"),
        Some(&token),
        Some(json!({})),
    )
    .await;
    assert_eq!(inv_status, StatusCode::CREATED, "{inv_body}");
    assert_eq!(inv_body["shipping_cents"], shipping_cents);
    assert_eq!(inv_body["total_cents"], total_cents);
    assert_eq!(inv_body["amount_paid_cents"], total_cents);
    assert_eq!(inv_body["status"], "paid");

    let line_items = inv_body["line_items"].as_array().expect("line_items");
    assert!(
        line_items.iter().any(|item| item["product_id"] == 0
            && item["product_name"] == "Delivery charge"
            && item["unit_price_cents"] == shipping_cents),
        "expected Delivery charge line item in {line_items:?}"
    );

    let (csv_status, csv_body) = common::request(
        app,
        Method::POST,
        "/api/admin/invoices/autocount-export",
        Some(&token),
        Some(json!({ "include_exported": true })),
    )
    .await;
    assert_eq!(csv_status, StatusCode::OK, "{csv_body}");
    let csv_text = csv_body.as_str().expect("CSV response text");
    assert!(
        csv_text.contains("'=CMD"),
        "expected formula prefix to be escaped with leading apostrophe in CSV: {csv_text}"
    );
    assert!(
        !csv_text.contains("\"=CMD"),
        "CSV must not expose unescaped '=CMD': {csv_text}"
    );
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn account_register_does_not_hijack_existing_guest_portal_profile(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "hijack-guard-admin", "secret123").await;
    let app = common::app(pool.clone());
    let admin_token = common::login(app.clone(), "hijack-guard-admin", "secret123").await;

    let (order_status, order_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Guest Loyalty Owner",
            "customer_email": "guest-loyalty@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(order_status, StatusCode::CREATED, "{order_body}");
    let order_id = order_body["id"].as_i64().expect("order id");
    let order_total = order_body["total_cents"].as_i64().expect("total_cents");

    // Settle payment so loyalty profile creation is triggered for the guest email.
    let (pay_status, pay_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/payments",
        Some(&admin_token),
        Some(json!({
            "order_id": order_id,
            "idempotency_key": format!("guest-loyalty-pay-{order_id}"),
            "amount_cents": order_total,
            "method": "Cash",
            "status": "Captured",
            "reference": "GLP-1",
            "notes": ""
        })),
    )
    .await;
    assert_eq!(pay_status, StatusCode::CREATED, "{pay_body}");

    let linked_before = sqlx::query_scalar::<_, Option<i32>>(
        "SELECT customer_account_id FROM customer_portal_profiles WHERE customer_email = 'guest-loyalty@example.com'",
    )
    .fetch_one(&pool)
    .await
    .expect("portal profile should exist");
    assert_eq!(linked_before, None);

    let (reg_status, reg_body) = common::request(
        app,
        Method::POST,
        "/api/account/register",
        None,
        Some(json!({
            "email": "guest-loyalty@example.com",
            "password": "StrongPassword123!",
            "display_name": "Attacker Claim"
        })),
    )
    .await;
    assert_eq!(reg_status, StatusCode::CREATED, "{reg_body}");

    let linked_after = sqlx::query_scalar::<_, Option<i32>>(
        "SELECT customer_account_id FROM customer_portal_profiles WHERE customer_email = 'guest-loyalty@example.com'",
    )
    .fetch_one(&pool)
    .await
    .expect("portal profile still exists");
    assert_eq!(
        linked_after, None,
        "registering must not hijack an existing guest portal profile"
    );
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn customer_lookup_hides_profile_when_unpaid_and_exposes_total_cents(pool: PgPool) {
    common::publish_seed_products(&pool).await;
    let app = common::app(pool.clone());

    let (order_status, order_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Unpaid Lookup",
            "customer_email": "unpaid-lookup@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }]
        })),
    )
    .await;
    assert_eq!(order_status, StatusCode::CREATED, "{order_body}");
    let order_id = order_body["id"].as_i64().expect("order id");
    let total_cents = order_body["total_cents"].as_i64().expect("total_cents");

    // Unauthenticated lookup hides loyalty profile PII both before and after payment.
    let (lookup_unpaid_status, lookup_unpaid_body) = common::request(
        app.clone(),
        Method::GET,
        &format!("/api/customer-portal/lookup?email=unpaid-lookup@example.com&order_id={order_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(lookup_unpaid_status, StatusCode::OK, "{lookup_unpaid_body}");
    assert!(
        lookup_unpaid_body["profile"].is_null(),
        "unauthenticated lookup must hide profile: {lookup_unpaid_body}"
    );
    assert_eq!(lookup_unpaid_body["orders"][0]["total_cents"], total_cents);

    sqlx::query("UPDATE order_sales_meta SET payment_status = 'paid' WHERE order_id = $1")
        .bind(order_id as i32)
        .execute(&pool)
        .await
        .expect("mark paid");

    let (lookup_paid_status, lookup_paid_body) = common::request(
        app,
        Method::GET,
        &format!("/api/customer-portal/lookup?email=unpaid-lookup@example.com&order_id={order_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(lookup_paid_status, StatusCode::OK, "{lookup_paid_body}");
    assert!(
        lookup_paid_body["profile"].is_null(),
        "unauthenticated lookup must omit loyalty profile even when paid: {lookup_paid_body}"
    );
    assert_eq!(lookup_paid_body["orders"][0]["total_cents"], total_cents);
}

#[sqlx::test(fixtures("../db/seed.sql"))]
async fn discount_flip_resets_paid_status_voided_invoice_reissues_and_image_dry_run_writes_nothing(
    pool: PgPool,
) {
    common::publish_seed_products(&pool).await;
    common::create_admin(&pool, "Super Admin", "inv-reissue-admin", "secret123").await;
    let app = common::app(pool.clone());
    let token = common::login(app.clone(), "inv-reissue-admin", "secret123").await;

    // 1. 100%-discounted order starts `paid` with loyalty points; overriding discount to 0 on
    //    invoice creation resets payment_status to `unpaid` and reverses awarded points.
    let (v_status, v_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/admin/vouchers",
        Some(&token),
        Some(json!({
            "code": "FREE100",
            "title": "100% Off",
            "description": "Free test voucher",
            "discount_type": "percent_bps",
            "discount_value": 10_000,
            "minimum_subtotal_cents": 0,
            "is_active": true,
            "is_stackable": false,
            "max_redemptions": null
        })),
    )
    .await;
    assert_eq!(v_status, StatusCode::CREATED, "{v_body}");

    let (o_status, o_body) = common::request(
        app.clone(),
        Method::POST,
        "/api/checkout",
        None,
        Some(json!({
            "customer_name": "Free Then Unpaid",
            "customer_email": "flip-unpaid@example.com",
            "items": [{ "product_id": 1, "quantity": 1 }],
            "voucher_code": "FREE100"
        })),
    )
    .await;
    assert_eq!(o_status, StatusCode::CREATED, "{o_body}");
    let order_id = o_body["id"].as_i64().expect("order id") as i32;

    let (status_before, total_orders_before, awarded_before): (String, i32, bool) = sqlx::query_as(
        r#"
        SELECT m.payment_status, p.total_orders, (o.loyalty_awarded_at IS NOT NULL)
        FROM orders o
        JOIN order_sales_meta m ON m.order_id = o.id
        JOIN customer_portal_profiles p ON LOWER(p.customer_email) = 'flip-unpaid@example.com'
        WHERE o.id = $1
        "#,
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .expect("meta and profile before override");
    assert_eq!(status_before, "paid");
    assert_eq!(total_orders_before, 1);
    assert!(awarded_before);

    // Clear the offer redemption so invoice discount_cents can be overridden back to 0 to
    // exercise a `0 -> >0` total transition.
    sqlx::query("DELETE FROM order_offer_redemptions WHERE order_id = $1")
        .bind(order_id)
        .execute(&pool)
        .await
        .expect("clear offer redemption to exercise 0 -> >0 discount flip");

    let (inv1_status, inv1_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/from-order/{order_id}"),
        Some(&token),
        Some(json!({ "discount_cents": 0 })),
    )
    .await;
    assert_eq!(inv1_status, StatusCode::CREATED, "{inv1_body}");
    let inv1_id = inv1_body["id"].as_i64().expect("inv1 id");
    assert!(inv1_body["total_cents"].as_i64().unwrap_or(0) > 0);

    let (status_after, total_orders_after, awarded_after): (String, i32, bool) = sqlx::query_as(
        r#"
        SELECT m.payment_status, p.total_orders, (o.loyalty_awarded_at IS NOT NULL)
        FROM orders o
        JOIN order_sales_meta m ON m.order_id = o.id
        JOIN customer_portal_profiles p ON LOWER(p.customer_email) = 'flip-unpaid@example.com'
        WHERE o.id = $1
        "#,
    )
    .bind(order_id)
    .fetch_one(&pool)
    .await
    .expect("meta and profile after flip");
    assert_eq!(status_after, "unpaid");
    assert_eq!(total_orders_after, 0);
    assert!(!awarded_after);

    // 2. Duplicate active invoice on same order is rejected, but voiding allows re-issuing.
    let (dup_status, _) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/from-order/{order_id}"),
        Some(&token),
        Some(json!({})),
    )
    .await;
    assert_eq!(dup_status, StatusCode::BAD_REQUEST);

    let (void_status, void_body) = common::request(
        app.clone(),
        Method::POST,
        &format!("/api/admin/invoices/{inv1_id}/void"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(void_status, StatusCode::OK, "{void_body}");

    let (inv2_status, inv2_body) = common::request(
        app,
        Method::POST,
        &format!("/api/admin/invoices/from-order/{order_id}"),
        Some(&token),
        Some(json!({})),
    )
    .await;
    assert_eq!(inv2_status, StatusCode::CREATED, "{inv2_body}");
    assert_ne!(inv2_body["id"], inv1_id);

    // 3. product_image_import dry_run = true leaves DB tables untouched.
    sqlx::query(
        "UPDATE products SET source_item_code = 'DRY-001', source_uom = 'UNIT' WHERE id = 1",
    )
    .execute(&pool)
    .await
    .expect("tag product 1");
    let orig_image_url =
        sqlx::query_scalar::<_, String>("SELECT image_url FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .expect("orig image url");

    let csv = "item_code,uom,image_url,source_owner,rights_status,match_confidence,review_status,candidate_page_url\nDRY-001,UNIT,/product-images/dry-run-check.webp,Ekoway,owned,A,approved,\n";
    let report = online_shopping_api::db::import_product_image_manifest(
        &pool,
        csv,
        true,
        "inv-reissue-admin",
    )
    .await
    .expect("dry run image import");
    assert!(report.dry_run);
    assert_eq!(report.products_matched, 1);
    assert_eq!(report.products_updated, 1);

    let image_url_after =
        sqlx::query_scalar::<_, String>("SELECT image_url FROM products WHERE id = 1")
            .fetch_one(&pool)
            .await
            .expect("image url after dry run");
    assert_eq!(image_url_after, orig_image_url);
    let hist_count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM product_image_history WHERE product_id = 1",
    )
    .fetch_one(&pool)
    .await
    .expect("history count");
    assert_eq!(hist_count, 0);
}
