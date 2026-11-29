use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{Category, Product};

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Promotion {
    pub label: String,
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ServiceItem {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ProStat {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StorefrontPayload {
    pub categories: Vec<Category>,
    pub products: Vec<Product>,
    /// Total matching the current filters, not the length of `products` — the storefront
    /// pages through a catalogue far larger than one response.
    pub total_products: i64,
    pub category_counts: Vec<CategoryCount>,
    pub promotions: Vec<Promotion>,
    pub services: Vec<ServiceItem>,
    pub pro_stats: Vec<ProStat>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StorefrontQuery {
    pub q: Option<String>,
    pub category: Option<String>,
    pub categories: Option<String>,
    pub min_price_cents: Option<i32>,
    pub max_price_cents: Option<i32>,
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub in_stock_only: Option<bool>,
    pub on_sale_only: Option<bool>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct CategoryCount {
    pub category_slug: String,
    pub count: i64,
}
