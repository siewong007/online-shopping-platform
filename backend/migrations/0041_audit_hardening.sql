ALTER TABLE invoices
    ADD COLUMN IF NOT EXISTS shipping_cents INTEGER NOT NULL DEFAULT 0;

ALTER TABLE order_sales_meta
    ADD COLUMN IF NOT EXISTS tax_rate_bps INTEGER;

ALTER TABLE orders
    ADD COLUMN IF NOT EXISTS loyalty_awarded_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS offers_released_at TIMESTAMPTZ;

UPDATE orders
SET loyalty_awarded_at = created_at
WHERE loyalty_awarded_at IS NULL
  AND NOT EXISTS (
      SELECT 1
      FROM payments p
      WHERE p.order_id = orders.id
        AND p.provider IS NOT NULL
        AND p.status <> 'Captured'
  );

UPDATE products
SET stock_quantity = 0
WHERE stock_quantity < 0;

UPDATE products
SET low_stock_threshold = 0
WHERE low_stock_threshold < 0;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'products_stock_quantity_nonneg'
          AND conrelid = 'products'::regclass
    ) THEN
        ALTER TABLE products
            ADD CONSTRAINT products_stock_quantity_nonneg CHECK (stock_quantity >= 0);
    END IF;

    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'products_low_stock_threshold_nonneg'
          AND conrelid = 'products'::regclass
    ) THEN
        ALTER TABLE products
            ADD CONSTRAINT products_low_stock_threshold_nonneg CHECK (low_stock_threshold >= 0);
    END IF;
END
$$;

-- Deduplicate any pre-existing multi-linked customer_portal_profiles before adding unique index.
WITH ranked AS (
    SELECT id,
           ROW_NUMBER() OVER (
               PARTITION BY customer_account_id
               ORDER BY id DESC
           ) AS rn
    FROM customer_portal_profiles
    WHERE customer_account_id IS NOT NULL
)
UPDATE customer_portal_profiles cpp
SET customer_account_id = NULL
FROM ranked
WHERE cpp.id = ranked.id
  AND ranked.rn > 1;

CREATE UNIQUE INDEX IF NOT EXISTS customer_portal_profiles_account_uidx
    ON customer_portal_profiles (customer_account_id)
    WHERE customer_account_id IS NOT NULL;

DO $$
DECLARE
    fk_name TEXT;
BEGIN
    SELECT conname
    INTO fk_name
    FROM pg_constraint
    WHERE conrelid = 'customer_portal_profiles'::regclass
      AND contype = 'f'
      AND confrelid = 'customer_accounts'::regclass
    LIMIT 1;

    IF fk_name IS NOT NULL THEN
        EXECUTE format(
            'ALTER TABLE customer_portal_profiles DROP CONSTRAINT %I',
            fk_name
        );
    END IF;

    ALTER TABLE customer_portal_profiles
        ADD CONSTRAINT customer_portal_profiles_customer_account_id_fkey
        FOREIGN KEY (customer_account_id)
        REFERENCES customer_accounts(id)
        ON DELETE SET NULL;
END
$$;

-- Keep only the newest unused reset token per account before enforcing partial uniqueness.
WITH ranked_tokens AS (
    SELECT id,
           ROW_NUMBER() OVER (
               PARTITION BY customer_account_id
               ORDER BY id DESC
           ) AS rn
    FROM customer_password_reset_tokens
    WHERE used_at IS NULL
)
DELETE FROM customer_password_reset_tokens cprt
USING ranked_tokens
WHERE cprt.id = ranked_tokens.id
  AND ranked_tokens.rn > 1;

CREATE UNIQUE INDEX IF NOT EXISTS customer_password_reset_tokens_active_uidx
    ON customer_password_reset_tokens (customer_account_id)
    WHERE used_at IS NULL;

CREATE TABLE IF NOT EXISTS customer_auth_throttles (
    id BIGSERIAL PRIMARY KEY,
    bucket_key TEXT NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS customer_auth_throttles_bucket_idx
    ON customer_auth_throttles (bucket_key, recorded_at DESC);

ALTER TABLE product_reviews
    ALTER COLUMN order_id DROP NOT NULL;

DO $$
DECLARE
    fk_name TEXT;
BEGIN
    SELECT conname
    INTO fk_name
    FROM pg_constraint
    WHERE conrelid = 'product_reviews'::regclass
      AND contype = 'f'
      AND confrelid = 'orders'::regclass
    LIMIT 1;

    IF fk_name IS NOT NULL THEN
        EXECUTE format(
            'ALTER TABLE product_reviews DROP CONSTRAINT %I',
            fk_name
        );
    END IF;

    ALTER TABLE product_reviews
        ADD CONSTRAINT product_reviews_order_id_fkey
        FOREIGN KEY (order_id)
        REFERENCES orders(id)
        ON DELETE SET NULL;
END
$$;

-- Invalidate legacy plaintext session tokens so only SHA-256 hashed tokens remain valid.
DELETE FROM admin_sessions;
DELETE FROM customer_sessions;
