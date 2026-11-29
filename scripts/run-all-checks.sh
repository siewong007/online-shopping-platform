#!/usr/bin/env bash
set -Eeuo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# Single source of truth for every shell script on the backup/restore/deploy surface lives in
# scripts/shell-manifest.txt (read by both this script and .github/workflows/ci.yml).
SCRIPTS=()
while IFS= read -r script_path; do
  [[ -n "$script_path" ]] && SCRIPTS+=("$script_path")
done < "$ROOT/scripts/shell-manifest.txt"

# Functional suites that need no postgres container. The three disaster-recovery suites
# (scripts/test-restore-atomicity.sh, scripts/restore-proof.sh,
# scripts/test-restore-proof-negative.sh) run in CI, which seeds an isolated database for
# them. Every suite is invoked as `bash <script>`: repository scripts are mode 100644 and
# must never be executed via a bare path.
SUITES=(
  scripts/test-migrate.sh
  scripts/test-backup-env-parser.sh
  scripts/test-backup.sh
  scripts/test-restore.sh
  scripts/test-predeploy.sh
  scripts/test-deploy.sh
  scripts/test-backup-health.sh
  scripts/test-preflight-capacity.sh
  scripts/test-release-bundle.sh
  scripts/test-age-header-helper.sh
  scripts/test-restore-proof-cleanup.sh
  scripts/test-snapshot-publish.sh
  scripts/test-disk-usage.sh
)

TMP_SC="$(mktemp -d "${TMPDIR:-/tmp}/run-all-checks.XXXXXX")"
chmod 0700 "$TMP_SC"
trap 'rm -rf -- "$TMP_SC"' EXIT

echo "=== 1. Checking script syntax with bash -n ==="
for f in "${SCRIPTS[@]}"; do
  [[ -f "$ROOT/$f" ]] || { echo "missing script: $f" >&2; exit 1; }
  sed 's/\r$//' "$ROOT/$f" | bash -n
  echo "  syntax OK: $f"
done

echo "=== 2. Running ShellCheck ==="
for f in "${SCRIPTS[@]}"; do
  sed 's/\r$//' "$ROOT/$f" > "$TMP_SC/lf-$(basename "$f")"
  shellcheck -x "$TMP_SC/lf-$(basename "$f")"
  echo "  shellcheck OK: $f"
done

echo "=== 3. Validating delivered systemd units (systemd-analyze verify) ==="
bash "$ROOT/scripts/test-systemd-units.sh"

echo "=== 4. Running Unit and Guardrail Test Suites ==="
for s in "${SUITES[@]}"; do
  echo "--- $s ---"
  bash "$ROOT/$s"
done

echo "=== ALL VERIFICATION CHECKS PASSED ==="
