use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};

use crate::{app_state::AppState, error, modules::customer_auth::model::CustomerIdentity};

use super::{dto::CreateReviewInput, model::ProductDetailPayload, service};
use crate::modules::reviews::model::ProductReview;

pub async fn product_detail(
    State(state): State<AppState>,
    identity: Option<CustomerIdentity>,
    Path(product_id): Path<i32>,
) -> Result<Json<ProductDetailPayload>, error::HttpError> {
    if !state.public_storefront_enabled {
        return Err((
            StatusCode::NOT_FOUND,
            "Storefront is not enabled.".to_string(),
        ));
    }
    let customer_account_id = identity.map(|identity| identity.customer_account_id);
    let payload = service::fetch_product_detail(&state.pool, product_id, customer_account_id)
        .await
        .map_err(|error| error::map_public_query_error("product detail query failed", error))?;

    payload
        .map(|mut detail| {
            if !state.public_prices_enabled {
                detail.product.price_cents = 0;
            }
            if !state.public_product_images_enabled {
                detail.product.image_url.clear();
            }
            Json(detail)
        })
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Product not found.".to_string()))
}

pub async fn create_review(
    State(state): State<AppState>,
    identity: CustomerIdentity,
    Path(product_id): Path<i32>,
    Json(input): Json<CreateReviewInput>,
) -> Result<(StatusCode, Json<ProductReview>), error::HttpError> {
    service::create_product_review(
        &state.pool,
        product_id,
        identity.customer_account_id,
        &input,
    )
    .await
    .map(|review| (StatusCode::CREATED, Json(review)))
    .map_err(map_review_error)
}

fn map_review_error(err: anyhow::Error) -> error::HttpError {
    if let Some(sqlx_err) = err.downcast_ref::<sqlx::Error>() {
        if let sqlx::Error::Database(db_err) = sqlx_err
            && db_err.code().as_deref() == Some("23505")
        {
            return (
                StatusCode::CONFLICT,
                "You've already reviewed this product.".to_string(),
            );
        }
        tracing::error!(error = ?sqlx_err, "review operation failed");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to submit review right now.".to_string(),
        );
    }

    let message = err.to_string();
    if message.contains("already reviewed") {
        (StatusCode::CONFLICT, message)
    } else if message.contains("Only customers who have purchased") {
        (StatusCode::FORBIDDEN, message)
    } else {
        (StatusCode::BAD_REQUEST, message)
    }
}
