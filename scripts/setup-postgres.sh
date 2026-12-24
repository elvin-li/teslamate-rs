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
ENCRYPTION_KEY_EXPLICIT="false"
PG_CONNECT_PORT=""
TMP_HBA=""
TMP_NEW_ENV=""

cleanup() {
  rm -f "${TMP_HBA:-}" "${TMP_NEW_ENV:-}"
}
trap cleanup EXIT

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
    --encryption-key) ENCRYPTION_KEY_ARG="${2:?missing value for --encryption-key}"; ENCRYPTION_KEY_EXPLICIT="true"; shift 2 ;;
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
b64_one() { printf '%s' "$1" | base64 | tr -d '\n\r'; }

validate_no_newlines() {
  local label="$1" val="$2"
  if [[ "$val" == *$'\n'* || "$val" == *$'\r'* ]]; then
    echo "Invalid ${label}: must not contain newlines" >&2
    exit 1
  fi
}

validate_no_newlines "--user" "$DB_USER"
validate_no_newlines "--db" "$DB_NAME"
validate_no_newlines "--listen" "$LISTEN_ADDR"

as_postgres() {
  if [[ "$(id -un)" == "postgres" ]]; then
    (cd / && "$@")
  elif command -v sudo >/dev/null 2>&1; then
    (cd / && sudo -u postgres "$@")
  elif command -v runuser >/dev/null 2>&1; then
    (cd / && runuser -u postgres -- "$@")
  elif command -v su-exec >/dev/null 2>&1; then
    (cd / && su-exec postgres "$@")
  else
    local cmd_q
    printf -v cmd_q '%q ' "$@"
    (cd / && su -s /bin/sh postgres -c "$cmd_q")
  fi
}

run_psql() {
  local port="${PG_CONNECT_PORT:-$DB_PORT}"
  if [[ "$OS_KIND" == "Darwin" ]]; then
    psql -v ON_ERROR_STOP=1 -p "$port" -U "$PG_SUPERUSER" -d postgres "$@"
  else
    as_postgres psql -v ON_ERROR_STOP=1 -p "$port" -d postgres "$@"
  fi
}

run_local_psql() {
  if [[ "$OS_KIND" == "Darwin" ]]; then
    psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p "$DB_PORT" -U "$PG_SUPERUSER" "$@"
  else
    as_postgres psql -v ON_ERROR_STOP=1 -p "$DB_PORT" "$@"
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
      PG_CONNECT_PORT="$DB_PORT"
      if run_psql -tAc "SELECT 1" >/dev/null 2>&1; then
        return 0
      fi
      if [[ "$DB_PORT" != "5432" ]]; then
        PG_CONNECT_PORT="5432"
        if run_psql -tAc "SELECT 1" >/dev/null 2>&1; then
          return 0
        fi
      fi
      PG_CONNECT_PORT=""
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

  ROLE_B64="$(b64_one "$DB_USER")"
  DB_B64="$(b64_one "$DB_NAME")"

  ROLE_EXISTS="$(run_local_psql -d postgres -tA <<SQL
SELECT CASE WHEN EXISTS (SELECT 1 FROM pg_roles WHERE rolname = convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8')) THEN '1' ELSE '0' END;
SQL
)"
  [[ "$ROLE_EXISTS" == "1" ]] || { echo "Error: role '${DB_USER}' does not exist." >&2; exit 1; }

  DB_EXISTS="$(run_local_psql -d postgres -tA <<SQL
SELECT CASE WHEN EXISTS (SELECT 1 FROM pg_database WHERE datname = convert_from(decode('${DB_B64}', 'base64'), 'UTF8')) THEN '1' ELSE '0' END;
SQL
)"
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

  run_local_psql -d postgres >/dev/null <<SQL
SELECT format('ALTER ROLE %I NOSUPERUSER', convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8'));
\gexec
SQL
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

validate_no_newlines "--password" "$DB_PASS"
validate_no_newlines "--encryption-key" "$ENCRYPTION_KEY_ARG"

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
    $SUDO env DEBIAN_FRONTEND=noninteractive apt-get install -y postgresql postgresql-contrib openssl
    $SUDO systemctl enable --now postgresql 2>/dev/null || $SUDO service postgresql start
  elif command -v dnf >/dev/null 2>&1; then
    if [[ -n "$PG_VERSION" ]]; then
      warn "--pg-version ${PG_VERSION} on RHEL/Fedora installs distro default PostgreSQL unless the PGDG repo is configured (install postgresql${PG_VERSION}-server postgresql${PG_VERSION}-contrib and re-run with --skip-install)."
    fi
    log "Installing postgresql-server and postgresql-contrib via dnf..."
    $SUDO dnf install -y postgresql-server postgresql-contrib openssl
    if ! $SUDO test -f /var/lib/pgsql/data/PG_VERSION; then
      $SUDO postgresql-setup --initdb
    fi
    $SUDO systemctl enable --now postgresql
  elif command -v apk >/dev/null 2>&1; then
    local apk_pg="${PG_VERSION:-17}"
    log "Installing postgresql${apk_pg} and postgresql${apk_pg}-contrib via apk..."
    $SUDO apk add --no-cache "postgresql${apk_pg}" "postgresql${apk_pg}-contrib" openssl su-exec
    $SUDO mkdir -p /run/postgresql "/var/lib/postgresql/${apk_pg}/data"
    $SUDO chown -R postgres:postgres /run/postgresql /var/lib/postgresql
    if ! $SUDO test -f "/var/lib/postgresql/${apk_pg}/data/PG_VERSION"; then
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

ensure_hba_rule() {
  local rule="$1"
  local hba_file
  hba_file="$(run_psql -tAc "SHOW hba_file;")"
  if $SUDO test -f "$hba_file"; then
    if ! $SUDO grep -Fq "$rule" "$hba_file"; then
      log "Adding pg_hba.conf rule: ${rule}"
      TMP_HBA="$(
        umask 077
        mktemp
      )"
      $SUDO awk -v rule="$rule" '
        BEGIN { inserted = 0 }
        !inserted && /^[[:space:]]*host[[:space:]]/ {
          print rule
          inserted = 1
        }
        { print }
        END {
          if (!inserted) print rule
        }
      ' "$hba_file" > "$TMP_HBA"
      $SUDO cp "$TMP_HBA" "$hba_file"
      rm -f "$TMP_HBA"
      TMP_HBA=""
      run_psql -c "SELECT pg_reload_conf();" >/dev/null
    fi
  else
    warn "Could not inspect pg_hba.conf at $hba_file; add '$rule' manually if needed."
  fi
}

HBA_FILE_CHK="$(run_psql -tAc "SHOW hba_file;" 2>/dev/null || true)"
if command -v dnf >/dev/null 2>&1 || { [[ "$OS_KIND" != "Darwin" && -n "$HBA_FILE_CHK" ]] && $SUDO grep -Eq '^[[:space:]]*host[[:space:]].*ident[[:space:]]*$' "$HBA_FILE_CHK" 2>/dev/null; }; then
  ensure_hba_rule "host    ${DB_NAME}    ${DB_USER}    127.0.0.1/32    scram-sha-256"
  ensure_hba_rule "host    ${DB_NAME}    ${DB_USER}    ::1/128         scram-sha-256"
fi

if [[ -n "$ALLOW_CIDR" ]]; then
  validate_no_newlines "--allow-cidr" "$ALLOW_CIDR"
  ensure_hba_rule "host    ${DB_NAME}    ${DB_USER}    ${ALLOW_CIDR}    scram-sha-256"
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
    elif command -v apk >/dev/null 2>&1; then
      local_pg_ver="${PG_VERSION:-17}"
      as_postgres pg_ctl -D "/var/lib/postgresql/${local_pg_ver}/data" -l "/tmp/pg${local_pg_ver}.log" restart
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
ROLE_B64="$(b64_one "$DB_USER")"
PASS_B64="$(b64_one "$DB_PASS")"
DB_B64="$(b64_one "$DB_NAME")"

run_local_psql -d postgres >/dev/null <<SQL
SELECT set_config('tm.role', convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8'), false),
       set_config('tm.pass', convert_from(decode('${PASS_B64}', 'base64'), 'UTF8'), false);
DO \$\$
DECLARE
  v_role text := current_setting('tm.role');
  v_pass text := current_setting('tm.pass');
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = v_role) THEN
    EXECUTE format('CREATE ROLE %I WITH LOGIN SUPERUSER PASSWORD %L', v_role, v_pass);
  ELSE
    EXECUTE format('ALTER ROLE %I WITH LOGIN SUPERUSER PASSWORD %L', v_role, v_pass);
  END IF;
END
\$\$;
SQL

DB_EXISTS="$(run_local_psql -d postgres -tA <<SQL
SELECT CASE WHEN EXISTS (SELECT 1 FROM pg_database WHERE datname = convert_from(decode('${DB_B64}', 'base64'), 'UTF8')) THEN '1' ELSE '0' END;
SQL
)"
if [[ "$DB_EXISTS" != "1" ]]; then
  run_local_psql -d postgres >/dev/null <<SQL
SELECT set_config('tm.db', convert_from(decode('${DB_B64}', 'base64'), 'UTF8'), false),
       set_config('tm.role', convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8'), false);
SELECT format('CREATE DATABASE %I OWNER %I ENCODING ''UTF8''', current_setting('tm.db'), current_setting('tm.role'));
\gexec
SQL
fi

run_local_psql -d "$DB_NAME" >/dev/null <<SQL
SELECT format('ALTER SCHEMA public OWNER TO %I', convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8'));
\gexec
SQL

CONN_HOST="127.0.0.1"
if [[ "$LISTEN_ADDR" != "127.0.0.1" && "$LISTEN_ADDR" != "localhost" && "$LISTEN_ADDR" != "*" && "$LISTEN_ADDR" != "0.0.0.0" ]]; then
  CONN_HOST="${LISTEN_ADDR%%,*}"
fi

TZ_VAL="$(detect_tz)"

ENV_DIR="$(dirname "$ENV_FILE")"
NEED_ENV_SUDO=""
if [[ "$(id -u)" -ne 0 ]]; then
  if [[ -e "$ENV_FILE" ]]; then
    [[ ! -w "$ENV_FILE" ]] && NEED_ENV_SUDO="$SUDO"
  else
    CHECK_ENV_DIR="$ENV_DIR"
    while [[ ! -e "$CHECK_ENV_DIR" && "$CHECK_ENV_DIR" != "/" ]]; do
      CHECK_ENV_DIR="$(dirname "$CHECK_ENV_DIR")"
    done
    if [[ ! -d "$CHECK_ENV_DIR" || ! -w "$CHECK_ENV_DIR" ]]; then
      NEED_ENV_SUDO="$SUDO"
    fi
  fi
fi

upsert_env_in_place() {
  local file="$1" key="$2" val="$3"
  local tmp_up
  tmp_up="$(mktemp)"
  chmod 600 "$tmp_up"
  TM_UPSERT_VAL="$val" awk -v k="$key" '
    BEGIN { found = 0; v = ENVIRON["TM_UPSERT_VAL"] }
    {
      raw = $0
      sub(/^[[:space:]]*export[[:space:]]+/, "", raw)
      idx = index(raw, "=")
      if (raw !~ /^[[:space:]]*#/ && idx > 0) {
        name = substr(raw, 1, idx - 1)
        gsub(/^[[:space:]]+|[[:space:]]+$/, "", name)
        if (name == k) {
          if (!found) {
            print k "=" v
            found = 1
          }
          next
        }
      }
      print $0
    }
    END {
      if (!found) print k "=" v
    }
  ' "$file" > "$tmp_up"
  cat "$tmp_up" > "$file"
  rm -f "$tmp_up"
}

$NEED_ENV_SUDO mkdir -p "$ENV_DIR"
TMP_NEW_ENV="$(mktemp)"
chmod 600 "$TMP_NEW_ENV"

if $NEED_ENV_SUDO test -f "$ENV_FILE"; then
  BACKUP_ENV="${ENV_FILE}.bak.$(date +%Y%m%d%H%M%S)"
  (
    umask 077
    $NEED_ENV_SUDO cp -p "$ENV_FILE" "$BACKUP_ENV"
    $NEED_ENV_SUDO chmod 600 "$BACKUP_ENV"
  )
  log "Backed up existing ${ENV_FILE} to ${BACKUP_ENV} (mode 600)"

  $NEED_ENV_SUDO cat "$ENV_FILE" > "$TMP_NEW_ENV"
  upsert_env_in_place "$TMP_NEW_ENV" "DATABASE_USER" "$DB_USER"
  upsert_env_in_place "$TMP_NEW_ENV" "DATABASE_PASS" "$DB_PASS"
  upsert_env_in_place "$TMP_NEW_ENV" "DATABASE_NAME" "$DB_NAME"
  upsert_env_in_place "$TMP_NEW_ENV" "DATABASE_HOST" "$CONN_HOST"
  upsert_env_in_place "$TMP_NEW_ENV" "DATABASE_PORT" "$DB_PORT"
  upsert_env_in_place "$TMP_NEW_ENV" "POSTGRES_USER" "$DB_USER"
  upsert_env_in_place "$TMP_NEW_ENV" "POSTGRES_PASSWORD" "$DB_PASS"
  upsert_env_in_place "$TMP_NEW_ENV" "POSTGRES_DB" "$DB_NAME"
  upsert_env_in_place "$TMP_NEW_ENV" "POSTGRES_SHARED_BUFFERS" "$SHARED_BUFFERS"
  if [[ "$ENCRYPTION_KEY_EXPLICIT" == "true" && -n "$ENCRYPTION_KEY_ARG" ]]; then
    upsert_env_in_place "$TMP_NEW_ENV" "ENCRYPTION_KEY" "$ENCRYPTION_KEY_ARG"
  fi
  if grep -Eq '^[[:space:]]*(export[[:space:]]+)?DATABASE_URL=' "$TMP_NEW_ENV"; then
    tmp_url="$(mktemp)"
    chmod 600 "$tmp_url"
    awk '
      /^[[:space:]]*(export[[:space:]]+)?DATABASE_URL=/ {
        print "# Commented out by setup-postgres.sh so updated DATABASE_* vars take effect:"
        print "# " $0
        next
      }
      { print }
    ' "$TMP_NEW_ENV" > "$tmp_url"
    mv "$tmp_url" "$TMP_NEW_ENV"
    chmod 600 "$TMP_NEW_ENV"
    log "Commented out stale DATABASE_URL in ${ENV_FILE} so updated DATABASE_* settings take effect"
  fi

  ORIG_OWNER=""
  if $NEED_ENV_SUDO stat -c '%u:%g' "$ENV_FILE" >/dev/null 2>&1; then
    ORIG_OWNER="$($NEED_ENV_SUDO stat -c '%u:%g' "$ENV_FILE" 2>/dev/null || true)"
  elif $NEED_ENV_SUDO stat -f '%u:%g' "$ENV_FILE" >/dev/null 2>&1; then
    ORIG_OWNER="$($NEED_ENV_SUDO stat -f '%u:%g' "$ENV_FILE" 2>/dev/null || true)"
  fi
  $NEED_ENV_SUDO install -m 0600 "$TMP_NEW_ENV" "$ENV_FILE"
  if [[ -n "$ORIG_OWNER" ]]; then
    $NEED_ENV_SUDO chown "$ORIG_OWNER" "$ENV_FILE" 2>/dev/null || true
  fi
  rm -f "$TMP_NEW_ENV"
  TMP_NEW_ENV=""
else
  (
    umask 077
    cat > "$TMP_NEW_ENV" <<ENV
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
  )
  $NEED_ENV_SUDO install -m 0600 "$TMP_NEW_ENV" "$ENV_FILE"
  rm -f "$TMP_NEW_ENV"
  TMP_NEW_ENV=""
fi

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
