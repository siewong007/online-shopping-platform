#!/usr/bin/env bash
# Deploy online-shopping-platform (staging) on the AIC cloud VPS.
#
# Usage (as root):
#   deploy.sh <7-to-40-char-hex-git-ref> <extracted-release-directory>
set -Eeuo pipefail
umask 077

# Profile constants are consumed by sourced deploy-lib.sh; DEPLOY_* overrides support tests.
# shellcheck disable=SC2034
readonly DEPLOY_LOG_PREFIX="online-shopping-staging-deploy"
readonly APP_DIR="${DEPLOY_APP_DIR:-/opt/online-shopping-staging}"
readonly RELEASES_DIR="${DEPLOY_RELEASES_DIR:-$APP_DIR/releases}"
readonly COMPOSE_FILE="${DEPLOY_COMPOSE_FILE:-$APP_DIR/docker-compose.prod.yml}"
readonly SECRETS_FILE="${DEPLOY_SECRETS_FILE:-$APP_DIR/secrets.env}"
readonly CURRENT_TAG_FILE="${DEPLOY_CURRENT_TAG_FILE:-$APP_DIR/current-tag}"
readonly ADMIN_PASSWORD_FILE="${DEPLOY_ADMIN_PASSWORD_FILE:-$APP_DIR/initial-admin-password}"
readonly LOCK_FILE="${DEPLOY_LOCK_FILE:-$APP_DIR/deploy.lock}"
readonly CADDY_LOCK_FILE="${DEPLOY_CADDY_LOCK_FILE:-/run/lock/online-shopping-caddy.lock}"
readonly CADDY_FILE=/etc/caddy/Caddyfile
readonly CADDY_SITE_FILE=/etc/caddy/ekowayhardware-staging.Caddyfile
readonly CADDY_SOURCE_SITE_NAME="ekowayhardware-staging.Caddyfile"
readonly CADDY_MANAGED_COMMENT="online-shopping STAGING (managed by /opt/online-shopping-staging/deploy.sh)"
readonly CADDY_BASIC_AUTH_HASH_FILE="${DEPLOY_BASIC_AUTH_HASH_FILE:-$APP_DIR/basic-auth.hash}"
readonly COMPOSE_PROJECT="online-shopping-staging"
readonly DB_CONTAINER="online-shopping-staging-db"
readonly BACKEND_CONTAINER="online-shopping-staging-backend"
readonly FRONTEND_CONTAINER="online-shopping-staging-frontend"
readonly BACKEND_IMAGE_REPO="online-shopping-staging-backend"
readonly FRONTEND_IMAGE_REPO="online-shopping-staging-frontend"
readonly BACKEND_PORT=4002
readonly FRONTEND_PORT=8084
readonly PUBLIC_URL="https://staging.ekowayhardware.com"
readonly POSTGRES_IMAGE_TAG="19beta1"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" >/dev/null 2>&1 && pwd)"

# shellcheck disable=SC1091,SC1090
if ! source "$SCRIPT_DIR/deploy-lib.sh" 2>/dev/null \
  && ! source "$APP_DIR/deploy-lib.sh" 2>/dev/null; then
  printf '[online-shopping-staging-deploy] ERROR: deploy-lib.sh is missing next to deploy.sh and in %s\n' "$APP_DIR" >&2
  exit 1
fi

readonly RELEASE_HARD_MIN_COMPONENTS="deploy.sh deploy-lib.sh migrate.sh docker-compose.prod.yml ekowayhardware-staging.Caddyfile"
read -ra RELEASE_HARD_MIN_ARRAY <<< "$RELEASE_HARD_MIN_COMPONENTS"
readonly RELEASE_HARD_MIN_ARRAY

install_backup_components() {
  log "Staging: backup systemd units intentionally NOT installed"
  return 0
}

install_disk_usage_monitor() {
  log "Staging: disk-usage systemd monitor intentionally NOT installed"
  return 0
}

verify_backup_components() {
  log "Staging: skipping off-server backup verification"
  return 0
}

backup_existing_database() {
  log "Staging: skipping pre-deploy database backup"
  return 0
}

# Keep entrypoint behind a source guard so tests can source staging helpers without running main_deploy.
if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  # Frozen with envctl (hotel-app-rust "Staging power" workflow): skip, successfully,
  # without touching containers. The VPS also stops any frozen container that starts.
  if [[ -e "${ENVCTL_FROZEN_DIR:-/etc/envctl/frozen}/online-shopping-staging" ]]; then
    printf '[%s] online-shopping-staging is frozen (envctl): deploy skipped. Turn it on first with hotel-app-rust Actions -> Staging power (online-shopping-staging, on).\n' "$DEPLOY_LOG_PREFIX"
    exit 0
  fi
  main_deploy "$@"
fi
