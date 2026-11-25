ALTER TABLE orders
    ADD COLUMN IF NOT EXISTS loyalty_points_awarded INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS loyalty_spend_awarded_cents INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS loyalty_email TEXT;

-- Repair 0041 backfill where pre-0041 orders had an earlier Failed/Void payment followed by
-- Captured, or had no payment rows at all.
UPDATE orders
SET loyalty_awarded_at = created_at
WHERE loyalty_awarded_at IS NULL
  AND (
      EXISTS (
          SELECT 1
          FROM payments p
          WHERE p.order_id = orders.id
            AND p.status = 'Captured'
      )
      OR NOT EXISTS (
          SELECT 1
          FROM payments p
          WHERE p.order_id = orders.id
      )
  );

UPDATE orders
SET loyalty_email = lower(orders.customer_email),
    loyalty_spend_awarded_cents = GREATEST(
        orders.subtotal_cents - COALESCE(
            (SELECT m.discount_cents FROM order_sales_meta m WHERE m.order_id = orders.id),
            0
        ),
        0
    ),
    loyalty_points_awarded = FLOOR(
        GREATEST(
            orders.subtotal_cents - COALESCE(
                (SELECT m.discount_cents FROM order_sales_meta m WHERE m.order_id = orders.id),
                0
            ),
            0
        )::numeric / 100
    )::int
WHERE loyalty_awarded_at IS NOT NULL
  AND loyalty_email IS NULL;

-- Ensure manual Refunded rows contribute 0 net captured amount.
UPDATE payments
SET amount_refunded_cents = amount_cents
WHERE status = 'Refunded'
  AND amount_refunded_cents = 0;

ALTER TABLE invoice_payments
    ADD COLUMN IF NOT EXISTS payment_id INTEGER REFERENCES payments(id) ON DELETE SET NULL;

CREATE UNIQUE INDEX IF NOT EXISTS idx_invoice_payments_invoice_payment
    ON invoice_payments (invoice_id, payment_id)
    WHERE payment_id IS NOT NULL;

-- Purge legacy plaintext guest support tokens omitted from 0041.
DELETE FROM support_sessions;

-- Allow deleting unused/historical promotions or vouchers after orders cancel without FK failure
-- while preserving label/code/discount snapshots on order_offer_redemptions.
DO $$
DECLARE
    fk_name TEXT;
BEGIN
    SELECT conname
    INTO fk_name
    FROM pg_constraint
    WHERE conrelid = 'order_offer_redemptions'::regclass
      AND contype = 'f'
      AND confrelid = 'promotions'::regclass
    LIMIT 1;

    IF fk_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE order_offer_redemptions DROP CONSTRAINT %I', fk_name);
    END IF;

    ALTER TABLE order_offer_redemptions
        ADD CONSTRAINT order_offer_redemptions_promotion_id_fkey
        FOREIGN KEY (promotion_id)
        REFERENCES promotions(id)
        ON DELETE SET NULL;

    SELECT conname
    INTO fk_name
    FROM pg_constraint
    WHERE conrelid = 'order_offer_redemptions'::regclass
      AND contype = 'f'
      AND confrelid = 'vouchers'::regclass
    LIMIT 1;

    IF fk_name IS NOT NULL THEN
        EXECUTE format('ALTER TABLE order_offer_redemptions DROP CONSTRAINT %I', fk_name);
    END IF;

    ALTER TABLE order_offer_redemptions
        ADD CONSTRAINT order_offer_redemptions_voucher_id_fkey
        FOREIGN KEY (voucher_id)
        REFERENCES vouchers(id)
        ON DELETE SET NULL;

    IF EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conrelid = 'order_offer_redemptions'::regclass
          AND conname = 'order_offer_redemptions_exactly_one_source_check'
    ) THEN
        ALTER TABLE order_offer_redemptions
            DROP CONSTRAINT order_offer_redemptions_exactly_one_source_check;
    END IF;

    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conrelid = 'order_offer_redemptions'::regclass
          AND conname = 'order_offer_redemptions_at_most_one_source_check'
    ) THEN
        ALTER TABLE order_offer_redemptions
            ADD CONSTRAINT order_offer_redemptions_at_most_one_source_check
            CHECK (NOT (promotion_id IS NOT NULL AND voucher_id IS NOT NULL));
    END IF;
END
$$;
