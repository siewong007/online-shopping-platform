use anyhow::Result;
use sqlx::PgPool;

use super::{
    dto::{
        CheckoutQuote, CheckoutQuoteInput, CreateOrderInput, CreateOrderReturnInput,
        InspectOrderReturnInput, UpdateOrderFulfillmentInput,
    },
    model::{Order, OrderReturnRecord},
};

pub async fn quote(pool: &PgPool, input: &CheckoutQuoteInput) -> Result<CheckoutQuote> {
    crate::db::quote_checkout(pool, input).await
}

pub async fn create_order(
    pool: &PgPool,
    input: &CreateOrderInput,
    customer_account_id: Option<i32>,
) -> Result<Order> {
    crate::db::create_order(pool, input, customer_account_id).await
}

pub async fn create_order_with_options(
    pool: &PgPool,
    input: &CreateOrderInput,
    customer_account_id: Option<i32>,
    customer_account_email: Option<&str>,
    channel: &str,
    require_published: bool,
    defer_loyalty: bool,
) -> Result<Order> {
    crate::db::create_order_with_options(
        pool,
        input,
        customer_account_id,
        customer_account_email,
        channel,
        require_published,
        defer_loyalty,
    )
    .await
}

pub async fn fetch_orders(
    pool: &PgPool,
    limit: i64,
    before: Option<i32>,
    q: Option<&str>,
) -> Result<Vec<Order>> {
    crate::db::fetch_orders(pool, limit, before, q).await
}

pub async fn update_order(pool: &PgPool, order_id: i32, input: &CreateOrderInput) -> Result<Order> {
    crate::db::update_order(pool, order_id, input).await
}

pub async fn delete_order(pool: &PgPool, order_id: i32) -> Result<()> {
    crate::db::delete_order(pool, order_id).await
}

pub async fn update_order_fulfillment(
    pool: &PgPool,
    order_id: i32,
    input: &UpdateOrderFulfillmentInput,
    changed_by: &str,
) -> Result<Order> {
    crate::db::update_order_fulfillment(pool, order_id, input, changed_by).await
}

pub async fn list_order_returns(
    pool: &PgPool,
    order_id: Option<i32>,
    status_filter: Option<&str>,
) -> Result<Vec<OrderReturnRecord>> {
    crate::db::list_order_returns(pool, order_id, status_filter).await
}

pub async fn create_order_return(
    pool: &PgPool,
    order_id: i32,
    input: &CreateOrderReturnInput,
    created_by: &str,
) -> Result<(OrderReturnRecord, bool)> {
    crate::db::create_order_return(pool, order_id, input, created_by).await
}

pub async fn inspect_order_return(
    pool: &PgPool,
    return_id: i32,
    input: &InspectOrderReturnInput,
    inspected_by: &str,
) -> Result<OrderReturnRecord> {
    crate::db::inspect_order_return(pool, return_id, input, inspected_by).await
}
