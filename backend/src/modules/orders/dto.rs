pub use crate::models::{
    AdminListQuery, CheckoutQuote, CheckoutQuoteInput, CreateOrderInput, CreateOrderReturnInput,
    InspectOrderReturnInput, UpdateOrderFulfillmentInput,
};

#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct OrderReturnListQuery {
    #[serde(default)]
    pub order_id: Option<i32>,
    #[serde(default)]
    pub status: Option<String>,
}
