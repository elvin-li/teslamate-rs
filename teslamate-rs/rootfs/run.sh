#!/usr/bin/with-contenv bashio
set -euo pipefail

export DATABASE_HOST
DATABASE_HOST="$(bashio::config 'database_host')"
export DATABASE_PORT
DATABASE_PORT="$(bashio::config 'database_port')"
export DATABASE_NAME
DATABASE_NAME="$(bashio::config 'database_name')"
export DATABASE_USER
DATABASE_USER="$(bashio::config 'database_user')"
export DATABASE_PASS
DATABASE_PASS="$(bashio::config 'database_pass')"
export DATABASE_SSL
DATABASE_SSL="$(bashio::config 'database_ssl')"
export DATABASE_POOL_SIZE="${DATABASE_POOL_SIZE:-3}"

export ENCRYPTION_KEY
ENCRYPTION_KEY="$(bashio::config 'encryption_key')"
if [[ -z "$ENCRYPTION_KEY" ]]; then
  bashio::exit.nok "encryption_key must be configured (compatible with existing TeslaMate Vault key)"
fi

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

bashio::log.info "Starting TeslaMate-RS (Ingress :4000, backups=$BACKUP_DIR)"
exec /usr/local/bin/teslamate-rs
