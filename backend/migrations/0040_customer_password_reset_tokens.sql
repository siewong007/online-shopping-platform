CREATE TABLE IF NOT EXISTS customer_password_reset_tokens (
    id SERIAL PRIMARY KEY,
    customer_account_id INTEGER NOT NULL REFERENCES customer_accounts(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL,
    used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS customer_password_reset_tokens_account_idx
    ON customer_password_reset_tokens (customer_account_id);
