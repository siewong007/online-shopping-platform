#!/usr/bin/env bash
# Single source of truth for applying checksummed SQL migrations and optional seed data.
#
# Usage:
#   deploy/migrate.sh [--database-url <uri> | --psql-cmd <cmd>] \
#     [--migrations-dir <dir>] [--seed-file <path>] [--seed-on-init <path>] [--quiet]
set -Eeuo pipefail

DATABASE_URL_ARG="${DATABASE_URL:-}"
PSQL_CMD_ARG=""
MIGRATIONS_DIR="backend/migrations"
SEED_FILE=""
SEED_ON_INIT=""
QUIET=0

usage() {
  cat <<'EOF'
Usage: migrate.sh [options]
  --database-url <uri>   PostgreSQL connection URI (defaults to $DATABASE_URL)
  --psql-cmd <cmd>       Explicit psql command prefix (e.g. "docker exec -i db psql -U u -d d")
  --migrations-dir <dir> Directory with NNNN_*.sql files (default: backend/migrations)
  --seed-file <path>     Idempotent seed SQL file to run after migrations
  --seed-on-init <path>  Seed SQL file to run only when app_schema_migrations starts empty
  --quiet                Suppress "Skipping already applied" output
  -h, --help             Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --database-url)
      [[ $# -ge 2 ]] || { echo "ERROR: --database-url requires a value" >&2; exit 2; }
      DATABASE_URL_ARG="$2"
      shift 2
      ;;
    --psql-cmd)
      [[ $# -ge 2 ]] || { echo "ERROR: --psql-cmd requires a value" >&2; exit 2; }
      PSQL_CMD_ARG="$2"
      shift 2
      ;;
    --migrations-dir)
      [[ $# -ge 2 ]] || { echo "ERROR: --migrations-dir requires a value" >&2; exit 2; }
      MIGRATIONS_DIR="$2"
      shift 2
      ;;
    --seed-file)
      [[ $# -ge 2 ]] || { echo "ERROR: --seed-file requires a value" >&2; exit 2; }
      SEED_FILE="$2"
      shift 2
      ;;
    --seed-on-init)
      [[ $# -ge 2 ]] || { echo "ERROR: --seed-on-init requires a value" >&2; exit 2; }
      SEED_ON_INIT="$2"
      shift 2
      ;;
    --quiet)
      QUIET=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "ERROR: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

[[ -d "$MIGRATIONS_DIR" ]] || { echo "ERROR: migrations directory not found: $MIGRATIONS_DIR" >&2; exit 1; }
if [[ -n "$SEED_FILE" && ! -f "$SEED_FILE" ]]; then
  echo "ERROR: seed file not found: $SEED_FILE" >&2
  exit 1
fi
if [[ -n "$SEED_ON_INIT" && ! -f "$SEED_ON_INIT" ]]; then
  echo "ERROR: seed-on-init file not found: $SEED_ON_INIT" >&2
  exit 1
fi

declare -a PSQL_BASE
if [[ -n "$PSQL_CMD_ARG" ]]; then
  read -r -a PSQL_BASE <<< "$PSQL_CMD_ARG"
elif [[ -n "$DATABASE_URL_ARG" ]]; then
  PSQL_BASE=(psql "$DATABASE_URL_ARG")
else
  echo "ERROR: set DATABASE_URL or pass --database-url / --psql-cmd" >&2
  exit 1
fi

run_psql_stdin() {
  "${PSQL_BASE[@]}" -v ON_ERROR_STOP=1
}

run_psql_scalar() {
  "${PSQL_BASE[@]}" -v ON_ERROR_STOP=1 -Atc "$1"
}

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

run_psql_stdin <<'SQL' >/dev/null
CREATE TABLE IF NOT EXISTS app_schema_migrations (
    version     INTEGER PRIMARY KEY,
    filename    TEXT NOT NULL UNIQUE,
    checksum    TEXT NOT NULL,
    applied_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
SQL

initial_mig_count=$(run_psql_scalar "SELECT COUNT(*) FROM app_schema_migrations" | tr -d '[:space:]')
has_existing=$(run_psql_scalar "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND table_name = 'categories')" | tr -d '[:space:]')
if [[ "$initial_mig_count" == "0" && "$has_existing" == "t" ]]; then
  echo "ERROR: database already has tables but app_schema_migrations is empty; refusing to replay 0001." >&2
  exit 1
fi

shopt -s nullglob
migrations=("$MIGRATIONS_DIR"/[0-9][0-9][0-9][0-9]_*.sql)
shopt -u nullglob

if (( ${#migrations[@]} == 0 )); then
  echo "ERROR: no NNNN_*.sql migrations found in $MIGRATIONS_DIR" >&2
  exit 1
fi

for migration in "${migrations[@]}"; do
  filename=${migration##*/}
  version=${filename%%_*}
  if [[ ! "$version" =~ ^[0-9]{4}$ ]]; then
    echo "ERROR: invalid migration filename: $filename" >&2
    exit 1
  fi
  version_num=$((10#$version))
  checksum=$(sha256_file "$migration")
  recorded=$(run_psql_scalar "SELECT checksum FROM app_schema_migrations WHERE version = $version_num LIMIT 1" | tr -d '[:space:]')

  if [[ -n "$recorded" ]]; then
    if [[ "$recorded" != "$checksum" ]]; then
      echo "ERROR: checksum mismatch for already-applied $filename (recorded=$recorded current=$checksum)" >&2
      exit 1
    fi
    if (( QUIET == 0 )); then
      echo "Skipping already applied $filename"
    fi
    continue
  fi

  echo "Applying $filename"
  filename_sql=${filename//\'/\'\'}
  {
    printf 'BEGIN;\n'
    cat "$migration"
    printf "\nINSERT INTO app_schema_migrations (version, filename, checksum) VALUES (%d, '%s', '%s');\nCOMMIT;\n" \
      "$version_num" "$filename_sql" "$checksum"
  } | run_psql_stdin
done

if [[ -n "$SEED_FILE" ]]; then
  echo "Applying seed ${SEED_FILE##*/}"
  run_psql_stdin < "$SEED_FILE"
elif [[ -n "$SEED_ON_INIT" && "$initial_mig_count" == "0" ]]; then
  echo "Applying initial seed ${SEED_ON_INIT##*/}"
  run_psql_stdin < "$SEED_ON_INIT"
fi
