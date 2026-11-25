-- Append-only performance indexes and pg_trgm extension for hot storefront,
-- dashboard, checkout, payment, support, and background sweep queries.

CREATE EXTENSION IF NOT EXISTS pg_trgm;

-- Storefront catalogue & low-stock queries
CREATE INDEX IF NOT EXISTS idx_products_storefront_featured_sort
    ON products (sort_order, id)
    WHERE featured = TRUE;

CREATE INDEX IF NOT EXISTS idx_products_storefront_instock_sort
    ON products (sort_order, id)
    WHERE featured = TRUE AND stock_quantity > 0;

CREATE INDEX IF NOT EXISTS idx_products_storefront_category_instock
    ON products (category_slug, sort_order, id)
    WHERE featured = TRUE AND stock_quantity > 0;

CREATE INDEX IF NOT EXISTS idx_products_storefront_category_featured
    ON products (category_slug, sort_order, id)
    WHERE featured = TRUE;

CREATE INDEX IF NOT EXISTS idx_products_low_stock
    ON products (id)
    WHERE stock_quantity <= low_stock_threshold;

CREATE INDEX IF NOT EXISTS idx_products_search_trgm
    ON products USING gin (name gin_trgm_ops, description gin_trgm_ops, badge gin_trgm_ops);

-- Order offer redemptions lookups by order, promotion, or voucher
CREATE INDEX IF NOT EXISTS idx_order_offer_redemptions_order_id
    ON order_offer_redemptions (order_id);

CREATE INDEX IF NOT EXISTS idx_order_offer_redemptions_promotion_id
    ON order_offer_redemptions (promotion_id)
    WHERE promotion_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_order_offer_redemptions_voucher_id
    ON order_offer_redemptions (voucher_id)
    WHERE voucher_id IS NOT NULL;

-- Orders abandoned-stock sweep, dashboard date ranges, and customer history
CREATE INDEX IF NOT EXISTS idx_orders_abandoned_received_sweep
    ON orders (created_at, id)
    WHERE stock_released_at IS NULL AND fulfillment_status = 'received';

CREATE INDEX IF NOT EXISTS idx_orders_created_at_id
    ON orders (created_at DESC, id DESC);

CREATE INDEX IF NOT EXISTS idx_orders_customer_account_created
    ON orders (customer_account_id, created_at DESC, id DESC)
    WHERE customer_account_id IS NOT NULL;

-- Payments ledger listing and covering captured-refund aggregation
CREATE INDEX IF NOT EXISTS idx_payments_created_at_id
    ON payments (created_at DESC, id DESC);

CREATE INDEX IF NOT EXISTS idx_payments_captured_order_covering
    ON payments (order_id) INCLUDE (amount_cents, amount_refunded_cents)
    WHERE status = 'Captured';

-- Case-insensitive customer portal profile email lookup
CREATE INDEX IF NOT EXISTS idx_customer_portal_profiles_email_lower
    ON customer_portal_profiles (lower(customer_email));

-- Order line-item product reference check (e.g., product deletion guard)
CREATE INDEX IF NOT EXISTS idx_order_items_product_id
    ON order_items (product_id);

-- Invoice payment deletion / join by payment_id
CREATE INDEX IF NOT EXISTS idx_invoice_payments_payment_id
    ON invoice_payments (payment_id)
    WHERE payment_id IS NOT NULL;

-- Gateway refund lookup by payment and status
CREATE INDEX IF NOT EXISTS idx_payment_refunds_payment_status
    ON payment_refunds (payment_id, status);

-- Product review pagination sorted by newest
CREATE INDEX IF NOT EXISTS idx_product_reviews_product_created
    ON product_reviews (product_id, created_at DESC);

-- Admin MFA challenge active token lookup & expiration sweeps
CREATE INDEX IF NOT EXISTS idx_admin_mfa_challenges_purpose_token
    ON admin_mfa_challenges (purpose, token_hash)
    WHERE consumed_at IS NULL;

CREATE INDEX IF NOT EXISTS idx_admin_mfa_challenges_expires_at
    ON admin_mfa_challenges (expires_at);

-- Throttle, support, reset, and email outbox cleanup / queue indexes
CREATE INDEX IF NOT EXISTS idx_portal_lookup_attempts_attempted_at
    ON portal_lookup_attempts (attempted_at);

CREATE INDEX IF NOT EXISTS idx_admin_login_failures_attempted_at
    ON admin_login_failures (attempted_at);

CREATE INDEX IF NOT EXISTS idx_customer_auth_throttles_recorded_at
    ON customer_auth_throttles (recorded_at);

CREATE INDEX IF NOT EXISTS idx_customer_password_reset_tokens_expires_at
    ON customer_password_reset_tokens (expires_at);

CREATE INDEX IF NOT EXISTS idx_support_conversations_guest_email_created
    ON support_conversations (lower(guest_email), created_at);

CREATE INDEX IF NOT EXISTS idx_email_outbox_created_at
    ON email_outbox (created_at);

CREATE INDEX IF NOT EXISTS idx_email_outbox_pending_next_attempt
    ON email_outbox (next_attempt_at)
    WHERE status NOT IN ('sent', 'failed') AND attempts < 5;
