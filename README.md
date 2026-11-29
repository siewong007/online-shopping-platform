# Ekoway Hardware (永光五金) — Web Platform

Official web platform for **Ekoway Hardware Sdn. Bhd.** (Sibu, Sarawak), built with a Rust Axum REST API, a React 19 + TypeScript SPA, and PostgreSQL.

![Rust](https://img.shields.io/badge/Rust-1.95.0-orange)
![React](https://img.shields.io/badge/React-19.3.1-61dafb)
![TypeScript](https://img.shields.io/badge/TypeScript-7.0.2-3178c6)
![PostgreSQL](https://img.shields.io/badge/PostgreSQL-19beta1-336791)
![License](https://img.shields.io/badge/License-MIT-yellow)

## Current Public Surface

The platform currently runs in **showcase-first mode** (`VITE_ENABLE_SHOP=false`, `VITE_ENABLE_ADMIN=false`):
- **Public Landing (`/`) & Policy Pages (`/privacy`, `/terms`, `/returns`, `/delivery`, `/contact`)**: trilingual (`EN` / `BM` / `中文`) store showcase, product departments, monthly highlights, store gallery, Google Maps location, and direct WhatsApp / phone / email enquiries.
- **Online Storefront (`/shop`, `/shop/products/:id`) & Admin Console (`/admin`)**: fully implemented in the codebase and gated behind build-time flags (`VITE_ENABLE_SHOP`, `VITE_ENABLE_ADMIN`) returning `404` until the business activates online ordering and operations.

## Built-in Platform Capabilities

- **Storefront (when `VITE_ENABLE_SHOP=true`)**: department navigation, job lenses, search, price/stock/sale filters, product detail view with Schema.org JSON-LD & verified-buyer reviews, promotions/vouchers, stock-aware cart drawer, HitPay / senangPay checkout, customer accounts (tiers, points, session management, password reset, guest order lookup), live support chat, and offline fallback data.
- **Admin Console (when `VITE_ENABLE_ADMIN=true`)**: RBAC-gated operations dashboard, exception queue, order & fulfillment board, catalog CRUD + AutoCount CSV & image manifest import, promotions/vouchers, payment ledger/reconciliation/refunds/UAT activation grants, sales pipeline, invoices + AutoCount CSV export, customer portal management, support inbox, settings, TOTP MFA, and persistent audit log.
- **API & Security**: Axum REST API with SQLx + PostgreSQL, separate Admin and Customer bearer-token realms, per-IP rate limiting, login throttling, Cloudflare Turnstile verification on public POST routes, asynchronous SMTP email outbox, abandoned-order stock sweep, and `/api/health` schema readiness probe. The route list, schema, and session rules are recorded in [docs/platform.md](./docs/platform.md).

## Tech Stack

| Layer | Technology |
|---|---|
| Frontend | React `19.3.1`, TypeScript `7.0.2`, Vite `8.3.8`, Bun `1.3.14`, ESLint `10`, Prettier |
| Backend | Rust `1.95.0` (edition 2024), Axum `0.8`, SQLx `0.8`, Tokio |
| Database | PostgreSQL `19beta1` (`docker-compose.yml` on `localhost:5433`) |
| Operations | Docker + Nginx + Caddy, GitHub Actions CI/CD, `age` + `rclone` encrypted off-server backups |

## Project Structure

```
online-shopping-platform/
├── backend/            # Rust Axum API
│   ├── src/
│   │   ├── main.rs     # Server bootstrap, background workers
│   │   ├── routes/     # Public, admin, and webhook routers
│   │   ├── db/         # SQLx queries by domain
│   │   ├── modules/    # Controllers, services, repositories, DTOs
│   │   └── models/     # Domain types
│   ├── migrations/     # Append-only SQL (baseline: 0001_schema.sql)
│   ├── db/seed.sql     # Idempotent reference data
│   └── Cargo.toml
├── frontend/           # React + TypeScript SPA
│   ├── src/
│   │   ├── App.tsx
│   │   ├── app/        # Feature flags, routing, admin shell, storefront sync
│   │   ├── modules/    # Feature modules (landing, storefront, dashboard, legal, etc.)
│   │   ├── shared/     # Shared components, HTTP client, SEO, notifications
│   │   ├── styles/     # Global CSS partials (no Tailwind)
│   │   ├── i18n/       # EN / BM / 中文 translations
│   │   └── data/       # Offline fallback data & permission page registry
│   ├── tests/          # Bun unit & component tests
│   └── package.json
├── deploy/             # Production/staging Compose, Caddyfiles, backup/restore scripts, systemd units
├── docs/               # Consolidated project documentation
├── scripts/            # CI & backup/restore/upgrade verification suites
├── docker-compose.yml  # Local PostgreSQL 19beta1
└── Makefile            # Local dev, migrate, lint, test, build commands
```

## Quick Start

### Prerequisites

- Rust `1.95.0+` (`rustup`)
- Bun `1.3.14+` and Node `22+` (for TypeScript native compiler / Husky hooks)
- Docker & Docker Compose, `psql`

### 1. Start PostgreSQL & Configure Environment

```bash
make db
cp backend/.env.example backend/.env
cp frontend/.env.example frontend/.env
```

Postgres runs on `localhost:5433` (user/pass/db: `project_depot`).  
To work on `/shop` or `/admin` locally, set `VITE_ENABLE_SHOP=true` and `VITE_ENABLE_ADMIN=true` in `frontend/.env`.  
Optional: set `VITE_TURNSTILE_SITE_KEY` (`frontend/.env`) and `TURNSTILE_SECRET_KEY` (`backend/.env`) to enable Cloudflare Turnstile locally; leaving both blank keeps public forms fail-open.

### 2. Apply Schema, Seed & Run Services

```bash
make migrate        # Applies backend/migrations/*.sql idempotently via deploy/migrate.sh
make seed           # Applies backend/db/seed.sql idempotently (or use `make db-reset` for a fresh DB)
make backend        # http://localhost:4000 (or cd backend && cargo run)
```

In a second terminal:

```bash
cd frontend && bun install
make frontend       # http://localhost:5173 (or bun run dev)
```

### Verification Commands

```bash
make format-check   # cargo fmt --check + prettier --check
make lint           # cargo clippy --all-targets -- -D warnings + eslint --max-warnings 0
make typecheck      # cargo check --all-targets + tsc -b
make test           # backend SQLx integration tests (needs DB up) + bun test
make build          # cargo build + frontend production build
bash scripts/run-all-checks.sh   # ShellCheck + bash -n + backup/restore guardrail suites
```

## Documentation

| Document | Purpose |
|---|---|
| [CONTRIBUTING.md](./CONTRIBUTING.md) | Branch workflow, commit rules, coding standards, verification gates |
| [CHANGELOG.md](./CHANGELOG.md) | Release and unreleased change history |
| [CLAUDE.md](./CLAUDE.md) | Repository architecture, conventions, and AI agent instructions |
| [docs/platform.md](./docs/platform.md) | Implemented routes, schema, sessions, workers, and frontend map |
| [docs/environments.md](./docs/environments.md) | Local / staging / production topology, env vars, CI/CD workflows |
| [docs/operations-runbook.md](./docs/operations-runbook.md) | Encrypted backups, disaster restore, and PostgreSQL cluster upgrades |
| [docs/roadmap.md](./docs/roadmap.md) | Remaining launch blockers and unimplemented engineering backlog |
| [docs/autocount.md](./docs/autocount.md) | AutoCount & MyInvois integration status, discovery questions, and roadmap |
| [docs/notifications.md](./docs/notifications.md) | Frontend notification, error-normalization, and validation patterns |
| [docs/refund-restock-policy.md](./docs/refund-restock-policy.md) | Refund ledger vs. physical inventory restock policy |

## License

Released under the [MIT License](./LICENSE).
