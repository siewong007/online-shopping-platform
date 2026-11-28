-- Append-only schema, financial integrity, and constraint hardening.

-- 1. Allow re-issuing an active invoice after voiding a prior invoice on the same order.
DO $$
DECLARE
    constraint_name TEXT;
BEGIN
    FOR constraint_name IN
        SELECT conname
        FROM pg_constraint
        WHERE conrelid = 'invoices'::regclass
          AND contype = 'u'
          AND pg_get_constraintdef(oid) = 'UNIQUE (order_id)'
    LOOP
        EXECUTE format('ALTER TABLE invoices DROP CONSTRAINT %I', constraint_name);
    END LOOP;
END
$$;

CREATE UNIQUE INDEX IF NOT EXISTS invoices_active_order_uidx
    ON invoices (order_id)
    WHERE voided_at IS NULL;

-- 2. Never convert gateway-synced invoice_payments into manual payments if a payment row is deleted.
DO $$
DECLARE
    fk_name TEXT;
BEGIN
    SELECT conname
    INTO fk_name
    FROM pg_constraint
    WHERE conrelid = 'invoice_payments'::regclass
      AND contype = 'f'
      AND confrelid = 'payments'::regclass
    LIMIT 1;

    IF fk_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE invoice_payments DROP CONSTRAINT %I', fk_name);
    END IF;

    ALTER TABLE invoice_payments
        ADD CONSTRAINT invoice_payments_payment_id_fkey
        FOREIGN KEY (payment_id)
        REFERENCES payments(id)
        ON DELETE CASCADE;
END
$$;

-- 3. Widen cumulative loyalty counters to BIGINT to prevent 32-bit overflow on B2B accounts.
ALTER TABLE customer_portal_profiles
    ALTER COLUMN points_balance TYPE BIGINT,
    ALTER COLUMN lifetime_purchase_cents TYPE BIGINT;

-- 4. Enforce non-negative monetary constraints and safe account deletion behavior.
UPDATE products
SET price_cents = 0
WHERE price_cents < 0;

UPDATE orders
SET subtotal_cents = 0
WHERE subtotal_cents < 0;

UPDATE order_items
SET unit_price_cents = 0
WHERE unit_price_cents < 0;

UPDATE order_sales_meta
SET discount_cents = GREATEST(discount_cents, 0),
    tax_cents = GREATEST(tax_cents, 0),
    shipping_cents = GREATEST(shipping_cents, 0),
    total_cents = GREATEST(total_cents, 0)
WHERE discount_cents < 0
   OR tax_cents < 0
   OR shipping_cents < 0
   OR total_cents < 0;

UPDATE invoices
SET subtotal_cents = GREATEST(subtotal_cents, 0),
    discount_cents = GREATEST(discount_cents, 0),
    tax_cents = GREATEST(tax_cents, 0),
    shipping_cents = GREATEST(shipping_cents, 0),
    total_cents = GREATEST(total_cents, 0)
WHERE subtotal_cents < 0
   OR discount_cents < 0
   OR tax_cents < 0
   OR shipping_cents < 0
   OR total_cents < 0;

DO $$
DECLARE
    fk_name TEXT;
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'products_price_cents_nonneg'
          AND conrelid = 'products'::regclass
    ) THEN
        ALTER TABLE products
            ADD CONSTRAINT products_price_cents_nonneg CHECK (price_cents >= 0);
    END IF;

    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'orders_subtotal_cents_nonneg'
          AND conrelid = 'orders'::regclass
    ) THEN
        ALTER TABLE orders
            ADD CONSTRAINT orders_subtotal_cents_nonneg CHECK (subtotal_cents >= 0);
    END IF;

    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'order_items_unit_price_nonneg'
          AND conrelid = 'order_items'::regclass
    ) THEN
        ALTER TABLE order_items
            ADD CONSTRAINT order_items_unit_price_nonneg CHECK (unit_price_cents >= 0);
    END IF;

    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'order_sales_meta_amounts_nonneg'
          AND conrelid = 'order_sales_meta'::regclass
    ) THEN
        ALTER TABLE order_sales_meta
            ADD CONSTRAINT order_sales_meta_amounts_nonneg
            CHECK (discount_cents >= 0 AND tax_cents >= 0 AND shipping_cents >= 0 AND total_cents >= 0);
    END IF;

    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'invoices_amounts_nonneg'
          AND conrelid = 'invoices'::regclass
    ) THEN
        ALTER TABLE invoices
            ADD CONSTRAINT invoices_amounts_nonneg
            CHECK (subtotal_cents >= 0 AND discount_cents >= 0 AND tax_cents >= 0 AND shipping_cents >= 0 AND total_cents >= 0);
    END IF;

    SELECT conname
    INTO fk_name
    FROM pg_constraint
    WHERE conrelid = 'orders'::regclass
      AND contype = 'f'
      AND confrelid = 'customer_accounts'::regclass
    LIMIT 1;

    IF fk_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE orders DROP CONSTRAINT %I', fk_name);
    END IF;

    ALTER TABLE orders
        ADD CONSTRAINT orders_customer_account_id_fkey
        FOREIGN KEY (customer_account_id)
        REFERENCES customer_accounts(id)
        ON DELETE SET NULL;
END
$$;

-- 5. Enforce case-insensitive email uniqueness on customer_portal_profiles.
WITH ranked_profiles AS (
    SELECT id,
           lower(customer_email) AS email_lower,
           ROW_NUMBER() OVER (
               PARTITION BY lower(customer_email)
               ORDER BY (customer_account_id IS NOT NULL) DESC, updated_at DESC, id DESC
           ) AS rn
    FROM customer_portal_profiles
)
DELETE FROM customer_portal_profiles cpp
USING ranked_profiles
WHERE cpp.id = ranked_profiles.id
  AND ranked_profiles.rn > 1;

UPDATE customer_portal_profiles
SET customer_email = lower(customer_email)
WHERE customer_email <> lower(customer_email);

CREATE UNIQUE INDEX IF NOT EXISTS customer_portal_profiles_email_lower_uidx
    ON customer_portal_profiles (lower(customer_email));

DROP INDEX IF EXISTS idx_customer_portal_profiles_email_lower;

-- 6. Covering index for settled (Captured + Refunded) revenue calculations.
CREATE INDEX IF NOT EXISTS idx_payments_settled_order_covering
    ON payments (order_id) INCLUDE (amount_cents, amount_refunded_cents)
    WHERE status IN ('Captured', 'Refunded');

-- 7. Admin session idle tracking and payment activation expiry sweep index.
ALTER TABLE admin_sessions
    ADD COLUMN IF NOT EXISTS last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now();

CREATE INDEX IF NOT EXISTS idx_payment_activation_grants_expires_at
    ON payment_activation_grants (expires_at);

-- 8. Drop superseded redundant indexes (covered by 0043 indexes).
DROP INDEX IF EXISTS idx_orders_stock_release_sweep;
DROP INDEX IF EXISTS orders_customer_account_id_idx;
DROP INDEX IF EXISTS product_reviews_product_id_idx;

-- 9. Reconcile 0034 shipping structure drift idempotently without enabling unapproved delivery.
INSERT INTO shipping_services
    (code, name, carrier, min_delivery_days, max_delivery_days, is_active, sort_order)
VALUES
    ('standard', 'Standard delivery', 'Online Shopping Delivery', 3, 5, FALSE, 1),
    ('express', 'Express delivery', 'Online Shopping Delivery', 1, 2, FALSE, 2)
ON CONFLICT (code) DO NOTHING;

INSERT INTO shipping_service_rates (service_id, shipping_class, base_cents, per_item_cents)
SELECT shipping_services.id, rates.shipping_class, rates.base_cents, rates.per_item_cents
FROM shipping_services
JOIN (
    VALUES
        ('standard', 'parcel', 699, 99),
        ('standard', 'bulky', 2499, 499),
        ('standard', 'freight', 7999, 1499),
        ('express', 'parcel', 1299, 149),
        ('express', 'bulky', 3999, 799)
) AS rates(service_code, shipping_class, base_cents, per_item_cents)
    ON rates.service_code = shipping_services.code
ON CONFLICT (service_id, shipping_class) DO NOTHING;

INSERT INTO system_settings (key, value, value_type, category, description)
SELECT
    'shipping.' || code || '.enabled',
    'false',
    'bool',
    'shipping',
    CASE code
        WHEN 'standard' THEN 'Enable standard delivery only after Ekoway approves its real rates and coverage.'
        ELSE 'Enable express delivery only after Ekoway approves its real rates and coverage.'
    END
FROM shipping_services
ON CONFLICT (key) DO NOTHING;

INSERT INTO system_settings (key, value, value_type, category, description)
SELECT
    'shipping.' || shipping_services.code || '.' || shipping_service_rates.shipping_class || '.base_cents',
    shipping_service_rates.base_cents::text,
    'int',
    'shipping',
    shipping_services.name || ' base charge for ' || shipping_service_rates.shipping_class || ' items, in cents.'
FROM shipping_service_rates
JOIN shipping_services ON shipping_services.id = shipping_service_rates.service_id
ON CONFLICT (key) DO NOTHING;

INSERT INTO system_settings (key, value, value_type, category, description)
SELECT
    'shipping.' || shipping_services.code || '.' || shipping_service_rates.shipping_class || '.per_item_cents',
    shipping_service_rates.per_item_cents::text,
    'int',
    'shipping',
    shipping_services.name || ' charge per ' || shipping_service_rates.shipping_class || ' item, in cents.'
FROM shipping_service_rates
JOIN shipping_services ON shipping_services.id = shipping_service_rates.service_id
ON CONFLICT (key) DO NOTHING;
