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

### Changed
- **Documentation Consolidation & Upgrade**:
  - Consolidated project documentation to one authoritative file per document type (`README.md`, `CLAUDE.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `docs/environments.md`, `docs/operations-runbook.md`, `docs/roadmap.md`, `docs/autocount.md`, `docs/notifications.md`, `docs/refund-restock-policy.md`, plus thin `AGENTS.md` pointer) and removed implemented/stale plans and `design/` handoff files.
- **Audit, Performance & Security Hardening**:
  - Resolved full-app audit, performance indexes (`0041`–`0043`), RBAC/role-feature regressions, and CI Postgres readiness race condition (`fdbf807`, `3808345`, `f8a6553`).
  - Upgraded frontend runtime/tooling to React `19.3.1`, Vite `8.3.8`, `@vitejs/plugin-react` `6.3.0`, TypeScript `7.0.2`, and synchronized backend `/api/health` targets.
  - Extracted storefront catalog/cart sync helpers (`frontend/src/app/storefrontSync.ts`), shared storefront helpers, and modal validation helpers; eliminated panicking `.unwrap()` calls in `backend/src/db/catalogue_import.rs`.
  - Updated GitHub Actions CI (`.github/workflows/ci.yml`) to enforce formatting, linting, strict typechecking, tests, builds, and backup/restore guardrails across `main`, `master`, and `joseph`.
