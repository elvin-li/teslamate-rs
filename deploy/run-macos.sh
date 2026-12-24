#!/usr/bin/env bash
set -euo pipefail

# Native macOS launcher for teslamate-rs:
# Sources the parent TeslaMate .env safely and maps POSTGRES_* -> DATABASE_* if unset.
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
PARENT_DIR="$(cd "$REPO_DIR/.." && pwd)"
ENV_FILE="$PARENT_DIR/.env"
if [[ ! -f "$ENV_FILE" && -f "$REPO_DIR/.env" ]]; then
  ENV_FILE="$REPO_DIR/.env"
fi

export PATH="/opt/homebrew/opt/postgresql@19/bin:/opt/homebrew/opt/postgresql@18/bin:/opt/homebrew/opt/postgresql@17/bin:/usr/local/opt/postgresql@19/bin:/usr/local/opt/postgresql@18/bin:/usr/local/opt/postgresql@17/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

if [[ -f "$ENV_FILE" ]]; then
  while IFS= read -r line || [[ -n "$line" ]]; do
    line="${line%$'\r'}"
    line="${line#"${line%%[![:space:]]*}"}"
    [[ -z "$line" || "${line:0:1}" == "#" ]] && continue
    if [[ "$line" == export\ * ]]; then
      line="${line#export }"
      line="${line#"${line%%[![:space:]]*}"}"
    fi
    [[ "$line" == *=* ]] || continue
    key="${line%%=*}"
    val="${line#*=}"
    key="${key%"${key##*[![:space:]]}"}"
    [[ "$key" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]] || continue
    if [[ ${#val} -ge 2 && "${val:0:1}" == "'" && "${val: -1}" == "'" ]]; then
      val="${val:1:${#val}-2}"
    elif [[ ${#val} -ge 2 && "${val:0:1}" == '"' && "${val: -1}" == '"' ]]; then
      val="${val:1:${#val}-2}"
    fi
    export "${key}=${val}"
  done < "$ENV_FILE"
fi

export DATABASE_USER="${DATABASE_USER:-${POSTGRES_USER:-teslamate}}"
export DATABASE_PASS="${DATABASE_PASS:-${POSTGRES_PASSWORD:-}}"
export DATABASE_NAME="${DATABASE_NAME:-${POSTGRES_DB:-teslamate}}"
export DATABASE_HOST="${DATABASE_HOST:-127.0.0.1}"
export DATABASE_PORT="${DATABASE_PORT:-5432}"
umask 0077
export DATABASE_POOL_SIZE="${DATABASE_POOL_SIZE:-6}"
export MQTT_HOST="${MQTT_HOST:-127.0.0.1}"
export MQTT_PORT="${MQTT_PORT:-1883}"
export PORT="${PORT:-4001}"
export HTTP_BINDING_ADDRESS="${HTTP_BINDING_ADDRESS:-127.0.0.1}"
# Set HTTP_UNIX_SOCKET (e.g. /path/to/teslamate-rs.sock) to bind a Unix domain socket instead of TCP PORT.
export HTTP_UNIX_SOCKET="${HTTP_UNIX_SOCKET:-}"

export IMPORT_DIR="${IMPORT_DIR:-$PARENT_DIR/import}"
export BACKUP_DIR="${BACKUP_DIR:-$PARENT_DIR/backups}"
export BACKUP_SCHEDULE_HOURS="${BACKUP_SCHEDULE_HOURS:-0}"
export BACKUP_RETENTION_COUNT="${BACKUP_RETENTION_COUNT:-14}"
export SRTM_CACHE_DIR="${SRTM_CACHE_DIR:-$HOME/Library/Caches/teslamate-srtm}"
mkdir -p "$SRTM_CACHE_DIR"

BIN="$REPO_DIR/target/release/teslamate-rs"
if [[ ! -x "$BIN" && -x "$REPO_DIR/teslamate-rs" ]]; then
  BIN="$REPO_DIR/teslamate-rs"
elif [[ ! -x "$BIN" ]] && command -v teslamate-rs >/dev/null 2>&1; then
  BIN="$(command -v teslamate-rs)"
fi
if [[ ! -x "$BIN" ]]; then
  echo "teslamate-rs binary not found at $REPO_DIR/target/release/teslamate-rs or in PATH." >&2
  exit 1
fi

exec "$BIN"
