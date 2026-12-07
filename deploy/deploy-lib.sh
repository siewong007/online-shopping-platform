#!/usr/bin/env bash
# Shared deployment library sourced by deploy/deploy.sh and deploy/deploy-staging.sh.
# Caller scripts define environment/profile constants before invoking these functions.
# shellcheck disable=SC2154

log() { printf '[%s] %s\n' "${DEPLOY_LOG_PREFIX:-online-shopping-deploy}" "$*"; }
die() { printf '[%s] ERROR: %s\n' "${DEPLOY_LOG_PREFIX:-online-shopping-deploy}" "$*" >&2; exit 1; }

resolve_deploy_helper() {
  local name="$1"
  local script_dir="${SCRIPT_DIR:-$(cd "$(dirname "${BASH_SOURCE[0]}")" >/dev/null 2>&1 && pwd)}"
  if [[ -f "$script_dir/$name" ]]; then
    printf '%s\n' "$script_dir/$name"
    return 0
  fi
  if [[ -n "${APP_DIR:-}" && -f "$APP_DIR/$name" ]]; then
    printf '%s\n' "$APP_DIR/$name"
    return 0
  fi
  return 1
}

ensure_secrets() {
  if [[ ! -f "$SECRETS_FILE" ]]; then
    log "Generating persistent database and admin-seed secrets on the VPS"
    local secrets_tmp
    secrets_tmp=$(mktemp "$APP_DIR/.secrets.env.XXXXXX")
    printf 'POSTGRES_PASSWORD=%s\nADMIN_SEED_PASSWORD=%s\n' \
      "$(openssl rand -hex 32)" \
      "$(openssl rand -hex 16)" > "$secrets_tmp"
    chmod 0600 "$secrets_tmp"
    mv "$secrets_tmp" "$SECRETS_FILE"
  fi

  chmod 0600 "$SECRETS_FILE"
  set -a
  # This root-owned file is generated immediately above.
  # shellcheck disable=SC1090
  source "$SECRETS_FILE"
  set +a

  [[ "${POSTGRES_PASSWORD:-}" =~ ^[A-Za-z0-9]{32,}$ ]] \
    || die "POSTGRES_PASSWORD in $SECRETS_FILE must be at least 32 hex characters"
  [[ "${ADMIN_SEED_PASSWORD:-}" =~ ^[A-Za-z0-9]{16,}$ ]] \
    || die "ADMIN_SEED_PASSWORD in $SECRETS_FILE must be at least 16 hex characters"

  if [[ ! -f "$ADMIN_PASSWORD_FILE" ]]; then
    printf 'username=admin\npassword=%s\ngenerated at %s\n' \
      "$ADMIN_SEED_PASSWORD" "$(date -u +%FT%TZ)" > "$ADMIN_PASSWORD_FILE"
    chmod 0600 "$ADMIN_PASSWORD_FILE"
    log "Initial admin credential written to $ADMIN_PASSWORD_FILE (root-only)"
  fi
}

install_release_files() {
  install -m 0644 "$RELEASE_DIR/docker-compose.prod.yml" "$COMPOSE_FILE"
  install -m 0750 "$RELEASE_DIR/deploy.sh" "$APP_DIR/deploy.sh"
  install -m 0644 "$RELEASE_DIR/deploy-lib.sh" "$APP_DIR/deploy-lib.sh"
  install -m 0750 "$RELEASE_DIR/migrate.sh" "$APP_DIR/migrate.sh"
  # The official PostgreSQL entrypoint processes these files as its non-root
  # postgres user, so this read-only directory must be traversable by it.
  install -d -m 0755 "$APP_DIR/initdb"
  rm -f -- "$APP_DIR/initdb"/*.sql
  install -m 0644 "$RELEASE_DIR"/initdb/*.sql "$APP_DIR/initdb/"
}

load_release_images() {
  log "Loading application images for $TAG"
  gzip -dc "$RELEASE_DIR/images/backend.tar.gz" | docker load >/dev/null
  gzip -dc "$RELEASE_DIR/images/frontend.tar.gz" | docker load >/dev/null
  docker image inspect "$BACKEND_IMAGE_REPO:$TAG" >/dev/null
  docker image inspect "$FRONTEND_IMAGE_REPO:$TAG" >/dev/null
  [[ $(docker image inspect --format '{{.Architecture}}' "$BACKEND_IMAGE_REPO:$TAG") == amd64 ]] \
    || die "backend image architecture is not amd64"
  [[ $(docker image inspect --format '{{.Architecture}}' "$FRONTEND_IMAGE_REPO:$TAG") == amd64 ]] \
    || die "frontend image architecture is not amd64"

  local pg_tag="${POSTGRES_IMAGE_TAG:-19beta1}"
  if ! docker image inspect "postgres:${pg_tag}" >/dev/null 2>&1; then
    log "Pulling postgres:${pg_tag} (first deployment only)"
    docker pull "postgres:${pg_tag}" >/dev/null
  fi
}

compose() {
  local -a extra=()
  if [[ "${COMPOSE_PROJECT:-}" == "online-shopping" && -f /opt/vps-infra/overrides/ekoway.resource.yml ]]; then
    extra+=(--file /opt/vps-infra/overrides/ekoway.resource.yml)
  fi
  docker compose \
    --project-name "$COMPOSE_PROJECT" \
    --file "$COMPOSE_FILE" \
    "${extra[@]}" \
    "$@"
}

container_health() {
  docker inspect \
    --format '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' \
    "$1" 2>/dev/null || true
}

wait_for_healthy() {
  local container=$1
  local deadline=$((SECONDS + 180))
  local status
  while (( SECONDS < deadline )); do
    status=$(container_health "$container")
    case "$status" in
      healthy) log "$container is healthy"; return 0 ;;
      exited|dead|unhealthy) log "$container entered state: $status"; return 1 ;;
    esac
    sleep 3
  done
  log "$container did not become healthy before the timeout (last state: ${status:-missing})"
  return 1
}

apply_pending_migrations() {
  local migrate_script
  migrate_script=$(resolve_deploy_helper "migrate.sh") \
    || die "migrate.sh is missing next to deploy.sh and in $APP_DIR"

  local -a migrate_args=(
    --psql-cmd "docker compose --project-name $COMPOSE_PROJECT --file $COMPOSE_FILE exec -T postgres psql -U shop_admin -d online_shopping"
    --migrations-dir "$APP_DIR/initdb"
    --quiet
  )
  if [[ -f "$APP_DIR/initdb/seed.sql" ]]; then
    migrate_args+=(--seed-on-init "$APP_DIR/initdb/seed.sql")
  fi

  bash "$migrate_script" "${migrate_args[@]}"
}

deploy_tag() {
  local target_tag=$1
  local run_migrations=${2:-yes}
  export IMAGE_TAG=$target_tag
  compose config >/dev/null || return 1
  compose up --detach postgres || return 1
  wait_for_healthy "$DB_CONTAINER" || return 1
  if [[ "$run_migrations" == yes ]]; then
    apply_pending_migrations || return 1
  fi
  compose up --detach --remove-orphans backend frontend || return 1
  wait_for_healthy "$BACKEND_CONTAINER" || return 1
  wait_for_healthy "$FRONTEND_CONTAINER" || return 1
  curl -fsS "http://127.0.0.1:${BACKEND_PORT}/api/health" >/dev/null || return 1
  curl -fsS "http://127.0.0.1:${FRONTEND_PORT}/health" >/dev/null || return 1
}

show_diagnostics() {
  compose ps >&2 || true
  compose logs --no-color --tail 100 postgres backend frontend >&2 || true
}

_configure_caddy_locked() {
  local site_tmp main_backup site_backup=""
  site_tmp=$(mktemp "$APP_DIR/.${CADDY_SOURCE_SITE_NAME}.XXXXXX")
  main_backup=$(mktemp "$APP_DIR/.Caddyfile.XXXXXX")
  cp -p "$CADDY_FILE" "$main_backup"
  if [[ -f "$CADDY_SITE_FILE" ]]; then
    site_backup=$(mktemp "$APP_DIR/.${CADDY_SOURCE_SITE_NAME}.previous.XXXXXX")
    cp -p "$CADDY_SITE_FILE" "$site_backup"
  fi

  install -m 0644 "$RELEASE_DIR/$CADDY_SOURCE_SITE_NAME" "$site_tmp"

  if [[ -n "${CADDY_BASIC_AUTH_HASH_FILE:-}" ]]; then
    local hash_file HASH site_content prefix suffix
    hash_file="$CADDY_BASIC_AUTH_HASH_FILE"
    if [[ ! -s "$hash_file" ]]; then
      log "ERROR: missing $hash_file — create with: caddy hash-password --plaintext '…' > $hash_file" >&2
      rm -f "$site_tmp" "$main_backup" "$site_backup"
      return 1
    fi
    HASH=$(tr -d '\r\n' < "$hash_file")
    site_content=$(<"$site_tmp")
    if [[ "$site_content" != *"__STAGING_BASIC_AUTH_HASH__"* ]]; then
      log "ERROR: placeholder __STAGING_BASIC_AUTH_HASH__ missing in $site_tmp" >&2
      rm -f "$site_tmp" "$main_backup" "$site_backup"
      return 1
    fi
    prefix="${site_content%%__STAGING_BASIC_AUTH_HASH__*}"
    suffix="${site_content#*__STAGING_BASIC_AUTH_HASH__}"
    while [[ "$suffix" == *"__STAGING_BASIC_AUTH_HASH__"* ]]; do
      suffix="${suffix%%__STAGING_BASIC_AUTH_HASH__*}${HASH}${suffix#*__STAGING_BASIC_AUTH_HASH__}"
    done
    printf '%s%s%s\n' "$prefix" "$HASH" "$suffix" > "$site_tmp"
  fi

  if getent group caddy >/dev/null 2>&1; then
    install -m 0640 -g caddy "$site_tmp" "$CADDY_SITE_FILE"
  else
    install -m 0644 "$site_tmp" "$CADDY_SITE_FILE"
  fi
  if ! grep -Fqx "import $CADDY_SITE_FILE" "$CADDY_FILE"; then
    printf '\n# %s\nimport %s\n' "$CADDY_MANAGED_COMMENT" "$CADDY_SITE_FILE" >> "$CADDY_FILE"
  fi

  if ! caddy validate --config "$CADDY_FILE"; then
    cp -p "$main_backup" "$CADDY_FILE"
    if [[ -n "$site_backup" ]]; then
      cp -p "$site_backup" "$CADDY_SITE_FILE"
    else
      rm -f "$CADDY_SITE_FILE"
    fi
    rm -f "$site_tmp" "$main_backup" "$site_backup"
    return 1
  fi

  if ! systemctl reload caddy; then
    cp -p "$main_backup" "$CADDY_FILE"
    if [[ -n "$site_backup" ]]; then
      cp -p "$site_backup" "$CADDY_SITE_FILE"
    else
      rm -f "$CADDY_SITE_FILE"
    fi
    systemctl reload caddy || true
    rm -f "$site_tmp" "$main_backup" "$site_backup"
    return 1
  fi

  rm -f "$site_tmp" "$main_backup"
  [[ -n "$site_backup" ]] && rm -f "$site_backup"
  return 0
}

configure_caddy() {
  local rc=0
  install -d -m 0755 "$(dirname "$CADDY_LOCK_FILE")"
  exec 7>"$CADDY_LOCK_FILE"
  flock 7
  _configure_caddy_locked || rc=$?
  exec 7>&-
  return "$rc"
}

cleanup_old_releases() {
  local keep_current=$1 keep_previous=$2 directory basename
  # RELEASES_DIR is defined in the sourcing deploy.sh / deploy-staging.sh.
  # shellcheck disable=SC2153
  for directory in "$RELEASES_DIR"/*; do
    [[ -d "$directory" ]] || continue
    basename=${directory##*/}
    if [[ "$basename" != "$keep_current" && "$basename" != "$keep_previous" ]]; then
      rm -rf -- "$directory"
    fi
  done
}

cleanup_old_images() {
  local repository=$1 keep_current=$2 keep_previous=$3 image_tag
  while IFS= read -r image_tag; do
    [[ -n "$image_tag" && "$image_tag" != '<none>' ]] || continue
    if [[ "$image_tag" != "$keep_current" && "$image_tag" != "$keep_previous" ]]; then
      docker image rm "$repository:$image_tag" >/dev/null 2>&1 || true
    fi
  done < <(docker image ls "$repository" --format '{{.Tag}}')
}

verify_release_payload() {
  local dir="$1" missing=0 count=0 component src target
  local min_count=${#RELEASE_HARD_MIN_ARRAY[@]}

  for component in "${RELEASE_HARD_MIN_ARRAY[@]}"; do
    if [[ ! -f "$dir/$component" ]]; then
      log "release payload is missing $component"
      missing=1
    fi
  done
  if [[ ! -f "$dir/release-components.txt" ]]; then
    log "release payload is missing release-components.txt"
    missing=1
  else
    while IFS=$'\t' read -r src target || [[ -n "$src" ]]; do
      [[ -n "$src" ]] || continue
      if [[ -z "$target" ]]; then
        log "release-components.txt contains a malformed line (no TAB-separated target): '$src'"
        missing=1
        continue
      fi
      count=$((count + 1))
      if [[ ! -f "$dir/$target" ]]; then
        log "release payload is missing $target"
        missing=1
      fi
    done < "$dir/release-components.txt"
    if (( count < min_count )); then
      log "release-components.txt declares only $count components (independent minimum $min_count); the manifest is empty, truncated or malformed"
      missing=1
    fi
  fi
  [[ -f "$dir/SHA256SUMS" ]] || { log "release payload is missing SHA256SUMS"; missing=1; }
  [[ -f "$dir/images/backend.tar.gz" ]] || { log "release payload is missing images/backend.tar.gz"; missing=1; }
  [[ -f "$dir/images/frontend.tar.gz" ]] || { log "release payload is missing images/frontend.tar.gz"; missing=1; }
  [[ -d "$dir/initdb" ]] || { log "release payload is missing initdb/"; missing=1; }
  if (( missing != 0 )); then
    die "release bundle is missing required components; refusing to deploy"
  fi
}

main_deploy() {
  local TAG="${1:-}" RELEASE_DIR="${2:-}"

  [[ $EUID -eq 0 ]] || die "run this script as root (sudo)"
  [[ "$TAG" =~ ^[0-9a-f]{7,40}$ ]] || die "image tag must be a 7-to-40-character lowercase hex git ref"
  [[ -n "$RELEASE_DIR" && -d "$RELEASE_DIR" ]] || die "release directory does not exist: $RELEASE_DIR"

  install -d -m 0750 "$APP_DIR" "$RELEASES_DIR"
  exec 9>"$LOCK_FILE"
  flock -n 9 || die "another online-shopping deployment is already running"

  verify_release_payload "$RELEASE_DIR"

  (
    cd "$RELEASE_DIR"
    sha256sum --check SHA256SUMS
  ) || die "release checksum verification failed"

  command -v docker >/dev/null 2>&1 || die "docker is not installed on this host"
  docker compose version >/dev/null 2>&1 || die "docker compose plugin is not installed on this host"
  command -v caddy >/dev/null 2>&1 || die "host Caddy is missing"
  [[ -f "$CADDY_FILE" ]] || die "host Caddyfile is missing: $CADDY_FILE"

  ensure_secrets
  backup_existing_database
  install_release_files
  install_backup_components
  install_disk_usage_monitor
  load_release_images

  previous_tag=""
  if [[ -s "$CURRENT_TAG_FILE" ]]; then
    read -r previous_tag < "$CURRENT_TAG_FILE"
    [[ "$previous_tag" =~ ^[0-9a-f]{7,40}$ ]] || previous_tag=""
  fi

  log "Starting release $TAG"
  if deploy_tag "$TAG" && configure_caddy; then
    printf '%s\n' "$TAG" > "$CURRENT_TAG_FILE"
    chmod 0600 "$CURRENT_TAG_FILE"
    cleanup_old_images "$BACKEND_IMAGE_REPO" "$TAG" "$previous_tag"
    cleanup_old_images "$FRONTEND_IMAGE_REPO" "$TAG" "$previous_tag"
    cleanup_old_releases "$TAG" "$previous_tag"
    log "Release $TAG is healthy on localhost:${BACKEND_PORT} and localhost:${FRONTEND_PORT}"
    log "Caddy is configured for $PUBLIC_URL"
    verify_backup_components
    exit 0
  fi

  log "Release $TAG failed; collecting diagnostics"
  export IMAGE_TAG=$TAG
  show_diagnostics

  if [[ -n "$previous_tag" ]] \
    && docker image inspect "$BACKEND_IMAGE_REPO:$previous_tag" >/dev/null 2>&1 \
    && docker image inspect "$FRONTEND_IMAGE_REPO:$previous_tag" >/dev/null 2>&1; then
    log "Rolling application containers back to $previous_tag"
    if [[ -f "$RELEASES_DIR/$previous_tag/docker-compose.prod.yml" ]]; then
      install -m 0644 "$RELEASES_DIR/$previous_tag/docker-compose.prod.yml" "$COMPOSE_FILE"
    fi
    if deploy_tag "$previous_tag" no; then
      log "Rollback succeeded"
    else
      log "Rollback failed; manual intervention is required"
      show_diagnostics
    fi
  else
    log "No complete previous release is available for automatic rollback"
    compose stop backend frontend >/dev/null 2>&1 || true
  fi

  die "deployment failed"
}
