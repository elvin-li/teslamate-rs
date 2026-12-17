#!/usr/bin/env bash
set -euo pipefail

# One-click PostgreSQL installer, low-RAM tuner, and schema initializer for TeslaMate-RS.
# Supports Debian/Ubuntu/Armbian/RPi OS, RHEL/Fedora, Alpine, and macOS Homebrew.

DB_USER="teslamate"
DB_PASS=""
DB_NAME="teslamate"
DB_PORT="5432"
LISTEN_ADDR="127.0.0.1"
ALLOW_CIDR=""
PROFILE="auto"
PG_VERSION=""
TZ_ARG=""
ENV_FILE=".env"
SKIP_INSTALL="false"
NO_TUNE="false"
NON_INTERACTIVE="false"
REVOKE_SUPERUSER="false"
FORCE="false"
ENCRYPTION_KEY_ARG=""

usage() {
  cat <<'EOF'
Usage: ./scripts/setup-postgres.sh [OPTIONS]

Install PostgreSQL (+ contrib for cube/earthdistance), apply low-RAM tuning,
create the TeslaMate role & database, and generate a ready-to-use .env file.

Options:
  --user <name>            PostgreSQL role name (default: teslamate)
  --password <pass>        PostgreSQL role password (auto-generated if omitted)
  --db <name>              PostgreSQL database name (default: teslamate)
  --port <port>            PostgreSQL listen port (default: 5432)
  --listen <addr>          PostgreSQL listen_addresses (default: 127.0.0.1)
  --allow-cidr <cidr>      Optional client CIDR added to pg_hba.conf (scram-sha-256)
  --pg-version <ver>       Target PG major version 15-19 (macOS/Alpine; auto-detects installed on macOS)
  --profile <mode>         Memory profile: auto | ultra-lean | balanced (default: auto)
                           auto chooses ultra-lean (shared_buffers=32MB) when RAM <= 2GB
  --no-tune                Skip ALTER SYSTEM tuning & PG restart (safe for shared PostgreSQL servers)
  --tz <timezone>          Runtime TZ written to .env (default: auto-detect host TZ, fallback UTC)
  --encryption-key <key>   Existing Cloak ENCRYPTION_KEY (auto-generated if omitted)
  --env-file <path>        Output .env path (default: .env)
  --skip-install           Skip OS package installation and configure existing server
  --non-interactive        Never prompt; generate missing secrets automatically
  --revoke-superuser       Standalone hardening: drop SUPERUSER on --user once migrations (>=109) exist
  --force                  With --revoke-superuser: bypass the schema_migrations count guard
  -h, --help               Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --user) DB_USER="${2:?missing value for --user}"; shift 2 ;;
    --password) DB_PASS="${2:?missing value for --password}"; shift 2 ;;
    --db) DB_NAME="${2:?missing value for --db}"; shift 2 ;;
    --port) DB_PORT="${2:?missing value for --port}"; shift 2 ;;
    --listen) LISTEN_ADDR="${2:?missing value for --listen}"; shift 2 ;;
    --allow-cidr) ALLOW_CIDR="${2:?missing value for --allow-cidr}"; shift 2 ;;
    --pg-version) PG_VERSION="${2:?missing value for --pg-version}"; shift 2 ;;
    --profile) PROFILE="${2:?missing value for --profile}"; shift 2 ;;
    --no-tune) NO_TUNE="true"; shift ;;
    --tz) TZ_ARG="${2:?missing value for --tz}"; shift 2 ;;
    --encryption-key) ENCRYPTION_KEY_ARG="${2:?missing value for --encryption-key}"; shift 2 ;;
    --env-file) ENV_FILE="${2:?missing value for --env-file}"; shift 2 ;;
    --skip-install) SKIP_INSTALL="true"; shift ;;
    --non-interactive) NON_INTERACTIVE="true"; shift ;;
    --revoke-superuser) REVOKE_SUPERUSER="true"; shift ;;
    --force) FORCE="true"; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage >&2; exit 1 ;;
  esac
done

case "$PROFILE" in
  auto|ultra-lean|balanced) ;;
  *) echo "Invalid --profile '$PROFILE' (expected auto|ultra-lean|balanced)" >&2; exit 1 ;;
esac

if ! [[ "$DB_PORT" =~ ^[0-9]+$ ]] || (( DB_PORT < 1 || DB_PORT > 65535 )); then
  echo "Invalid --port '$DB_PORT'" >&2
  exit 1
fi

if [[ -n "$PG_VERSION" ]]; then
  if ! [[ "$PG_VERSION" =~ ^(15|16|17|18|19)$ ]]; then
    echo "Invalid --pg-version '$PG_VERSION' (expected 15..19)" >&2
    exit 1
  fi
fi

log() { printf '[setup-postgres] %s\n' "$*"; }
warn() { printf '[setup-postgres] WARN: %s\n' "$*" >&2; }

OS_KIND="$(uname -s)"
PG_SUPERUSER="postgres"
BREW_PG_VER="17"

SUDO=""
if [[ "$OS_KIND" != "Darwin" && "$(id -u)" -ne 0 ]]; then
  if command -v sudo >/dev/null 2>&1; then
    SUDO="sudo"
  else
    echo "Root or sudo privileges are required on Linux." >&2
    exit 1
  fi
fi

detect_macos_pg() {
  if [[ -n "$PG_VERSION" ]]; then
    BREW_PG_VER="$PG_VERSION"
  else
    local v
    BREW_PG_VER=""
    for v in 19 18 17 16 15; do
      if [[ -x "/opt/homebrew/opt/postgresql@${v}/bin/psql" || -x "/usr/local/opt/postgresql@${v}/bin/psql" ]]; then
        BREW_PG_VER="$v"
        break
      fi
    done
    BREW_PG_VER="${BREW_PG_VER:-17}"
  fi
  export PATH="/opt/homebrew/opt/postgresql@${BREW_PG_VER}/bin:/usr/local/opt/postgresql@${BREW_PG_VER}/bin:$PATH"
  PG_SUPERUSER="$(whoami)"
}

detect_tz() {
  if [[ -n "$TZ_ARG" ]]; then
    printf '%s\n' "$TZ_ARG"
    return
  fi
  if [[ -n "${TZ:-}" ]]; then
    printf '%s\n' "$TZ"
    return
  fi
  if command -v timedatectl >/dev/null 2>&1; then
    local td_tz
    td_tz="$(timedatectl show -p Timezone --value 2>/dev/null || true)"
    if [[ -n "$td_tz" ]]; then
      printf '%s\n' "$td_tz"
      return
    fi
  fi
  if [[ -f /etc/timezone ]]; then
    local etc_tz
    etc_tz="$(tr -d ' \t\r\n' </etc/timezone 2>/dev/null || true)"
    if [[ -n "$etc_tz" ]]; then
      printf '%s\n' "$etc_tz"
      return
    fi
  fi
  if [[ -L /etc/localtime ]]; then
    local lt_target
    lt_target="$(readlink /etc/localtime 2>/dev/null || true)"
    if [[ "$lt_target" == *zoneinfo/* ]]; then
      printf '%s\n' "${lt_target#*zoneinfo/}"
      return
    fi
  fi
  printf 'UTC\n'
}

sql_str() { printf '%s' "$1" | sed "s/'/''/g"; }
sql_ident() { printf '%s' "$1" | sed 's/"/""/g'; }

run_psql() {
  if [[ "$OS_KIND" == "Darwin" ]]; then
    psql -v ON_ERROR_STOP=1 -U "$PG_SUPERUSER" -d postgres "$@"
  else
    $SUDO -u postgres psql -v ON_ERROR_STOP=1 -d postgres "$@"
  fi
}

run_local_psql() {
  if [[ "$OS_KIND" == "Darwin" ]]; then
    psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p "$DB_PORT" -U "$PG_SUPERUSER" "$@"
  else
    $SUDO -u postgres psql -v ON_ERROR_STOP=1 -p "$DB_PORT" "$@"
  fi
}

wait_for_pg() {
  local mode="${1:-socket}"
  for _ in $(seq 1 20); do
    if [[ "$mode" == "local" ]]; then
      if run_local_psql -d postgres -tAc "SELECT 1" >/dev/null 2>&1; then
        return 0
      fi
    else
      if run_psql -tAc "SELECT 1" >/dev/null 2>&1; then
        return 0
      fi
    fi
    sleep 1
  done
  echo "Error: PostgreSQL did not become ready within 20 seconds." >&2
  exit 1
}

if [[ "$REVOKE_SUPERUSER" == "true" ]]; then
  if [[ "$OS_KIND" == "Darwin" ]]; then
    detect_macos_pg
  fi
  wait_for_pg local

  ROLE_ESC="$(sql_str "$DB_USER")"
  ROLE_IDENT="$(sql_ident "$DB_USER")"
  DB_ESC="$(sql_str "$DB_NAME")"

  ROLE_EXISTS="$(run_local_psql -d postgres -tAc "SELECT 1 FROM pg_roles WHERE rolname = '${ROLE_ESC}';")"
  [[ "$ROLE_EXISTS" == "1" ]] || { echo "Error: role '${DB_USER}' does not exist." >&2; exit 1; }

  DB_EXISTS="$(run_local_psql -d postgres -tAc "SELECT 1 FROM pg_database WHERE datname = '${DB_ESC}';")"
  [[ "$DB_EXISTS" == "1" ]] || { echo "Error: database '${DB_NAME}' does not exist." >&2; exit 1; }

  if [[ "$FORCE" != "true" ]]; then
    HAS_MIG_TABLE="$(run_local_psql -d "$DB_NAME" -tAc "SELECT to_regclass('public.schema_migrations') IS NOT NULL;")"
    if [[ "$HAS_MIG_TABLE" != "t" ]]; then
      echo "Error: public.schema_migrations does not exist in '${DB_NAME}'. Boot TeslaMate-RS once before revoking SUPERUSER (or pass --force)." >&2
      exit 1
    fi
    MIG_COUNT="$(run_local_psql -d "$DB_NAME" -tAc "SELECT count(*) FROM public.schema_migrations;")"
    if (( MIG_COUNT < 109 )); then
      echo "Error: found only ${MIG_COUNT} Ecto migrations in '${DB_NAME}' (expected >= 109). Boot TeslaMate-RS once before revoking SUPERUSER (or pass --force)." >&2
      exit 1
    fi
    log "Verified ${MIG_COUNT} Ecto migrations in '${DB_NAME}'."
  fi

  run_local_psql -d postgres -c "ALTER ROLE \"${ROLE_IDENT}\" NOSUPERUSER;"
  log "Revoked SUPERUSER from role '${DB_USER}'."
  exit 0
fi

detect_ram_mb() {
  if [[ "$OS_KIND" == "Darwin" ]]; then
    sysctl -n hw.memsize 2>/dev/null | awk '{printf "%d", $1/1024/1024}'
  elif [[ -r /proc/meminfo ]]; then
    awk '/MemTotal:/ {printf "%d", $2/1024}' /proc/meminfo
  else
    echo "2048"
  fi
}

RAM_MB="$(detect_ram_mb)"
if [[ "$PROFILE" == "auto" ]]; then
  if (( RAM_MB <= 2048 )); then
    PROFILE="ultra-lean"
  else
    PROFILE="balanced"
  fi
fi
log "Detected system RAM: ${RAM_MB} MB -> tuning profile: ${PROFILE} (no-tune=${NO_TUNE})"

gen_secret() {
  local bytes="$1"
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex "$bytes"
  else
    head -c "$bytes" /dev/urandom | od -An -tx1 | tr -d ' \n'
  fi
}

if [[ -z "$DB_PASS" ]]; then
  if [[ "$NON_INTERACTIVE" == "true" ]] || [[ ! -t 0 ]]; then
    DB_PASS="$(gen_secret 24)"
  else
    read -r -s -p "PostgreSQL password for '${DB_USER}' (leave blank to auto-generate): " DB_PASS
    echo ""
    if [[ -z "$DB_PASS" ]]; then
      DB_PASS="$(gen_secret 24)"
    fi
  fi
fi

if [[ -z "$ENCRYPTION_KEY_ARG" ]]; then
  ENCRYPTION_KEY_ARG="$(gen_secret 32)"
fi

install_postgres() {
  if [[ "$OS_KIND" == "Darwin" ]]; then
    if ! command -v brew >/dev/null 2>&1; then
      echo "Homebrew is required on macOS (https://brew.sh)." >&2
      exit 1
    fi
    detect_macos_pg
    log "Installing postgresql@${BREW_PG_VER} via Homebrew..."
    brew install "postgresql@${BREW_PG_VER}"
    brew services start "postgresql@${BREW_PG_VER}"
    return
  fi

  if command -v apt-get >/dev/null 2>&1; then
    if [[ -n "$PG_VERSION" ]]; then
      warn "--pg-version ${PG_VERSION} on Debian/Ubuntu installs distro default PostgreSQL unless the PGDG repo is configured (install postgresql-${PG_VERSION} postgresql-contrib-${PG_VERSION} from apt.postgresql.org and re-run with --skip-install)."
    fi
    log "Installing postgresql and postgresql-contrib via apt..."
    $SUDO apt-get update
    DEBIAN_FRONTEND=noninteractive $SUDO apt-get install -y postgresql postgresql-contrib openssl
    $SUDO systemctl enable --now postgresql 2>/dev/null || $SUDO service postgresql start
  elif command -v dnf >/dev/null 2>&1; then
    if [[ -n "$PG_VERSION" ]]; then
      warn "--pg-version ${PG_VERSION} on RHEL/Fedora installs distro default PostgreSQL unless the PGDG repo is configured (install postgresql${PG_VERSION}-server postgresql${PG_VERSION}-contrib and re-run with --skip-install)."
    fi
    log "Installing postgresql-server and postgresql-contrib via dnf..."
    $SUDO dnf install -y postgresql-server postgresql-contrib openssl
    if [[ ! -f /var/lib/pgsql/data/PG_VERSION ]]; then
      $SUDO postgresql-setup --initdb
    fi
    $SUDO systemctl enable --now postgresql
  elif command -v apk >/dev/null 2>&1; then
    local apk_pg="${PG_VERSION:-17}"
    log "Installing postgresql${apk_pg} and postgresql${apk_pg}-contrib via apk..."
    $SUDO apk add --no-cache "postgresql${apk_pg}" "postgresql${apk_pg}-contrib" openssl su-exec
    $SUDO mkdir -p /run/postgresql "/var/lib/postgresql/${apk_pg}/data"
    $SUDO chown -R postgres:postgres /run/postgresql /var/lib/postgresql
    if [[ ! -f "/var/lib/postgresql/${apk_pg}/data/PG_VERSION" ]]; then
      $SUDO su-exec postgres initdb -D "/var/lib/postgresql/${apk_pg}/data" -E UTF8 --locale=C
    fi
    if command -v rc-service >/dev/null 2>&1; then
      $SUDO rc-update add postgresql default 2>/dev/null || true
      $SUDO rc-service postgresql start
    else
      $SUDO su-exec postgres pg_ctl -D "/var/lib/postgresql/${apk_pg}/data" -l "/tmp/pg${apk_pg}.log" start
    fi
  else
    echo "Unsupported package manager. Install PostgreSQL + contrib manually and re-run with --skip-install." >&2
    exit 1
  fi
}

if [[ "$SKIP_INSTALL" == "false" ]]; then
  install_postgres
else
  log "Skipping package installation (--skip-install)"
  if [[ "$OS_KIND" == "Darwin" ]]; then
    detect_macos_pg
    log "Using macOS Homebrew postgresql@${BREW_PG_VER} (psql superuser: ${PG_SUPERUSER})"
  fi
fi

wait_for_pg socket

if [[ "$PROFILE" == "ultra-lean" ]]; then
  MAX_CONN=20
  SHARED_BUFFERS="32MB"
  EFFECTIVE_CACHE="128MB"
  WORK_MEM="4MB"
  MAINT_WORK_MEM="32MB"
  WAL_BUFFERS="2MB"
  MIN_WAL="32MB"
  MAX_WAL="256MB"
  AV_NAPTIME="5min"
else
  MAX_CONN=30
  SHARED_BUFFERS="128MB"
  EFFECTIVE_CACHE="512MB"
  WORK_MEM="8MB"
  MAINT_WORK_MEM="64MB"
  WAL_BUFFERS="4MB"
  MIN_WAL="64MB"
  MAX_WAL="512MB"
  AV_NAPTIME="2min"
fi

if [[ "$NO_TUNE" == "false" ]]; then
  log "Applying ${PROFILE} PostgreSQL settings via ALTER SYSTEM..."
  PREV_STATIC="$(run_psql -tAc "SELECT current_setting('shared_buffers')||'|'||current_setting('max_connections')||'|'||current_setting('port')||'|'||current_setting('listen_addresses');")"

  run_psql <<SQL
ALTER SYSTEM SET listen_addresses = '$(sql_str "$LISTEN_ADDR")';
ALTER SYSTEM SET port = '${DB_PORT}';
ALTER SYSTEM SET max_connections = '${MAX_CONN}';
ALTER SYSTEM SET shared_buffers = '${SHARED_BUFFERS}';
ALTER SYSTEM SET effective_cache_size = '${EFFECTIVE_CACHE}';
ALTER SYSTEM SET work_mem = '${WORK_MEM}';
ALTER SYSTEM SET maintenance_work_mem = '${MAINT_WORK_MEM}';
ALTER SYSTEM SET wal_buffers = '${WAL_BUFFERS}';
ALTER SYSTEM SET min_wal_size = '${MIN_WAL}';
ALTER SYSTEM SET max_wal_size = '${MAX_WAL}';
ALTER SYSTEM SET checkpoint_completion_target = '0.9';
ALTER SYSTEM SET wal_compression = 'on';
ALTER SYSTEM SET random_page_cost = '1.1';
ALTER SYSTEM SET jit = 'off';
ALTER SYSTEM SET autovacuum_max_workers = '2';
ALTER SYSTEM SET autovacuum_naptime = '${AV_NAPTIME}';
SELECT pg_reload_conf();
SQL
else
  log "Skipping ALTER SYSTEM tuning and server restart (--no-tune)"
fi

if [[ -n "$ALLOW_CIDR" ]]; then
  HBA_FILE="$(run_psql -tAc "SHOW hba_file;")"
  HBA_LINE="host    ${DB_NAME}    ${DB_USER}    ${ALLOW_CIDR}    scram-sha-256"
  if [[ -f "$HBA_FILE" ]]; then
    if ! $SUDO grep -Fq "$HBA_LINE" "$HBA_FILE"; then
      log "Adding pg_hba.conf rule for ${ALLOW_CIDR}..."
      printf '%s\n' "$HBA_LINE" | $SUDO tee -a "$HBA_FILE" >/dev/null
      run_psql -c "SELECT pg_reload_conf();" >/dev/null
    fi
  else
    warn "Could not inspect pg_hba.conf at $HBA_FILE; add '$HBA_LINE' manually if needed."
  fi
fi

# Restart PostgreSQL once if static parameters (shared_buffers/max_connections/port/listen_addresses) require it
if [[ "$NO_TUNE" == "false" ]]; then
  PENDING_RESTART="$(run_psql -tAc "SELECT count(*) FROM pg_settings WHERE pending_restart = true;" || echo 0)"
  if [[ "${PENDING_RESTART:-0}" -gt 0 ]]; then
    log "Restarting PostgreSQL to activate static memory/network parameters (prev: ${PREV_STATIC})..."
    if [[ "$OS_KIND" == "Darwin" ]]; then
      if command -v brew >/dev/null 2>&1; then
        brew services restart "postgresql@${BREW_PG_VER}"
      fi
    elif command -v systemctl >/dev/null 2>&1; then
      $SUDO systemctl restart postgresql
    elif command -v rc-service >/dev/null 2>&1; then
      $SUDO rc-service postgresql restart
    elif command -v service >/dev/null 2>&1; then
      $SUDO service postgresql restart
    fi
    wait_for_pg local
  fi
fi

log "Verifying cube and earthdistance extension availability..."
EXT_COUNT="$(run_local_psql -d postgres -tAc "SELECT count(*) FROM pg_available_extensions WHERE name IN ('cube', 'earthdistance');")"
if [[ "${EXT_COUNT:-0}" -lt 2 ]]; then
  echo "Required PostgreSQL contrib extensions (cube, earthdistance) are missing. Install postgresql-contrib first." >&2
  exit 1
fi

log "Creating/updating role '${DB_USER}' and database '${DB_NAME}'..."
ROLE_ESC="$(sql_str "$DB_USER")"
PASS_ESC="$(sql_str "$DB_PASS")"
ROLE_IDENT="$(sql_ident "$DB_USER")"
DB_ESC="$(sql_str "$DB_NAME")"
DB_IDENT="$(sql_ident "$DB_NAME")"

run_local_psql -d postgres <<SQL
DO \$\$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '${ROLE_ESC}') THEN
    CREATE ROLE "${ROLE_IDENT}" WITH LOGIN SUPERUSER PASSWORD '${PASS_ESC}';
  ELSE
    ALTER ROLE "${ROLE_IDENT}" WITH LOGIN SUPERUSER PASSWORD '${PASS_ESC}';
  END IF;
END
\$\$;
SQL

DB_EXISTS="$(run_local_psql -d postgres -tAc "SELECT 1 FROM pg_database WHERE datname = '${DB_ESC}';")"
if [[ "$DB_EXISTS" != "1" ]]; then
  run_local_psql -d postgres -c "CREATE DATABASE \"${DB_IDENT}\" OWNER \"${ROLE_IDENT}\" ENCODING 'UTF8';"
fi

run_local_psql -d "$DB_NAME" -c "ALTER SCHEMA public OWNER TO \"${ROLE_IDENT}\";"

ENV_DIR="$(dirname "$ENV_FILE")"
mkdir -p "$ENV_DIR"
if [[ -f "$ENV_FILE" ]]; then
  BACKUP_ENV="${ENV_FILE}.bak.$(date +%Y%m%d%H%M%S)"
  cp "$ENV_FILE" "$BACKUP_ENV"
  chmod 600 "$BACKUP_ENV"
  log "Backed up existing ${ENV_FILE} to ${BACKUP_ENV} (mode 600)"
fi

CONN_HOST="127.0.0.1"
if [[ "$LISTEN_ADDR" != "127.0.0.1" && "$LISTEN_ADDR" != "localhost" && "$LISTEN_ADDR" != "*" && "$LISTEN_ADDR" != "0.0.0.0" ]]; then
  CONN_HOST="${LISTEN_ADDR%%,*}"
fi

TZ_VAL="$(detect_tz)"

umask 077
cat > "$ENV_FILE" <<ENV
# Generated by scripts/setup-postgres.sh (${PROFILE} profile, no-tune=${NO_TUNE})
ENCRYPTION_KEY=${ENCRYPTION_KEY_ARG}

# Compatible with both TeslaMate-RS and official TeslaMate
DATABASE_USER=${DB_USER}
DATABASE_PASS=${DB_PASS}
DATABASE_NAME=${DB_NAME}
DATABASE_HOST=${CONN_HOST}
DATABASE_PORT=${DB_PORT}
DATABASE_POOL_SIZE=3
DATABASE_SSL=false

POSTGRES_USER=${DB_USER}
POSTGRES_PASSWORD=${DB_PASS}
POSTGRES_DB=${DB_NAME}
POSTGRES_SHARED_BUFFERS=${SHARED_BUFFERS}

# Enable MQTT by setting DISABLE_MQTT=false once your broker is ready
DISABLE_MQTT=true
MQTT_HOST=127.0.0.1
MQTT_PORT=1883
MQTT_USERNAME=
MQTT_PASSWORD=
MQTT_NAMESPACE=
MQTT_HOME_ASSISTANT_DISCOVERY=false

# Local storage paths (for systemd use /var/lib/teslamate/{backups,import,srtm}; Docker maps /backups,/import,/srtm)
BACKUP_DIR=./backups
IMPORT_DIR=./import
SRTM_CACHE_DIR=./srtm
BACKUP_SCHEDULE_HOURS=0
BACKUP_RETENTION_COUNT=14

TZ=${TZ_VAL}
PORT=4000

# Optional HTTP Basic Auth (leave AUTH_PASSWORD empty to disable)
AUTH_USERNAME=admin
AUTH_PASSWORD=
ENV
chmod 600 "$ENV_FILE"

TUNING_DESC="${PROFILE} (shared_buffers=${SHARED_BUFFERS}, max_connections=${MAX_CONN}, jit=off)"
if [[ "$NO_TUNE" == "true" ]]; then
  TUNING_DESC="skipped (--no-tune)"
fi

cat <<EOF

[setup-postgres] Done! Summary:
  - Tuning         : ${TUNING_DESC}
  - Database       : ${DB_NAME} (owner=${DB_USER}, port=${DB_PORT}, listen=${LISTEN_ADDR})
  - Extensions OK  : cube, earthdistance available
  - Env file       : ${ENV_FILE} (mode 600, TZ=${TZ_VAL})

Next verification command (reads secrets from ${ENV_FILE} without exposing passwords):
  set -a && . "${ENV_FILE}" && set +a && PGPASSWORD="\$DATABASE_PASS" psql -h "\$DATABASE_HOST" -p "\$DATABASE_PORT" -U "\$DATABASE_USER" -d "\$DATABASE_NAME" -c 'SELECT version();'

Security note:
  '${DB_USER}' is granted SUPERUSER so TeslaMate's geo-extension Ecto migrations
  (DROP/CREATE EXTENSION earthdistance) succeed cleanly on first boot.
  On shared PostgreSQL hosts, revoke SUPERUSER after TeslaMate-RS boots once:
    ./scripts/setup-postgres.sh --revoke-superuser --user "${DB_USER}" --db "${DB_NAME}"
EOF
