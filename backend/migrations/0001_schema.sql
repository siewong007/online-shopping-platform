-- Consolidated baseline database schema for Ekoway Hardware (永光五金).
-- Pure DDL only: reference and initial data live in `backend/db/seed.sql`.
-- Future schema changes must be added incrementally as `0002_<description>.sql`, `0003_...`.

-- ============================================================================
-- 1. Extensions
-- ============================================================================

CREATE EXTENSION IF NOT EXISTS pg_trgm WITH SCHEMA public;

-- ============================================================================
-- 2. RBAC, Admin Auth & Security Throttles
-- ============================================================================

CREATE TABLE roles (
    id              SERIAL PRIMARY KEY,
    name            TEXT NOT NULL UNIQUE,
    description     TEXT NOT NULL DEFAULT '',
    is_super_admin  BOOLEAN NOT NULL DEFAULT FALSE,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE permission_pages (
    id          SERIAL PRIMARY KEY,
    slug        TEXT NOT NULL UNIQUE,
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    sort_order  INTEGER NOT NULL
);

CREATE TABLE role_page_permissions (
    role_id     INTEGER NOT NULL REFERENCES roles(id) ON DELETE CASCADE,
    page_id     INTEGER NOT NULL REFERENCES permission_pages(id) ON DELETE CASCADE,
    can_create  BOOLEAN NOT NULL DEFAULT FALSE,
    can_read    BOOLEAN NOT NULL DEFAULT FALSE,
    can_update  BOOLEAN NOT NULL DEFAULT FALSE,
    can_delete  BOOLEAN NOT NULL DEFAULT FALSE,
    PRIMARY KEY (role_id, page_id)
);

CREATE TABLE admin_users (
    id            SERIAL PRIMARY KEY,
    username      TEXT NOT NULL,
    display_name  TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    role_id       INTEGER NOT NULL REFERENCES roles(id) ON DELETE RESTRICT,
    is_active     BOOLEAN NOT NULL DEFAULT TRUE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE admin_sessions (
    id              SERIAL PRIMARY KEY,
    token           TEXT NOT NULL UNIQUE,
    admin_user_id   INTEGER NOT NULL REFERENCES admin_users(id) ON DELETE CASCADE,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at      TIMESTAMPTZ NOT NULL,
    mfa_verified_at TIMESTAMPTZ,
    last_seen_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE admin_mfa_factors (
    admin_user_id      INTEGER PRIMARY KEY REFERENCES admin_users(id) ON DELETE CASCADE,
    secret_ciphertext  BYTEA NOT NULL,
    nonce              BYTEA NOT NULL,
    key_version        SMALLINT NOT NULL DEFAULT 1,
    last_accepted_step BIGINT,
    enrolled_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    disabled_at        TIMESTAMPTZ
);

CREATE TABLE admin_mfa_recovery_codes (
    id            SERIAL PRIMARY KEY,
    admin_user_id INTEGER NOT NULL REFERENCES admin_users(id) ON DELETE CASCADE,
    code_hash     TEXT NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    used_at       TIMESTAMPTZ
);

CREATE TABLE admin_mfa_challenges (
    id                UUID PRIMARY KEY,
    admin_user_id     INTEGER NOT NULL REFERENCES admin_users(id) ON DELETE CASCADE,
    token_hash        TEXT NOT NULL,
    purpose           TEXT NOT NULL CHECK (purpose IN ('enrollment', 'login', 'disable')),
    secret_ciphertext BYTEA,
    nonce             BYTEA,
    attempts          SMALLINT NOT NULL DEFAULT 0 CHECK (attempts >= 0 AND attempts <= 5),
    expires_at        TIMESTAMPTZ NOT NULL,
    consumed_at       TIMESTAMPTZ,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE admin_login_failures (
    id           BIGSERIAL PRIMARY KEY,
    username     TEXT NOT NULL,
    source_ip    TEXT NOT NULL DEFAULT '',
    attempted_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- ============================================================================
-- 3. Catalog, Storefront Merchandising & Suppliers
-- ============================================================================

CREATE TABLE categories (
    slug       TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    teaser     TEXT NOT NULL,
    sort_order INTEGER NOT NULL
);

CREATE TABLE products (
    id                  SERIAL PRIMARY KEY,
    name                TEXT NOT NULL,
    category_slug       TEXT NOT NULL REFERENCES categories(slug),
    price_cents         INTEGER NOT NULL,
    badge               TEXT NOT NULL,
    description         TEXT NOT NULL,
    tone                TEXT NOT NULL,
    featured            BOOLEAN NOT NULL DEFAULT TRUE,
    sort_order          INTEGER NOT NULL,
    stock_quantity      INTEGER NOT NULL DEFAULT 0,
    low_stock_threshold INTEGER NOT NULL DEFAULT 10,
    image_url           TEXT NOT NULL DEFAULT '',
    shipping_class      TEXT NOT NULL DEFAULT 'parcel'
        CHECK (shipping_class IN ('parcel', 'bulky', 'freight', 'pickup_only')),
    source_item_code    TEXT NOT NULL DEFAULT '',
    source_uom          TEXT NOT NULL DEFAULT '',
    imported_at         TIMESTAMPTZ,
    CONSTRAINT products_low_stock_threshold_nonneg CHECK (low_stock_threshold >= 0),
    CONSTRAINT products_price_cents_nonneg CHECK (price_cents >= 0),
    CONSTRAINT products_stock_quantity_nonneg CHECK (stock_quantity >= 0)
);

CREATE TABLE product_image_metadata (
    product_id       INTEGER PRIMARY KEY REFERENCES products(id) ON DELETE CASCADE,
    source_owner     TEXT NOT NULL,
    source_page_url  TEXT NOT NULL DEFAULT '',
    rights_status    TEXT NOT NULL
        CHECK (rights_status IN ('owned', 'supplier-approved', 'manufacturer-approved')),
    match_confidence TEXT NOT NULL CHECK (match_confidence IN ('A', 'B')),
    review_status    TEXT NOT NULL DEFAULT 'approved' CHECK (review_status = 'approved'),
    updated_by       TEXT NOT NULL,
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE product_image_history (
    id                 BIGSERIAL PRIMARY KEY,
    product_id         INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    previous_image_url TEXT NOT NULL,
    new_image_url      TEXT NOT NULL,
    source_owner       TEXT NOT NULL,
    source_page_url    TEXT NOT NULL DEFAULT '',
    rights_status      TEXT NOT NULL,
    match_confidence   TEXT NOT NULL,
    changed_by         TEXT NOT NULL,
    changed_at         TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE supplier_info (
    id    SERIAL PRIMARY KEY,
    name  TEXT NOT NULL,
    email TEXT NOT NULL,
    phone TEXT
);

CREATE TABLE product_supplier (
    product_id  INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    supplier_id INTEGER NOT NULL REFERENCES supplier_info(id) ON DELETE CASCADE,
    PRIMARY KEY (product_id, supplier_id)
);

CREATE TABLE services (
    id          SERIAL PRIMARY KEY,
    name        TEXT NOT NULL,
    description TEXT NOT NULL,
    sort_order  INTEGER NOT NULL
);

CREATE TABLE pro_stats (
    id         SERIAL PRIMARY KEY,
    label      TEXT NOT NULL,
    value      TEXT NOT NULL,
    sort_order INTEGER NOT NULL
);

CREATE TABLE admin_metrics (
    id         SERIAL PRIMARY KEY,
    label      TEXT NOT NULL,
    value      TEXT NOT NULL,
    detail     TEXT NOT NULL,
    sort_order INTEGER NOT NULL
);

CREATE TABLE inventory_items (
    id          SERIAL PRIMARY KEY,
    department  TEXT NOT NULL,
    on_hand     TEXT NOT NULL,
    lead_region TEXT NOT NULL,
    status      TEXT NOT NULL,
    note        TEXT NOT NULL,
    sort_order  INTEGER NOT NULL
);

CREATE TABLE fulfillment_items (
    id         SERIAL PRIMARY KEY,
    stage      TEXT NOT NULL,
    title      TEXT NOT NULL,
    detail     TEXT NOT NULL,
    sort_order INTEGER NOT NULL
);

CREATE TABLE campaign_options (
    id          SERIAL PRIMARY KEY,
    name        TEXT NOT NULL,
    description TEXT NOT NULL,
    sort_order  INTEGER NOT NULL
);

CREATE TABLE activity_items (
    id          SERIAL PRIMARY KEY,
    happened_at TEXT NOT NULL,
    detail      TEXT NOT NULL,
    sort_order  INTEGER NOT NULL
);

-- ============================================================================
-- 4. Customers, Accounts, MFA, Sessions & Membership
-- ============================================================================

CREATE TABLE customer_accounts (
    id            SERIAL PRIMARY KEY,
    email         TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    display_name  TEXT NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE customer_sessions (
    id                  SERIAL PRIMARY KEY,
    token               TEXT NOT NULL UNIQUE,
    customer_account_id INTEGER NOT NULL REFERENCES customer_accounts(id) ON DELETE CASCADE,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at          TIMESTAMPTZ NOT NULL,
    user_agent          TEXT,
    last_seen_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    mfa_verified_at     TIMESTAMPTZ
);

CREATE TABLE customer_mfa_factors (
    customer_account_id INTEGER PRIMARY KEY REFERENCES customer_accounts(id) ON DELETE CASCADE,
    secret_ciphertext   BYTEA NOT NULL,
    nonce               BYTEA NOT NULL,
    key_version         SMALLINT NOT NULL DEFAULT 1,
    last_accepted_step  BIGINT,
    enrolled_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    disabled_at         TIMESTAMPTZ
);

CREATE TABLE customer_mfa_recovery_codes (
    id                  SERIAL PRIMARY KEY,
    customer_account_id INTEGER NOT NULL REFERENCES customer_accounts(id) ON DELETE CASCADE,
    code_hash           TEXT NOT NULL,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    used_at             TIMESTAMPTZ
);

CREATE TABLE customer_mfa_challenges (
    id                  UUID PRIMARY KEY,
    customer_account_id INTEGER NOT NULL REFERENCES customer_accounts(id) ON DELETE CASCADE,
    token_hash          TEXT NOT NULL,
    purpose             TEXT NOT NULL CHECK (purpose IN ('enrollment', 'login', 'disable')),
    secret_ciphertext   BYTEA,
    nonce               BYTEA,
    attempts            SMALLINT NOT NULL DEFAULT 0 CHECK (attempts >= 0 AND attempts <= 5),
    expires_at          TIMESTAMPTZ NOT NULL,
    consumed_at         TIMESTAMPTZ,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE customer_password_reset_tokens (
    id                  SERIAL PRIMARY KEY,
    customer_account_id INTEGER NOT NULL REFERENCES customer_accounts(id) ON DELETE CASCADE,
    token_hash          TEXT NOT NULL UNIQUE,
    expires_at          TIMESTAMPTZ NOT NULL,
    used_at             TIMESTAMPTZ,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE customer_auth_throttles (
    id          BIGSERIAL PRIMARY KEY,
    bucket_key  TEXT NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE customer_portal_profiles (
    id                      SERIAL PRIMARY KEY,
    customer_name           TEXT NOT NULL,
    customer_email          TEXT NOT NULL UNIQUE,
    membership_tier         TEXT NOT NULL DEFAULT 'Bronze',
    points_balance          BIGINT NOT NULL DEFAULT 0 CHECK (points_balance >= 0),
    lifetime_purchase_cents BIGINT NOT NULL DEFAULT 0 CHECK (lifetime_purchase_cents >= 0),
    total_orders            INTEGER NOT NULL DEFAULT 0 CHECK (total_orders >= 0),
    last_purchase_at        TIMESTAMPTZ,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    customer_account_id     INTEGER REFERENCES customer_accounts(id) ON DELETE SET NULL
);

CREATE TABLE portal_lookup_attempts (
    id           BIGSERIAL PRIMARY KEY,
    email        TEXT NOT NULL,
    source_ip    TEXT NOT NULL DEFAULT '',
    attempted_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE membership_tiers (
    id                          SERIAL PRIMARY KEY,
    name                        TEXT NOT NULL UNIQUE,
    rank                        INTEGER NOT NULL UNIQUE,
    min_lifetime_purchase_cents INTEGER NOT NULL DEFAULT 0
        CHECK (min_lifetime_purchase_cents >= 0),
    points_multiplier           NUMERIC(4, 2) NOT NULL DEFAULT 1.00
        CHECK (points_multiplier > 0),
    created_at                  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at                  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE membership_benefits (
    id          SERIAL PRIMARY KEY,
    tier_id     INTEGER NOT NULL REFERENCES membership_tiers(id) ON DELETE CASCADE,
    title       TEXT NOT NULL,
    description TEXT,
    sort_order  INTEGER NOT NULL DEFAULT 0
);

-- ============================================================================
-- 5. Offers (Promotions & Vouchers) and Shipping
-- ============================================================================

CREATE TABLE promotions (
    id                     SERIAL PRIMARY KEY,
    label                  TEXT NOT NULL,
    title                  TEXT NOT NULL,
    description            TEXT NOT NULL,
    sort_order             INTEGER NOT NULL,
    discount_type          TEXT CHECK (discount_type IS NULL OR discount_type IN ('fixed_cents', 'percent_bps')),
    discount_value         INTEGER,
    minimum_subtotal_cents INTEGER NOT NULL DEFAULT 0 CHECK (minimum_subtotal_cents >= 0),
    starts_at              TIMESTAMPTZ,
    ends_at                TIMESTAMPTZ,
    is_active              BOOLEAN NOT NULL DEFAULT TRUE,
    is_stackable           BOOLEAN NOT NULL DEFAULT FALSE,
    max_redemptions        INTEGER CHECK (max_redemptions IS NULL OR max_redemptions > 0),
    redemption_count       INTEGER NOT NULL DEFAULT 0 CHECK (redemption_count >= 0),
    created_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT promotions_active_window_check
        CHECK (starts_at IS NULL OR ends_at IS NULL OR ends_at >= starts_at),
    CONSTRAINT promotions_discount_value_pair_check
        CHECK ((discount_type IS NULL) = (discount_value IS NULL)),
    CONSTRAINT promotions_discount_value_positive_check
        CHECK (discount_type IS NULL OR discount_value > 0),
    CONSTRAINT promotions_percent_bps_check
        CHECK (discount_type IS DISTINCT FROM 'percent_bps' OR discount_value <= 10000)
);

CREATE TABLE vouchers (
    id                     SERIAL PRIMARY KEY,
    code                   TEXT NOT NULL,
    title                  TEXT NOT NULL,
    description            TEXT NOT NULL,
    discount_type          TEXT NOT NULL CHECK (discount_type IN ('fixed_cents', 'percent_bps')),
    discount_value         INTEGER NOT NULL,
    minimum_subtotal_cents INTEGER NOT NULL DEFAULT 0 CHECK (minimum_subtotal_cents >= 0),
    starts_at              TIMESTAMPTZ,
    ends_at                TIMESTAMPTZ,
    is_active              BOOLEAN NOT NULL DEFAULT TRUE,
    is_stackable           BOOLEAN NOT NULL DEFAULT FALSE,
    max_redemptions        INTEGER CHECK (max_redemptions IS NULL OR max_redemptions > 0),
    redemption_count       INTEGER NOT NULL DEFAULT 0 CHECK (redemption_count >= 0),
    is_public              BOOLEAN NOT NULL DEFAULT FALSE,
    created_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT vouchers_active_window_check
        CHECK (starts_at IS NULL OR ends_at IS NULL OR ends_at >= starts_at),
    CONSTRAINT vouchers_discount_value_positive_check CHECK (discount_value > 0),
    CONSTRAINT vouchers_percent_bps_check
        CHECK (discount_type <> 'percent_bps' OR discount_value <= 10000)
);

CREATE TABLE shipping_services (
    id                SERIAL PRIMARY KEY,
    code              TEXT NOT NULL UNIQUE,
    name              TEXT NOT NULL,
    carrier           TEXT NOT NULL,
    min_delivery_days INTEGER NOT NULL CHECK (min_delivery_days >= 0),
    max_delivery_days INTEGER NOT NULL,
    is_active         BOOLEAN NOT NULL DEFAULT TRUE,
    sort_order        INTEGER NOT NULL,
    CONSTRAINT shipping_services_check CHECK (max_delivery_days >= min_delivery_days)
);

CREATE TABLE shipping_service_rates (
    service_id     INTEGER NOT NULL REFERENCES shipping_services(id) ON DELETE CASCADE,
    shipping_class TEXT NOT NULL CHECK (shipping_class IN ('parcel', 'bulky', 'freight')),
    base_cents     INTEGER NOT NULL CHECK (base_cents >= 0),
    per_item_cents INTEGER NOT NULL CHECK (per_item_cents >= 0),
    PRIMARY KEY (service_id, shipping_class)
);

-- ============================================================================
-- 6. Orders, Reviews, Fulfillment & Shipments
-- ============================================================================

CREATE TABLE orders (
    id                          SERIAL PRIMARY KEY,
    customer_name               TEXT NOT NULL,
    customer_email              TEXT NOT NULL,
    subtotal_cents              INTEGER NOT NULL,
    created_at                  TIMESTAMPTZ NOT NULL DEFAULT now(),
    fulfillment_status          TEXT NOT NULL DEFAULT 'received',
    fulfillment_method          TEXT NOT NULL DEFAULT 'pickup',
    customer_account_id         INTEGER REFERENCES customer_accounts(id) ON DELETE SET NULL,
    stock_released_at           TIMESTAMPTZ,
    customer_phone              TEXT NOT NULL DEFAULT '',
    stock_reacquired_at         TIMESTAMPTZ,
    loyalty_awarded_at          TIMESTAMPTZ,
    offers_released_at          TIMESTAMPTZ,
    loyalty_points_awarded      INTEGER NOT NULL DEFAULT 0,
    loyalty_spend_awarded_cents INTEGER NOT NULL DEFAULT 0,
    loyalty_email               TEXT,
    CONSTRAINT orders_subtotal_cents_nonneg CHECK (subtotal_cents >= 0)
);

CREATE TABLE order_items (
    id               SERIAL PRIMARY KEY,
    order_id         INTEGER NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    product_id       INTEGER NOT NULL REFERENCES products(id),
    product_name     TEXT NOT NULL,
    unit_price_cents INTEGER NOT NULL,
    quantity         INTEGER NOT NULL CHECK (quantity > 0),
    CONSTRAINT order_items_unit_price_nonneg CHECK (unit_price_cents >= 0)
);

CREATE TABLE order_fulfillment_history (
    id          SERIAL PRIMARY KEY,
    order_id    INTEGER NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    from_status TEXT,
    to_status   TEXT NOT NULL,
    note        TEXT NOT NULL DEFAULT '',
    changed_by  TEXT NOT NULL DEFAULT '',
    happened_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE order_offer_redemptions (
    id                      SERIAL PRIMARY KEY,
    order_id                INTEGER NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    promotion_id            INTEGER REFERENCES promotions(id) ON DELETE SET NULL,
    voucher_id              INTEGER REFERENCES vouchers(id) ON DELETE SET NULL,
    discount_snapshot_cents INTEGER NOT NULL CHECK (discount_snapshot_cents >= 0),
    label_snapshot          TEXT NOT NULL,
    code_snapshot           TEXT,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT order_offer_redemptions_at_most_one_source_check
        CHECK (NOT (promotion_id IS NOT NULL AND voucher_id IS NOT NULL))
);

CREATE TABLE order_shipping_addresses (
    order_id       INTEGER PRIMARY KEY REFERENCES orders(id) ON DELETE CASCADE,
    recipient_name TEXT NOT NULL,
    phone          TEXT NOT NULL,
    address_line1  TEXT NOT NULL,
    address_line2  TEXT NOT NULL DEFAULT '',
    city           TEXT NOT NULL,
    state          TEXT NOT NULL,
    postal_code    TEXT NOT NULL,
    country_code   TEXT NOT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE shipments (
    id                    SERIAL PRIMARY KEY,
    order_id              INTEGER NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    shipping_service_code TEXT NOT NULL,
    shipping_service_name TEXT NOT NULL,
    carrier               TEXT NOT NULL,
    shipping_cents        INTEGER NOT NULL CHECK (shipping_cents >= 0),
    status                TEXT NOT NULL DEFAULT 'pending' CHECK (
        status IN (
            'pending',
            'label_created',
            'in_transit',
            'out_for_delivery',
            'delivered',
            'exception',
            'canceled'
        )
    ),
    tracking_number       TEXT NOT NULL DEFAULT '',
    tracking_url          TEXT NOT NULL DEFAULT '',
    estimated_delivery_at TIMESTAMPTZ,
    shipped_at            TIMESTAMPTZ,
    delivered_at          TIMESTAMPTZ,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE shipment_events (
    id          SERIAL PRIMARY KEY,
    shipment_id INTEGER NOT NULL REFERENCES shipments(id) ON DELETE CASCADE,
    status      TEXT NOT NULL,
    detail      TEXT NOT NULL DEFAULT '',
    happened_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE product_reviews (
    id                  SERIAL PRIMARY KEY,
    product_id          INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    customer_account_id INTEGER NOT NULL REFERENCES customer_accounts(id) ON DELETE CASCADE,
    order_id            INTEGER REFERENCES orders(id) ON DELETE SET NULL,
    rating              SMALLINT NOT NULL CHECK (rating >= 1 AND rating <= 5),
    body                TEXT NOT NULL,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (product_id, customer_account_id)
);

-- ============================================================================
-- 7. Sales, Payments, Refunds, Activation & Invoices
-- ============================================================================

CREATE TABLE order_sales_meta (
    order_id              INTEGER PRIMARY KEY REFERENCES orders(id) ON DELETE CASCADE,
    status                TEXT NOT NULL DEFAULT 'confirmed',
    payment_status        TEXT NOT NULL DEFAULT 'unpaid',
    channel               TEXT NOT NULL DEFAULT 'web',
    sales_rep             TEXT NOT NULL DEFAULT '',
    discount_cents        INTEGER NOT NULL DEFAULT 0,
    tax_cents             INTEGER NOT NULL DEFAULT 0,
    total_cents           INTEGER NOT NULL DEFAULT 0,
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    manual_discount_cents INTEGER NOT NULL DEFAULT 0 CHECK (manual_discount_cents >= 0),
    shipping_cents        INTEGER NOT NULL DEFAULT 0,
    tax_rate_bps          INTEGER,
    CONSTRAINT order_sales_meta_amounts_nonneg
        CHECK (discount_cents >= 0 AND tax_cents >= 0 AND shipping_cents >= 0 AND total_cents >= 0)
);

CREATE TABLE sales_status_history (
    id          SERIAL PRIMARY KEY,
    order_id    INTEGER NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    from_status TEXT,
    to_status   TEXT NOT NULL,
    changed_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    note        TEXT NOT NULL DEFAULT ''
);

CREATE TABLE payments (
    id                    SERIAL PRIMARY KEY,
    order_id              INTEGER NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    idempotency_key       TEXT NOT NULL UNIQUE,
    amount_cents          INTEGER NOT NULL CHECK (amount_cents > 0),
    method                TEXT NOT NULL,
    status                TEXT NOT NULL
        CHECK (status IN ('Pending', 'Captured', 'Refunded', 'Failed', 'Void')),
    reference             TEXT NOT NULL DEFAULT '',
    notes                 TEXT NOT NULL DEFAULT '',
    processed_at          TIMESTAMPTZ,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    provider              TEXT NOT NULL DEFAULT 'manual',
    provider_order_id     TEXT NOT NULL DEFAULT '',
    provider_request_id   TEXT NOT NULL DEFAULT '',
    provider_payment_id   TEXT NOT NULL DEFAULT '',
    currency              TEXT NOT NULL DEFAULT 'MYR',
    amount_refunded_cents INTEGER NOT NULL DEFAULT 0,
    CONSTRAINT payments_check
        CHECK (amount_refunded_cents >= 0 AND amount_refunded_cents <= amount_cents)
);

CREATE TABLE payment_gateway_events (
    id                  BIGSERIAL PRIMARY KEY,
    payment_id          INTEGER NOT NULL REFERENCES payments(id) ON DELETE CASCADE,
    provider            TEXT NOT NULL,
    event_key           TEXT NOT NULL,
    provider_request_id TEXT NOT NULL,
    provider_payment_id TEXT NOT NULL DEFAULT '',
    event_status        TEXT NOT NULL,
    payload_sha256      TEXT NOT NULL,
    outcome             TEXT NOT NULL,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (provider, event_key)
);

CREATE TABLE payment_refunds (
    id                 BIGSERIAL PRIMARY KEY,
    payment_id         INTEGER NOT NULL REFERENCES payments(id) ON DELETE CASCADE,
    provider           TEXT NOT NULL,
    idempotency_key    TEXT NOT NULL,
    provider_refund_id TEXT NOT NULL DEFAULT '',
    amount_cents       INTEGER NOT NULL CHECK (amount_cents > 0),
    currency           TEXT NOT NULL,
    status             TEXT NOT NULL
        CHECK (status IN ('Pending', 'Succeeded', 'Failed', 'Unknown')),
    failure_reason     TEXT NOT NULL DEFAULT '',
    requested_by       TEXT NOT NULL,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (provider, idempotency_key)
);

CREATE TABLE payment_stock_exceptions (
    id          BIGSERIAL PRIMARY KEY,
    order_id    INTEGER NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    payment_id  INTEGER NOT NULL REFERENCES payments(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,
    details     TEXT NOT NULL,
    resolved_at TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (payment_id, kind)
);

CREATE TABLE payment_activation_grants (
    id           BIGSERIAL PRIMARY KEY,
    token_sha256 TEXT NOT NULL UNIQUE,
    label        TEXT NOT NULL DEFAULT '',
    issued_by    TEXT NOT NULL,
    expires_at   TIMESTAMPTZ NOT NULL,
    consumed_at  TIMESTAMPTZ,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE invoices (
    id                              SERIAL PRIMARY KEY,
    invoice_number                  TEXT NOT NULL UNIQUE,
    order_id                        INTEGER NOT NULL REFERENCES orders(id),
    billing_name                    TEXT NOT NULL,
    billing_email                   TEXT NOT NULL,
    billing_address                 TEXT NOT NULL DEFAULT '',
    subtotal_cents                  INTEGER NOT NULL,
    discount_cents                  INTEGER NOT NULL DEFAULT 0,
    tax_cents                       INTEGER NOT NULL DEFAULT 0,
    total_cents                     INTEGER NOT NULL,
    issued_at                       TIMESTAMPTZ NOT NULL DEFAULT now(),
    due_at                          TIMESTAMPTZ NOT NULL,
    voided_at                       TIMESTAMPTZ,
    created_at                      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at                      TIMESTAMPTZ NOT NULL DEFAULT now(),
    buyer_tin                       TEXT,
    buyer_registration_number       TEXT,
    buyer_sst_registration_number   TEXT,
    exported_to_autocount_at        TIMESTAMPTZ,
    shipping_cents                  INTEGER NOT NULL DEFAULT 0,
    CONSTRAINT invoices_amounts_nonneg
        CHECK (subtotal_cents >= 0 AND discount_cents >= 0 AND tax_cents >= 0 AND shipping_cents >= 0 AND total_cents >= 0)
);

CREATE TABLE invoice_line_items (
    id               SERIAL PRIMARY KEY,
    invoice_id       INTEGER NOT NULL REFERENCES invoices(id) ON DELETE CASCADE,
    product_id       INTEGER NOT NULL,
    product_name     TEXT NOT NULL,
    unit_price_cents INTEGER NOT NULL,
    quantity         INTEGER NOT NULL CHECK (quantity > 0),
    tax_code         TEXT,
    tax_rate_bps     INTEGER,
    tax_cents        INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE invoice_payments (
    id           SERIAL PRIMARY KEY,
    invoice_id   INTEGER NOT NULL REFERENCES invoices(id) ON DELETE CASCADE,
    amount_cents INTEGER NOT NULL CHECK (amount_cents > 0),
    method       TEXT NOT NULL DEFAULT 'other',
    paid_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    note         TEXT NOT NULL DEFAULT '',
    payment_id   INTEGER REFERENCES payments(id) ON DELETE CASCADE
);

-- ============================================================================
-- 8. Support Chat, System Settings, Outbox & Audit Log
-- ============================================================================

CREATE TABLE support_conversations (
    id                     SERIAL PRIMARY KEY,
    guest_name             TEXT NOT NULL,
    guest_email            TEXT NOT NULL,
    customer_account_id    INTEGER REFERENCES customer_accounts(id) ON DELETE SET NULL,
    assigned_admin_user_id INTEGER REFERENCES admin_users(id) ON DELETE SET NULL,
    status                 TEXT NOT NULL DEFAULT 'open'
        CHECK (status IN ('open', 'pending', 'closed')),
    created_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_message_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT support_conversations_guest_email_not_blank
        CHECK (char_length(TRIM(BOTH FROM guest_email)) > 0),
    CONSTRAINT support_conversations_guest_name_not_blank
        CHECK (char_length(TRIM(BOTH FROM guest_name)) > 0)
);

CREATE TABLE support_messages (
    id              SERIAL PRIMARY KEY,
    conversation_id INTEGER NOT NULL REFERENCES support_conversations(id) ON DELETE CASCADE,
    author_kind     TEXT NOT NULL CHECK (author_kind IN ('guest', 'admin')),
    admin_user_id   INTEGER REFERENCES admin_users(id) ON DELETE SET NULL,
    body            TEXT NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT support_messages_body_length_check
        CHECK (char_length(body) >= 1 AND char_length(body) <= 2000)
);

CREATE TABLE support_sessions (
    id              SERIAL PRIMARY KEY,
    token           TEXT NOT NULL UNIQUE,
    conversation_id INTEGER NOT NULL REFERENCES support_conversations(id) ON DELETE CASCADE,
    expires_at      TIMESTAMPTZ NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE system_settings (
    key         TEXT PRIMARY KEY,
    value       TEXT NOT NULL,
    value_type  TEXT NOT NULL,
    category    TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE email_outbox (
    id              BIGSERIAL PRIMARY KEY,
    recipient       TEXT NOT NULL,
    subject         TEXT NOT NULL,
    body            TEXT NOT NULL,
    status          TEXT NOT NULL DEFAULT 'queued',
    attempts        INTEGER NOT NULL DEFAULT 0,
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_error      TEXT NOT NULL DEFAULT '',
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    sent_at         TIMESTAMPTZ
);

CREATE TABLE audit_events (
    id          SERIAL PRIMARY KEY,
    actor       TEXT NOT NULL,
    action      TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id   TEXT NOT NULL DEFAULT '',
    detail      TEXT NOT NULL DEFAULT '',
    happened_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- ============================================================================
-- 9. Indexes (Unique, Partial, Covering, Trigram & Lookup)
-- ============================================================================

-- RBAC & Admin Auth
CREATE UNIQUE INDEX idx_roles_single_super_admin
    ON roles (is_super_admin) WHERE is_super_admin = TRUE;
CREATE UNIQUE INDEX idx_admin_users_username_ci
    ON admin_users (lower(username));
CREATE INDEX idx_admin_sessions_admin_user_id
    ON admin_sessions (admin_user_id);
CREATE INDEX idx_admin_sessions_expires_at
    ON admin_sessions (expires_at);
CREATE UNIQUE INDEX admin_mfa_recovery_codes_active_hash_idx
    ON admin_mfa_recovery_codes (admin_user_id, code_hash) WHERE used_at IS NULL;
CREATE INDEX admin_mfa_challenges_active_user_idx
    ON admin_mfa_challenges (admin_user_id, expires_at) WHERE consumed_at IS NULL;
CREATE INDEX idx_admin_mfa_challenges_expires_at
    ON admin_mfa_challenges (expires_at);
CREATE INDEX idx_admin_mfa_challenges_purpose_token
    ON admin_mfa_challenges (purpose, token_hash) WHERE consumed_at IS NULL;
CREATE INDEX idx_admin_login_failures_attempted_at
    ON admin_login_failures (attempted_at);
CREATE INDEX idx_admin_login_failures_ip_time
    ON admin_login_failures (source_ip, attempted_at);
CREATE INDEX idx_admin_login_failures_username_time
    ON admin_login_failures (username, attempted_at);

-- Catalog & Products
CREATE INDEX idx_products_low_stock
    ON products (id) WHERE stock_quantity <= low_stock_threshold;
CREATE INDEX idx_products_search_trgm
    ON products USING gin (name gin_trgm_ops, description gin_trgm_ops, badge gin_trgm_ops);
CREATE INDEX idx_products_storefront_category_featured
    ON products (category_slug, sort_order, id) WHERE featured = TRUE;
CREATE INDEX idx_products_storefront_category_instock
    ON products (category_slug, sort_order, id) WHERE featured = TRUE AND stock_quantity > 0;
CREATE INDEX idx_products_storefront_featured_sort
    ON products (sort_order, id) WHERE featured = TRUE;
CREATE INDEX idx_products_storefront_instock_sort
    ON products (sort_order, id) WHERE featured = TRUE AND stock_quantity > 0;
CREATE INDEX products_imported_at_idx
    ON products (imported_at) WHERE source_item_code <> '';
CREATE UNIQUE INDEX products_source_key_idx
    ON products (source_item_code, source_uom) WHERE source_item_code <> '';
CREATE INDEX product_image_history_product_idx
    ON product_image_history (product_id, changed_at DESC);

-- Customers, MFA, Sessions & Membership
CREATE UNIQUE INDEX customer_accounts_email_lower_idx
    ON customer_accounts (lower(email));
CREATE INDEX customer_auth_throttles_bucket_idx
    ON customer_auth_throttles (bucket_key, recorded_at DESC);
CREATE INDEX idx_customer_auth_throttles_recorded_at
    ON customer_auth_throttles (recorded_at);
CREATE INDEX customer_sessions_customer_account_id_idx
    ON customer_sessions (customer_account_id);
CREATE INDEX customer_sessions_customer_account_last_seen_idx
    ON customer_sessions (customer_account_id, last_seen_at DESC);
CREATE INDEX customer_sessions_expires_at_idx
    ON customer_sessions (expires_at);
CREATE UNIQUE INDEX customer_mfa_recovery_codes_active_hash_idx
    ON customer_mfa_recovery_codes (customer_account_id, code_hash) WHERE used_at IS NULL;
CREATE INDEX customer_mfa_challenges_active_user_idx
    ON customer_mfa_challenges (customer_account_id, expires_at) WHERE consumed_at IS NULL;
CREATE INDEX customer_password_reset_tokens_account_idx
    ON customer_password_reset_tokens (customer_account_id);
CREATE UNIQUE INDEX customer_password_reset_tokens_active_uidx
    ON customer_password_reset_tokens (customer_account_id) WHERE used_at IS NULL;
CREATE INDEX idx_customer_password_reset_tokens_expires_at
    ON customer_password_reset_tokens (expires_at);
CREATE UNIQUE INDEX customer_portal_profiles_account_uidx
    ON customer_portal_profiles (customer_account_id) WHERE customer_account_id IS NOT NULL;
CREATE UNIQUE INDEX customer_portal_profiles_email_lower_uidx
    ON customer_portal_profiles (lower(customer_email));
CREATE INDEX idx_customer_portal_profiles_updated_at
    ON customer_portal_profiles (updated_at DESC);
CREATE INDEX idx_portal_lookup_attempts_attempted_at
    ON portal_lookup_attempts (attempted_at);
CREATE INDEX idx_portal_lookup_attempts_email_time
    ON portal_lookup_attempts (email, attempted_at);
CREATE INDEX idx_portal_lookup_attempts_ip_time
    ON portal_lookup_attempts (source_ip, attempted_at);
CREATE INDEX idx_membership_benefits_tier_id
    ON membership_benefits (tier_id);

-- Offers & Shipping
CREATE INDEX idx_promotions_active_window
    ON promotions (starts_at, ends_at) WHERE is_active;
CREATE INDEX idx_vouchers_active_window
    ON vouchers (starts_at, ends_at) WHERE is_active;
CREATE UNIQUE INDEX idx_vouchers_code_lower_unique
    ON vouchers (lower(code));

-- Orders, Reviews & Shipments
CREATE INDEX idx_orders_abandoned_received_sweep
    ON orders (created_at, id) WHERE stock_released_at IS NULL AND fulfillment_status = 'received';
CREATE INDEX idx_orders_created_at_id
    ON orders (created_at DESC, id DESC);
CREATE INDEX idx_orders_customer_account_created
    ON orders (customer_account_id, created_at DESC, id DESC) WHERE customer_account_id IS NOT NULL;
CREATE INDEX orders_customer_email_lower_idx
    ON orders (lower(customer_email));
CREATE INDEX idx_order_items_order_id
    ON order_items (order_id);
CREATE INDEX idx_order_items_product_id
    ON order_items (product_id);
CREATE INDEX idx_order_fulfillment_history_order_id
    ON order_fulfillment_history (order_id);
CREATE INDEX idx_order_offer_redemptions_order_id
    ON order_offer_redemptions (order_id);
CREATE UNIQUE INDEX idx_order_offer_redemptions_order_promotion_unique
    ON order_offer_redemptions (order_id, promotion_id) WHERE promotion_id IS NOT NULL;
CREATE UNIQUE INDEX idx_order_offer_redemptions_order_voucher_unique
    ON order_offer_redemptions (order_id, voucher_id) WHERE voucher_id IS NOT NULL;
CREATE INDEX idx_order_offer_redemptions_promotion_id
    ON order_offer_redemptions (promotion_id) WHERE promotion_id IS NOT NULL;
CREATE INDEX idx_order_offer_redemptions_voucher_id
    ON order_offer_redemptions (voucher_id) WHERE voucher_id IS NOT NULL;
CREATE INDEX shipments_order_id_idx
    ON shipments (order_id);
CREATE INDEX shipments_status_idx
    ON shipments (status, id DESC);
CREATE INDEX shipment_events_shipment_id_idx
    ON shipment_events (shipment_id, happened_at, id);
CREATE INDEX idx_product_reviews_product_created
    ON product_reviews (product_id, created_at DESC);

-- Sales, Payments & Invoices
CREATE INDEX idx_sales_status_history_order_id
    ON sales_status_history (order_id);
CREATE INDEX idx_payments_order_id
    ON payments (order_id);
CREATE INDEX idx_payments_status
    ON payments (status);
CREATE INDEX idx_payments_created_at_id
    ON payments (created_at DESC, id DESC);
CREATE UNIQUE INDEX idx_payments_provider_request_id
    ON payments (provider, provider_request_id) WHERE provider_request_id <> '';
CREATE INDEX idx_payments_captured_order_covering
    ON payments (order_id) INCLUDE (amount_cents, amount_refunded_cents) WHERE status = 'Captured';
CREATE INDEX idx_payments_settled_order_covering
    ON payments (order_id) INCLUDE (amount_cents, amount_refunded_cents) WHERE status IN ('Captured', 'Refunded');
CREATE INDEX idx_payment_gateway_events_payment
    ON payment_gateway_events (payment_id, created_at);
CREATE INDEX idx_payment_refunds_payment_status
    ON payment_refunds (payment_id, status);
CREATE UNIQUE INDEX idx_payment_refunds_provider_id
    ON payment_refunds (provider, provider_refund_id) WHERE provider_refund_id <> '';
CREATE INDEX idx_payment_activation_grants_expires_at
    ON payment_activation_grants (expires_at);
CREATE UNIQUE INDEX invoices_active_order_uidx
    ON invoices (order_id) WHERE voided_at IS NULL;
CREATE INDEX idx_invoices_exported_to_autocount_at
    ON invoices (exported_to_autocount_at);
CREATE INDEX idx_invoice_line_items_invoice_id
    ON invoice_line_items (invoice_id);
CREATE INDEX idx_invoice_payments_invoice_id
    ON invoice_payments (invoice_id);
CREATE UNIQUE INDEX idx_invoice_payments_invoice_payment
    ON invoice_payments (invoice_id, payment_id) WHERE payment_id IS NOT NULL;
CREATE INDEX idx_invoice_payments_payment_id
    ON invoice_payments (payment_id) WHERE payment_id IS NOT NULL;

-- Support, Outbox & Audit
CREATE INDEX idx_support_conversations_guest_email_created
    ON support_conversations (lower(guest_email), created_at);
CREATE INDEX idx_support_conversations_inbox
    ON support_conversations (last_message_at DESC, id DESC);
CREATE INDEX idx_support_conversations_status_inbox
    ON support_conversations (status, last_message_at DESC, id DESC);
CREATE INDEX idx_support_messages_conversation_id
    ON support_messages (conversation_id, id);
CREATE INDEX idx_support_sessions_conversation_id
    ON support_sessions (conversation_id);
CREATE INDEX idx_support_sessions_expires_at
    ON support_sessions (expires_at);
CREATE INDEX email_outbox_next_attempt_idx
    ON email_outbox (next_attempt_at) WHERE status <> 'sent';
CREATE INDEX idx_email_outbox_created_at
    ON email_outbox (created_at);
CREATE INDEX idx_email_outbox_pending_next_attempt
    ON email_outbox (next_attempt_at) WHERE status NOT IN ('sent', 'failed') AND attempts < 5;
CREATE INDEX audit_events_happened_at_idx
    ON audit_events (happened_at DESC);
