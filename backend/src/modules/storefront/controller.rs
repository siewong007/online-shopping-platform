use std::fmt::Write;

use axum::{
    Json,
    extract::{Query, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
};

use crate::{app_state::AppState, error};

use super::{
    dto::{StorefrontPayload, StorefrontQuery},
    service,
};

pub async fn storefront(
    State(state): State<AppState>,
    Query(query): Query<StorefrontQuery>,
) -> Result<Json<StorefrontPayload>, StatusCode> {
    if !state.public_storefront_enabled {
        return Err(StatusCode::NOT_FOUND);
    }
    service::fetch_storefront(&state.pool, &query)
        .await
        .map(Json)
        .map_err(|error| error::map_query_error("storefront query failed", error))
}

/// The public sitemap: the static pages plus every product page the storefront currently
/// publishes. Served by the API (rather than a checked-in static file) so the product list can
/// never go stale against a live catalogue of thousands of SKUs.
pub async fn sitemap(
    State(state): State<AppState>,
) -> Result<(StatusCode, HeaderMap, String), StatusCode> {
    let origin = std::env::var("PUBLIC_SITE_ORIGIN")
        .unwrap_or_else(|_| "https://ekowayhardware.com".to_string());
    let trimmed_origin = origin.trim_end_matches('/');

    let product_ids = if state.public_storefront_enabled {
        service::fetch_published_product_ids(&state.pool)
            .await
            .map_err(|error| {
                tracing::error!(%error, "sitemap query failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?
    } else {
        Vec::new()
    };

    let mut xml = String::with_capacity(512 + product_ids.len() * 110);
    xml.push_str(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for (path, priority) in [
        ("/", "1.0"),
        ("/shop", "0.9"),
        ("/contact", "0.7"),
        ("/delivery", "0.6"),
        ("/returns", "0.5"),
        ("/terms", "0.3"),
        ("/privacy", "0.3"),
    ] {
        if path == "/shop" && !state.public_storefront_enabled {
            continue;
        }
        let _ = writeln!(
            xml,
            "  <url><loc>{trimmed_origin}{path}</loc><priority>{priority}</priority></url>"
        );
    }
    for id in product_ids {
        let _ = writeln!(
            xml,
            "  <url><loc>{trimmed_origin}/shop/products/{id}</loc><priority>0.7</priority></url>"
        );
    }
    xml.push_str("</urlset>\n");

    let mut headers = HeaderMap::new();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/xml; charset=utf-8"),
    );
    headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300, stale-while-revalidate=600"),
    );
    Ok((StatusCode::OK, headers, xml))
}
