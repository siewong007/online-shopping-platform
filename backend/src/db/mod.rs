mod admin;
mod audit;
mod catalog;
mod catalogue_import;
mod customer_auth;
mod customer_portal;
mod dashboard;
mod email_outbox;
mod invoices;
mod membership;
mod mfa;
mod offers;
mod orders;
mod payment_activation;
mod payments;
mod permissions;
mod product_image_import;
mod reviews;
mod sales;
mod settings;
mod shipping;
mod storefront;
mod support;

pub use admin::*;
pub use audit::*;
pub use catalog::*;
pub use catalogue_import::*;
pub use customer_auth::*;
pub use customer_portal::*;
pub use dashboard::*;
pub use email_outbox::*;
pub use invoices::*;
pub use membership::*;
pub use mfa::*;
pub use offers::*;
pub use orders::*;
pub use payment_activation::*;
pub use payments::*;
pub use permissions::*;
pub use product_image_import::*;
pub use reviews::*;
pub use sales::*;
pub use settings::*;
pub(crate) use shipping::*;
pub use storefront::*;
pub use support::*;

pub(crate) fn ilike_pattern(raw: Option<&str>) -> Option<String> {
    let trimmed = raw.map(str::trim).filter(|text| !text.is_empty())?;
    let escaped = trimmed
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    Some(format!("%{escaped}%"))
}
