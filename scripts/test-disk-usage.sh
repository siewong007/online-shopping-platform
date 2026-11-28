#!/usr/bin/env bash
# Guardrail test suite for scripts/check-disk-usage.sh using isolated stubs.
set -Eeuo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DISK_SH="$ROOT/scripts/check-disk-usage.sh"

TMP="$(mktemp -d "${TMPDIR:-/tmp}/test-disk-usage.XXXXXX")"
chmod 0700 "$TMP"
PASS=0
FAIL=0
trap 'rm -rf -- "$TMP"' EXIT

FAKEBIN="$TMP/bin"
mkdir -p "$FAKEBIN" "$TMP/app"

cat > "$FAKEBIN/df" <<'DF'
#!/usr/bin/env bash
printf 'Filesystem 1024-blocks Used Available Capacity Mounted on\n'
printf '/dev/fake 1000000 500000 500000 %s%% /\n' "${FAKE_DISK_PCT:-40}"
DF
chmod 0700 "$FAKEBIN/df"

HOOK_LOG="$TMP/hook.log"
cat > "$FAKEBIN/notify-hook.sh" <<'HOOK'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "${HOOK_LOG_FILE:?}"
HOOK
chmod 0700 "$FAKEBIN/notify-hook.sh"

assert_eq() {
  local name="$1" actual="$2" expected="$3"
  if [[ "$actual" == "$expected" ]]; then
    PASS=$((PASS + 1))
    echo "ok:   $name"
  else
    FAIL=$((FAIL + 1))
    echo "FAIL: $name — expected '$expected', got '$actual'"
  fi
}

export PATH="$FAKEBIN:$PATH"
export HOOK_LOG_FILE="$HOOK_LOG"
export DISK_APP_DIR="$TMP/app"
export DISK_MARKER="$TMP/app/disk-usage.marker"
export DISK_USAGE_THRESHOLD=85
export DISK_USAGE_ALERT_COOLDOWN_SECONDS=3600

# 1. Under threshold -> healthy (exit 0), clears any stale marker.
printf 'alerted_at_epoch=100\n' > "$DISK_MARKER"
export FAKE_DISK_PCT=40
rc=0
bash "$DISK_SH" >/dev/null 2>&1 || rc=$?
assert_eq "healthy_exits_0" "$rc" "0"
assert_eq "healthy_clears_stale_marker" "$( [[ ! -e "$DISK_MARKER" ]] && echo cleared || echo present )" "cleared"

# 2. Over threshold + backup.env parser integration (verifies non-subshell source fix).
cat > "$TMP/app/backup.env" <<EOF
BACKUP_NOTIFY_HOOK=$FAKEBIN/notify-hook.sh
EOF
chmod 0600 "$TMP/app/backup.env"
cp "$ROOT/deploy/backup-env-parser.sh" "$TMP/app/backup-env-parser.sh"

export FAKE_DISK_PCT=90
: > "$HOOK_LOG"
rc=0
bash "$DISK_SH" >/dev/null 2>&1 || rc=$?
assert_eq "over_threshold_exits_1" "$rc" "1"
assert_eq "marker_created" "$( [[ -f "$DISK_MARKER" ]] && echo yes || echo no )" "yes"
assert_eq "hook_invoked_from_backup_env" "$(wc -l < "$HOOK_LOG" | tr -d ' ')" "1"
if grep -qF "disk_usage_high / 90" "$HOOK_LOG"; then
  PASS=$((PASS + 1))
  echo "ok:   hook_payload"
else
  FAIL=$((FAIL + 1))
  echo "FAIL: hook_payload"
fi

# 3. Repeat within cooldown suppresses duplicate hook invocation.
rc=0
bash "$DISK_SH" >/dev/null 2>&1 || rc=$?
assert_eq "cooldown_suppresses_repeat_hook" "$(wc -l < "$HOOK_LOG" | tr -d ' ')" "1"
assert_eq "cooldown_still_exits_1" "$rc" "1"

# 4. Expired cooldown triggers a fresh hook invocation.
printf 'alerted_at_epoch=1\n' > "$DISK_MARKER"
rc=0
bash "$DISK_SH" >/dev/null 2>&1 || rc=$?
assert_eq "expired_cooldown_retriggers_hook" "$(wc -l < "$HOOK_LOG" | tr -d ' ')" "2"

# 5. Drop back under threshold -> clears marker (auto-resolve).
export FAKE_DISK_PCT=70
rc=0
bash "$DISK_SH" >/dev/null 2>&1 || rc=$?
assert_eq "resolved_exits_0" "$rc" "0"
assert_eq "resolved_removes_marker" "$( [[ ! -e "$DISK_MARKER" ]] && echo cleared || echo present )" "cleared"

echo "SUMMARY: PASS=$PASS FAIL=$FAIL"
(( FAIL == 0 ))
