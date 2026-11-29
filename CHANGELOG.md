# Changelog

All notable changes to the Ekoway Hardware platform will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **Pre-launch Showcase Feature Flags (`VITE_ENABLE_SHOP`, `VITE_ENABLE_ADMIN`)**:
  - Added build-time route and UI feature flags in `frontend/src/app/featureFlags.ts` (both default `false`) to hide online shopping (`/shop`, `/shop/products/*`, account/cart drawers, support chat launcher) and the admin dashboard (`/admin`) while keeping all backend/frontend code intact for launch.
  - Updated `LandingView`, `PublicSiteChrome`, `LegalPage`, `StatusPage`, and `frontend/index.html` `<noscript>` fallback to omit shopping links when disabled and route landing CTAs/categories directly to WhatsApp enquiries.
  - Added `Disallow: /shop` to `frontend/public/robots.txt` and unit/component tests in `frontend/tests/app/hidden-surfaces.test.tsx` and `frontend/tests/app/role-feature-regressions.test.ts`.
- **Code Quality & Verification Gates**:
  - Prettier formatting check (`bun run format:check`), ESLint 10 (`--max-warnings 0`), strict TypeScript (`tsc -b` across `src/` and `tests/`), Husky + `lint-staged` pre-commit hooks, and expanded unit/integration test coverage.
  - Environment configuration templates (`backend/.env.example`, `frontend/.env.example`) and operational documentation (`docs/environments.md`, `docs/operations-runbook.md`).
- **Platform record** ([docs/platform.md](./docs/platform.md)): HTTP routes, schema domains, admin and customer session rules, background workers, seeded business settings, and the frontend map. Launch work stays in [docs/roadmap.md](./docs/roadmap.md).

### Changed
- **Documentation Consolidation & Upgrade**:
  - Consolidated project documentation to one authoritative file per document type (`README.md`, `CLAUDE.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `docs/platform.md`, `docs/environments.md`, `docs/operations-runbook.md`, `docs/roadmap.md`, `docs/autocount.md`, `docs/notifications.md`, `docs/refund-restock-policy.md`, plus thin `AGENTS.md` pointer) and removed implemented/stale plans and `design/` handoff files.
  - Corrected drifted paths (`backend/src/routes/`, `backend/src/models/`, `backend/db/seed.sql`, CSS locations) and recorded host disk monitoring in the operations runbook.
- **Audit, Performance & Security Hardening**:
  - Resolved full-app audit, performance indexes, RBAC/role-feature regressions, and CI Postgres readiness race condition (`fdbf807`, `3808345`, `f8a6553`). Those index changes now live inside the baseline `backend/migrations/0001_schema.sql`. The tree has that single migration; do not look for `0041`–`0044` files.
  - Upgraded frontend runtime/tooling to React `19.3.1`, Vite `8.3.8`, `@vitejs/plugin-react` `6.3.0`, TypeScript `7.0.2`, and synchronized backend `/api/health` targets.
  - Extracted storefront catalog/cart sync helpers (`frontend/src/app/storefrontSync.ts`), shared storefront helpers, and modal validation helpers; eliminated panicking `.unwrap()` calls in `backend/src/db/catalogue_import.rs`.
  - GitHub Actions CI (`.github/workflows/ci.yml`) enforces formatting, linting, strict typechecking, tests, builds, and backup/restore guardrails. Triggers are `pull_request` and push to `master` only.
  - Separated admin and public Argon2 limits, required the current password for admin MFA enrollment, moved customer password-reset tokens to `#reset_token=`, and kept legacy unpaid `POST /api/checkout` closed (`410`) unless explicitly enabled (`8885f91`).
  - Pinned supply-chain updates: nginx `1.31-alpine`, `totp-rs` `6`, `sha2` `0.11`, `hmac` `0.13`, `chacha20poly1305` `0.11`, `base64` `0.23`, `actions/checkout` `7`, `actions/cache` `6`. Rust and Bun image pins stay on `backend/rust-toolchain.toml` (`1.95.0`) and `.bun-version` (`1.3.14`). Dependabot groups weekly updates and ignores minor/major bumps of those two base images.
