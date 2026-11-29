mod common;

use axum::http::{Method, StatusCode};
use sqlx::PgPool;

#[sqlx::test]
async fn readiness_is_ok_when_critical_schema_is_present(pool: PgPool) {
    let app = common::app(pool);
    let (status, body) = common::request(app, Method::GET, "/api/health", None, None).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");
}

#[sqlx::test]
async fn readiness_fails_closed_when_a_required_migration_is_missing(pool: PgPool) {
    sqlx::query("DROP TABLE product_reviews")
        .execute(&pool)
        .await
        .expect("drop the isolated test database table");

    let app = common::app(pool);
    let (status, body) = common::request(app, Method::GET, "/api/health", None, None).await;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body, "Service is not ready.");
}

#[sqlx::test]
async fn readiness_fails_closed_when_shipping_schema_is_missing(pool: PgPool) {
    sqlx::query("DROP TABLE shipping_services CASCADE")
        .execute(&pool)
        .await
        .expect("drop the isolated test database shipping tables");

    let app = common::app(pool);
    let (status, body) = common::request(app, Method::GET, "/api/health", None, None).await;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body, "Service is not ready.");
}

#[sqlx::test]
async fn seed_script_is_idempotent_and_keeps_shipping_disabled(pool: PgPool) {
    let seed_sql = include_str!("../db/seed.sql");
    sqlx::raw_sql(seed_sql)
        .execute(&pool)
        .await
        .expect("apply consolidated seed script");
    sqlx::raw_sql(seed_sql)
        .execute(&pool)
        .await
        .expect("re-applying consolidated seed script must be idempotent");

    let role_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM roles")
        .fetch_one(&pool)
        .await
        .expect("count seeded roles");
    let product_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM products")
        .fetch_one(&pool)
        .await
        .expect("count seeded products");
    let active_shipping_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM shipping_services WHERE is_active = TRUE")
            .fetch_one(&pool)
            .await
            .expect("count active shipping services");
    let shipping_rate_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM shipping_service_rates")
            .fetch_one(&pool)
            .await
            .expect("count seeded shipping rates");
    let enabled_delivery_settings: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM system_settings WHERE key IN ('shipping.standard.enabled', 'shipping.express.enabled') AND value <> 'false'",
    )
    .fetch_one(&pool)
    .await
    .expect("count enabled delivery settings");

    assert_eq!(role_count, 4);
    assert_eq!(product_count, 8);
    assert_eq!(active_shipping_count, 0);
    assert_eq!(shipping_rate_count, 5);
    assert_eq!(enabled_delivery_settings, 0);

    let app = common::app(pool);
    let (status, body) = common::request(app, Method::GET, "/api/health", None, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}
