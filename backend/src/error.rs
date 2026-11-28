use axum::http::StatusCode;

pub type HttpError = (StatusCode, String);

pub fn map_query_error(context: &str, error: anyhow::Error) -> StatusCode {
    tracing::error!("{context}: {error:?}");
    StatusCode::INTERNAL_SERVER_ERROR
}

pub fn map_admin_error(error: anyhow::Error) -> HttpError {
    tracing::error!("admin mutation failed: {error:?}");
    for cause in error.chain() {
        if cause.is::<reqwest::Error>() {
            return (
                StatusCode::BAD_GATEWAY,
                "Upstream payment service is temporarily unavailable.".to_string(),
            );
        }
        if cause.is::<sqlx::Error>()
            || cause.is::<std::io::Error>()
            || cause.is::<tokio::task::JoinError>()
            || cause.is::<serde_json::Error>()
            || cause.is::<std::env::VarError>()
        {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to process this request.".to_string(),
            );
        }
    }
    (StatusCode::BAD_REQUEST, error.to_string())
}

pub fn map_public_mutation_error(error: anyhow::Error) -> HttpError {
    tracing::error!("public mutation failed: {error:?}");
    for cause in error.chain() {
        if cause.is::<reqwest::Error>() {
            return (
                StatusCode::BAD_GATEWAY,
                "Payment service is temporarily unavailable.".to_string(),
            );
        }
        if cause.is::<sqlx::Error>()
            || cause.is::<std::io::Error>()
            || cause.is::<tokio::task::JoinError>()
            || cause.is::<serde_json::Error>()
            || cause.is::<std::env::VarError>()
            || cause.is::<std::fmt::Error>()
        {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to process this request.".to_string(),
            );
        }
    }
    (StatusCode::BAD_REQUEST, error.to_string())
}

pub fn map_admin_query_error(context: &str, error: anyhow::Error) -> HttpError {
    tracing::error!("{context}: {error:?}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Unable to load admin records.".to_string(),
    )
}

pub fn map_public_query_error(context: &str, error: anyhow::Error) -> HttpError {
    tracing::error!("{context}: {error:?}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Unable to load customer records.".to_string(),
    )
}
