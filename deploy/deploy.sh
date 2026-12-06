#!/usr/bin/env bash
# shellcheck disable=SC2034
# Deploy online-shopping-platform (production) on the AIC cloud VPS.
#
# Usage (as root):
#   deploy.sh <7-to-40-char-hex-git-ref> <extracted-release-directory>
set -Eeuo pipefail
umask 077

# Paths and profile constants are consumed by sourced deploy-lib.sh; DEPLOY_* overrides support tests.
readonly DEPLOY_LOG_PREFIX="online-shopping-deploy"
readonly APP_DIR="${DEPLOY_APP_DIR:-/opt/online-shopping}"
readonly RELEASES_DIR="${DEPLOY_RELEASES_DIR:-$APP_DIR/releases}"
readonly COMPOSE_FILE="${DEPLOY_COMPOSE_FILE:-$APP_DIR/docker-compose.prod.yml}"
readonly SECRETS_FILE="${DEPLOY_SECRETS_FILE:-$APP_DIR/secrets.env}"
readonly CURRENT_TAG_FILE="${DEPLOY_CURRENT_TAG_FILE:-$APP_DIR/current-tag}"
readonly ADMIN_PASSWORD_FILE="${DEPLOY_ADMIN_PASSWORD_FILE:-$APP_DIR/initial-admin-password}"
readonly BACKUP_DIR="${DEPLOY_BACKUP_DIR:-$APP_DIR/backups}"
readonly LOCK_FILE="${DEPLOY_LOCK_FILE:-$APP_DIR/deploy.lock}"
readonly CADDY_LOCK_FILE="${DEPLOY_CADDY_LOCK_FILE:-/run/lock/online-shopping-caddy.lock}"
readonly SYSTEMD_DIR="${DEPLOY_SYSTEMD_DIR:-/etc/systemd/system}"
readonly CADDY_FILE=/etc/caddy/Caddyfile
readonly CADDY_SITE_FILE=/etc/caddy/ekowayhardware.Caddyfile
readonly CADDY_SOURCE_SITE_NAME="ekowayhardware.Caddyfile"
readonly CADDY_MANAGED_COMMENT="online-shopping-platform (managed by /opt/online-shopping/deploy.sh)"
readonly CADDY_BASIC_AUTH_HASH_FILE=""
readonly COMPOSE_PROJECT="online-shopping"
readonly DB_CONTAINER="online-shopping-db"
readonly BACKEND_CONTAINER="online-shopping-backend"
readonly FRONTEND_CONTAINER="online-shopping-frontend"
readonly BACKEND_IMAGE_REPO="online-shopping-backend"
readonly FRONTEND_IMAGE_REPO="online-shopping-frontend"
readonly BACKEND_PORT=4000
readonly FRONTEND_PORT=8082
readonly PUBLIC_URL="https://ekowayhardware.com"
readonly POSTGRES_IMAGE_TAG="19beta1"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" >/dev/null 2>&1 && pwd)"

# shellcheck disable=SC1091,SC1090
if ! source "$SCRIPT_DIR/deploy-lib.sh" 2>/dev/null \
  && ! source "$APP_DIR/deploy-lib.sh" 2>/dev/null; then
  printf '[online-shopping-deploy] ERROR: deploy-lib.sh is missing next to deploy.sh and in %s\n' "$APP_DIR" >&2
  exit 1
fi
# shellcheck disable=SC1091,SC1090
if ! source "$SCRIPT_DIR/backup-env-parser.sh" 2>/dev/null \
  && ! source "$APP_DIR/backup-env-parser.sh" 2>/dev/null; then
  die "backup-env-parser.sh is missing next to deploy.sh and in $APP_DIR; refusing to deploy without the strict parser"
fi
if ! command -v parse_backup_env >/dev/null 2>&1; then
  die "backup-env-parser.sh failed to load (parse_backup_env not defined); refusing to deploy"
fi
# shellcheck disable=SC1091,SC1090
if ! source "$SCRIPT_DIR/backup-capacity.sh" 2>/dev/null \
  && ! source "$APP_DIR/backup-capacity.sh" 2>/dev/null; then
  die "backup-capacity.sh is missing next to deploy.sh and in $APP_DIR; refusing to deploy without the shared backup rules"
fi
if ! command -v age_header_has_recipient_stanza >/dev/null 2>&1; then
  die "backup-capacity.sh failed to load (age_header_has_recipient_stanza not defined); refusing to deploy"
fi

# N3: independent hard minimum for the production release bundle.
readonly RELEASE_HARD_MIN_COMPONENTS="deploy.sh deploy-lib.sh migrate.sh docker-compose.prod.yml ekowayhardware.Caddyfile \
backup.sh backup-capacity.sh backup-env-parser.sh restore.sh backup.env.example \
online-shopping-backup.service online-shopping-backup.timer online-shopping-backup-health.service \
online-shopping-backup-health.timer online-shopping-backup-notify.service notify-backup-failure.sh \
preflight-backup.sh check-backup-health.sh check-disk-usage.sh upgrade-postgres-cluster.sh \
online-shopping-disk-usage.service online-shopping-disk-usage.timer"
read -ra RELEASE_HARD_MIN_ARRAY <<< "$RELEASE_HARD_MIN_COMPONENTS"
readonly RELEASE_HARD_MIN_ARRAY

install_backup_components() {
  log "Installing encrypted backup components"
  # RELEASE_DIR is assigned in sourced deploy-lib.sh.
  # shellcheck disable=SC2153
  if ! install -m 0750 "$RELEASE_DIR/backup.sh" "$APP_DIR/backup.sh" \
    || ! install -m 0750 "$RELEASE_DIR/restore.sh" "$APP_DIR/restore.sh" \
    || ! install -m 0644 "$RELEASE_DIR/backup-capacity.sh" "$APP_DIR/backup-capacity.sh" \
    || ! install -m 0644 "$RELEASE_DIR/backup-env-parser.sh" "$APP_DIR/backup-env-parser.sh" \
    || ! install -m 0750 "$RELEASE_DIR/preflight-backup.sh" "$APP_DIR/preflight-backup.sh" \
    || ! install -m 0750 "$RELEASE_DIR/check-backup-health.sh" "$APP_DIR/check-backup-health.sh" \
    || ! install -m 0750 "$RELEASE_DIR/notify-backup-failure.sh" "$APP_DIR/notify-backup-failure.sh" \
    || ! install -m 0644 "$RELEASE_DIR/backup.env.example" "$APP_DIR/backup.env.example"; then
    log "WARNING: failed to install the encrypted backup scripts under $APP_DIR"
    log "         scheduled encrypted backups are NOT AVAILABLE; the application deployment continues"
    log "         investigate permissions/disk space, then reinstall the backup components manually"
    return 0
  fi
  if ! install -m 0644 "$RELEASE_DIR/online-shopping-backup.service" "$SYSTEMD_DIR/online-shopping-backup.service" \
    || ! install -m 0644 "$RELEASE_DIR/online-shopping-backup.timer" "$SYSTEMD_DIR/online-shopping-backup.timer" \
    || ! install -m 0644 "$RELEASE_DIR/online-shopping-backup-health.service" "$SYSTEMD_DIR/online-shopping-backup-health.service" \
    || ! install -m 0644 "$RELEASE_DIR/online-shopping-backup-health.timer" "$SYSTEMD_DIR/online-shopping-backup-health.timer" \
    || ! install -m 0644 "$RELEASE_DIR/online-shopping-backup-notify.service" "$SYSTEMD_DIR/online-shopping-backup-notify.service"; then
    log "WARNING: failed to install the backup systemd units into $SYSTEMD_DIR"
    log "         scheduled encrypted backups are NOT ACTIVE; the application deployment continues"
    return 0
  fi
  if ! systemctl daemon-reload; then
    log "WARNING: systemctl daemon-reload failed; scheduled encrypted backups are NOT ACTIVE"
    log "         the application deployment continues"
    return 0
  fi

  if [[ -f "$APP_DIR/backup.env" ]] \
    && parse_backup_env "$APP_DIR/backup.env" enforce_perms \
    && [[ -n "${BACKUP_AGE_RECIPIENT:-}" && -n "${BACKUP_RCLONE_REMOTE:-}" && -n "${BACKUP_RCLONE_PATH:-}" ]]; then
    if systemctl enable --now online-shopping-backup.timer >/dev/null 2>&1; then
      log "Scheduled encrypted backups timer ACTIVE; off-server VERIFICATION pending (runs after the stack is healthy)"
      if systemctl enable --now online-shopping-backup-health.timer >/dev/null 2>&1; then
        log "Backup health monitoring timer ACTIVE"
      else
        log "WARNING: online-shopping-backup-health.timer failed to enable; backup freshness will not be monitored"
      fi
    else
      log "WARNING: scheduled encrypted backups are NOT ACTIVE"
      log "         failed to enable online-shopping-backup.timer; the application deployment continues"
      log "         activate manually once systemd is healthy: systemctl enable --now online-shopping-backup.timer"
    fi
  else
    systemctl disable online-shopping-backup.timer >/dev/null 2>&1 || true
    systemctl stop online-shopping-backup.timer >/dev/null 2>&1 || true
    systemctl disable online-shopping-backup-health.timer >/dev/null 2>&1 || true
    systemctl stop online-shopping-backup-health.timer >/dev/null 2>&1 || true
    log "Scheduled encrypted backups installed but DISABLED: provision $APP_DIR/backup.env (root-owned, mode 0600)"
    log "with BACKUP_AGE_RECIPIENT, BACKUP_RCLONE_REMOTE and BACKUP_RCLONE_PATH to activate"
  fi
}

install_disk_usage_monitor() {
  log "Installing disk-usage monitor"
  if ! install -m 0750 "$RELEASE_DIR/check-disk-usage.sh" "$APP_DIR/check-disk-usage.sh" \
    || ! install -m 0644 "$RELEASE_DIR/online-shopping-disk-usage.service" "$SYSTEMD_DIR/online-shopping-disk-usage.service" \
    || ! install -m 0644 "$RELEASE_DIR/online-shopping-disk-usage.timer" "$SYSTEMD_DIR/online-shopping-disk-usage.timer"; then
    log "WARNING: failed to install the disk-usage monitor under $APP_DIR / $SYSTEMD_DIR"
    log "         disk usage will NOT be monitored; the application deployment continues"
    return 0
  fi
  if ! systemctl daemon-reload; then
    log "WARNING: systemctl daemon-reload failed; disk-usage monitoring is NOT ACTIVE"
    return 0
  fi
  if systemctl enable --now online-shopping-disk-usage.timer >/dev/null 2>&1; then
    log "Disk-usage monitoring timer ACTIVE (daily check of the root filesystem)"
  else
    log "WARNING: online-shopping-disk-usage.timer failed to enable; disk usage will not be monitored"
    log "         activate manually once systemd is healthy: systemctl enable --now online-shopping-disk-usage.timer"
  fi
}

verify_backup_components() {
  local rc status_file
  if [[ ! -x "$APP_DIR/backup.sh" ]]; then
    log "WARNING: no installed backup.sh to verify; scheduled encrypted backups are NOT VERIFIED"
    return 0
  fi
  set +e
  "$APP_DIR/backup.sh" >"$APP_DIR/backup-verify.log" 2>&1
  rc=$?
  set -e
  status_file="$APP_DIR/backup-status.json"
  if (( rc == 0 )) && [[ -f "$status_file" ]] \
    && grep -q '"status": "ok"' "$status_file" \
    && grep -q '"remote_destination_identifier": "' "$status_file"; then
    log "Scheduled encrypted backups ACTIVE and VERIFIED: a fresh backup succeeded to the off-server destination"
  else
    log "WARNING: scheduled encrypted backups are NOT VERIFIED"
    log "         the verification backup run failed; see $APP_DIR/backup-verify.log"
    log "         the timer may be enabled, but no fresh off-server backup has been proven yet"
    log "         investigate before relying on scheduled backups: /opt/online-shopping/backup.sh"
  fi
}

backup_existing_database() {
  local running inspect_rc inspect_err inspect_result inspect_lines i
  set +e
  inspect_result=$({
    set +e
    err_tmp=$(mktemp "${TMPDIR:-/tmp}/deploy-inspect.XXXXXX")
    running=$(docker inspect --format '{{.State.Running}}' online-shopping-db 2>"$err_tmp")
    inspect_rc=$?
    inspect_err=$(cat "$err_tmp" 2>/dev/null || true)
    rm -f -- "$err_tmp"
    printf '%s\n%s\n%s' "$inspect_rc" "$running" "$inspect_err"
  }) || true
  set -e
  mapfile -t inspect_lines <<<"${inspect_result:-}"$'\n'
  inspect_rc="${inspect_lines[0]:-}"
  running="${inspect_lines[1]:-}"
  inspect_err=""
  if (( ${#inspect_lines[@]} > 2 )); then
    for (( i = 2; i < ${#inspect_lines[@]} - 1; i++ )); do
      inspect_err+="${inspect_lines[$i]}"$'\n'
    done
    inspect_err="${inspect_err%$'\n'}"
  fi
  if (( inspect_rc != 0 )); then
    if grep -qiE 'no such (object|container)' <<<"$inspect_err"; then
      log "no database container present yet; skipping pre-deploy backup"
      return 0
    fi
    if grep -qiE 'cannot connect to the docker daemon|is the docker daemon running|permission denied|got permission denied' <<<"$inspect_err"; then
      die "pre-deploy backup failed: cannot reach the docker daemon ($inspect_err)"
    fi
    die "pre-deploy backup failed: docker inspect online-shopping-db reported: ${inspect_err:-<no stderr output>}"
  fi
  [[ -n "$running" ]] || die "pre-deploy backup failed: docker inspect online-shopping-db returned no running state"
  [[ "$running" == "true" ]] || { log "database container not running; skipping pre-deploy backup"; return 0; }

  install -d -m 0700 "$BACKUP_DIR"
  exec 8>"$APP_DIR/backup.lock"
  if ! flock -w "${DEPLOY_BACKUP_LOCK_TIMEOUT:-300}" 8; then
    die "pre-deploy backup could not acquire the backup lock within ${DEPLOY_BACKUP_LOCK_TIMEOUT:-300}s; a scheduled or manual backup may be stuck. Retry the deployment after it finishes or investigate."
  fi

  local recipient timestamp backup_tmp backup_path
  command -v age >/dev/null 2>&1 \
    || die "secure pre-deploy backup requires 'age' (install age first); refusing to write a plaintext dump"
  if ! parse_backup_env "$APP_DIR/backup.env" enforce_perms; then
    die "secure pre-deploy backup requires a valid root-only (mode 0600) $APP_DIR/backup.env; refusing to write a plaintext dump"
  fi
  [[ -n "${BACKUP_AGE_RECIPIENT:-}" ]] \
    || die "BACKUP_AGE_RECIPIENT is not set in $APP_DIR/backup.env; refusing to write a plaintext dump"
  recipient="$BACKUP_AGE_RECIPIENT"

  timestamp=$(date -u +%Y%m%dT%H%M%SZ)
  backup_path="$BACKUP_DIR/predeploy-$timestamp.dump.age"
  backup_tmp=$(mktemp "$BACKUP_DIR/.predeploy.XXXXXX")
  log "Creating encrypted local pre-deploy database backup (age only; no remote required)"
  log "Backing up database online_shopping"

  local -a pipeline_status predeploy_env=()
  if [[ -n "${BACKUP_DB_PASSWORD:-}" ]]; then
    export PGPASSWORD="$BACKUP_DB_PASSWORD"
    predeploy_env=(-e PGPASSWORD)
  fi
  set +e
  docker exec "${predeploy_env[@]}" online-shopping-db \
    pg_dump --format=custom --no-owner --no-acl -U shop_admin online_shopping \
    | age --encrypt --recipient "$recipient" --output "$backup_tmp"
  pipeline_status=("${PIPESTATUS[@]}")
  set -e

  if (( pipeline_status[1] != 0 && pipeline_status[1] != 141 )); then
    rm -f "$backup_tmp"
    exec 8>&-
    die "pre-deploy backup failed: age encryption failed (exit ${pipeline_status[1]}); deployment aborted"
  fi
  if (( pipeline_status[0] != 0 )); then
    rm -f "$backup_tmp"
    exec 8>&-
    die "pre-deploy backup failed: pg_dump failed (exit ${pipeline_status[0]}); deployment aborted"
  fi
  if (( pipeline_status[1] != 0 )); then
    rm -f "$backup_tmp"
    exec 8>&-
    die "pre-deploy backup failed: age encryption failed (exit ${pipeline_status[1]}); deployment aborted"
  fi
  if [[ ! -s "$backup_tmp" ]]; then
    rm -f "$backup_tmp"
    exec 8>&-
    die "pre-deploy backup failed: encrypted output is empty; deployment aborted"
  fi
  if ! head -c 100 "$backup_tmp" | grep -q '^age-encryption.org/v1'; then
    rm -f "$backup_tmp"
    exec 8>&-
    die "pre-deploy backup failed: encrypted output has no age header; deployment aborted"
  fi
  if ! age_header_has_recipient_stanza "$backup_tmp"; then
    rm -f "$backup_tmp"
    exec 8>&-
    die "pre-deploy backup failed: encrypted output does not contain a valid age X25519 recipient stanza; deployment aborted"
  fi

  chmod 0600 "$backup_tmp"
  mv -f "$backup_tmp" "$backup_path"
  log "Encrypted pre-deploy backup ready: $backup_path"

  if compgen -G "$BACKUP_DIR/predeploy-*.dump" >/dev/null 2>&1; then
    log "Removing legacy plaintext pre-deploy dumps from $BACKUP_DIR"
    rm -f -- "$BACKUP_DIR"/predeploy-*.dump
  fi

  local backups=() index
  mapfile -t backups < <(
    find "$BACKUP_DIR" -maxdepth 1 -type f \
      -name 'predeploy-[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]T[0-9][0-9][0-9][0-9][0-9][0-9]Z.dump.age' \
      -printf '%f\n' | sort -r
  )
  for ((index = 3; index < ${#backups[@]}; index++)); do
    rm -f -- "$BACKUP_DIR/${backups[$index]}"
    log "pruned pre-deploy backup ${backups[$index]}"
  done

  exec 8>&-
}

# Keep entrypoint behind a source guard so test-predeploy.sh and test-deploy.sh can source functions.
if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main_deploy "$@"
fi
