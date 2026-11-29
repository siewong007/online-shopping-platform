# Contributing

Thanks for contributing to the Ekoway Hardware platform. This document describes setup, workflow, conventions, and required verification gates.

## Getting Started

Follow the [Quick Start](./README.md#quick-start) in `README.md` to start PostgreSQL (`make db`), apply migrations (`make migrate`), and run the backend and frontend locally.

## Workflow

1. Create a focused branch off `master`:
   ```bash
   git checkout -b feat/<short-description>
   ```
   Use descriptive prefixes: `feat/`, `fix/`, `refactor/`, `docs/`, `chore/`, `test/`.
2. Make small, focused commits following [Conventional Commits](https://www.conventionalcommits.org/):
   `<type>: <short imperative summary>` (under ~72 characters, explaining *why* in the body when non-obvious).
3. Stage named files explicitly (`git add <file1> <file2>`); never run `git add -A`.
4. Run all verification gates before opening a PR.

## Coding Standards

### Rust (`backend/`)
- Domain types live under `backend/src/models/` (re-exported from `models/mod.rs`). Database queries live under `backend/src/db/` (single files like `db/settings.rs` or cohesive directory modules like `db/{orders,payments,invoices}/`; do not create `backend/src/db.rs`). HTTP wiring lives under `backend/src/routes/`; handlers under `backend/src/modules/` stay thin.
- Use `anyhow::Result` internally and map errors to HTTP status codes at the controller boundary.
- Keep `cargo fmt` and `cargo clippy --all-targets -- -D warnings` clean.

### TypeScript / React (`frontend/`)
- Functional components and hooks only; keep `.tsx` files limited to React component exports so Vite Fast Refresh and `eslint-plugin-react-refresh` remain clean.
- Keep shared types in `frontend/src/types.ts` and `modules/*/types.ts`. Keep non-component helpers in `.ts` modules. Keep fallback storefront data working when the API is offline (`frontend/src/data/fallback.ts`, `frontend/src/data/storefrontFallback.ts`).
- Do not introduce Tailwind or a third-party UI/CSS framework without discussion. Styling lives in `frontend/src/styles.css`, `frontend/src/styles/*.css`, and the module stylesheets `landing.css`, `storefront.css`, and `dashboard/admin.css`.

### SQL (`backend/migrations/` & `backend/db/`)
- Baseline schema lives in `backend/migrations/0001_schema.sql` (pure DDL only) and idempotent baseline seed data lives in `backend/db/seed.sql`.
- Incremental schema changes are **append-only**: never edit an already-applied migration. Check `ls backend/migrations/` for the current highest number and add `NNNN_<description>.sql`. The live baseline is `0001_schema.sql`.
- When a change adds or removes a route, table, worker, session rule, feature flag, or seeded business setting, update [docs/platform.md](./docs/platform.md) in the same change.
- Apply locally with `make migrate` (delegates to `deploy/migrate.sh`, tracking SHA-256 checksums in `app_schema_migrations`), `make seed` for reference data, or `make db-reset` for a clean rebuild.

## Verification Gates

Pre-commit hooks (Husky + `lint-staged`) check staged Rust and frontend files automatically. Before pushing or opening a PR, run:

```bash
# Backend
cd backend
cargo fmt --check
cargo clippy --all-targets -- -D warnings
DATABASE_URL=postgres://project_depot:project_depot@localhost:5433/project_depot cargo test

# Frontend
cd ../frontend
bun run format:check
bun run lint
bun run typecheck
bun run test
bun run build

# Shell / backup guardrails
cd ..
bash scripts/run-all-checks.sh
```

Or use the root `Makefile` targets (`make format-check`, `make lint`, `make typecheck`, `make test`, `make build`, `make audit`).

If your change affects UI views, verify the rendered behavior in a live browser (`VITE_ENABLE_SHOP=true` / `VITE_ENABLE_ADMIN=true` in `frontend/.env` when testing gated storefront or admin flows) and include screenshots or test notes in the PR.

## License

By contributing, you agree that your contributions will be licensed under the [MIT License](./LICENSE).
