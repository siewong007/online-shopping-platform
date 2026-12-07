use anyhow::Result;
use sqlx::PgPool;

use crate::{
    models::Paged,
    modules::{audit, auth::model::AdminIdentity},
};

use super::{
    dto::{
        CheckoutQuote, CheckoutQuoteInput, CreateOrderInput, CreateOrderReturnInput,
        InspectOrderReturnInput, UpdateOrderFulfillmentInput,
    },
    model::{Order, OrderReturnRecord},
    repository,
};

const DEFAULT_LIST_LIMIT: i64 = 50;
const MAX_LIST_LIMIT: i64 = 100;

pub async fn fetch_orders(
    pool: &PgPool,
    limit: Option<i64>,
    before: Option<i32>,
    q: Option<&str>,
) -> Result<Paged<Order>> {
    let limit = limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT);
    let mut items = repository::fetch_orders(pool, limit + 1, before, q).await?;
    let has_more = items.len() > limit as usize;
    if has_more {
        items.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        items.last().map(|order| order.id)
    } else {
        None
    };

    Ok(Paged { items, next_cursor })
}

pub async fn create_order(
    pool: &PgPool,
    actor: &str,
    input: &CreateOrderInput,
    customer_account_id: Option<i32>,
) -> Result<Order> {
    create_order_with_options(
        pool,
        actor,
        input,
        customer_account_id,
        None,
        "web",
        true,
        false,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn create_order_with_options(
    pool: &PgPool,
    actor: &str,
    input: &CreateOrderInput,
    customer_account_id: Option<i32>,
    customer_account_email: Option<&str>,
    channel: &str,
    require_published: bool,
    defer_loyalty: bool,
) -> Result<Order> {
    let order = repository::create_order_with_options(
        pool,
        input,
        customer_account_id,
        customer_account_email,
        channel,
        require_published,
        defer_loyalty,
    )
    .await?;
    audit::service::record_event(
        pool,
        actor,
        "create",
        "order",
        &order.id.to_string(),
        &order.customer_name,
    )
    .await;
    Ok(order)
}

pub async fn quote(pool: &PgPool, input: &CheckoutQuoteInput) -> Result<CheckoutQuote> {
    repository::quote(pool, input).await
}

pub async fn update_order(
    pool: &PgPool,
    identity: &AdminIdentity,
    order_id: i32,
    input: &CreateOrderInput,
) -> Result<Order> {
    let order = repository::update_order(pool, order_id, input).await?;
    audit::service::record_event(
        pool,
        &identity.username,
        "update",
        "order",
        &order.id.to_string(),
        &order.customer_name,
    )
    .await;
    Ok(order)
}

pub async fn delete_order(pool: &PgPool, identity: &AdminIdentity, order_id: i32) -> Result<()> {
    repository::delete_order(pool, order_id).await?;
    audit::service::record_event(
        pool,
        &identity.username,
        "delete",
        "order",
        &order_id.to_string(),
        "",
    )
    .await;
    Ok(())
}

pub async fn update_order_fulfillment(
    pool: &PgPool,
    order_id: i32,
    input: &UpdateOrderFulfillmentInput,
    changed_by: &str,
) -> Result<Order> {
    let order = repository::update_order_fulfillment(pool, order_id, input, changed_by).await?;
    audit::service::record_event(
        pool,
        changed_by,
        "update",
        "order_fulfillment",
        &order.id.to_string(),
        &input.to_status,
    )
    .await;
    Ok(order)
}

pub async fn list_order_returns(
    pool: &PgPool,
    order_id: Option<i32>,
    status_filter: Option<&str>,
) -> Result<Vec<OrderReturnRecord>> {
    repository::list_order_returns(pool, order_id, status_filter).await
}

pub async fn create_order_return(
    pool: &PgPool,
    identity: &AdminIdentity,
    order_id: i32,
    input: &CreateOrderReturnInput,
) -> Result<(OrderReturnRecord, bool)> {
    let (record, created) =
        repository::create_order_return(pool, order_id, input, &identity.username).await?;
    if created {
        audit::service::record_event(
            pool,
            &identity.username,
            "create",
            "order_return",
            &record.id.to_string(),
            &format!("order #{}", record.order_id),
        )
        .await;
    }
    Ok((record, created))
}

pub async fn inspect_order_return(
    pool: &PgPool,
    identity: &AdminIdentity,
    return_id: i32,
    input: &InspectOrderReturnInput,
) -> Result<OrderReturnRecord> {
    let record =
        repository::inspect_order_return(pool, return_id, input, &identity.username).await?;
    let total_accepted: i64 = record
        .items
        .iter()
        .map(|item| i64::from(item.accepted_quantity))
        .sum();
    audit::service::record_event(
        pool,
        &identity.username,
        "inspect",
        "order_return",
        &record.id.to_string(),
        &format!("order #{} restocked {}", record.order_id, total_accepted),
    )
    .await;
    Ok(record)
}
