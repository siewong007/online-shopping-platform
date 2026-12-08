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

fn sanitize_query_for_privacy(mut query: StorefrontQuery, public_prices: bool) -> StorefrontQuery {
    if !public_prices {
        query.min_price_cents = None;
        query.max_price_cents = None;
        if matches!(
            query.sort.as_deref(),
            Some("price_asc") | Some("price_desc")
        ) {
            query.sort = Some("featured".to_string());
        }
    }
    query
}

fn redact_storefront_payload(
    mut payload: StorefrontPayload,
    public_prices: bool,
    public_images: bool,
) -> StorefrontPayload {
    for product in &mut payload.products {
        if !public_prices {
            product.price_cents = 0;
        }
        if !public_images {
            product.image_url.clear();
        }
    }
    payload
}

pub async fn storefront(
    State(state): State<AppState>,
    Query(query): Query<StorefrontQuery>,
) -> Result<Json<StorefrontPayload>, StatusCode> {
    if !state.public_storefront_enabled {
        return Err(StatusCode::NOT_FOUND);
    }
    let safe_query = sanitize_query_for_privacy(query, state.public_prices_enabled);
    service::fetch_storefront(&state.pool, &safe_query)
        .await
        .map(|payload| {
            Json(redact_storefront_payload(
                payload,
                state.public_prices_enabled,
                state.public_product_images_enabled,
            ))
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Product;

    fn sample_payload() -> StorefrontPayload {
        StorefrontPayload {
            categories: vec![],
            products: vec![Product {
                id: 1,
                name: "Hammer Drill".to_string(),
                category_slug: "tools".to_string(),
                price_cents: 24900,
                badge: String::new(),
                description: String::new(),
                tone: String::new(),
                featured: true,
                stock_quantity: 5,
                low_stock_threshold: 1,
                image_url: "/product-images/drill.webp".to_string(),
                avg_rating: None,
                review_count: 0,
            }],
            total_products: 1,
            category_counts: vec![],
            promotions: vec![],
            services: vec![],
            pro_stats: vec![],
        }
    }

    #[test]
    fn price_and_image_hidden_mode_neutralizes_query_and_redacts_fields() {
        let q = StorefrontQuery {
            q: Some("drill".to_string()),
            category: None,
            categories: None,
            min_price_cents: Some(1000),
            max_price_cents: Some(5000),
            sort: Some("price_asc".to_string()),
            limit: None,
            offset: None,
            in_stock_only: None,
            on_sale_only: None,
        };
        let sanitized = sanitize_query_for_privacy(q, false);
        assert!(sanitized.min_price_cents.is_none());
        assert!(sanitized.max_price_cents.is_none());
        assert_eq!(sanitized.sort.as_deref(), Some("featured"));

        let redacted = redact_storefront_payload(sample_payload(), false, false);
        assert_eq!(redacted.products[0].price_cents, 0);
        assert_eq!(redacted.products[0].image_url, "");

        let shown = redact_storefront_payload(sample_payload(), true, true);
        assert_eq!(shown.products[0].price_cents, 24900);
        assert_eq!(shown.products[0].image_url, "/product-images/drill.webp");
    }
}
