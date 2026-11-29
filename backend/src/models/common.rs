use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<i32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdminListQuery {
    pub limit: Option<i64>,
    pub before: Option<i32>,
    #[serde(default)]
    pub q: Option<String>,
}
