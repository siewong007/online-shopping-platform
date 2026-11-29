DATABASE_URL ?= postgres://project_depot:project_depot@localhost:5433/project_depot

.PHONY: db migrate seed db-reset backend frontend backend-check frontend-build lint format format-check typecheck test build check shell-check audit

db:
	docker compose up -d db

migrate:
	@bash deploy/migrate.sh --database-url "$(DATABASE_URL)" --migrations-dir backend/migrations

seed:
	@psql "$(DATABASE_URL)" -v ON_ERROR_STOP=1 -f backend/db/seed.sql

db-reset:
	@psql "$(DATABASE_URL)" -v ON_ERROR_STOP=1 -c "DROP SCHEMA public CASCADE; CREATE SCHEMA public;"
	@$(MAKE) migrate seed

backend:
	cd backend && cargo run

frontend:
	cd frontend && bun run dev

lint:
	cd backend && cargo clippy --all-targets -- -D warnings
	cd frontend && bun run lint

format:
	cd backend && cargo fmt
	cd frontend && bun run format

format-check:
	cd backend && cargo fmt --check
	cd frontend && bun run format:check

typecheck:
	cd backend && cargo check --all-targets
	cd frontend && bun run typecheck

test:
	cd backend && DATABASE_URL="$(DATABASE_URL)" cargo test
	cd frontend && bun run test

build:
	cd backend && cargo build
	cd frontend && bun run build

check: format-check lint typecheck test build

shell-check:
	bash scripts/run-all-checks.sh

backend-check:
	cd backend && cargo fmt --check
	cd backend && cargo clippy --all-targets -- -D warnings
	cd backend && cargo build

frontend-build:
	cd frontend && bun run build

audit:
	cd backend && cargo audit
	cd frontend && bun audit --audit-level=high
