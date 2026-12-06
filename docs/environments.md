# Environments & Deployment Guide

Runtime environments, infrastructure topology, environment variables, and CI/CD workflows for **Ekoway Hardware** (`ekowayhardware.com`).

---

## 1. Environment Matrix

| Dimension | Local Development | Staging | Production |
|---|---|---|---|
| **Host / Platform** | Local developer workstation | AIC VPS (`vps-av1w`) | AIC VPS (`vps-av1w`) |
| **Directory** | Workspace root | `/opt/online-shopping-staging` | `/opt/online-shopping` |
| **Compose Project** | Local Docker Compose | `online-shopping-staging` (`deploy/docker-compose.staging.yml`) | `online-shopping` (`deploy/docker-compose.prod.yml`) |
| **Public Hostname** | `http://localhost:5173` / `127.0.0.1:4000` | `https://staging.ekowayhardware.com` | `https://ekowayhardware.com` |
| **API Loopback Port** | `127.0.0.1:4000` | `127.0.0.1:4002` | `127.0.0.1:4000` |
| **Frontend Port** | `127.0.0.1:5173` (Vite dev) | `127.0.0.1:8084` (Nginx container) | `127.0.0.1:8082` (Nginx container) |
| **Database Access** | `localhost:5433` (Docker `db` service) | Internal Docker network (`docker exec online-shopping-staging-db`) | Internal Docker network (`docker exec online-shopping-db`) |
| **Reverse Proxy** | Vite dev server | Host Caddy (`deploy/ekowayhardware-staging.Caddyfile`) | Host Caddy (`deploy/ekowayhardware.Caddyfile`) |
| **Access Control** | Open local loopback | Caddy HTTP Basic Auth (`staging`) except webhooks & Bearer-authenticated routes | Public access (`POST /api/checkout` blocked `503` at Caddy until live checkout release) |
| **Payment Provider** | HitPay / senangPay sandbox | HitPay / senangPay sandbox | Configured via root-owned `secrets.env` (`HITPAY_MODE` / `PAYMENT_PRIMARY_PROVIDER`) |
| **Payment Activation** | `disabled` (unless overridden in `backend/.env`) | Controlled via `secrets.env` (`disabled` when unset) | `disabled` when unset (`controlled` for UAT, then `public` at launch) |

### VPS Capacity & Staging Notes

- The AIC VPS has ~2 GiB RAM shared across multiple Compose stacks (`payroll`, `saliminn.my`, `online-shopping`, `online-shopping-staging`). Every container in `deploy/docker-compose.*.yml` sets a hard `mem_limit` to prevent OOM interference across stacks.
- Staging credentials on the VPS:
  - Caddy basic-auth user `staging`: password in `/opt/online-shopping-staging/basic-auth.password`
  - Initial seeded admin password: `/opt/online-shopping-staging/initial-admin-password`

---

## 2. Environment Variables Specification

Templates live in `backend/.env.example` and `frontend/.env.example`. Never commit `backend/.env` or `frontend/.env`.

### 2.1 Backend Variables (`backend/.env` / VPS `secrets.env`)

| Variable | Required | Default | Description |
|---|---|---|---|
| `DATABASE_URL` | **Yes** | — | PostgreSQL connection string (`postgres://project_depot:project_depot@localhost:5433/project_depot` locally) |
| `DATABASE_MAX_CONNECTIONS` | No | `25` | SQLx pool max connections (clamped `5..=100`; `deploy/docker-compose.{prod,staging}.yml` set `12` to leave VPS RAM headroom) |
| `APP_HOST` | No | `127.0.0.1` | Bind interface for Axum HTTP server (`0.0.0.0` inside Docker) |
| `APP_PORT` | No | `4000` | Port for Axum HTTP server |
| `APP_ENV` | No | `development` | `development` or `production`; fails closed in production if Turnstile uses a non-Cloudflare URL or `ALLOW_LEGACY_UNPAID_CHECKOUT` is unset without test context |
| `ALLOW_LEGACY_UNPAID_CHECKOUT` | No | `false` | Fail-closed gate for deprecated unpaid `POST /api/checkout` (returns `410 Gone` unless explicitly set `true` in non-production environments) |
| `PUBLIC_STOREFRONT_ENABLED` | No | `false` | Fail-closed gate for public storefront endpoints (`/api/storefront`, `/api/storefront/products/{id}`, `/api/offers`, `/api/checkout/quote`) and `/shop` sitemap URLs while `VITE_ENABLE_SHOP=false` |
| `FRONTEND_ORIGIN` | **Yes** | `http://localhost:5173` | Allowed CORS origin and redirect validation base (used for `#reset_token=` customer password-reset links) |
| `PUBLIC_SITE_ORIGIN` | No | `https://ekowayhardware.com` | Canonical origin used by `/api/storefront/sitemap.xml` |
| `ADMIN_SEED_PASSWORD` | No | Random on first boot | Initial password for seeded `admin` super admin (≥ 12 chars + complexity) |
| `RATE_LIMIT_PER_MINUTE` | No | `120` | Fixed-window per-IP request limit on public routes (`0` disables); admin sessions enforce a `2h` idle timeout (`last_seen_at`) and `24h` absolute TTL |
| `TRUST_PROXY` | No | `false` | Trusts `X-Forwarded-For` / `X-Real-IP` headers from a reverse proxy (`deploy/docker-compose.{prod,staging}.yml` and `backend/.env.example` set `true`) |
| `TRUST_CLOUDFLARE_HEADER` | No | `false` | Trusts `CF-Connecting-IP` (Compose defaults to `false`; enable in `secrets.env` only when origin traffic arrives exclusively via Cloudflare) |
| `MFA_ENCRYPTION_KEY` | Recommended | — | 32-byte base64 or hex key encrypting TOTP secrets (`openssl rand -base64 32`) |
| `PAYMENT_ACTIVATION_MODE` | No | `disabled` | `disabled`, `controlled` (requires single-use admin grant header), or `public` |
| `PAYMENT_PRIMARY_PROVIDER` | No | `""` (senangPay fallback) | Set `hitpay` when HitPay credentials are configured |
| `SENANGPAY_MERCHANT_ID` / `SENANGPAY_SECRET_KEY` / `SENANGPAY_MODE` | No | `""` / `""` / `sandbox` | senangPay gateway credentials and mode (`sandbox` or `live`) |
| `HITPAY_MODE` | No | `sandbox` | `sandbox` or `production` |
| `HITPAY_SANDBOX_API_KEY` / `HITPAY_SANDBOX_WEBHOOK_SALT` / `HITPAY_SANDBOX_API_URL` / `HITPAY_REDIRECT_URL` | No | `https://api.sandbox.hit-pay.com` | HitPay sandbox credentials and browser return URL |
| `HITPAY_PRODUCTION_API_KEY` / `HITPAY_PRODUCTION_WEBHOOK_SALT` / `HITPAY_PRODUCTION_API_URL` | No | `https://api.hit-pay.com` | Live HitPay credentials (never reuse sandbox keys) |
| `TURNSTILE_SECRET_KEY` | No | — | Cloudflare Turnstile server secret (unset = fail-open for local dev) |
| `TURNSTILE_SITEVERIFY_URL` | No | Cloudflare siteverify | Test-only verifier URL. Ignored when `APP_ENV=production` |
| `HITPAY_API_KEY` / `HITPAY_WEBHOOK_SALT` | No | — | Legacy sandbox aliases. New environments use `HITPAY_SANDBOX_*` |
| `SMTP_HOST` / `SMTP_PORT` / `SMTP_USERNAME` / `SMTP_PASSWORD` / `SMTP_FROM_ADDRESS` | No | Port `587` | Transactional email relay (`SMTP_HOST` and `SMTP_FROM_ADDRESS` must both be set if enabled) |
| `RUST_LOG` | No | `info,tower_http=info` | Tracing filter directives (`backend/.env.example` sets `info,online_shopping=debug`) |

### 2.2 Frontend Build/Runtime Variables (`frontend/.env`)

| Variable | Default | Description |
|---|---|---|
| `VITE_API_URL` | `""` (falls back to `http://localhost:4000` in dev / same-origin in prod) | Backend API origin override |
| `VITE_ENABLE_SHOP` | `false` | Enables `/shop`, `/shop/products/*`, and public shop/account/cart/support-chat entry points (`"true"` to enable) |
| `VITE_ENABLE_ADMIN` | `false` | Enables `/admin` route and admin session restoration (`"true"` to enable) |
| `VITE_ENABLE_PURCHASE` | `true` | Enables add-to-cart once `VITE_ENABLE_SHOP=true` (`"false"` disables purchasing) |
| `VITE_ENABLE_DELIVERY` | `false` | Enables delivery address/rate options during checkout (`"true"` to enable) |
| `VITE_ENABLE_CARD_PAY` | `false` | Enables direct card/FPX gateway checkout (`"true"` to enable) |
| `VITE_TURNSTILE_SITE_KEY` | `""` | Cloudflare Turnstile public site key (`""` renders no widget) |

---

## 3. Verification & CI/CD Workflows

### Local Verification Gates

```bash
# Backend
cd backend && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test

# Frontend
cd frontend && bun run format:check && bun run lint && bun run typecheck && bun run test && bun run build

# Shell / backup guardrails
bash scripts/run-all-checks.sh
```

### GitHub Actions Workflows

| Workflow | Trigger | Purpose |
|---|---|---|
| `.github/workflows/ci.yml` | `pull_request` + push to `master` | Runs Rust fmt/clippy/`cargo audit`/migrations+seed/tests, Bun format/lint/typecheck/test/build/`bun audit`, `bash -n` + ShellCheck + `systemd-analyze verify`, unit guardrail suites, and 3 isolated Docker Postgres disaster-recovery suites |
| `.github/workflows/deploy-staging.yml` | `workflow_run` after `CI` succeeds on `master`, or `workflow_dispatch` (enforces `master` + passing `CI` run) | Builds `linux/amd64` images with scoped BuildKit caches, uploads checksummed bundle via SSH to `/opt/online-shopping-staging`, and verifies `https://staging.ekowayhardware.com/health` |
| `.github/workflows/deploy.yml` | `workflow_run` after `Deploy staging` succeeds on `master` only (no manual dispatch) | Builds `linux/amd64` images with scoped BuildKit caches, checks VPS disk capacity, deploys checksummed bundle to `/opt/online-shopping`, runs pre-deploy encrypted dump + post-deploy backup check, and verifies `https://ekowayhardware.com/health` |
| `.github/workflows/pg-upgrade.yml` | `workflow_dispatch` (`environment`: `staging` \| `production`, confirm `UPGRADE POSTGRES`) | Runs dry-run preflight then executes `scripts/upgrade-postgres-cluster.sh` on the selected VPS environment and commits matching `postgres:` tag pins to Git |

`GET /api/health` returns `{ status, rust_target, react_target, postgres_target }` after a schema readiness check. `503` means the database or required columns are unavailable. Route and session behavior is recorded in [platform.md](platform.md).

Dependabot (`.github/dependabot.yml`) opens weekly grouped updates for Cargo, frontend npm, root npm, Docker, and GitHub Actions. It ignores semver-minor and semver-major updates of the `rust` and `oven/bun` base images so those stay pinned to `backend/rust-toolchain.toml` and `.bun-version`.
