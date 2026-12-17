#!/usr/bin/env sh
set -eu

REPO="elvin-li/teslamate-rs"
RAW_BASE="https://raw.githubusercontent.com/${REPO}/main"
INSTALL_DIR="./teslamate-rs"
PORT="4000"
PORT_SET=0
VERSION="latest"
TZ_ARG=""
WITH_MQTT=0
EXTERNAL_DB=0
DB_HOST="host.docker.internal"
WITH_AUTH=0
AUTH_USER="admin"
AUTH_PASS=""
ACTION="install"
PURGE=0
NO_START=0
TMP_COMPOSE=""

cleanup() {
  rm -f "${TMP_COMPOSE:-}"
}
trap cleanup EXIT INT TERM

usage() {
  cat <<'EOF'
TeslaMate-RS Docker installer & manager

Usage:
  install.sh [options]

Install / Upgrade options:
  --dir <path>             Target directory (default: ./teslamate-rs)
  --port <port>            HTTP listen port (default: 4000)
  --version <tag>          Container image tag (default: latest, e.g. 0.8.1 or v0.8.1)
  --tz <timezone>          Container TZ (default: auto-detect host TZ, fallback UTC)
  --with-mqtt              Enable built-in Mosquitto broker (--profile mqtt) & DISABLE_MQTT=false
  --external-db            Use deploy/docker-compose.external-db.yml (no local PostgreSQL)
  --db-host <host>         External PostgreSQL host for --external-db (default: host.docker.internal)
  --with-auth              Enable HTTP Basic Auth in new .env (auto-generates password if omitted)
  --auth-user <user>       Basic Auth username (default: admin)
  --auth-password <pass>   Basic Auth password (implies --with-auth)
  --no-start               Download files and generate .env without starting containers

Management actions:
  --upgrade, --update      Refresh compose file, pull image, and recreate containers (preserves .env)
  --status                 Show container status and /health/ready check
  --logs                   Show recent teslamate-rs container logs
  --uninstall              Stop and remove containers (keeps .env, backups, import, srtm, DB volume)
  --purge                  With --uninstall: also delete Docker volumes (DESTROYS embedded DB volume!)
  -h, --help               Show this help message
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --dir)
      [ "$#" -ge 2 ] || { echo "Missing value for --dir" >&2; exit 1; }
      INSTALL_DIR="$2"
      shift 2
      ;;
    --port)
      [ "$#" -ge 2 ] || { echo "Missing value for --port" >&2; exit 1; }
      PORT="$2"
      PORT_SET=1
      shift 2
      ;;
    --version)
      [ "$#" -ge 2 ] || { echo "Missing value for --version" >&2; exit 1; }
      VERSION="${2#v}"
      shift 2
      ;;
    --tz)
      [ "$#" -ge 2 ] || { echo "Missing value for --tz" >&2; exit 1; }
      TZ_ARG="$2"
      shift 2
      ;;
    --with-mqtt)
      WITH_MQTT=1
      shift
      ;;
    --external-db)
      EXTERNAL_DB=1
      shift
      ;;
    --db-host)
      [ "$#" -ge 2 ] || { echo "Missing value for --db-host" >&2; exit 1; }
      DB_HOST="$2"
      shift 2
      ;;
    --with-auth)
      WITH_AUTH=1
      shift
      ;;
    --auth-user)
      [ "$#" -ge 2 ] || { echo "Missing value for --auth-user" >&2; exit 1; }
      AUTH_USER="$2"
      shift 2
      ;;
    --auth-password)
      [ "$#" -ge 2 ] || { echo "Missing value for --auth-password" >&2; exit 1; }
      AUTH_PASS="$2"
      WITH_AUTH=1
      shift 2
      ;;
    --upgrade|--update)
      ACTION="upgrade"
      shift
      ;;
    --status)
      ACTION="status"
      shift
      ;;
    --logs)
      ACTION="logs"
      shift
      ;;
    --uninstall)
      ACTION="uninstall"
      shift
      ;;
    --purge)
      PURGE=1
      shift
      ;;
    --no-start)
      NO_START=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

case "$PORT" in
  ''|*[!0-9]*)
    echo "Invalid port: $PORT (must be 1..65535)" >&2
    exit 1
    ;;
esac
if [ "$PORT" -lt 1 ] || [ "$PORT" -gt 65535 ]; then
  echo "Invalid port: $PORT (must be 1..65535)" >&2
  exit 1
fi

if [ "$PURGE" -eq 1 ] && [ "$ACTION" != "uninstall" ]; then
  echo "Error: --purge can only be used together with --uninstall." >&2
  exit 1
fi

if ! command -v docker >/dev/null 2>&1; then
  echo "Error: docker is not installed or not in PATH." >&2
  exit 1
fi

if ! docker compose version >/dev/null 2>&1; then
  echo "Error: 'docker compose' plugin is required." >&2
  exit 1
fi

if ! docker info >/dev/null 2>&1; then
  echo "Error: Docker daemon is not running or current user lacks permission to access Docker socket." >&2
  exit 1
fi

# Safely read a single key from .env without executing shell code
read_env_var() {
  file="$1"
  key="$2"
  [ -f "$file" ] || return 0
  awk -F= -v k="$key" '
    /^[[:space:]]*#/ || /^[[:space:]]*$/ { next }
    {
      line = $0
      sub(/^[[:space:]]*export[[:space:]]+/, "", line)
      idx = index(line, "=")
      if (idx == 0) next
      name = substr(line, 1, idx - 1)
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", name)
      if (name == k) {
        val = substr(line, idx + 1)
        gsub(/^[[:space:]]+|[[:space:]]+$/, "", val)
        if ((val ~ /^".*"$/) || (val ~ /^'\''.*'\''$/)) {
          val = substr(val, 2, length(val) - 2)
        }
        print val
        exit
      }
    }
  ' "$file"
}

detect_tz() {
  if [ -n "$TZ_ARG" ]; then
    printf '%s\n' "$TZ_ARG"
    return
  fi
  if [ -n "${TZ:-}" ]; then
    printf '%s\n' "$TZ"
    return
  fi
  if command -v timedatectl >/dev/null 2>&1; then
    td_tz=$(timedatectl show -p Timezone --value 2>/dev/null || true)
    if [ -n "$td_tz" ]; then
      printf '%s\n' "$td_tz"
      return
    fi
  fi
  if [ -f /etc/timezone ]; then
    etc_tz=$(tr -d ' \t\r\n' </etc/timezone 2>/dev/null || true)
    if [ -n "$etc_tz" ]; then
      printf '%s\n' "$etc_tz"
      return
    fi
  fi
  if [ -L /etc/localtime ]; then
    lt_target=$(readlink /etc/localtime 2>/dev/null || true)
    case "$lt_target" in
      *zoneinfo/*)
        printf '%s\n' "${lt_target#*zoneinfo/}"
        return
        ;;
    esac
  fi
  printf 'UTC\n'
}

fetch_url() {
  url="$1"
  dest="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url" -o "$dest"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$dest" "$url"
  else
    echo "Error: curl or wget is required to download configuration." >&2
    exit 1
  fi
}

gen_secret() {
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex 24
  elif [ -r /dev/urandom ]; then
    LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 48
  else
    echo "Error: cannot generate secure random secret (no openssl or /dev/urandom)." >&2
    exit 1
  fi
}

http_probe_ok() {
  probe_url="$1"
  if command -v curl >/dev/null 2>&1; then
    curl -fsS --max-time 3 "$probe_url" >/dev/null 2>&1
  elif command -v wget >/dev/null 2>&1; then
    wget -qO- -T 3 "$probe_url" >/dev/null 2>&1
  else
    return 1
  fi
}

port_in_use() {
  p="$1"
  if command -v ss >/dev/null 2>&1; then
    ss -lnt 2>/dev/null | awk '{print $4}' | grep -Eq "[:.]${p}$"
    return $?
  elif command -v lsof >/dev/null 2>&1; then
    lsof -nP -iTCP:"$p" -sTCP:LISTEN >/dev/null 2>&1
    return $?
  fi
  return 1
}

ENV_FILE="${INSTALL_DIR}/.env"
COMPOSE_FILE="${INSTALL_DIR}/docker-compose.yml"

# Determine MQTT profile setting for management actions & upgrades
resolve_profile_args() {
  if [ "$WITH_MQTT" -eq 1 ]; then
    printf '%s' "--profile mqtt"
    return
  fi
  if [ -f "$ENV_FILE" ]; then
    cur_disable=$(read_env_var "$ENV_FILE" "DISABLE_MQTT")
    cur_host=$(read_env_var "$ENV_FILE" "MQTT_HOST")
    if [ "$cur_disable" = "false" ] && { [ -z "$cur_host" ] || [ "$cur_host" = "mosquitto" ]; }; then
      printf '%s' "--profile mqtt"
      return
    fi
  fi
  if [ -f "$COMPOSE_FILE" ]; then
    if (cd "$INSTALL_DIR" && docker compose ps --status running --services 2>/dev/null | grep -qx "mosquitto"); then
      printf '%s' "--profile mqtt"
      return
    fi
  fi
  printf ''
}

effective_port() {
  if [ "$PORT_SET" -eq 1 ]; then
    printf '%s' "$PORT"
    return
  fi
  env_p=$(read_env_var "$ENV_FILE" "PORT")
  if [ -n "$env_p" ]; then
    printf '%s' "$env_p"
  else
    printf '%s' "$PORT"
  fi
}

if [ "$ACTION" = "status" ]; then
  [ -f "$COMPOSE_FILE" ] || { echo "No docker-compose.yml found in ${INSTALL_DIR}" >&2; exit 1; }
  CHECK_PORT=$(effective_port)
  (cd "$INSTALL_DIR" && docker compose --profile mqtt ps)
  echo ""
  if http_probe_ok "http://127.0.0.1:${CHECK_PORT}/health/ready"; then
    echo "Health check: READY (http://127.0.0.1:${CHECK_PORT}/health/ready)"
  else
    echo "Health check: NOT READY (http://127.0.0.1:${CHECK_PORT}/health/ready)"
    exit 1
  fi
  exit 0
fi

if [ "$ACTION" = "logs" ]; then
  [ -f "$COMPOSE_FILE" ] || { echo "No docker-compose.yml found in ${INSTALL_DIR}" >&2; exit 1; }
  (cd "$INSTALL_DIR" && docker compose logs --tail=100 teslamate-rs)
  exit 0
fi

if [ "$ACTION" = "uninstall" ]; then
  [ -f "$COMPOSE_FILE" ] || { echo "No docker-compose.yml found in ${INSTALL_DIR}" >&2; exit 1; }
  if [ "$PURGE" -eq 1 ]; then
    echo "Stopping containers and removing Docker volumes (--purge)..."
    (cd "$INSTALL_DIR" && docker compose --profile mqtt down -v --remove-orphans)
  else
    echo "Stopping and removing containers (preserving Docker volumes, .env, and data directories)..."
    (cd "$INSTALL_DIR" && docker compose --profile mqtt down --remove-orphans)
  fi
  echo "Done. Preserved host files under ${INSTALL_DIR} (.env, backups/, import/, srtm/)."
  exit 0
fi

if [ "$ACTION" = "upgrade" ]; then
  [ -d "$INSTALL_DIR" ] && [ -f "$ENV_FILE" ] || {
    echo "Error: existing installation not found in ${INSTALL_DIR} (missing ${ENV_FILE})." >&2
    exit 1
  }
  if [ "$EXTERNAL_DB" -eq 0 ] && [ -f "$COMPOSE_FILE" ]; then
    if ! grep -q '^  database:' "$COMPOSE_FILE" 2>/dev/null; then
      EXTERNAL_DB=1
    fi
  fi
fi

mkdir -p "$INSTALL_DIR" "$INSTALL_DIR/backups" "$INSTALL_DIR/import" "$INSTALL_DIR/srtm"

if [ "$EXTERNAL_DB" -eq 1 ]; then
  COMPOSE_URL="${RAW_BASE}/deploy/docker-compose.external-db.yml"
  echo "Downloading external-db docker-compose.yml into ${INSTALL_DIR}..."
else
  COMPOSE_URL="${RAW_BASE}/docker-compose.yml"
  echo "Downloading docker-compose.yml into ${INSTALL_DIR}..."
fi

TMP_COMPOSE="${INSTALL_DIR}/docker-compose.yml.tmp.$$"
fetch_url "$COMPOSE_URL" "$TMP_COMPOSE"

if [ "$EXTERNAL_DB" -eq 1 ]; then
  sed -e '/^[[:space:]]*build:/d' \
      -e 's|\.\./backups:|./backups:|g' \
      -e 's|\.\./import:|./import:|g' \
      -e 's|\.\./srtm:|./srtm:|g' \
      "$TMP_COMPOSE" > "${COMPOSE_FILE}.new"
else
  sed -e '/^[[:space:]]*build:/d' "$TMP_COMPOSE" > "${COMPOSE_FILE}.new"
fi
rm -f "$TMP_COMPOSE"
TMP_COMPOSE=""

if [ "$VERSION" != "latest" ]; then
  sed "s|ghcr.io/${REPO}:latest|ghcr.io/${REPO}:${VERSION}|g" "${COMPOSE_FILE}.new" > "$COMPOSE_FILE"
  rm -f "${COMPOSE_FILE}.new"
else
  mv -f "${COMPOSE_FILE}.new" "$COMPOSE_FILE"
fi

AUTH_GENERATED=""
EXT_NEEDS_CONFIG=0

if [ -f "$ENV_FILE" ]; then
  echo "Existing ${ENV_FILE} found; preserving credentials and configuration."
else
  TZ_VAL=$(detect_tz)
  if [ "$WITH_MQTT" -eq 1 ]; then
    DISABLE_MQTT_VAL="false"
  else
    DISABLE_MQTT_VAL="true"
  fi

  if [ "$WITH_AUTH" -eq 1 ] && [ -z "$AUTH_PASS" ]; then
    AUTH_PASS=$(gen_secret)
    AUTH_GENERATED="$AUTH_PASS"
  fi

  if [ "$EXTERNAL_DB" -eq 1 ]; then
    ENC_KEY="replace_with_existing_or_new_encryption_key"
    DB_PASS="replace_with_existing_db_password"
    DB_HOST_VAL="$DB_HOST"
    MQTT_HOST_VAL="host.docker.internal"
    EXT_NEEDS_CONFIG=1
  else
    ENC_KEY=$(gen_secret)
    DB_PASS=$(gen_secret)
    DB_HOST_VAL="database"
    MQTT_HOST_VAL="mosquitto"
  fi

  umask 077
  cat > "$ENV_FILE" <<EOF
ENCRYPTION_KEY=${ENC_KEY}

DATABASE_USER=teslamate
DATABASE_PASS=${DB_PASS}
DATABASE_NAME=teslamate
DATABASE_HOST=${DB_HOST_VAL}
DATABASE_PORT=5432
DATABASE_POOL_SIZE=3
DATABASE_SSL=false

POSTGRES_USER=teslamate
POSTGRES_PASSWORD=${DB_PASS}
POSTGRES_DB=teslamate
POSTGRES_SHARED_BUFFERS=32MB

DISABLE_MQTT=${DISABLE_MQTT_VAL}
MQTT_HOST=${MQTT_HOST_VAL}
MQTT_PORT=1883
MQTT_USERNAME=
MQTT_PASSWORD=
MQTT_NAMESPACE=
MQTT_HOME_ASSISTANT_DISCOVERY=false
MQTT_BIND_ADDR=127.0.0.1

SRTM_CACHE_DIR=/srtm
DISABLE_TERRAIN=false
BACKUP_SCHEDULE_HOURS=0
BACKUP_RETENTION_COUNT=14

TZ=${TZ_VAL}
PORT=${PORT}

AUTH_USERNAME=${AUTH_USER}
AUTH_PASSWORD=${AUTH_PASS}
EOF
  chmod 600 "$ENV_FILE"
  if [ "$EXT_NEEDS_CONFIG" -eq 1 ]; then
    echo "Generated template ${ENV_FILE} for external PostgreSQL (mode 600)."
  else
    echo "Generated ${ENV_FILE} with random ENCRYPTION_KEY and DATABASE_PASS (mode 600)."
  fi
fi

if [ "$EXT_NEEDS_CONFIG" -eq 1 ]; then
  echo ""
  echo "External PostgreSQL template prepared in ${INSTALL_DIR}."
  echo "Next steps:"
  echo "  1. Edit ${ENV_FILE} and set your existing ENCRYPTION_KEY, DATABASE_HOST, DATABASE_USER, DATABASE_PASS, and DATABASE_NAME."
  echo "  2. Start with: cd ${INSTALL_DIR} && docker compose up -d"
  exit 0
fi

if [ "$NO_START" -eq 1 ]; then
  echo ""
  echo "Prepared TeslaMate-RS in ${INSTALL_DIR} (--no-start set)."
  echo "Start later with: cd ${INSTALL_DIR} && docker compose up -d"
  exit 0
fi

CHECK_PORT=$(effective_port)
if [ "$ACTION" = "install" ] && port_in_use "$CHECK_PORT"; then
  echo "Warning: TCP port ${CHECK_PORT} appears to be in use on the host. If startup fails, pass --port <free-port>." >&2
fi

PROFILE_ARGS=$(resolve_profile_args)
echo "Pulling image and starting TeslaMate-RS..."
# shellcheck disable=SC2086
(cd "$INSTALL_DIR" && docker compose $PROFILE_ARGS pull && docker compose $PROFILE_ARGS up -d --no-build --remove-orphans)

echo "Waiting for http://127.0.0.1:${CHECK_PORT}/health/ready ..."
READY=0
i=0
while [ "$i" -lt 30 ]; do
  if http_probe_ok "http://127.0.0.1:${CHECK_PORT}/health/ready"; then
    READY=1
    break
  fi
  i=$((i + 1))
  sleep 2
done

echo ""
if [ "$READY" -eq 1 ]; then
  echo "TeslaMate-RS is ready at http://localhost:${CHECK_PORT}/"
else
  echo "Containers started, still warming up. Check logs with:"
  echo "  cd ${INSTALL_DIR} && docker compose logs -f teslamate-rs"
fi

if [ -n "$AUTH_GENERATED" ]; then
  echo "Basic Auth enabled (user: ${AUTH_USER}) with generated password: ${AUTH_GENERATED}"
  echo "Store this password now — it will not be printed again."
fi

echo "Secrets stored in ${ENV_FILE} — back up ENCRYPTION_KEY safely!"
echo "Useful commands:"
echo "  Upgrade : curl -fsSL ${RAW_BASE}/scripts/install.sh | sh -s -- --dir ${INSTALL_DIR} --upgrade"
echo "  Status  : cd ${INSTALL_DIR} && docker compose ps"
echo "  Diagnose: curl -fsSL ${RAW_BASE}/scripts/doctor.sh | sh -s -- --dir ${INSTALL_DIR} --url http://127.0.0.1:${CHECK_PORT}"
