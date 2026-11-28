DATABASE_URL ?= postgres://project_depot:project_depot@localhost:5433/project_depot

.PHONY: db migrate backend frontend backend-check frontend-build lint format format-check typecheck test build audit

db:
	docker compose up -d db

migrate:
	@bash -euo pipefail -c ' \
	  DB="$(DATABASE_URL)"; \
	  psql "$$DB" -v ON_ERROR_STOP=1 -c "CREATE TABLE IF NOT EXISTS app_schema_migrations (version INTEGER PRIMARY KEY, filename TEXT NOT NULL UNIQUE, checksum TEXT NOT NULL, applied_at TIMESTAMPTZ NOT NULL DEFAULT now());"; \
	  mig_count=$$(psql "$$DB" -At -v ON_ERROR_STOP=1 -c "SELECT COUNT(*) FROM app_schema_migrations"); \
	  has_existing=$$(psql "$$DB" -At -v ON_ERROR_STOP=1 -c "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = '\''public'\'' AND table_name = '\''categories'\'')"); \
	  if [[ "$$mig_count" == "0" && "$$has_existing" == "t" ]]; then \
	    echo "ERROR: database already has tables but app_schema_migrations is empty; refusing to replay 0001." >&2; \
	    exit 1; \
	  fi; \
	  for migration in backend/migrations/[0-9][0-9][0-9][0-9]_*.sql; do \
	    filename=$$(basename "$$migration"); \
	    version=$$((10#$${filename%%_*})); \
	    if command -v sha256sum >/dev/null 2>&1; then \
	      checksum=$$(sha256sum "$$migration" | cut -d" " -f1); \
	    else \
	      checksum=$$(shasum -a 256 "$$migration" | cut -d" " -f1); \
	    fi; \
	    recorded=$$(psql "$$DB" -At -v ON_ERROR_STOP=1 -c "SELECT checksum FROM app_schema_migrations WHERE version = $$version LIMIT 1"); \
	    if [[ -n "$$recorded" ]]; then \
	      if [[ "$$recorded" != "$$checksum" ]]; then \
	        echo "ERROR: checksum mismatch for already-applied $$filename (recorded=$$recorded current=$$checksum)" >&2; \
	        exit 1; \
	      fi; \
	      echo "Skipping already applied $$filename"; \
	      continue; \
	    fi; \
	    echo "Applying $$filename"; \
	    { printf "BEGIN;\n"; cat "$$migration"; printf "\nINSERT INTO app_schema_migrations (version, filename, checksum) VALUES (%d, '\''%s'\'', '\''%s'\'');\nCOMMIT;\n" "$$version" "$$filename" "$$checksum"; } | psql "$$DB" -v ON_ERROR_STOP=1; \
	  done'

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
	cd backend && DATABASE_URL=postgres://project_depot:project_depot@localhost:5433/project_depot cargo test
	cd frontend && bun run test

build:
	cd backend && cargo build
	cd frontend && bun run build

backend-check:
	cd backend && cargo fmt --check
	cd backend && cargo clippy --all-targets -- -D warnings
	cd backend && cargo build

frontend-build:
	cd frontend && bun run build

audit:
	cd backend && cargo audit --ignore RUSTSEC-2026-0459 --ignore RUSTSEC-2023-0071
	cd frontend && bun audit --audit-level=high
