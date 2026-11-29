# CLAUDE.md

Single source of truth for AI coding agents working in this repository.

## Read This First (Every Session)

- **Concurrent editing**: other sessions/editors may be active on this same working tree. Re-read a file immediately before every edit; stage named files only (never `git add -A`); leave unrelated dirty files untouched.
- **Path quoting**: the repository path has a trailing space after `"SSD"` (`"/Volumes/APPLE EXTERNAL SSD /Personal Projects/online-shopping-platform"`) — always double-quote it in shell commands.
- **Migrations are append-only**: never edit an applied migration in `backend/migrations/`. Run `ls backend/migrations/` to get the next `NNNN_<description>.sql` number — never rely on a number cached in prose.
- **Non-interactive Postgres**: always supply the full connection URI or `PGPASSWORD` so utilities (`psql`, `pg_dump`, `dropdb`) never block prompting for a password.

## On-Demand Documentation Index

| When you are… | Read |
|---|---|
| Checking routes, schema, sessions, workers, or the frontend map | [docs/platform.md](docs/platform.md) |
| Checking environments, env vars, or CI/CD workflows | [docs/environments.md](docs/environments.md) |
| Running backups, restores, or Postgres cluster upgrades | [docs/operations-runbook.md](docs/operations-runbook.md) |
| Reviewing pre-launch blockers or open backlog items | [docs/roadmap.md](docs/roadmap.md) |
| Working on AutoCount / MyInvois accounting integration | [docs/autocount.md](docs/autocount.md) |
| Working on frontend toasts, banners, or error normalization | [docs/notifications.md](docs/notifications.md) |
| Touching refund, cancellation, or stock-release behavior | [docs/refund-restock-policy.md](docs/refund-restock-policy.md) |
| Checking branch/PR workflow or coding standards | [CONTRIBUTING.md](CONTRIBUTING.md) |

## Project & Feature Flags

**Ekoway Hardware (永光五金)** — hardware storefront, showcase landing site, and operations console.

- `backend/` — Rust `1.95.0` (edition 2024), Axum `0.8`, SQLx `0.8`, PostgreSQL `19beta1`
- `frontend/` — React `19.3.1`, TypeScript `7.0.2`, Vite `8.3.8`, Bun `1.3.14`
- `docker-compose.yml` — PostgreSQL `19beta1` on `localhost:5433` (user/pass/db: `project_depot`)
- **Surface flags** (`frontend/src/app/featureFlags.ts`): `VITE_ENABLE_SHOP` and `VITE_ENABLE_ADMIN` both default to `false` (hiding `/shop`, `/shop/products/*`, `/admin`, account/cart drawers, and support chat until launch). Set both to `true` in local `frontend/.env` when developing or testing storefront/admin UI.

## Running Locally

```bash
make db             # docker compose up -d db (localhost:5433)
make migrate        # applies backend/migrations/*.sql via deploy/migrate.sh
make seed           # applies backend/db/seed.sql idempotently (or `make db-reset`)
make backend        # cd backend && cargo run  (http://localhost:4000)
make frontend       # cd frontend && bun run dev (http://localhost:5173)
```

Keep `FRONTEND_ORIGIN` (default `http://localhost:5173`) aligned with the Vite dev port or API calls will fail CORS checks.

## Verification Gates

A change is not complete until the applicable gates pass in this session:

- **Backend**: `cd backend && cargo fmt --check && cargo clippy --all-targets -- -D warnings && DATABASE_URL=postgres://project_depot:project_depot@localhost:5433/project_depot cargo test`
- **Frontend**: `cd frontend && bun run format:check && bun run lint && bun run typecheck && bun run test && bun run build`
- **Dependency audit**: `make audit` (`cd backend && cargo audit` configured via `backend/.cargo/audit.toml`, and `cd frontend && bun audit --audit-level=high`)
- **Shell / backup guardrails**: `bash scripts/run-all-checks.sh` (`systemd-analyze verify` requires Linux; on macOS run `bash -n`, `shellcheck`, and the portable `scripts/test-*.sh` suites)
- **UI changes**: exercise the affected flow in a real browser — type-checking alone never proves UI behavior.

## Conventions

### Rust (`backend/`)
- Domain types live under `backend/src/models/` (re-exported via `models/mod.rs`).
- Database access lives under `backend/src/db/` (one file or cohesive directory module per area, e.g. `db/orders/`, `db/payments/`, `db/invoices/`, `db/settings.rs`) — never create `backend/src/db.rs`.
- HTTP wiring lives under `backend/src/routes/` with thin handlers under `backend/src/modules/`.
- When a change adds or removes a route, table, worker, session rule, feature flag, or seeded business setting, update [docs/platform.md](docs/platform.md) in the same change.
- Use `anyhow::Result` internally; map to typed HTTP status errors at the controller boundary. Avoid `.unwrap()` on fallible paths.

### React / TypeScript (`frontend/`)
- Functional components and hooks only; prefer `@/*` path imports over deep relative `../../../` paths.
- Keep `.tsx` files limited to React component exports (`eslint-plugin-react-refresh` / `--max-warnings 0`); put shared helpers and constants in `.ts` files.
- Keep admin console state and mutations isolated in `frontend/src/app/AdminShell.tsx`, lazy-loaded from `frontend/src/App.tsx` only when `VITE_ENABLE_ADMIN=true` and `/admin` is active.
- Shared types live in `frontend/src/types.ts` and `modules/*/types.ts`; API client exports live directly in `modules/*/api/*.ts`.
- Preserve offline fallback data (`frontend/src/data/fallback.ts`, `storefrontFallback.ts`) — the storefront must render if the API is unreachable.
- Tailwind is **not** installed; styling lives in `frontend/src/styles.css` (`frontend/src/styles/*.css`) and module CSS files. Do not introduce a CSS framework without asking.

### Commits
Conventional Commits: `feat:`, `fix:`, `refactor:`, `docs:`, `chore:`, `test:`. Keep subjects short and imperative; explain *why* in the body when non-obvious.

## Guardrails & What Not to Do

- **Ask before**: adding dependencies (`Cargo.toml`, `package.json`), modifying applied migrations, deleting user-owned work outside task scope, changing external API contracts, or taking irreversible/external actions.
- **Stop after 2 failed retries**: if two attempts at the same step fail with different errors or require bypassing a safety check/gate/fallback path, stop and re-evaluate rather than guessing a third workaround.
- **Verify against the tree**: confirm file paths, symbols, and migration numbers on disk rather than relying on prose.
- **Keep secrets untracked**: never commit `backend/.env`, `frontend/.env`, `postgres-data/`, or build artifacts (`target/`, `dist/`, `node_modules/`).
- **External services**: Cloudflare Turnstile (`TURNSTILE_SECRET_KEY` / `VITE_TURNSTILE_SITE_KEY`) fails open when unset; `/api/health` (`backend/src/modules/health/controller.rs`) reports target stack versions (`RUST_TARGET`, `REACT_TARGET`, `postgres_target`) and must stay in sync when versions change.
