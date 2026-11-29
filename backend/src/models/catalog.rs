use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Category {
    pub slug: String,
    pub name: String,
    pub teaser: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Product {
    pub id: i32,
    pub name: String,
    pub category_slug: String,
    pub price_cents: i32,
    pub badge: String,
    pub description: String,
    pub tone: String,
    pub featured: bool,
    pub stock_quantity: i32,
    pub low_stock_threshold: i32,
    pub image_url: String,
    pub avg_rating: Option<f64>,
    pub review_count: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateCategoryInput {
    pub slug: String,
    pub name: String,
    pub teaser: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateCategoryInput {
    pub name: String,
    pub teaser: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateProductInput {
    pub name: String,
    pub category_slug: String,
    pub price_cents: i32,
    pub badge: String,
    pub description: String,
    pub tone: String,
    pub featured: bool,
    pub stock_quantity: i32,
    pub low_stock_threshold: i32,
    pub image_url: Option<String>,
}

pub type UpdateProductInput = CreateProductInput;

#[derive(Debug, Clone, Serialize)]
pub struct AdminCatalogPayload {
    pub categories: Vec<Category>,
    pub products: Vec<Product>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateProductStockInput {
    pub stock_quantity: i32,
    pub low_stock_threshold: i32,
}

#[derive(Debug, Clone)]
pub struct CatalogueImportRow {
    pub item_code: String,
    pub name: String,
    pub category: String,
    pub uom: String,
    pub stock_quantity: i32,
    pub price_cents: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueImportReport {
    pub rows_read: usize,
    pub products_created: usize,
    pub products_updated: usize,
    pub categories_created: usize,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ProductImageManifestRow {
    pub item_code: String,
    pub uom: String,
    pub image_url: String,
    pub source_owner: String,
    pub source_page_url: String,
    pub rights_status: String,
    pub match_confidence: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProductImageImportQuery {
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProductImageImportReport {
    pub dry_run: bool,
    pub rows_read: usize,
    pub rows_pending: usize,
    pub approved_rows: usize,
    pub products_matched: usize,
    pub products_updated: usize,
    pub products_unchanged: usize,
    pub problems: Vec<String>,
}
