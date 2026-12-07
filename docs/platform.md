# Platform Record

What the Ekoway Hardware codebase implements today. Launch blockers and unfinished work stay in [roadmap.md](roadmap.md). Environment variables and deploy topology stay in [environments.md](environments.md). Backup and Postgres upgrade steps stay in [operations-runbook.md](operations-runbook.md).

Stack pins (Rust `1.95.0`, React `19.3.1`, TypeScript `7.0.2`, Vite `8.3.8`, Bun `1.3.14`, PostgreSQL `19beta1`) live in `CLAUDE.md` and are echoed by `GET /api/health`. Bump `backend/src/modules/health/controller.rs` (`REACT_TARGET`, `postgres_target`; `RUST_TARGET` follows `CARGO_PKG_RUST_VERSION` / `backend/rust-toolchain.toml`) in the same change as the pin.

---

## 1. Surfaces

Production is showcase-first. `VITE_ENABLE_SHOP` and `VITE_ENABLE_ADMIN` default to `false`.

| Path | When | What |
|---|---|---|
| `/` | Always | Trilingual landing (`EN` / `BM` / `中文`) |
| `/privacy`, `/terms`, `/returns`, `/delivery`, `/contact` | Always | Legal and contact pages (`frontend/src/modules/legal/content.ts`) |
| `/forbidden` | Always | Forbidden view. `robots.txt` disallows it |
| `/shop` | `VITE_ENABLE_SHOP=true` | Storefront. Otherwise `404` |
| `/shop/products/:id` | `VITE_ENABLE_SHOP=true` | Product detail (`id` is an integer `1..=2147483647`). Otherwise `404` |
| `/admin` | `VITE_ENABLE_ADMIN=true` | Operations console. Otherwise `404` |
| Anything else | Always | Not-found view |

Shop query keys (`frontend/src/app/routing.ts`): `q`, `category`, `min`, `max` (RM, stored as cents), `sort` (`featured`, `price_asc`, `price_desc`, `name`), `in_stock`, `sale`, `job`. Admin tabs use `?tab=`.

Additional shop flags (they do nothing until the shop surface is on):

| Flag | Default | Effect |
|---|---|---|
| `VITE_ENABLE_PURCHASE` | `true` | Add-to-cart |
| `VITE_ENABLE_DELIVERY` | `false` | Delivery address and rate options at checkout |
| `VITE_ENABLE_CARD_PAY` | `false` | Card / FPX gateway checkout |

Job lenses (`rain`, `water`, `wet`, `cut` in `frontend/src/modules/storefront/jobLenses.ts`) are defined with `approvedForProduction: false` and empty `departmentSlugs`. They are not a live merchandising taxonomy.

Offline catalogue data is `frontend/src/data/fallback.ts` and `frontend/src/data/storefrontFallback.ts`. The landing and storefront must still render when the API is down.

Admin console state stays in `frontend/src/app/AdminShell.tsx`, lazy-loaded from `App.tsx` only when the admin flag is on and `/admin` is active.

---

## 2. HTTP API

Router: `backend/src/routes/mod.rs`. Handlers stay thin under `backend/src/modules/`. Queries live under `backend/src/db/`.

Shared controls on the Axum service:

- CORS allows one origin (`FRONTEND_ORIGIN`) and methods `GET`, `POST`, `PUT`, `DELETE`. Extra request headers: `X-Payment-Activation` and `cf-turnstile-token`.
- Public routes use a fixed-window per-IP limiter (`RATE_LIMIT_PER_MINUTE`, default `120`; `0` disables). `/api/health` and the two payment webhooks are outside that limiter.
- Cloudflare Turnstile (`TURNSTILE_SECRET_KEY`) covers the public POST surfaces listed below. Unset means fail-open. `TURNSTILE_SITEVERIFY_URL` is a non-production test override; production ignores it and calls Cloudflare.
- Request timeout is 30 seconds (`504`). In-flight concurrency cap is 128.
- API responses set `Content-Security-Policy: default-src 'none'; frame-ancestors 'none'`, `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, and `Cache-Control: no-store` (sitemap excluded; a handler-set cache header is kept).
- The production SPA policy is separate and lives in `frontend/nginx.conf`.

`GET /api/health` is a readiness probe. The first call in a process checks that critical columns exist (`WHERE FALSE`, so it does not scan data) and later calls run `SELECT 1`. Failure is `503` with `"Service is not ready."`. Success JSON is `{ status, rust_target, react_target, postgres_target }`.

### Public

| Method | Path | Notes |
|---|---|---|
| `GET` | `/api/storefront` | Published catalogue (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `GET` | `/api/storefront/sitemap.xml` | URLs use `PUBLIC_SITE_ORIGIN` (omits `/shop` and `/shop/products/*` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `GET` | `/api/storefront/products/{product_id}` | Detail plus verified-buyer reviews (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `GET` | `/api/offers` | Public promotions and vouchers (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `POST` | `/api/support/conversations` | Turnstile. Opens a guest thread |
| `GET` | `/api/support/conversation` | Guest session thread (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `PUT` | `/api/support/conversation` | Close the guest thread (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `GET` | `/api/support/messages` | Turnstile on this route (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `POST` | `/api/support/messages` | Turnstile on this route (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `GET` | `/api/customer-portal/lookup` | Guest lookup by email and order id. Returns that order only. 5 attempts per email and 30 per IP per 10 minutes. Loyalty profile is omitted (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `POST` | `/api/checkout` | Turnstile. Legacy unpaid checkout. `410 Gone` unless `ALLOW_LEGACY_UNPAID_CHECKOUT=true` outside production. Caddy also returns `503` for this path in production until launch |
| `POST` | `/api/checkout/payment` | Turnstile. Gateway checkout. Obeys `PAYMENT_ACTIVATION_MODE` |
| `POST` | `/api/checkout/quote` | Rate limit only. No Turnstile, because the storefront re-quotes on cart edits and Turnstile tokens are single-use (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `POST` | `/api/account/register` | Turnstile (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `POST` | `/api/account/login` | Turnstile (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `POST` | `/api/account/password-reset/request` | Turnstile. Link uses `#reset_token=` on `FRONTEND_ORIGIN` (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `POST` | `/api/account/password-reset/confirm` | `404` while `PUBLIC_STOREFRONT_ENABLED=false` |
| `POST` | `/api/account/logout` | `404` while `PUBLIC_STOREFRONT_ENABLED=false` |
| `GET` | `/api/account/me` | Bearer customer session (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `GET` | `/api/account/sessions` | `404` while `PUBLIC_STOREFRONT_ENABLED=false` |
| `DELETE` | `/api/account/sessions/others` | `404` while `PUBLIC_STOREFRONT_ENABLED=false` |
| `DELETE` | `/api/account/sessions/{session_id}` | `404` while `PUBLIC_STOREFRONT_ENABLED=false` |
| `POST` | `/api/account/products/{product_id}/reviews` | Turnstile. Verified buyer (`404` while `PUBLIC_STOREFRONT_ENABLED=false`) |
| `GET` | `/api/customer-portal/me/membership` | `404` while `PUBLIC_STOREFRONT_ENABLED=false` |
| `GET` | `/api/customer-portal/me/benefits` | `404` while `PUBLIC_STOREFRONT_ENABLED=false` |
| `GET` | `/api/customer-portal/me/transactions` | `404` while `PUBLIC_STOREFRONT_ENABLED=false` |

There is no `DELETE /api/account/me`. Erasure is a launch decision; see [roadmap.md](roadmap.md).

### Webhooks

| Method | Path |
|---|---|
| `POST` | `/api/payments/senangpay/callback` |
| `POST` | `/api/payments/hitpay/webhook` |

### Admin

Bearer admin session. RBAC is page plus action (`frontend/src/data/pageRegistry.ts` matches seeded `permission_pages`). Login and MFA posts are rate-limited. Catalogue imports also require their permission guard before the body is read, and accept up to 16 MiB.

| Method | Path |
|---|---|
| `POST` | `/api/admin/login` |
| `POST` | `/api/admin/login/verify` |
| `POST` | `/api/admin/logout` |
| `POST` | `/api/admin/mfa/enrollment` |
| `POST` | `/api/admin/mfa/enrollment/verify` |
| `POST` | `/api/admin/mfa/disable` |
| `GET` | `/api/admin/mfa/status` |
| `GET` | `/api/admin/me` |
| `PUT` | `/api/admin/me/password` |
| `GET`, `POST` | `/api/admin/users` |
| `PUT` | `/api/admin/users/{user_id}` |
| `PUT` | `/api/admin/users/{user_id}/status` |
| `PUT` | `/api/admin/users/{user_id}/password` |
| `DELETE` | `/api/admin/users/{user_id}/mfa` |
| `GET` | `/api/admin/dashboard` |
| `GET` | `/api/admin/audit-events` |
| `GET` | `/api/admin/support/conversations` |
| `PUT` | `/api/admin/support/conversations/{conversation_id}` |
| `GET`, `POST` | `/api/admin/support/conversations/{conversation_id}/messages` |
| `GET`, `POST` | `/api/admin/promotions` |
| `PUT`, `DELETE` | `/api/admin/promotions/{promotion_id}` |
| `GET`, `POST` | `/api/admin/vouchers` |
| `PUT`, `DELETE` | `/api/admin/vouchers/{voucher_id}` |
| `GET`, `POST` | `/api/admin/orders` |
| `PUT`, `DELETE` | `/api/admin/orders/{order_id}` |
| `PUT` | `/api/admin/orders/{order_id}/fulfillment` |
| `GET` | `/api/admin/returns` |
| `POST` | `/api/admin/orders/{order_id}/returns` |
| `POST` | `/api/admin/returns/{return_id}/inspect` |
| `GET`, `POST` | `/api/admin/payments` |
| `PUT`, `DELETE` | `/api/admin/payments/{payment_id}` |
| `GET` | `/api/admin/payments/stock-exceptions` |
| `POST` | `/api/admin/payments/stock-exceptions/{exception_id}/resolve` |
| `POST` | `/api/admin/payments/activation-grants` |
| `POST` | `/api/admin/payments/{payment_id}/reconcile` |
| `POST` | `/api/admin/payments/{payment_id}/refund` |
| `GET` | `/api/admin/sales` |
| `GET` | `/api/admin/sales/summary` |
| `PUT` | `/api/admin/sales/{order_id}` |
| `PUT` | `/api/admin/sales/{order_id}/status` |
| `GET` | `/api/admin/invoices` |
| `POST` | `/api/admin/invoices/from-order/{order_id}` |
| `POST` | `/api/admin/invoices/autocount-export` |
| `PUT` | `/api/admin/invoices/{invoice_id}` |
| `POST` | `/api/admin/invoices/{invoice_id}/void` |
| `POST` | `/api/admin/invoices/{invoice_id}/payments` |
| `GET` | `/api/admin/settings` |
| `PUT` | `/api/admin/settings/{key}` |
| `GET`, `POST` | `/api/admin/customer-portal` |
| `PUT`, `DELETE` | `/api/admin/customer-portal/{profile_id}` |
| `GET` | `/api/admin/permissions` |
| `POST` | `/api/admin/roles` |
| `PUT`, `DELETE` | `/api/admin/roles/{role_id}` |
| `PUT` | `/api/admin/role-permissions` |
| `POST` | `/api/admin/categories` |
| `PUT`, `DELETE` | `/api/admin/categories/{slug}` |
| `GET` | `/api/admin/catalog` |
| `POST` | `/api/admin/products` |
| `PUT`, `DELETE` | `/api/admin/products/{product_id}` |
| `PUT` | `/api/admin/products/{product_id}/stock` |
| `POST` | `/api/admin/catalogue/import` |
| `POST` | `/api/admin/catalogue/images/import` |

---

## 3. Identity, payments, and workers

Two bearer realms. Tokens are stored as SHA-256 hashes.

| Realm | Lifetime | Notes |
|---|---|---|
| Admin | `expires_at` 24 hours from issue, and `last_seen_at` must be within 2 hours | `last_seen_at` refreshes at most every 5 minutes. If the user has an active TOTP factor, `mfa_verified_at` is required. Inactive users are rejected |
| Customer | `expires_at` 30 days from issue | No idle cutoff. Password-reset tokens last 1 hour. Login throttles are recorded in `customer_auth_throttles` |

Admin TOTP is implemented (`/api/admin/mfa/*`). Secrets are encrypted with `MFA_ENCRYPTION_KEY` (32 bytes, base64 or hex). Missing key: enrollment returns `503`, and an already-enrolled admin cannot finish login. Enrollment requires the current password. `customer_mfa_factors`, `customer_mfa_recovery_codes`, and `customer_mfa_challenges` exist so the readiness probe can see them. There is no customer MFA HTTP API.

Seeded roles (`backend/db/seed.sql`): Super Admin (`is_super_admin`), Store Manager, Catalog Specialist, Fulfillment Lead. Page slugs: `admin-overview`, `admin-inventory`, `admin-fulfillment`, `admin-campaigns`, `admin-catalog`, `admin-orders`, `admin-payments`, `admin-customers`, `admin-settings`, `admin-sales`, `admin-invoices`, `admin-permissions`, `storefront`, `admin-support`. Audit-event reads require `admin-permissions` Read. The first `admin` user password comes from `ADMIN_SEED_PASSWORD` (at least 12 characters plus complexity) or a one-time random password printed on first boot.

Public and admin password hashing use separate Argon2 concurrency limits. When a limit is saturated the API returns `503` instead of queueing unbounded work.

`PAYMENT_ACTIVATION_MODE`: `disabled` (default; no new payment starts), `controlled` (one single-use super-admin grant in `X-Payment-Activation`, issued at `POST /api/admin/payments/activation-grants`), or `public`. Any other value refuses to boot. Webhooks, refunds, and reconciliation of payments that already exist keep working in every mode. Refunds do not restock; see [refund-restock-policy.md](refund-restock-policy.md).

`PAYMENT_PRIMARY_PROVIDER=hitpay` selects HitPay when that credential pair is complete. Blank keeps the senangPay credential fallback. Sandbox still accepts legacy `HITPAY_API_KEY` and `HITPAY_WEBHOOK_SALT`. New environments use `HITPAY_SANDBOX_*` / `HITPAY_PRODUCTION_*`. Production mode refuses sandbox credentials and pins the live API host.

Background tasks started in `backend/src/main.rs`, both stopped on Ctrl-C or SIGTERM:

| Worker | Interval | Behavior |
|---|---|---|
| Abandoned-stock sweep | 5 minutes | Releases stock on never-paid orders older than `inventory.unpaid_release_minutes` (seeded `60`). `0` keeps the ticker and makes the pass a no-op. A late captured payment reacquires stock or writes `payment_stock_exceptions` |
| Email outbox | 30 seconds | Sends queued SMTP mail when `SMTP_HOST` and `SMTP_FROM_ADDRESS` are both set. A half-configured pair refuses to boot. Retries back off. Permanently failed sends are audited as `email_failed`. Sent rows older than 7 days are deleted |

---

## 4. Data

Migrations: `backend/migrations/0001_schema.sql` (base DDL) and `backend/migrations/0002_returns_and_stock_exceptions.sql` (return inspection ledger & stock exception resolution metadata). Idempotent reference data is `backend/db/seed.sql`. `deploy/migrate.sh` records SHA-256 checksums in `app_schema_migrations`. The next schema change is `0003_*.sql`. Do not edit applied migrations.

| Area | Tables |
|---|---|
| Access | `roles`, `permission_pages`, `role_page_permissions`, `admin_users`, `admin_sessions`, `admin_mfa_factors`, `admin_mfa_recovery_codes`, `admin_mfa_challenges`, `admin_login_failures` |
| Catalogue | `categories`, `products`, `product_image_metadata`, `product_image_history`, `supplier_info`, `product_supplier`, `services`, `pro_stats`, `inventory_items` |
| Customers | `customer_accounts`, `customer_sessions`, `customer_mfa_factors`, `customer_mfa_recovery_codes`, `customer_mfa_challenges`, `customer_password_reset_tokens`, `customer_auth_throttles`, `customer_portal_profiles`, `portal_lookup_attempts`, `membership_tiers`, `membership_benefits` |
| Offers and shipping | `promotions`, `vouchers`, `shipping_services`, `shipping_service_rates` |
| Orders | `orders`, `order_items`, `order_fulfillment_history`, `order_offer_redemptions`, `order_shipping_addresses`, `shipments`, `shipment_events`, `product_reviews`, `order_returns`, `order_return_items` |
| Money | `order_sales_meta`, `sales_status_history`, `payments`, `payment_gateway_events`, `payment_refunds`, `payment_stock_exceptions`, `payment_activation_grants`, `invoices`, `invoice_line_items`, `invoice_payments` |
| Operations | `support_conversations`, `support_messages`, `support_sessions`, `system_settings`, `email_outbox`, `audit_events`, `fulfillment_items`, `campaign_options`, `activity_items`, `admin_metrics` |

Seeded company settings (editable at `/api/admin/settings/{key}`): company name `EKOWAY HARDWARE SDN. BHD.`, SSM `1353510-A`, Sibu address on Lorong Salim 17, phone `084-253 883`, WhatsApp `+60 17-405 6993`, privacy contact `James Wong` / `ekowayhardware@gmail.com`, currency `MYR`. Tax rate is `0` basis points until SST is confirmed. Invoice prefix `INV-`, next sequence `1001`, payment terms `30` days. Catalogue import low-stock threshold is `3`.

Membership tiers by lifetime spend: Bronze (RM 0, 1x), Silver (RM 500, 1.25x), Gold (RM 1,500, 1.5x), Pro Xtra (RM 3,000, 2x). Benefit copy is seeded with those tiers. Delivery-threshold benefit text is copy only. Standard and express shipping rows exist, and `shipping.standard.enabled` / `shipping.express.enabled` are `false` until Ekoway approves real rates. Placeholder rate cents are in `seed.sql` and must not be treated as a published tariff.

AutoCount catalogue import and invoice CSV export are implemented. File shape and the unbuilt API bridge are in [autocount.md](autocount.md).

---

## 5. Frontend map

| Path | Role |
|---|---|
| `frontend/src/App.tsx` | Public shell and route switch |
| `frontend/src/app/` | Feature flags, routing, admin shell, storefront sync |
| `frontend/src/modules/` | One folder per feature: landing, legal, storefront, auth, customer auth, customer portal, catalog, orders, payments, invoices, offers, sales, reviews, support, dashboard, settings, permissions, admin users, audit |
| `frontend/src/shared/` | HTTP client, SEO, CSV, formatters, notifications |
| `frontend/src/i18n/` | `EN` / `BM` / `中文` |
| `frontend/src/styles.css` plus `frontend/src/styles/*.css` | Global styles. No Tailwind |
| `frontend/src/modules/landing/landing.css`, `storefront/storefront.css`, `dashboard/admin.css` | Feature styles |
| `frontend/tests/` | Bun tests |

Notification behavior is [notifications.md](notifications.md).

---

## 6. Keeping this file true

Update this record in the same change when you add or remove a route, table, worker, session rule, feature flag, or seeded business setting. Point launch decisions at [roadmap.md](roadmap.md) instead of copying them here.
