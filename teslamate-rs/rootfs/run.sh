#!/usr/bin/with-contenv bashio
# shellcheck shell=bash
set -euo pipefail

cfg_str() {
  local key="$1"
  local val=""
  if bashio::config.has_value "$key"; then
    val="$(bashio::config "$key")"
  fi
  if [[ "$val" == "null" ]]; then
    val=""
  fi
  printf '%s' "$val"
}

DB_MODE="$(cfg_str 'database_mode')"
if [[ -z "$DB_MODE" ]]; then
  DB_MODE="embedded"
fi

DB_NAME="$(cfg_str 'database_name')"
DB_USER="$(cfg_str 'database_user')"
DB_PASS="$(cfg_str 'database_pass')"
ENCRYPTION_KEY_CFG="$(cfg_str 'encryption_key')"

gen_hex() {
  local bytes="$1"
  head -c "$bytes" /dev/urandom | od -An -tx1 | tr -d ' \n'
}

b64_one() {
  printf '%s' "$1" | base64 | tr -d '\n\r'
}

if bashio::config.true 'mqtt_enabled'; then
  export DISABLE_MQTT="false"
  MQTT_HOST_CFG="$(cfg_str 'mqtt_host')"
  if [[ -n "$MQTT_HOST_CFG" ]]; then
    export MQTT_HOST="$MQTT_HOST_CFG"
    MQTT_PORT_CFG="$(cfg_str 'mqtt_port')"
    export MQTT_PORT="${MQTT_PORT_CFG:-1883}"
    MQTT_USERNAME="$(cfg_str 'mqtt_username')"
    export MQTT_USERNAME
    MQTT_PASSWORD="$(cfg_str 'mqtt_password')"
    export MQTT_PASSWORD
  elif bashio::services.available 'mqtt'; then
    export MQTT_HOST
    MQTT_HOST="$(bashio::services mqtt 'host')"
    MQTT_PORT_SVC="$(bashio::services mqtt 'port')"
    export MQTT_PORT="${MQTT_PORT_SVC:-1883}"
    export MQTT_USERNAME
    MQTT_USERNAME="$(bashio::services mqtt 'username')"
    export MQTT_PASSWORD
    MQTT_PASSWORD="$(bashio::services mqtt 'password')"
  else
    bashio::log.warning "MQTT enabled but mqtt_host is empty and Supervisor mqtt service not found; disabling MQTT"
    export DISABLE_MQTT="true"
  fi
  MQTT_NAMESPACE="$(cfg_str 'mqtt_namespace')"
  export MQTT_NAMESPACE
  export MQTT_HOME_ASSISTANT_DISCOVERY
  MQTT_HOME_ASSISTANT_DISCOVERY="$(cfg_str 'mqtt_home_assistant_discovery')"
  export MQTT_HOME_ASSISTANT_DISCOVERY_PREFIX
  MQTT_HOME_ASSISTANT_DISCOVERY_PREFIX="$(cfg_str 'mqtt_home_assistant_discovery_prefix')"
else
  export DISABLE_MQTT="true"
fi

export BACKUP_DIR="/backup/teslamate-rs"
export BACKUP_SCHEDULE_HOURS
BACKUP_SCHEDULE_HOURS="$(bashio::config 'backup_schedule_hours')"
export BACKUP_RETENTION_COUNT
BACKUP_RETENTION_COUNT="$(bashio::config 'backup_retention_count')"

export IMPORT_DIR="/share/teslamate-rs/import"
export SRTM_CACHE_DIR="/data/srtm_cache"
export DISABLE_TERRAIN
DISABLE_TERRAIN="$(bashio::config 'disable_terrain')"
export TZ
TZ="$(bashio::config 'tz')"

mkdir -p "$BACKUP_DIR" "$IMPORT_DIR" "$SRTM_CACHE_DIR"

export PORT="4000"
export HTTP_BINDING_ADDRESS="0.0.0.0"
export TRUST_PROXY_HEADERS="${TRUST_PROXY_HEADERS:-true}"
export DATABASE_POOL_SIZE="${DATABASE_POOL_SIZE:-6}"
if bashio::config.has_value 'auth_password'; then
  export AUTH_PASSWORD="$(bashio::config 'auth_password')"
fi
if bashio::config.has_value 'database_ssl_ca_cert_file'; then
  export DATABASE_SSL_CA_CERT_FILE="$(bashio::config 'database_ssl_ca_cert_file')"
fi

if [[ "$DB_MODE" == "embedded" ]]; then
  if [[ -z "$ENCRYPTION_KEY_CFG" ]]; then
    KEY_FILE="/data/.encryption_key"
    if [[ ! -s "$KEY_FILE" ]]; then
      (
        umask 077
        gen_hex 32 > "$KEY_FILE"
      )
      chmod 600 "$KEY_FILE"
      bashio::log.warning "Generated new ENCRYPTION_KEY in /data/.encryption_key — back up this Add-on snapshot or copy the key if migrating later!"
    fi
    ENCRYPTION_KEY_CFG="$(cat "$KEY_FILE")"
  fi
  export ENCRYPTION_KEY="$ENCRYPTION_KEY_CFG"

  if [[ -z "$DB_PASS" ]]; then
    PASS_FILE="/data/.pg_pass"
    if [[ ! -s "$PASS_FILE" ]]; then
      (
        umask 077
        gen_hex 24 > "$PASS_FILE"
      )
      chmod 600 "$PASS_FILE"
    fi
    DB_PASS="$(cat "$PASS_FILE")"
  fi

  PGDATA="/data/pgdata"
  SB="$(bashio::config 'postgres_shared_buffers_mb')"
  if ! [[ "$SB" =~ ^[0-9]+$ ]] || (( SB < 16 )); then
    SB=32
  fi
  EFF_CACHE=$((SB * 4))

  mkdir -p /run/postgresql "$PGDATA"
  chown -R postgres:postgres /run/postgresql "$PGDATA"
  chmod 700 "$PGDATA"

  if [[ ! -f "$PGDATA/PG_VERSION" ]]; then
    bashio::log.info "Initializing embedded PostgreSQL 17 cluster in $PGDATA..."
    su-exec postgres initdb -D "$PGDATA" -E UTF8 --locale=C --username=postgres >/dev/null
  fi

  bashio::log.info "Starting embedded PostgreSQL 17 (shared_buffers=${SB}MB, max_connections=20, jit=off)..."
  su-exec postgres pg_ctl -D "$PGDATA" \
    -o "-c listen_addresses=127.0.0.1 -c port=5432 -c shared_buffers=${SB}MB -c max_connections=20 -c work_mem=4MB -c maintenance_work_mem=32MB -c effective_cache_size=${EFF_CACHE}MB -c jit=off -c wal_compression=on -c checkpoint_completion_target=0.9 -c autovacuum_max_workers=2 -c autovacuum_naptime=5min" \
    -l /data/postgres.log -w start

  READY="false"
  for _ in $(seq 1 30); do
    if su-exec postgres pg_isready -h 127.0.0.1 -p 5432 >/dev/null 2>&1; then
      READY="true"
      break
    fi
    sleep 1
  done
  if [[ "$READY" != "true" ]]; then
    tail -n 30 /data/postgres.log >&2 || true
    bashio::exit.nok "Embedded PostgreSQL 17 failed to become ready within 30s"
  fi

  for _cfg_val in "$DB_USER" "$DB_NAME" "$DB_PASS"; do
    case "$_cfg_val" in
      *$'\n'*|*$'\r'*) bashio::exit.nok "Database user, name, and password must not contain newlines" ;;
    esac
  done
  ROLE_B64="$(b64_one "$DB_USER")"
  PASS_B64="$(b64_one "$DB_PASS")"
  DB_B64="$(b64_one "$DB_NAME")"

  su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d postgres >/dev/null <<SQL
SELECT set_config('tm.role', convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8'), false),
       set_config('tm.pass', convert_from(decode('${PASS_B64}', 'base64'), 'UTF8'), false);
DO \$\$
DECLARE
  v_role text := current_setting('tm.role');
  v_pass text := current_setting('tm.pass');
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = v_role) THEN
    EXECUTE format('CREATE ROLE %I WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD %L', v_role, v_pass);
  ELSE
    EXECUTE format('ALTER ROLE %I WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD %L', v_role, v_pass);
  END IF;
END
\$\$;
SQL

  DB_EXISTS="$(su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d postgres -tA <<SQL
SELECT CASE WHEN EXISTS (SELECT 1 FROM pg_database WHERE datname = convert_from(decode('${DB_B64}', 'base64'), 'UTF8')) THEN '1' ELSE '0' END;
SQL
)"
  if [[ "$DB_EXISTS" != "1" ]]; then
    su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d postgres >/dev/null <<SQL
SELECT set_config('tm.db', convert_from(decode('${DB_B64}', 'base64'), 'UTF8'), false),
       set_config('tm.role', convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8'), false);
SELECT format('CREATE DATABASE %I OWNER %I ENCODING ''UTF8''', current_setting('tm.db'), current_setting('tm.role'));
\gexec
SQL
  fi
  su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d "$DB_NAME" >/dev/null <<SQL
CREATE EXTENSION IF NOT EXISTS cube;
CREATE EXTENSION IF NOT EXISTS earthdistance;
SQL
  su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d "$DB_NAME" >/dev/null <<SQL
SELECT format('ALTER SCHEMA public OWNER TO %I', convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8'));
\gexec
SQL

  # Fresh databases need temporary SUPERUSER so Ecto migrations 20190925/20240929/20250407
  # can DROP/CREATE/UPDATE the cube & earthdistance C extensions. We drop SUPERUSER
  # immediately once migration 20250407155134 is recorded.
  NEEDS_TEMP_SU="0"
  if [[ "$DB_EXISTS" != "1" ]]; then
    NEEDS_TEMP_SU="1"
  else
    MIG_DONE="$(su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d "$DB_NAME" -tA -c "SELECT CASE WHEN to_regclass('public.schema_migrations') IS NOT NULL AND EXISTS (SELECT 1 FROM public.schema_migrations WHERE version = 20250407155134) THEN '1' ELSE '0' END;" 2>/dev/null || echo "0")"
    if [[ "$MIG_DONE" != "1" ]]; then
      NEEDS_TEMP_SU="1"
    fi
  fi
  if [[ "$NEEDS_TEMP_SU" == "1" ]]; then
    bashio::log.info "Granting temporary SUPERUSER to DB role for initial geo-extension migrations..."
    su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d postgres >/dev/null <<SQL
SELECT format('ALTER ROLE %I SUPERUSER', convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8'));
\gexec
SQL
  fi

  export DATABASE_HOST="127.0.0.1"
  export DATABASE_PORT="5432"
  export DATABASE_NAME="$DB_NAME"
  export DATABASE_USER="$DB_USER"
  export DATABASE_PASS="$DB_PASS"
  export DATABASE_SSL="false"

  bashio::log.info "Starting TeslaMate-RS (Ingress :4000, database_mode=embedded, backups=$BACKUP_DIR)"

  CHILD_PID=""
  REVOKE_PID=""
  revoke_temp_su() {
    if [[ "$NEEDS_TEMP_SU" == "1" ]]; then
      if su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d postgres >/dev/null <<SQL
SELECT format('ALTER ROLE %I NOSUPERUSER', convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8'));
\gexec
SQL
      then
        bashio::log.info "Revoked temporary SUPERUSER from DB role."
        NEEDS_TEMP_SU="0"
      else
        bashio::log.error "Failed to revoke temporary SUPERUSER from DB role!"
      fi
    fi
  }
  stop_stack() {
    if [[ -n "$REVOKE_PID" ]] && kill -0 "$REVOKE_PID" 2>/dev/null; then
      kill -TERM "$REVOKE_PID" 2>/dev/null || true
      wait "$REVOKE_PID" 2>/dev/null || true
    fi
    if [[ -n "$CHILD_PID" ]] && kill -0 "$CHILD_PID" 2>/dev/null; then
      kill -TERM "$CHILD_PID" 2>/dev/null || true
      wait "$CHILD_PID" || true
    fi
    revoke_temp_su
    bashio::log.info "Stopping embedded PostgreSQL 17 cleanly..."
    su-exec postgres pg_ctl -D "$PGDATA" -m fast stop >/dev/null 2>&1 || true
    exit 0
  }
  trap stop_stack SIGTERM SIGINT

  /usr/local/bin/teslamate-rs &
  CHILD_PID="$!"

  if [[ "$NEEDS_TEMP_SU" == "1" ]]; then
    (
      TRIES=0
      while kill -0 "$CHILD_PID" 2>/dev/null; do
        sleep 2
        TRIES=$((TRIES + 1))
        DONE="$(su-exec postgres psql -h 127.0.0.1 -p 5432 -d "$DB_NAME" -tA -c "SELECT CASE WHEN to_regclass('public.schema_migrations') IS NOT NULL AND EXISTS (SELECT 1 FROM public.schema_migrations WHERE version = 20250407155134) THEN '1' ELSE '0' END;" 2>/dev/null || echo "0")"
        if [[ "$DONE" == "1" ]]; then
          if su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d postgres >/dev/null <<SQL
SELECT format('ALTER ROLE %I NOSUPERUSER', convert_from(decode('${ROLE_B64}', 'base64'), 'UTF8'));
\gexec
SQL
          then
            bashio::log.info "Initial geo-extension migrations complete; revoked temporary SUPERUSER."
            exit 0
          else
            bashio::log.error "Failed to revoke temporary SUPERUSER after migration; will retry."
          fi
        fi
        if (( TRIES % 90 == 0 )); then
          bashio::log.warning "Still waiting for initial geo-extension migrations to finish before revoking temporary SUPERUSER (${TRIES}x2s)..."
        fi
      done
    ) &
    REVOKE_PID="$!"
  fi

  EXIT_CODE=0
  wait "$CHILD_PID" || EXIT_CODE=$?
  if [[ -n "$REVOKE_PID" ]] && kill -0 "$REVOKE_PID" 2>/dev/null; then
    kill -TERM "$REVOKE_PID" 2>/dev/null || true
    wait "$REVOKE_PID" 2>/dev/null || true
  fi
  revoke_temp_su
  su-exec postgres pg_ctl -D "$PGDATA" -m fast stop >/dev/null 2>&1 || true
  exit "$EXIT_CODE"
fi

# External PostgreSQL mode: skip embedded PG daemon completely for minimal memory usage
export DATABASE_HOST
DATABASE_HOST="$(cfg_str 'database_host')"
if [[ -z "$DATABASE_HOST" ]]; then
  bashio::exit.nok "database_host must be configured when database_mode is 'external'"
fi
DB_PORT_CFG="$(cfg_str 'database_port')"
export DATABASE_PORT="${DB_PORT_CFG:-5432}"
export DATABASE_NAME="$DB_NAME"
export DATABASE_USER="$DB_USER"
export DATABASE_PASS="$DB_PASS"
export DATABASE_SSL
DATABASE_SSL="$(cfg_str 'database_ssl')"

if [[ -z "$ENCRYPTION_KEY_CFG" ]]; then
  bashio::exit.nok "encryption_key must be configured in external database mode (compatible with TeslaMate Vault key)"
fi
export ENCRYPTION_KEY="$ENCRYPTION_KEY_CFG"

bashio::log.info "Starting TeslaMate-RS (Ingress :4000, database_mode=external host=$DATABASE_HOST, backups=$BACKUP_DIR)"
exec /usr/local/bin/teslamate-rs
