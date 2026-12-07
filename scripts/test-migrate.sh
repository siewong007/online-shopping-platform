#!/usr/bin/env bash
#
# Unit tests for deploy/migrate.sh using a stateful stub psql binary (no Docker/Postgres needed).
# Covers:
#   - fresh migration apply + ledger insert + --seed-on-init execution,
#   - idempotent re-run (skips applied migration, does NOT re-run --seed-on-init),
#   - incremental 0002_*.sql migration apply while skipping 0001,
#   - fail-closed on checksum mismatch for an already-applied migration,
#   - fail-closed on pre-existing schema with empty app_schema_migrations,
#   - --seed-file runs every time.
set -Eeuo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MIGRATE_SH="$ROOT/deploy/migrate.sh"

TMP="$(mktemp -d "${TMPDIR:-/tmp}/test-migrate.XXXXXX")"
chmod 0700 "$TMP"
PASS=0
FAIL=0
trap 'rm -rf -- "$TMP"' EXIT

STATE="$TMP/state"
FAKEBIN="$TMP/bin"
MIGS="$TMP/migrations"
mkdir -p "$STATE" "$FAKEBIN" "$MIGS"

: > "$STATE/ledger"
: > "$STATE/calls.log"
echo "f" > "$STATE/has_categories"

cat > "$FAKEBIN/psql" <<'PSQL'
#!/usr/bin/env bash
set -euo pipefail
STATE_DIR="${TEST_MIGRATE_STATE:?}"
sql_query=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    -v) shift 2 ;;
    -Atc) sql_query="$2"; shift 2 ;;
    *) shift ;;
  esac
done

if [[ -n "$sql_query" ]]; then
  case "$sql_query" in
    "SELECT COUNT(*) FROM app_schema_migrations")
      wc -l < "$STATE_DIR/ledger" | tr -d ' '
      ;;
    "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND table_name = 'categories')")
      cat "$STATE_DIR/has_categories"
      ;;
    "SELECT checksum FROM app_schema_migrations WHERE version = "*)
      ver=$(printf '%s' "$sql_query" | sed -E 's/.*version = ([0-9]+).*/\1/')
      awk -F'|' -v v="$ver" '$1 == v { print $3; exit }' "$STATE_DIR/ledger"
      ;;
    "SELECT (COUNT(*) = 44"*)
      count=$(wc -l < "$STATE_DIR/ledger" | tr -d ' ')
      if [[ "$count" == "44" ]] \
        && grep -q '^1|0001_initial\.sql|77ab81837d5cb2dc3cf2ec12ec25584c520b9bb157a4216151cbc40e69d33225$' "$STATE_DIR/ledger" \
        && grep -qE '^44\|0044_security_integrity_hardening\.sql\|(314fb28feb9278357c36a7dcb857f28eb9c92fe8830e637d85d8c567d4f7f662|fcf50d93c523b858b229953b0fc61539a96af0621b7954aeae79739e6ba3384f)$' "$STATE_DIR/ledger"; then
        echo "t"
      else
        echo "f"
      fi
      ;;
    *)
      echo "unexpected scalar query: $sql_query" >&2
      exit 99
      ;;
  esac
  exit 0
fi

stdin_sql=$(cat)
if printf '%s' "$stdin_sql" | grep -q 'CREATE TABLE IF NOT EXISTS app_schema_migrations'; then
  exit 0
fi
if printf '%s' "$stdin_sql" | grep -q 'DELETE FROM app_schema_migrations WHERE version BETWEEN 1 AND 44'; then
  awk -F'|' '$1 < 1 || $1 > 44' "$STATE_DIR/ledger" > "$STATE_DIR/ledger.tmp"
  mv "$STATE_DIR/ledger.tmp" "$STATE_DIR/ledger"
  printf 'rebaseline:0001..0044\n' >> "$STATE_DIR/calls.log"
fi
if printf '%s' "$stdin_sql" | grep -q 'INSERT INTO app_schema_migrations'; then
  line=$(printf '%s' "$stdin_sql" | grep 'INSERT INTO app_schema_migrations' | tail -n 1)
  ver=$(printf '%s' "$line" | sed -E "s/.*VALUES \(([0-9]+), '([^']+)', '([^']+)'\).*/\1/")
  fname=$(printf '%s' "$line" | sed -E "s/.*VALUES \(([0-9]+), '([^']+)', '([^']+)'\).*/\2/")
  csum=$(printf '%s' "$line" | sed -E "s/.*VALUES \(([0-9]+), '([^']+)', '([^']+)'\).*/\3/")
  printf '%s|%s|%s\n' "$ver" "$fname" "$csum" >> "$STATE_DIR/ledger"
  printf 'apply:%s\n' "$fname" >> "$STATE_DIR/calls.log"
  echo "t" > "$STATE_DIR/has_categories"
  exit 0
fi
if printf '%s' "$stdin_sql" | grep -q 'SEED_MARKER'; then
  printf 'seed\n' >> "$STATE_DIR/calls.log"
  exit 0
fi
exit 0
PSQL
chmod 0700 "$FAKEBIN/psql"

export PATH="$FAKEBIN:$PATH"
export TEST_MIGRATE_STATE="$STATE"

cat > "$MIGS/0001_schema.sql" <<'SQL'
CREATE TABLE categories (slug TEXT PRIMARY KEY);
SQL
cat > "$TMP/seed.sql" <<'SQL'
-- SEED_MARKER
SELECT 1;
SQL

expect_ok() {
  local name="$1"
  shift
  if ( "$@" ) >"$TMP/.out" 2>&1; then
    PASS=$((PASS + 1)); echo "ok:   $name"
  else
    FAIL=$((FAIL + 1)); echo "FAIL: $name"
    sed 's/^/      /' "$TMP/.out"
  fi
}

expect_fail() {
  local name="$1" pattern="$2"
  shift 2
  if ( "$@" ) >"$TMP/.out" 2>&1; then
    FAIL=$((FAIL + 1)); echo "FAIL: $name (unexpectedly succeeded)"
  elif grep -q "$pattern" "$TMP/.out"; then
    PASS=$((PASS + 1)); echo "ok:   $name"
  else
    FAIL=$((FAIL + 1)); echo "FAIL: $name (missing '$pattern')"
    sed 's/^/      /' "$TMP/.out"
  fi
}

# 1. Fresh DB applies 0001 and runs --seed-on-init
expect_ok "fresh_apply_and_seed_on_init" \
  bash "$MIGRATE_SH" --database-url "postgres://stub/db" --migrations-dir "$MIGS" --seed-on-init "$TMP/seed.sql"
[[ "$(tr '\n' ',' < "$STATE/calls.log")" == "apply:0001_schema.sql,seed," ]] \
  || { FAIL=$((FAIL + 1)); echo "FAIL: unexpected calls on fresh apply: $(cat "$STATE/calls.log")"; }

# 2. Re-run skips 0001 and skips --seed-on-init
: > "$STATE/calls.log"
expect_ok "idempotent_rerun_skips_seed_on_init" \
  bash "$MIGRATE_SH" --database-url "postgres://stub/db" --migrations-dir "$MIGS" --seed-on-init "$TMP/seed.sql"
[[ ! -s "$STATE/calls.log" ]] \
  || { FAIL=$((FAIL + 1)); echo "FAIL: expected zero apply/seed calls on rerun, got: $(cat "$STATE/calls.log")"; }

# 3. Adding incremental 0002 applies only 0002
cat > "$MIGS/0002_add_feature.sql" <<'SQL'
ALTER TABLE categories ADD COLUMN active BOOLEAN NOT NULL DEFAULT TRUE;
SQL
: > "$STATE/calls.log"
expect_ok "incremental_0002_applies" \
  bash "$MIGRATE_SH" --database-url "postgres://stub/db" --migrations-dir "$MIGS" --seed-file "$TMP/seed.sql"
[[ "$(tr '\n' ',' < "$STATE/calls.log")" == "apply:0002_add_feature.sql,seed," ]] \
  || { FAIL=$((FAIL + 1)); echo "FAIL: unexpected calls on incremental apply: $(cat "$STATE/calls.log")"; }

# 4. Modifying already-applied 0001 fails closed on checksum mismatch
echo "-- tampered" >> "$MIGS/0001_schema.sql"
expect_fail "checksum_mismatch_fails_closed" "checksum mismatch" \
  bash "$MIGRATE_SH" --database-url "postgres://stub/db" --migrations-dir "$MIGS"

# 5. Pre-existing schema with empty app_schema_migrations fails closed
: > "$STATE/ledger"
echo "t" > "$STATE/has_categories"
expect_fail "empty_ledger_guard_fails_closed" "app_schema_migrations is empty" \
  bash "$MIGRATE_SH" --database-url "postgres://stub/db" --migrations-dir "$MIGS"

# 6. Pre-squash 44-row ledger re-baselines cleanly when 0001_schema.sql matches exact canonical digest
seed_legacy_44_ledger() {
  : > "$STATE/ledger"
  printf '1|0001_initial.sql|77ab81837d5cb2dc3cf2ec12ec25584c520b9bb157a4216151cbc40e69d33225\n' >> "$STATE/ledger"
  local i
  for (( i = 2; i <= 43; i++ )); do
    printf '%d|%04d_legacy.sql|legacy_%04d\n' "$i" "$i" "$i" >> "$STATE/ledger"
  done
  printf '44|0044_security_integrity_hardening.sql|314fb28feb9278357c36a7dcb857f28eb9c92fe8830e637d85d8c567d4f7f662\n' >> "$STATE/ledger"
}

cp "$ROOT/backend/migrations/0001_schema.sql" "$MIGS/0001_schema.sql"
rm -f "$MIGS/0002_add_feature.sql"
seed_legacy_44_ledger
cat > "$MIGS/0002_add_feature.sql" <<'SQL'
ALTER TABLE categories ADD COLUMN active BOOLEAN NOT NULL DEFAULT TRUE;
SQL
: > "$STATE/calls.log"
expect_ok "legacy_44_ledger_rebaselines_and_applies_0002" \
  bash "$MIGRATE_SH" --database-url "postgres://stub/db" --migrations-dir "$MIGS"
[[ "$(tr '\n' ',' < "$STATE/calls.log")" == "rebaseline:0001..0044,apply:0001_schema.sql,apply:0002_add_feature.sql," ]] \
  || { FAIL=$((FAIL + 1)); echo "FAIL: unexpected calls on legacy re-baseline: $(cat "$STATE/calls.log")"; }
[[ "$(grep '^1|' "$STATE/ledger")" == "1|0001_schema.sql|89f48d355b717f1bbeede0663efc41884976050714387835011b8d582358de82" ]] \
  || { FAIL=$((FAIL + 1)); echo "FAIL: ledger version 1 not re-baselined: $(grep '^1|' "$STATE/ledger")"; }

# 7. Pre-squash 44-row ledger rejects a tampered 0001_schema.sql cleanly
seed_legacy_44_ledger
echo "-- tampered" >> "$MIGS/0001_schema.sql"
rm -f "$MIGS/0002_add_feature.sql"
expect_fail "legacy_44_ledger_rejects_tampered_baseline" "checksum mismatch" \
  bash "$MIGRATE_SH" --database-url "postgres://stub/db" --migrations-dir "$MIGS"

echo
echo "PASS: $PASS  FAIL: $FAIL"
(( FAIL == 0 ))
