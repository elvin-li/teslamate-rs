#!/usr/bin/with-contenv bashio
set -euo pipefail

DB_MODE="$(bashio::config 'database_mode')"
if [[ -z "$DB_MODE" || "$DB_MODE" == "null" ]]; then
  DB_MODE="embedded"
fi

DB_NAME="$(bashio::config 'database_name')"
DB_USER="$(bashio::config 'database_user')"
DB_PASS="$(bashio::config 'database_pass')"
ENCRYPTION_KEY_CFG="$(bashio::config 'encryption_key')"

gen_hex() {
  local bytes="$1"
  head -c "$bytes" /dev/urandom | od -An -tx1 | tr -d ' \n'
}

sql_str() { printf '%s' "$1" | sed "s/'/''/g"; }
sql_ident() { printf '%s' "$1" | sed 's/"/""/g'; }

if bashio::config.true 'mqtt_enabled'; then
  export DISABLE_MQTT="false"
  MQTT_HOST_CFG="$(bashio::config 'mqtt_host')"
  if [[ -n "$MQTT_HOST_CFG" ]]; then
    export MQTT_HOST="$MQTT_HOST_CFG"
    export MQTT_PORT="$(bashio::config 'mqtt_port')"
    export MQTT_USERNAME="$(bashio::config 'mqtt_username')"
    export MQTT_PASSWORD="$(bashio::config 'mqtt_password')"
  elif bashio::services.available 'mqtt'; then
    export MQTT_HOST
    MQTT_HOST="$(bashio::services mqtt 'host')"
    export MQTT_PORT
    MQTT_PORT="$(bashio::services mqtt 'port')"
    export MQTT_USERNAME
    MQTT_USERNAME="$(bashio::services mqtt 'username')"
    export MQTT_PASSWORD
    MQTT_PASSWORD="$(bashio::services mqtt 'password')"
  else
    bashio::log.warning "MQTT enabled but mqtt_host is empty and Supervisor mqtt service not found; disabling MQTT"
    export DISABLE_MQTT="true"
  fi
  export MQTT_NAMESPACE="$(bashio::config 'mqtt_namespace')"
  export MQTT_HOME_ASSISTANT_DISCOVERY
  MQTT_HOME_ASSISTANT_DISCOVERY="$(bashio::config 'mqtt_home_assistant_discovery')"
  export MQTT_HOME_ASSISTANT_DISCOVERY_PREFIX
  MQTT_HOME_ASSISTANT_DISCOVERY_PREFIX="$(bashio::config 'mqtt_home_assistant_discovery_prefix')"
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
export DATABASE_POOL_SIZE="${DATABASE_POOL_SIZE:-3}"

if [[ "$DB_MODE" == "embedded" ]]; then
  if [[ -z "$ENCRYPTION_KEY_CFG" ]]; then
    KEY_FILE="/data/.encryption_key"
    if [[ ! -s "$KEY_FILE" ]]; then
      gen_hex 32 > "$KEY_FILE"
      chmod 600 "$KEY_FILE"
      bashio::log.warning "Generated new ENCRYPTION_KEY in /data/.encryption_key — back up this Add-on snapshot or copy the key if migrating later!"
    fi
    ENCRYPTION_KEY_CFG="$(cat "$KEY_FILE")"
  fi
  export ENCRYPTION_KEY="$ENCRYPTION_KEY_CFG"

  if [[ -z "$DB_PASS" ]]; then
    PASS_FILE="/data/.pg_pass"
    if [[ ! -s "$PASS_FILE" ]]; then
      gen_hex 24 > "$PASS_FILE"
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

  ROLE_ESC="$(sql_str "$DB_USER")"
  PASS_ESC="$(sql_str "$DB_PASS")"
  ROLE_IDENT="$(sql_ident "$DB_USER")"
  DB_ESC="$(sql_str "$DB_NAME")"
  DB_IDENT="$(sql_ident "$DB_NAME")"

  su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d postgres >/dev/null <<SQL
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

  DB_EXISTS="$(su-exec postgres psql -h 127.0.0.1 -p 5432 -d postgres -tAc "SELECT 1 FROM pg_database WHERE datname = '${DB_ESC}';")"
  if [[ "$DB_EXISTS" != "1" ]]; then
    su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d postgres -c "CREATE DATABASE \"${DB_IDENT}\" OWNER \"${ROLE_IDENT}\" ENCODING 'UTF8';" >/dev/null
  fi
  su-exec postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -d "$DB_NAME" -c "ALTER SCHEMA public OWNER TO \"${ROLE_IDENT}\";" >/dev/null

  export DATABASE_HOST="127.0.0.1"
  export DATABASE_PORT="5432"
  export DATABASE_NAME="$DB_NAME"
  export DATABASE_USER="$DB_USER"
  export DATABASE_PASS="$DB_PASS"
  export DATABASE_SSL="false"

  bashio::log.info "Starting TeslaMate-RS (Ingress :4000, database_mode=embedded, backups=$BACKUP_DIR)"

  CHILD_PID=""
  stop_stack() {
    if [[ -n "$CHILD_PID" ]] && kill -0 "$CHILD_PID" 2>/dev/null; then
      kill -TERM "$CHILD_PID" 2>/dev/null || true
      wait "$CHILD_PID" || true
    fi
    bashio::log.info "Stopping embedded PostgreSQL 17 cleanly..."
    su-exec postgres pg_ctl -D "$PGDATA" -m fast stop >/dev/null 2>&1 || true
    exit 0
  }
  trap stop_stack SIGTERM SIGINT

  /usr/local/bin/teslamate-rs &
  CHILD_PID="$!"
  wait "$CHILD_PID"
  EXIT_CODE=$?
  su-exec postgres pg_ctl -D "$PGDATA" -m fast stop >/dev/null 2>&1 || true
  exit "$EXIT_CODE"
fi

# External PostgreSQL mode: skip embedded PG daemon completely for minimal memory usage
export DATABASE_HOST
DATABASE_HOST="$(bashio::config 'database_host')"
if [[ -z "$DATABASE_HOST" ]]; then
  bashio::exit.nok "database_host must be configured when database_mode is 'external'"
fi
export DATABASE_PORT
DATABASE_PORT="$(bashio::config 'database_port')"
export DATABASE_NAME="$DB_NAME"
export DATABASE_USER="$DB_USER"
export DATABASE_PASS="$DB_PASS"
export DATABASE_SSL
DATABASE_SSL="$(bashio::config 'database_ssl')"

if [[ -z "$ENCRYPTION_KEY_CFG" ]]; then
  bashio::exit.nok "encryption_key must be configured in external database mode (compatible with TeslaMate Vault key)"
fi
export ENCRYPTION_KEY="$ENCRYPTION_KEY_CFG"

bashio::log.info "Starting TeslaMate-RS (Ingress :4000, database_mode=external host=$DATABASE_HOST, backups=$BACKUP_DIR)"
exec /usr/local/bin/teslamate-rs
