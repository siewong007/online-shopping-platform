# Operations Runbook

Production backup, disaster restore, and PostgreSQL cluster upgrade procedures for **Ekoway Hardware** (`ekowayhardware.com`). This document contains no secrets.

---

## 1. Encrypted Off-Server Backups & Restore (`P0-BKP-01`)

### Architecture

```
systemd timer (02:30 UTC) ──┐
manual (root) ──────────────┼──► /opt/online-shopping/backup.sh
                            │        │  flock on backup.lock (no two dumps overlap)
                            ▼        ▼
                        pg_dump → age → online-shopping-<UTC>-<daily|weekly>.dump.age
                             │        │  mode 0600, atomic rename, .sha256 sidecar, rclone copy
                             │        │  + provider-independent SHA-256 download verification
                             ▼        ▼
                       deploy.sh pre-deploy safety: local age-encrypted predeploy-*.dump.age
                       (pg_dump → age only — no rclone/network; works even if the remote is down;
                        waits on the backup lock with a BOUNDED timeout)
```

Restore (`deploy/restore.sh`) runs `pg_restore --clean --if-exists --single-transaction --exit-on-error` — the whole restore is **one transaction**, so a mid-restore failure rolls the target back to its previous state. The archive restored by `scripts/restore-proof.sh` is **downloaded back from the remote** (the local upload copy is deleted first), proving the stored object is restorable, not just the local file.

The server only ever holds the **age public recipient**. The matching **private identity is held off-server by the owner** and is used only during a restore.

### Runtime configuration

Real file: `/opt/online-shopping/backup.env` (root, mode `0600`). Template in Git: `deploy/backup.env.example`.

| Variable | Meaning |
|---|---|
| `BACKUP_AGE_RECIPIENT` | `age` public recipient (public material) |
| `BACKUP_RCLONE_REMOTE` | `rclone` remote name (credentials live in `/root/.config/rclone/rclone.conf`) |
| `BACKUP_RCLONE_PATH` | Destination directory on that remote |
| `BACKUP_RCLONE_CONTIMEOUT` | Connect timeout for every `rclone` call (default `15s`) |
| `BACKUP_RCLONE_TIMEOUT` | Overall timeout for every `rclone` call (default `120s`) |
| `BACKUP_DB_PASSWORD` | Optional; handed to the dump via `docker exec -e PGPASSWORD`, never argv |
| `BACKUP_LOCAL_DIR` | Local encrypted archive dir (default `/opt/online-shopping/backups`) |
| `BACKUP_LOCAL_RETENTION_COUNT` | Local encrypted copies to keep (default `3`) |
| `BACKUP_REMOTE_DAILY_RETENTION` | Remote daily tier to keep (default `14`) |
| `BACKUP_REMOTE_WEEKLY_RETENTION` | Remote weekly tier to keep (default `8`) |
| `BACKUP_WEEKLY_DAY` | Day of week for weekly tier, `1`=Mon..`7`=Sun (default `7`) |
| `BACKUP_DB_CONTAINER` / `BACKUP_DB_USER` / `BACKUP_DB_NAME` | Source database (defaults match production) |
| `BACKUP_NOTIFY_HOOK` | Optional executable path invoked as `<hook> backup_failed <status-file> <category>` on failure; leave unset to rely on the marker + `CRITICAL` journal entry |

The config file is loaded by a **strict `KEY=VALUE` parser** (`deploy/backup-env-parser.sh`) — never `source`d as shell code — and must be root-owned with mode `0600` when running as root. **Inline comments are NOT stripped**: write notes on their own `#` lines and never after a value. The backup **fails closed**: if the recipient, remote, or path are missing, it errors out instead of producing an unencrypted or local-only archive.

### Dependency setup (production, once)

```bash
apt-get install -y age rclone          # plus docker (already present)
sudo -s
mkdir -p /root/.config/rclone && chmod 0700 /root/.config/rclone
rclone config                           # create the owner's remote
chmod 0600 /root/.config/rclone/rclone.conf

age-keygen -o /root/ekoway-backup-age-identity.txt   # SECRET — copy OFF the server
chmod 0600 /root/ekoway-backup-age-identity.txt
age-keygen -y /root/ekoway-backup-age-identity.txt   # prints the public recipient
# Put the recipient into /opt/online-shopping/backup.env, then delete the private copy:
rm /root/ekoway-backup-age-identity.txt
```

### Deploy integration & pre-deploy safety

`deploy/deploy.sh` requires the release bundle to ship every component listed in `deploy/release-components.txt`, installs scripts and systemd units into `/opt/online-shopping/` and `/etc/systemd/system/`, and runs `systemctl daemon-reload`. It enables `online-shopping-backup.timer` only when a root-owned, mode-`0600` `backup.env` already contains the recipient, remote, and path; otherwise units are installed disabled.

- Backup-component **install failures never abort an otherwise good application deploy** (reported prominently as `NOT AVAILABLE` / `NOT ACTIVE`).
- Merely enabling the timer is logged as `"timer ACTIVE; verification pending"`. After the stack is healthy, `deploy.sh` executes the installed pipeline (`verify_backup_components`); only a fresh `status: ok` with a non-null remote destination logs `"ACTIVE and VERIFIED"`.
- The deploy-time pre-deploy safety backup is **local age-encrypted only** (`predeploy-*.dump.age`, newest 3 kept) and **fails closed**: if `age` is missing, `BACKUP_AGE_RECIPIENT` is missing/invalid, the Docker daemon is unreachable, or the backup lock cannot be acquired within `DEPLOY_BACKUP_LOCK_TIMEOUT` (default `300s`), `deploy.sh` aborts rather than write a plaintext dump.

### Preflight, manual run, and status checks

```bash
# Host readiness check (read-only against DB/remote)
sudo /opt/online-shopping/preflight-backup.sh

# Enable and inspect timers
sudo systemctl enable --now online-shopping-backup.timer
systemctl is-enabled online-shopping-backup.timer
systemctl status online-shopping-backup.timer
systemctl list-timers | grep online-shopping-backup

# Manual encrypted backup + remote verification
sudo /opt/online-shopping/backup.sh
rclone lsf --files-only <remote>:<path>/
rclone size <remote>:<path>/
cat /opt/online-shopping/backup-status.json
```

`/opt/online-shopping/backup-status.json` is written atomically. Monitoring should treat anything other than `"status": "ok"` as unprotected:
- `status: "running"` is written immediately upon lock acquisition so a crashed/killed job can never leave a stale `ok`.
- `status: "ok"` is written only after remote upload and verification succeed.
- `status: "error"` records `error_category` (`config`, `db_unavailable`, `dump_failed`, `encrypt_failed`, `upload_failed`, `upload_verify_failed`, `interrupted`, `unexpected_error`, etc.).
- `duration_seconds` records the measured baseline used to tune `TimeoutStartSec` via `sudo systemctl edit online-shopping-backup.service`.

### Failure visibility

Every non-zero backup or health-check exit triggers `online-shopping-backup-notify.service` (`deploy/notify-backup-failure.sh`), which:
1. Writes `/opt/online-shopping/backup-failure.marker` (mode `0600`) with `notified_at`, `category`, `status_file`, and `hook`.
2. Emits a `CRITICAL` syslog/journal entry (`logger -p user.crit`).
3. Executes `BACKUP_NOTIFY_HOOK backup_failed <status-file> <category>` if configured.

Weekly or alert-response staff check:

```bash
sudo test -e /opt/online-shopping/backup-failure.marker \
  && echo "A BACKUP FAILED SINCE THE LAST CHECK — see /opt/online-shopping/backup-status.json" \
  || echo "no backup failure marker"
sudo systemctl status online-shopping-backup.service
sudo journalctl -p crit -u online-shopping-backup.service -u online-shopping-backup-health.service -n 20
```

After fixing the root cause, run a manual backup and remove the marker only once `backup-status.json` shows `"status": "ok"`.

### Isolated restore proof

On any Linux host with Docker, `age`, and `rclone`:

```bash
bash scripts/restore-proof.sh
bash scripts/test-restore-proof-negative.sh   # empty/damaged/wrong-source targets must FAIL
bash scripts/test-restore-atomicity.sh        # injected mid-restore failure leaves target unchanged
```

### Disaster restore procedure

1. Obtain the off-server `age` private identity and the latest `online-shopping-*.dump.age` from the remote.
2. Provision a running Postgres container matching the archive's major/beta server version (`postgres:19beta1` in `deploy/docker-compose.prod.yml`; container `online-shopping-db`).
3. Verify the archive read-only first:
   ```bash
   PGPASSWORD=... /opt/online-shopping/restore.sh --verify online-shopping-....dump.age \
     --identity /path/to/ekoway-backup-age.txt --container online-shopping-db
   ```
4. Execute the guarded destructive restore (all target flags must be bare identifiers; production requires canonical names and `--confirm-production`):
   ```bash
   export PGPASSWORD=...   # from /opt/online-shopping/secrets.env
   /opt/online-shopping/restore.sh --restore online-shopping-....dump.age \
     --container online-shopping-db --database online_shopping --db-user shop_admin \
     --identity /path/to/ekoway-backup-age.txt --destroy-target --target-kind production \
     --confirm-production "RESTORE online_shopping"
   ```
   Guardrails validate before decryption; `pg_restore --clean --if-exists --single-transaction --exit-on-error` rolls back on mid-restore errors; post-restore checks verify the readiness schema and `app_schema_migrations` ledger.
5. Restart backend/frontend containers so the application reconnects.

#### Fresh or replacement host sequence (`D3`)

When `online-shopping-db` does not exist yet on a replacement host, `restore.sh` fails closed with `target_resolution_failed`:
1. Start the canonical `online-shopping-db` container cleanly first (no restore yet).
2. Create a separate isolated target (`--container online-shopping-db-restore --database restore_proof --target-kind isolated`) and restore into it.
3. Validate parity and readiness checks against the isolated target.
4. Promote only after validation (re-run with `--target-kind production --confirm-production "RESTORE online_shopping"` or dump/restore into `online_shopping`).
5. Restart backend/frontend containers and confirm `/api/health`.

### Key custody, retention, and troubleshooting

- **Key custody**: keep the `age` private identity off-server only (never in Git, never on the VPS, never in the backup bucket). `secrets.env` is not included in database backups.
- **Retention**: keeps `BACKUP_LOCAL_RETENTION_COUNT` (default `3`) locally, and `BACKUP_REMOTE_DAILY_RETENTION` (`14`) + `BACKUP_REMOTE_WEEKLY_RETENTION` (`8`) remotely, ordered deterministically by ISO timestamp in the filename. Pruning only runs after remote size + SHA-256 verification succeeds.

| Code / `error_category` | Cause / Fix |
|---|---|
| `config` | `backup.env` missing, malformed, or wrong permissions (must be root-owned mode `0600`) |
| `db_unavailable` | `online-shopping-db` not running; check `docker ps` |
| `dump_failed` | `pg_dump` errored; check `journalctl -u online-shopping-backup.service` |
| `encrypt_failed` | `age` errored; verify `BACKUP_AGE_RECIPIENT` |
| `upload_failed` / `upload_verify_failed` | `rclone` copy, size, or SHA-256 download check failed; inspect remote connectivity |
| `already_running` / `interrupted` / `running` | Lock held, signal caught, or process killed (`running` is never treated as `ok`) |
| `missing_target` / `invalid_target` / `production_confirmation_required` | Missing or non-canonical restore flags / missing `--confirm-production` |
| `target_resolution_failed` | Target container not found by `docker inspect` (follow fresh-host sequence `D3`) |
| `archive_not_restorable` / `insufficient_staging_space` / `restore_failed` / `restore_verify_failed` | Corrupt dump/wrong key, < 2x archive size free, SQL restore error (rolled back), or missing schema/ledger |

---

## 2. PostgreSQL Cluster Upgrade Runbook (`19beta1` → Newer Catalog Version or PG 18 GA)

Same-major PostgreSQL beta releases can change `CATALOG_VERSION_NO` (for example `19beta1` `202605131` → `19beta3` `202607272`), and moving to the stable GA release (`18`) likewise crosses an on-disk catalog boundary. When that happens, PostgreSQL refuses to mount the existing data directory (`FATAL: database files are incompatible with server`). Moving across any major/catalog-version boundary requires **dump → fresh cluster → restore**, automated by `scripts/upgrade-postgres-cluster.sh` and `.github/workflows/pg-upgrade.yml`.

### PostgreSQL 18 GA Migration Readiness (Current Pin: `postgres:19beta1`)

Production, staging, CI, and local development currently keep `postgres:19beta1` pinned intentionally. Because PostgreSQL 19 is pre-GA beta software, plan the convergence to **PostgreSQL 18 GA** (`postgres:18` or `postgres:18.x`) during a maintenance window rather than remaining permanently on a beta engine:

1. **Before switching**: keep all migrations purely standard PostgreSQL SQL/PLpgSQL compatible with PG 18+ (no PG 19-only syntax).
2. **Backup/dump invariant**: `upgrade-postgres-cluster.sh` acquires `backup.lock`, pre-pulls the target engine, **stops `frontend` and `backend` before taking `pg_dump -Fc`** so no writes slip in between dump and volume swap, retains a raw tarball snapshot (`chmod 0700` staging directory) during the soak window, and encrypts the pre-upgrade dump with `age` once restore and verification succeed.
3. **Executing the cutover**: dispatch `.github/workflows/pg-upgrade.yml` first with `environment=staging` (which upgrades staging and flips staging pins), then with `environment=production` (which upgrades production and flips production/shared pins).
4. **Admin session & deploy cadence**: admin Bearer sessions now enforce a `2h` idle timeout (`admin_sessions.last_seen_at`) and `24h` maximum lifetime; production deploys in `.github/workflows/deploy.yml` chain automatically after `Deploy staging` succeeds on `master`.

### What `scripts/upgrade-postgres-cluster.sh` does

1. **Preflight** (read-only with `DRY_RUN=1`): checks root, layout, healthy containers, distinct tags, and ≥ 512 MB free disk.
2. **Lock & pre-pull**: acquires the shared `backup.lock` and pre-pulls the target Postgres image before stopping traffic.
3. **Quiesced dump**: stops `frontend` and `backend` BEFORE running `pg_dump -Fc` of `online_shopping`, verifies with `pg_restore -l` (must contain `TABLE DATA`), writes an `age`-encrypted archival copy when configured, and rolls back to starting the app stack if dump fails.
4. **Volume snapshot**: stops Postgres and writes a rollback tar archive (`/opt/online-shopping/pgdata-<oldtag>-<ts>.tar.gz`).
5. **Engine flip & fresh initdb**: updates the tag in the live `docker-compose.prod.yml` (keeping `.bak-<ts>`), drops the old volume, and starts the new engine (roles/passwords come from compose env).
6. **Restore & verify**: runs `pg_restore --exit-on-error` + `ANALYZE`, starts the stack, and gates on container healthchecks plus loopback `/api/health`.
7. **Auto-rollback**: any failure after step 5 restores `.bak-<ts>`, recreates the old volume from the tar snapshot, and restarts the old engine.

### Window procedure

The preferred path is the manual GitHub Actions workflow `.github/workflows/pg-upgrade.yml` (type `UPGRADE POSTGRES` to confirm), which runs `DRY_RUN=1` preflight, executes the upgrade on the VPS, and commits the matching tag pin flip in Git. To run directly on the VPS:

```bash
# 1. Read-only preflight
sudo DRY_RUN=1 bash /opt/online-shopping/releases/"$(cat /opt/online-shopping/current-tag)"/upgrade-postgres-cluster.sh 19beta3

# 2. Execute upgrade (expect brief downtime)
sudo bash /opt/online-shopping/releases/"$(cat /opt/online-shopping/current-tag)"/upgrade-postgres-cluster.sh 19beta3

# 3. Smoke-test https://ekowayhardware.com (including /api/health)
# 4. After soaking >= 24h, clean up printed artifacts:
#    rm -rf /opt/online-shopping/pg-upgrade-<ts> \
#           /opt/online-shopping/pgdata-<oldtag>-<ts>.tar.gz \
#           /opt/online-shopping/docker-compose.prod.yml.bak-<ts>
```

#### Match the Git pin immediately (if run manually)

Do **not** push unrelated changes to `master` until the Git repo's pinned `postgres:` tag matches the live cluster — otherwise the next automated deploy will recreate the old engine against the new cluster and crash-loop:

```bash
rg -l 'postgres:19beta1' deploy .github scripts docker-compose.yml README.md CLAUDE.md docs
# Update all matching pins + backend/src/modules/health/controller.rs postgres_target, then commit and push.
```

#### Local development variant

Local dev uses the `./postgres-data` bind mount (`db` service, user/db `project_depot`):

```bash
docker compose exec db pg_dump -Fc -U project_depot project_depot > /tmp/local-pre-upgrade.dump
docker compose down
mv postgres-data "postgres-data-beta1-backup-$(date +%Y%m%d)"
# Update the postgres image tag in docker-compose.yml, then:
docker compose up -d db && sleep 5
docker compose exec -T db pg_restore -U project_depot -d project_depot < /tmp/local-pre-upgrade.dump
docker compose up -d
```

---

## 3. Host Disk Monitoring

`online-shopping-disk-usage.timer` runs `check-disk-usage.sh` daily at 02:45 UTC. It reads root filesystem usage (`df -P /`) and alerts at `DISK_USAGE_THRESHOLD` (default `85`):

1. Writes `/opt/online-shopping/disk-usage.marker` (mode `0600`).
2. Emits a `user.warning` journal entry.
3. If `BACKUP_NOTIFY_HOOK` is set, runs `<hook> disk_usage_high <mountpoint> <usage-percent>`.

While usage stays at or above the threshold, the hook fires at most once per `DISK_USAGE_ALERT_COOLDOWN_SECONDS` (default `21600`, 6 hours). Dropping under the threshold deletes the marker. This unit does **not** use `OnFailure=online-shopping-backup-notify.service`, so a disk warning is not recorded as a backup failure.

```bash
sudo systemctl status online-shopping-disk-usage.timer
sudo test -e /opt/online-shopping/disk-usage.marker \
  && echo "DISK USAGE IS HIGH" \
  || echo "no disk-usage marker"
```

`online-shopping-backup-health.timer` runs every 15 minutes. `check-backup-health.sh` fails when `backup-status.json` is missing, `error`, `ok` but older than 36 hours (`CHECK_BACKUP_STALE_SECONDS`), `running` for longer than 6 hours, or any other status. Failure writes `backup-health.FAILED` and starts `online-shopping-backup-notify.service`.
