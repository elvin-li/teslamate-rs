#!/usr/bin/env bash
set -euo pipefail

# Native macOS launcher for teslamate-rs:
# Sources the parent TeslaMate .env safely and maps POSTGRES_* -> DATABASE_* if unset.
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
PARENT_DIR="$(cd "$REPO_DIR/.." && pwd)"
PARENT_ENV="$PARENT_DIR/.env"

export PATH="/opt/homebrew/opt/postgresql@19/bin:/opt/homebrew/opt/postgresql@18/bin:/opt/homebrew/opt/postgresql@17/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

if [[ -f "$PARENT_ENV" ]]; then
  set -a
  # shellcheck disable=SC1090
  source "$PARENT_ENV"
  set +a
fi

export DATABASE_USER="${DATABASE_USER:-${POSTGRES_USER:-teslamate}}"
export DATABASE_PASS="${DATABASE_PASS:-${POSTGRES_PASSWORD:-}}"
export DATABASE_NAME="${DATABASE_NAME:-${POSTGRES_DB:-teslamate}}"
export DATABASE_HOST="${DATABASE_HOST:-127.0.0.1}"
export DATABASE_PORT="${DATABASE_PORT:-5432}"
export DATABASE_POOL_SIZE="${DATABASE_POOL_SIZE:-3}"
export MQTT_HOST="${MQTT_HOST:-127.0.0.1}"
export MQTT_PORT="${MQTT_PORT:-1883}"
export PORT="${PORT:-4001}"
export HTTP_BINDING_ADDRESS="${HTTP_BINDING_ADDRESS:-127.0.0.1}"

export IMPORT_DIR="${IMPORT_DIR:-$PARENT_DIR/import}"
export BACKUP_DIR="${BACKUP_DIR:-$PARENT_DIR/backups}"
export BACKUP_SCHEDULE_HOURS="${BACKUP_SCHEDULE_HOURS:-0}"
export BACKUP_RETENTION_COUNT="${BACKUP_RETENTION_COUNT:-14}"
export SRTM_CACHE_DIR="${SRTM_CACHE_DIR:-$HOME/Library/Caches/teslamate-srtm}"
mkdir -p "$SRTM_CACHE_DIR"

BIN="$REPO_DIR/target/release/teslamate-rs"
if [[ ! -x "$BIN" ]]; then
  echo "Release binary not found at $BIN; run 'cargo build --release' first." >&2
  exit 1
fi

exec "$BIN"
