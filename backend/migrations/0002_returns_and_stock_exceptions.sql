-- Resolution audit metadata for late-payment stock/offer exceptions.
ALTER TABLE payment_stock_exceptions
    ADD COLUMN IF NOT EXISTS resolved_by TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS resolution_action TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS resolution_note TEXT NOT NULL DEFAULT '';

-- Item-level return requests and inspected, idempotent restock ledger (docs/refund-restock-policy.md).
CREATE TABLE IF NOT EXISTS order_returns (
    id SERIAL PRIMARY KEY,
    order_id INTEGER NOT NULL REFERENCES orders(id) ON DELETE RESTRICT,
    status TEXT NOT NULL DEFAULT 'requested'
        CHECK (status IN ('requested', 'inspected', 'closed')),
    reason TEXT NOT NULL DEFAULT '',
    inspection_note TEXT NOT NULL DEFAULT '',
    idempotency_key TEXT NOT NULL UNIQUE,
    created_by TEXT NOT NULL DEFAULT '',
    inspected_by TEXT NOT NULL DEFAULT '',
    inspected_at TIMESTAMPTZ,
    restocked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS order_returns_order_id_idx
    ON order_returns (order_id, id DESC);

CREATE INDEX IF NOT EXISTS order_returns_status_idx
    ON order_returns (status, id DESC);

CREATE TABLE IF NOT EXISTS order_return_items (
    id SERIAL PRIMARY KEY,
    return_id INTEGER NOT NULL REFERENCES order_returns(id) ON DELETE CASCADE,
    product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    product_name TEXT NOT NULL,
    ordered_quantity INTEGER NOT NULL CHECK (ordered_quantity > 0),
    requested_quantity INTEGER NOT NULL CHECK (requested_quantity > 0),
    received_quantity INTEGER NOT NULL DEFAULT 0 CHECK (received_quantity >= 0),
    accepted_quantity INTEGER NOT NULL DEFAULT 0 CHECK (accepted_quantity >= 0),
    rejected_quantity INTEGER NOT NULL DEFAULT 0 CHECK (rejected_quantity >= 0),
    condition_note TEXT NOT NULL DEFAULT '',
    restocked_at TIMESTAMPTZ,
    CHECK (requested_quantity <= ordered_quantity),
    CHECK (received_quantity <= requested_quantity),
    CHECK (accepted_quantity + rejected_quantity <= received_quantity),
    UNIQUE (return_id, product_id)
);

CREATE INDEX IF NOT EXISTS order_return_items_product_id_idx
    ON order_return_items (product_id);
