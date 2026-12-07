use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};

use crate::{
    app_state::AppState,
    error,
    models::Paged,
    modules::{
        auth::model::AdminIdentity, customer_auth::model::CustomerIdentity, payments::activation,
        permissions,
    },
};

use super::{
    dto::{
        AdminListQuery, CheckoutQuote, CheckoutQuoteInput, CreateOrderInput,
        CreateOrderReturnInput, InspectOrderReturnInput, OrderReturnListQuery,
        UpdateOrderFulfillmentInput,
    },
    model::{Order, OrderReturnRecord},
    service,
};

pub async fn admin_orders(
    State(state): State<AppState>,
    identity: AdminIdentity,
    Query(query): Query<AdminListQuery>,
) -> Result<Json<Paged<Order>>, error::HttpError> {
    permissions::service::ensure_any_permission(
        &state.pool,
        &identity,
        &[
            (
                permissions::model::ADMIN_ORDERS_PAGE,
                permissions::model::PermissionAction::Read,
            ),
            (
                permissions::model::ADMIN_FULFILLMENT_PAGE,
                permissions::model::PermissionAction::Read,
            ),
            (
                permissions::model::ADMIN_INVOICES_PAGE,
                permissions::model::PermissionAction::Create,
            ),
            (
                permissions::model::ADMIN_PAYMENTS_PAGE,
                permissions::model::PermissionAction::Create,
            ),
        ],
        "order",
    )
    .await?;

    service::fetch_orders(&state.pool, query.limit, query.before, query.q.as_deref())
        .await
        .map(Json)
        .map_err(|error| error::map_admin_query_error("admin orders query failed", error))
}

pub async fn admin_create_order(
    State(state): State<AppState>,
    identity: AdminIdentity,
    Json(input): Json<CreateOrderInput>,
) -> Result<(StatusCode, Json<Order>), error::HttpError> {
    permissions::service::ensure_permission(
        &state.pool,
        &identity,
        permissions::model::ADMIN_ORDERS_PAGE,
        permissions::model::PermissionAction::Create,
        "order",
    )
    .await?;

    let order = service::create_order_with_options(
        &state.pool,
        &identity.username,
        &input,
        None,
        None,
        "admin",
        false,
        true,
    )
    .await
    .map_err(error::map_admin_error)?;
    // Durable outbox: a confirmation email that cannot be sent must never fail the order it
    // confirms.
    state
        .emailer
        .enqueue_order_confirmation(&state.pool, &order)
        .await;
    Ok((StatusCode::CREATED, Json(order)))
}

pub async fn admin_update_order(
    State(state): State<AppState>,
    Path(order_id): Path<i32>,
    identity: AdminIdentity,
    Json(input): Json<CreateOrderInput>,
) -> Result<Json<Order>, error::HttpError> {
    permissions::service::ensure_permission(
        &state.pool,
        &identity,
        permissions::model::ADMIN_ORDERS_PAGE,
        permissions::model::PermissionAction::Update,
        "order",
    )
    .await?;

    service::update_order(&state.pool, &identity, order_id, &input)
        .await
        .map(Json)
        .map_err(error::map_admin_error)
}

pub async fn admin_delete_order(
    State(state): State<AppState>,
    Path(order_id): Path<i32>,
    identity: AdminIdentity,
) -> Result<StatusCode, error::HttpError> {
    permissions::service::ensure_permission(
        &state.pool,
        &identity,
        permissions::model::ADMIN_ORDERS_PAGE,
        permissions::model::PermissionAction::Delete,
        "order",
    )
    .await?;

    service::delete_order(&state.pool, &identity, order_id)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(error::map_admin_error)
}

pub async fn admin_update_order_fulfillment(
    State(state): State<AppState>,
    Path(order_id): Path<i32>,
    identity: AdminIdentity,
    Json(input): Json<UpdateOrderFulfillmentInput>,
) -> Result<Json<Order>, error::HttpError> {
    permissions::service::ensure_any_permission(
        &state.pool,
        &identity,
        &[
            (
                permissions::model::ADMIN_ORDERS_PAGE,
                permissions::model::PermissionAction::Update,
            ),
            (
                permissions::model::ADMIN_FULFILLMENT_PAGE,
                permissions::model::PermissionAction::Update,
            ),
        ],
        "order",
    )
    .await?;

    service::update_order_fulfillment(&state.pool, order_id, &input, &identity.username)
        .await
        .map(Json)
        .map_err(error::map_admin_error)
}

pub async fn admin_list_returns(
    State(state): State<AppState>,
    identity: AdminIdentity,
    Query(query): Query<OrderReturnListQuery>,
) -> Result<Json<Vec<OrderReturnRecord>>, error::HttpError> {
    permissions::service::ensure_any_permission(
        &state.pool,
        &identity,
        &[
            (
                permissions::model::ADMIN_ORDERS_PAGE,
                permissions::model::PermissionAction::Read,
            ),
            (
                permissions::model::ADMIN_FULFILLMENT_PAGE,
                permissions::model::PermissionAction::Read,
            ),
            (
                permissions::model::ADMIN_INVENTORY_PAGE,
                permissions::model::PermissionAction::Read,
            ),
        ],
        "return",
    )
    .await?;

    service::list_order_returns(&state.pool, query.order_id, query.status.as_deref())
        .await
        .map(Json)
        .map_err(|error| error::map_admin_query_error("admin returns query failed", error))
}

pub async fn admin_create_order_return(
    State(state): State<AppState>,
    Path(order_id): Path<i32>,
    identity: AdminIdentity,
    Json(input): Json<CreateOrderReturnInput>,
) -> Result<(StatusCode, Json<OrderReturnRecord>), error::HttpError> {
    permissions::service::ensure_any_permission(
        &state.pool,
        &identity,
        &[
            (
                permissions::model::ADMIN_ORDERS_PAGE,
                permissions::model::PermissionAction::Update,
            ),
            (
                permissions::model::ADMIN_FULFILLMENT_PAGE,
                permissions::model::PermissionAction::Update,
            ),
        ],
        "return",
    )
    .await?;

    service::create_order_return(&state.pool, &identity, order_id, &input)
        .await
        .map(|(record, created)| {
            (
                if created {
                    StatusCode::CREATED
                } else {
                    StatusCode::OK
                },
                Json(record),
            )
        })
        .map_err(error::map_admin_error)
}

pub async fn admin_inspect_order_return(
    State(state): State<AppState>,
    Path(return_id): Path<i32>,
    identity: AdminIdentity,
    Json(input): Json<InspectOrderReturnInput>,
) -> Result<Json<OrderReturnRecord>, error::HttpError> {
    permissions::service::ensure_any_permission(
        &state.pool,
        &identity,
        &[
            (
                permissions::model::ADMIN_ORDERS_PAGE,
                permissions::model::PermissionAction::Update,
            ),
            (
                permissions::model::ADMIN_FULFILLMENT_PAGE,
                permissions::model::PermissionAction::Update,
            ),
            (
                permissions::model::ADMIN_INVENTORY_PAGE,
                permissions::model::PermissionAction::Update,
            ),
        ],
        "return",
    )
    .await?;

    service::inspect_order_return(&state.pool, &identity, return_id, &input)
        .await
        .map(Json)
        .map_err(error::map_admin_error)
}

pub async fn checkout(
    State(state): State<AppState>,
    identity: Option<CustomerIdentity>,
    Json(input): Json<CreateOrderInput>,
) -> Result<(StatusCode, Json<Order>), error::HttpError> {
    // Same server-side gate as the secure checkout route: in `disabled` or `controlled` mode this
    // legacy route must not create orders or hold stock either, so a deployment that mis-sets
    // APP_ENV cannot reopen a bypass around the payment activation gate. `public` mode keeps the
    // historical local-development behavior below.
    match state.payment_activation_mode {
        activation::PaymentActivationMode::Disabled
        | activation::PaymentActivationMode::Controlled => {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                activation::GATE_REJECTION_MESSAGE.to_string(),
            ));
        }
        activation::PaymentActivationMode::Public => {}
    }

    // The shopper UI uses the gateway-backed checkout route. Keep this compatibility route
    // available only for local development and integration tests when explicitly opted in via
    // `ALLOW_LEGACY_UNPAID_CHECKOUT=true`, and never let a production deployment reserve stock
    // without collecting payment. `APP_ENV` and opt-in flags are resolved once at startup.
    if !state.allow_legacy_unpaid_checkout || state.app_is_production {
        return Err((
            StatusCode::GONE,
            "This checkout route is unavailable. Please use the secure checkout.".to_string(),
        ));
    }

    let (customer_account_id, customer_account_email) = match identity {
        Some(identity) => (Some(identity.customer_account_id), Some(identity.email)),
        None => (None, None),
    };
    let order = service::create_order_with_options(
        &state.pool,
        "customer",
        &input,
        customer_account_id,
        customer_account_email.as_deref(),
        "web",
        true,
        true,
    )
    .await
    .map_err(error::map_public_mutation_error)?;
    state
        .emailer
        .enqueue_order_confirmation(&state.pool, &order)
        .await;
    Ok((StatusCode::CREATED, Json(order)))
}

pub async fn quote(
    State(state): State<AppState>,
    Json(input): Json<CheckoutQuoteInput>,
) -> Result<Json<CheckoutQuote>, error::HttpError> {
    if !state.public_storefront_enabled {
        return Err((
            StatusCode::NOT_FOUND,
            "Storefront is not enabled.".to_string(),
        ));
    }
    service::quote(&state.pool, &input)
        .await
        .map(Json)
        .map_err(error::map_public_mutation_error)
}
