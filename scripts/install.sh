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
NO_AUTH=0
AUTH_USER="admin"
AUTH_USER_SET=0
AUTH_PASS=""
AUTH_PASS_EXPLICIT=0
INSTALL_DOCKER=0
DOMAIN=""
EMAIL=""
CF_TOKEN=""
QUICK_TUNNEL=0
WITH_WATCHTOWER=0
BIND_ARG=""
ACTION="install"
PURGE=0
NO_START=0
TMP_COMPOSE=""
TMP_ENV=""
DOCKER_SUDO=""

cleanup() {
  rm -f "${TMP_COMPOSE:-}" "${TMP_ENV:-}"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

usage() {
  cat <<'EOF'
TeslaMate-RS Docker & Cloud VPS installer / manager

Usage:
  install.sh [options]

Install / Cloud / Reverse Proxy options:
  --dir <path>             Target directory (default: ./teslamate-rs)
  --port <port>            HTTP listen port (default: 4000)
  --version <tag>          Container image tag (default: latest, e.g. 0.8.1 or v0.8.1)
  --tz <timezone>          Container TZ (default: auto-detect host TZ, fallback UTC)
  --install-docker         Install Docker Engine + Compose plugin on blank Linux VPS if missing
  --domain <fqdn>          Enable Caddy automatic Let's Encrypt HTTPS for this domain (binds HTTP to 127.0.0.1)
  --email <email>          Optional ACME email for Caddy Let's Encrypt notifications (with --domain)
  --cf-token <token>       Enable Cloudflare Zero Trust fixed-domain tunnel (no open ports required)
  --quick-tunnel           Enable temporary Cloudflare Quick Tunnel (https://*.trycloudflare.com)
  --with-watchtower        Enable daily 04:30 auto-updates for teslamate-rs container only (never DB)
  --bind <addr>            Host HTTP bind IP override (default: 127.0.0.1 with HTTPS/Tunnel, else 0.0.0.0)
  --with-mqtt              Enable built-in Mosquitto broker (--profile mqtt) & DISABLE_MQTT=false
  --external-db            Use deploy/docker-compose.external-db.yml (no local PostgreSQL)
  --db-host <host>         External PostgreSQL host for --external-db (default: host.docker.internal)
  --with-auth              Enable HTTP Basic Auth in .env (auto-generates password if omitted)
  --auth-user <user>       Basic Auth username (default: admin)
  --auth-password <pass>   Basic Auth password (implies --with-auth)
  --no-auth                Skip automatic Basic Auth when using --domain / --cf-token / --quick-tunnel
  --no-start               Download files and generate .env without starting containers

Management actions:
  --upgrade, --update      Refresh compose & active overlays, pull images, recreate containers (preserves .env)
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
    --install-docker)
      INSTALL_DOCKER=1
      shift
      ;;
    --domain)
      [ "$#" -ge 2 ] || { echo "Missing value for --domain" >&2; exit 1; }
      DOMAIN="$2"
      shift 2
      ;;
    --email)
      [ "$#" -ge 2 ] || { echo "Missing value for --email" >&2; exit 1; }
      EMAIL="$2"
      shift 2
      ;;
    --cf-token)
      [ "$#" -ge 2 ] || { echo "Missing value for --cf-token" >&2; exit 1; }
      CF_TOKEN="$2"
      shift 2
      ;;
    --quick-tunnel)
      QUICK_TUNNEL=1
      shift
      ;;
    --with-watchtower)
      WITH_WATCHTOWER=1
      shift
      ;;
    --bind)
      [ "$#" -ge 2 ] || { echo "Missing value for --bind" >&2; exit 1; }
      BIND_ARG="$2"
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
    --no-auth)
      NO_AUTH=1
      shift
      ;;
    --auth-user)
      [ "$#" -ge 2 ] || { echo "Missing value for --auth-user" >&2; exit 1; }
      AUTH_USER="$2"
      AUTH_USER_SET=1
      shift 2
      ;;
    --auth-password)
      [ "$#" -ge 2 ] || { echo "Missing value for --auth-password" >&2; exit 1; }
      AUTH_PASS="$2"
      AUTH_PASS_EXPLICIT=1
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

# Validate CLI options before touching Docker or filesystem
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

INGRESS_COUNT=0
[ -n "$DOMAIN" ] && INGRESS_COUNT=$((INGRESS_COUNT + 1))
[ -n "$CF_TOKEN" ] && INGRESS_COUNT=$((INGRESS_COUNT + 1))
[ "$QUICK_TUNNEL" -eq 1 ] && INGRESS_COUNT=$((INGRESS_COUNT + 1))
if [ "$INGRESS_COUNT" -gt 1 ]; then
  echo "Error: --domain, --cf-token, and --quick-tunnel are mutually exclusive; choose one ingress mode." >&2
  exit 1
fi

if [ -n "$DOMAIN" ]; then
  DOMAIN="${DOMAIN#https://}"
  DOMAIN="${DOMAIN#http://}"
  DOMAIN="${DOMAIN%/}"
  case "$DOMAIN" in
    ''|*[[:space:]]*|*/*|*\{*|*\}*|*\;*|*\"*|*\'*)
      echo "Invalid --domain: '$DOMAIN' (expected a bare hostname such as teslamate.example.com)" >&2
      exit 1
      ;;
  esac
fi

if [ -n "$EMAIL" ]; then
  case "$EMAIL" in
    *[[:space:]]*|*\{*|*\}*|*\;*|*\"*|*\'*)
      echo "Invalid --email: '$EMAIL'" >&2
      exit 1
      ;;
  esac
fi

NL_CHAR=$(printf '\n_')
NL_CHAR=${NL_CHAR%_}
CR_CHAR=$(printf '\r')
check_no_newlines() {
  flag_name="$1"
  flag_val="$2"
  case "$flag_val" in
    *"$NL_CHAR"*|*"$CR_CHAR"*)
      echo "Invalid ${flag_name}: value must not contain newline characters." >&2
      exit 1
      ;;
  esac
}
check_no_newlines "--domain" "$DOMAIN"
check_no_newlines "--email" "$EMAIL"
check_no_newlines "--cf-token" "$CF_TOKEN"
check_no_newlines "--auth-user" "$AUTH_USER"
check_no_newlines "--auth-password" "$AUTH_PASS"
check_no_newlines "--tz" "$TZ_ARG"
check_no_newlines "--db-host" "$DB_HOST"
check_no_newlines "--bind" "$BIND_ARG"

if [ "$VERSION" != "latest" ]; then
  case "$VERSION" in
    ''|*[!0-9A-Za-z._-]*)
      echo "Invalid --version: '$VERSION' (expected latest or semver tag like 0.8.1)" >&2
      exit 1
      ;;
  esac
fi

if [ "$AUTH_PASS_EXPLICIT" -eq 1 ]; then
  case "$AUTH_PASS" in
    ''|replace_with*)
      echo "Error: --auth-password must not be empty or a placeholder (replace_with*)." >&2
      exit 1
      ;;
  esac
fi

if [ -n "$CF_TOKEN" ] || [ "$QUICK_TUNNEL" -eq 1 ]; then
  case "$(uname -m)" in
    armv7l|armv8l|armv7|armhf)
      echo "Error: Cloudflare Tunnel Docker images (cloudflare/cloudflared) only support amd64 and arm64 (detected $(uname -m)). Use --domain (Caddy HTTPS), Tailscale, or native cloudflared-linux-arm instead." >&2
      exit 1
      ;;
  esac
fi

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

fetch_stdout() {
  url="$1"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO- "$url"
  else
    echo "Error: curl or wget is required." >&2
    exit 1
  fi
}

ensure_docker() {
  SUDO=""
  if [ "$(id -u)" -ne 0 ] && command -v sudo >/dev/null 2>&1; then
    SUDO="sudo"
  fi

  if ! command -v docker >/dev/null 2>&1; then
    if [ "$INSTALL_DOCKER" -eq 1 ]; then
      if [ "$(uname -s)" != "Linux" ]; then
        echo "Error: --install-docker is only supported on Linux (install Docker Desktop or OrbStack on $(uname -s))." >&2
        exit 1
      fi
      if [ "$(id -u)" -ne 0 ] && [ -z "$SUDO" ]; then
        echo "Error: root or sudo is required to install Docker Engine." >&2
        exit 1
      fi
      echo "Installing Docker Engine + Compose plugin via https://get.docker.com ..."
      if [ -n "$SUDO" ]; then
        fetch_stdout "https://get.docker.com" | $SUDO sh
      else
        fetch_stdout "https://get.docker.com" | sh
      fi
      if command -v systemctl >/dev/null 2>&1; then
        $SUDO systemctl enable --now docker >/dev/null 2>&1 || true
      fi
      if [ "$(id -u)" -ne 0 ] && command -v usermod >/dev/null 2>&1; then
        CUR_USER=$(id -un)
        $SUDO usermod -aG docker "$CUR_USER" >/dev/null 2>&1 || true
      fi
      DOCKER_SUDO="$SUDO"
    else
      echo "Error: docker is not installed. Re-run with --install-docker (Linux) or install Docker first." >&2
      exit 1
    fi
  fi

  if ! $DOCKER_SUDO docker compose version >/dev/null 2>&1; then
    echo "Error: 'docker compose' plugin is required." >&2
    exit 1
  fi

  if ! $DOCKER_SUDO docker info >/dev/null 2>&1; then
    if [ -z "$DOCKER_SUDO" ] && [ "$(id -u)" -ne 0 ] && [ -n "$SUDO" ]; then
      if $SUDO docker info >/dev/null 2>&1; then
        DOCKER_SUDO="$SUDO"
        return 0
      fi
    fi
    echo "Error: Docker daemon is not running or current user lacks permission to access Docker socket." >&2
    exit 1
  fi
}

ensure_docker

dc() {
  (unset COMPOSE_FILE; cd "$INSTALL_DIR" && $DOCKER_SUDO docker compose "$@")
}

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

# Safely set or replace KEY=VALUE in .env without shell expansion or sed-delimiter pitfalls
upsert_env_var() {
  file="$1"
  key="$2"
  val="$3"
  TMP_ENV="${file}.tmp.$$"
  (
    umask 077
    TM_UPSERT_VAL="$val" awk -v k="$key" '
      BEGIN { found = 0; v = ENVIRON["TM_UPSERT_VAL"] }
      {
        line = $0
        raw = line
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
        print line
      }
      END {
        if (!found) print k "=" v
      }
    ' "$file" > "$TMP_ENV"
    chmod 600 "$TMP_ENV"
  )
  mv -f "$TMP_ENV" "$file"
  TMP_ENV=""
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
BASE_COMPOSE_YML="${INSTALL_DIR}/docker-compose.yml"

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
  if [ -f "$BASE_COMPOSE_YML" ]; then
    if dc --profile mqtt ps --status running --services 2>/dev/null | grep -qx "mosquitto"; then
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

effective_probe_host() {
  cur_bind=$(read_env_var "$ENV_FILE" "HTTP_BIND_ADDR")
  if [ -n "$cur_bind" ] && [ "$cur_bind" != "0.0.0.0" ] && [ "$cur_bind" != "::" ] && [ "$cur_bind" != "127.0.0.1" ]; then
    case "$cur_bind" in
      \[*\]) printf '%s' "$cur_bind" ;;
      *:*) printf '[%s]' "$cur_bind" ;;
      *) printf '%s' "$cur_bind" ;;
    esac
  else
    printf '127.0.0.1'
  fi
}

if [ "$ACTION" = "status" ]; then
  [ -f "$BASE_COMPOSE_YML" ] || { echo "No docker-compose.yml found in ${INSTALL_DIR}" >&2; exit 1; }
  CHECK_PORT=$(effective_port)
  PROBE_HOST=$(effective_probe_host)
  dc --profile mqtt ps
  echo ""
  if http_probe_ok "http://${PROBE_HOST}:${CHECK_PORT}/health/ready"; then
    echo "Health check: READY (http://${PROBE_HOST}:${CHECK_PORT}/health/ready)"
  else
    echo "Health check: NOT READY (http://${PROBE_HOST}:${CHECK_PORT}/health/ready)"
    exit 1
  fi
  exit 0
fi

if [ "$ACTION" = "logs" ]; then
  [ -f "$BASE_COMPOSE_YML" ] || { echo "No docker-compose.yml found in ${INSTALL_DIR}" >&2; exit 1; }
  dc logs --tail=100 teslamate-rs
  exit 0
fi

if [ "$ACTION" = "uninstall" ]; then
  [ -f "$BASE_COMPOSE_YML" ] || { echo "No docker-compose.yml found in ${INSTALL_DIR}" >&2; exit 1; }
  if [ "$PURGE" -eq 1 ]; then
    echo "Stopping containers and removing Docker volumes (--purge)..."
    dc --profile mqtt down -v --remove-orphans
  else
    echo "Stopping and removing containers (preserving Docker volumes, .env, and data directories)..."
    dc --profile mqtt down --remove-orphans
  fi
  echo "Done. Preserved host files under ${INSTALL_DIR} (.env, backups/, import/, srtm/)."
  exit 0
fi

if [ "$ACTION" = "upgrade" ]; then
  [ -d "$INSTALL_DIR" ] && [ -f "$ENV_FILE" ] || {
    echo "Error: existing installation not found in ${INSTALL_DIR} (missing ${ENV_FILE})." >&2
    exit 1
  }
  if [ "$EXTERNAL_DB" -eq 0 ] && [ -f "$BASE_COMPOSE_YML" ]; then
    if ! grep -q '^  database:' "$BASE_COMPOSE_YML" 2>/dev/null; then
      EXTERNAL_DB=1
    fi
  fi
fi

mkdir -p "$INSTALL_DIR" "$INSTALL_DIR/backups" "$INSTALL_DIR/import" "$INSTALL_DIR/srtm" "$INSTALL_DIR/scripts"
if [ "$(id -u)" -eq 0 ]; then
  chown -R 10001:10001 "$INSTALL_DIR/backups" "$INSTALL_DIR/import" "$INSTALL_DIR/srtm" 2>/dev/null || true
else
  chmod 0775 "$INSTALL_DIR/backups" "$INSTALL_DIR/import" "$INSTALL_DIR/srtm" 2>/dev/null || true
  DIR_NEEDS_CHOWN=0
  for d in "$INSTALL_DIR/backups" "$INSTALL_DIR/import" "$INSTALL_DIR/srtm"; do
    d_uid="$(stat -c '%u' "$d" 2>/dev/null || stat -f '%u' "$d" 2>/dev/null || echo "")"
    d_perm="$(stat -c '%a' "$d" 2>/dev/null || stat -f '%Lp' "$d" 2>/dev/null || echo "")"
    case "$d_perm" in
      *7|*6|*3|*2) other_w=1 ;;
      *) other_w=0 ;;
    esac
    if [ "$d_uid" != "10001" ] && [ "$other_w" -eq 0 ]; then
      DIR_NEEDS_CHOWN=1
    fi
  done
  if [ "$DIR_NEEDS_CHOWN" -eq 1 ]; then
    echo "Warning: container runs as UID 10001 (read_only rootfs); run 'sudo chown -R 10001:10001 ${INSTALL_DIR}/{backups,import,srtm}' so backups/import/SRTM writes succeed." >&2
  fi
fi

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
      "$TMP_COMPOSE" > "${BASE_COMPOSE_YML}.new"
else
  sed -e '/^[[:space:]]*build:/d' "$TMP_COMPOSE" > "${BASE_COMPOSE_YML}.new"
fi
rm -f "$TMP_COMPOSE"
TMP_COMPOSE=""

if [ "$VERSION" != "latest" ]; then
  sed "s|ghcr.io/${REPO}:latest|ghcr.io/${REPO}:${VERSION}|g" "${BASE_COMPOSE_YML}.new" > "$BASE_COMPOSE_YML"
  rm -f "${BASE_COMPOSE_YML}.new"
else
  mv -f "${BASE_COMPOSE_YML}.new" "$BASE_COMPOSE_YML"
fi

TMP_COMPOSE="${INSTALL_DIR}/scripts/backup.sh.tmp.$$"
if fetch_url "${RAW_BASE}/scripts/backup.sh" "$TMP_COMPOSE" 2>/dev/null; then
  chmod 0755 "$TMP_COMPOSE"
  mv -f "$TMP_COMPOSE" "${INSTALL_DIR}/scripts/backup.sh"
fi
rm -f "$TMP_COMPOSE"
TMP_COMPOSE=""

# Resolve active overlays (CLI flags override, otherwise preserve existing setup on re-run/--upgrade)
WANT_CADDY=0
WANT_CF=0
WANT_QUICK=0
WANT_WT=0

[ -n "$DOMAIN" ] && WANT_CADDY=1
[ -n "$CF_TOKEN" ] && WANT_CF=1
[ "$QUICK_TUNNEL" -eq 1 ] && WANT_QUICK=1
[ "$WITH_WATCHTOWER" -eq 1 ] && WANT_WT=1

if [ -f "$ENV_FILE" ]; then
  OLD_COMPOSE=$(read_env_var "$ENV_FILE" "COMPOSE_FILE")
  if [ "$INGRESS_COUNT" -eq 0 ]; then
    case ":${OLD_COMPOSE}:" in
      *:docker-compose.caddy.yml:*) WANT_CADDY=1 ;;
      *:docker-compose.cf-tunnel.yml:*) WANT_CF=1 ;;
      *:docker-compose.quick-tunnel.yml:*) WANT_QUICK=1 ;;
      *)
        if [ -f "${INSTALL_DIR}/docker-compose.caddy.yml" ]; then
          WANT_CADDY=1
        elif [ -f "${INSTALL_DIR}/docker-compose.cf-tunnel.yml" ]; then
          WANT_CF=1
        elif [ -f "${INSTALL_DIR}/docker-compose.quick-tunnel.yml" ]; then
          WANT_QUICK=1
        fi
        ;;
    esac
  fi
  if [ "$WANT_WT" -eq 0 ]; then
    case ":${OLD_COMPOSE}:" in
      *:docker-compose.watchtower.yml:*) WANT_WT=1 ;;
      *) [ -f "${INSTALL_DIR}/docker-compose.watchtower.yml" ] && WANT_WT=1 ;;
    esac
  fi
fi

download_overlay() {
  ov_name="$1"
  TMP_COMPOSE="${INSTALL_DIR}/${ov_name}.tmp.$$"
  fetch_url "${RAW_BASE}/deploy/${ov_name}" "$TMP_COMPOSE"
  mv -f "$TMP_COMPOSE" "${INSTALL_DIR}/${ov_name}"
  TMP_COMPOSE=""
}

COMPOSE_LIST="docker-compose.yml"
if [ "$WANT_CADDY" -eq 1 ]; then
  download_overlay "docker-compose.caddy.yml"
  COMPOSE_LIST="${COMPOSE_LIST}:docker-compose.caddy.yml"
elif [ "$WANT_CF" -eq 1 ]; then
  download_overlay "docker-compose.cf-tunnel.yml"
  COMPOSE_LIST="${COMPOSE_LIST}:docker-compose.cf-tunnel.yml"
elif [ "$WANT_QUICK" -eq 1 ]; then
  download_overlay "docker-compose.quick-tunnel.yml"
  COMPOSE_LIST="${COMPOSE_LIST}:docker-compose.quick-tunnel.yml"
fi

if [ "$WANT_WT" -eq 1 ]; then
  download_overlay "docker-compose.watchtower.yml"
  COMPOSE_LIST="${COMPOSE_LIST}:docker-compose.watchtower.yml"
fi

PUBLIC_INGRESS=0
if [ "$WANT_CADDY" -eq 1 ] || [ "$WANT_CF" -eq 1 ] || [ "$WANT_QUICK" -eq 1 ]; then
  PUBLIC_INGRESS=1
fi

AUTH_GENERATED=""
EXT_NEEDS_CONFIG=0

if [ -f "$ENV_FILE" ]; then
  echo "Existing ${ENV_FILE} found; preserving credentials and configuration."
  cur_auth_user=$(read_env_var "$ENV_FILE" "AUTH_USERNAME")
  if [ "$AUTH_PASS_EXPLICIT" -eq 1 ]; then
    if [ "$AUTH_USER_SET" -eq 1 ] || [ -z "$cur_auth_user" ]; then
      upsert_env_var "$ENV_FILE" "AUTH_USERNAME" "$AUTH_USER"
    fi
    upsert_env_var "$ENV_FILE" "AUTH_PASSWORD" "$AUTH_PASS"
  elif [ "$ACTION" != "upgrade" ] && { [ "$PUBLIC_INGRESS" -eq 1 ] || [ "$WITH_AUTH" -eq 1 ]; } && [ "$NO_AUTH" -eq 0 ]; then
    cur_auth=$(read_env_var "$ENV_FILE" "AUTH_PASSWORD")
    if [ -z "$cur_auth" ]; then
      AUTH_PASS=$(gen_secret)
      AUTH_GENERATED="$AUTH_PASS"
      if [ "$AUTH_USER_SET" -eq 1 ] || [ -z "$cur_auth_user" ]; then
        upsert_env_var "$ENV_FILE" "AUTH_USERNAME" "$AUTH_USER"
      fi
      upsert_env_var "$ENV_FILE" "AUTH_PASSWORD" "$AUTH_PASS"
    elif [ "$AUTH_USER_SET" -eq 1 ]; then
      upsert_env_var "$ENV_FILE" "AUTH_USERNAME" "$AUTH_USER"
    fi
  elif [ "$AUTH_USER_SET" -eq 1 ]; then
    upsert_env_var "$ENV_FILE" "AUTH_USERNAME" "$AUTH_USER"
  fi
else
  TZ_VAL=$(detect_tz)
  if [ "$WITH_MQTT" -eq 1 ]; then
    DISABLE_MQTT_VAL="false"
  else
    DISABLE_MQTT_VAL="true"
  fi

  if { [ "$WITH_AUTH" -eq 1 ] || [ "$PUBLIC_INGRESS" -eq 1 ]; } && [ "$NO_AUTH" -eq 0 ] && [ -z "$AUTH_PASS" ]; then
    AUTH_PASS=$(gen_secret)
    AUTH_GENERATED="$AUTH_PASS"
  fi

  if [ -n "$BIND_ARG" ]; then
    BIND_VAL="$BIND_ARG"
  elif [ "$PUBLIC_INGRESS" -eq 1 ]; then
    BIND_VAL="127.0.0.1"
  else
    BIND_VAL="0.0.0.0"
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
HTTP_BIND_ADDR=${BIND_VAL}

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

# Apply explicit cloud/overlay updates cleanly to .env
if [ "$COMPOSE_LIST" != "docker-compose.yml" ]; then
  upsert_env_var "$ENV_FILE" "COMPOSE_FILE" "$COMPOSE_LIST"
fi
if [ -n "$BIND_ARG" ]; then
  upsert_env_var "$ENV_FILE" "HTTP_BIND_ADDR" "$BIND_ARG"
elif [ "$PUBLIC_INGRESS" -eq 1 ]; then
  cur_bind=$(read_env_var "$ENV_FILE" "HTTP_BIND_ADDR")
  if [ -z "$cur_bind" ] || [ "$cur_bind" = "0.0.0.0" ]; then
    upsert_env_var "$ENV_FILE" "HTTP_BIND_ADDR" "127.0.0.1"
  fi
fi
[ -n "$DOMAIN" ] && upsert_env_var "$ENV_FILE" "TESLAMATE_DOMAIN" "$DOMAIN"
[ -n "$CF_TOKEN" ] && upsert_env_var "$ENV_FILE" "CF_TUNNEL_TOKEN" "$CF_TOKEN"
[ "$PORT_SET" -eq 1 ] && upsert_env_var "$ENV_FILE" "PORT" "$PORT"
[ "$WITH_MQTT" -eq 1 ] && upsert_env_var "$ENV_FILE" "DISABLE_MQTT" "false"
[ -n "$TZ_ARG" ] && upsert_env_var "$ENV_FILE" "TZ" "$TZ_ARG"

CHECK_PORT=$(effective_port)
PROBE_HOST=$(effective_probe_host)

if [ "$WANT_CADDY" -eq 1 ]; then
  CADDY_FILE="${INSTALL_DIR}/Caddyfile"
  if [ -n "$DOMAIN" ]; then
    if [ -f "$CADDY_FILE" ]; then
      CADDY_BAK="${CADDY_FILE}.bak.$(date +%Y%m%d%H%M%S)"
      cp "$CADDY_FILE" "$CADDY_BAK"
      echo "Backed up existing Caddyfile to ${CADDY_BAK}"
    fi
    {
      if [ -n "$EMAIL" ]; then
        printf '{\n    email %s\n}\n\n' "$EMAIL"
      fi
      printf '%s {\n' "$DOMAIN"
      cat <<'EOF'
    encode zstd gzip
    header {
        Strict-Transport-Security "max-age=31536000; includeSubDomains"
        X-Content-Type-Options "nosniff"
        X-Frame-Options "SAMEORIGIN"
        Referrer-Policy "strict-origin-when-cross-origin"
    }
    reverse_proxy teslamate-rs:{$PORT:4000}
}
EOF
    } > "$CADDY_FILE"
    echo "Wrote ${CADDY_FILE} for https://${DOMAIN}/"
  elif [ ! -f "$CADDY_FILE" ]; then
    echo "Error: Caddy overlay enabled but ${CADDY_FILE} is missing; pass --domain <fqdn>." >&2
    exit 1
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

if [ "$ACTION" = "install" ] && [ "$PUBLIC_INGRESS" -eq 0 ] && port_in_use "$CHECK_PORT"; then
  echo "Warning: TCP port ${CHECK_PORT} appears to be in use on the host. If startup fails, pass --port <free-port>." >&2
fi

PROFILE_ARGS=$(resolve_profile_args)
echo "Pulling images and starting TeslaMate-RS..."
if [ -n "$PROFILE_ARGS" ]; then
  # shellcheck disable=SC2086
  dc $PROFILE_ARGS pull
  # shellcheck disable=SC2086
  dc $PROFILE_ARGS up -d --no-build --remove-orphans
else
  dc pull
  dc up -d --no-build --remove-orphans
fi

echo "Waiting for http://${PROBE_HOST}:${CHECK_PORT}/health/ready ..."
READY=0
i=0
while [ "$i" -lt 30 ]; do
  if http_probe_ok "http://${PROBE_HOST}:${CHECK_PORT}/health/ready"; then
    READY=1
    break
  fi
  i=$((i + 1))
  sleep 2
done

QUICK_URL=""
if [ "$WANT_QUICK" -eq 1 ]; then
  q=0
  while [ "$q" -lt 8 ]; do
    QUICK_URL=$(dc logs --no-color cloudflared 2>/dev/null | grep -Eo 'https://[a-zA-Z0-9-]+\.trycloudflare\.com' | tail -n 1 || true)
    if [ -n "$QUICK_URL" ]; then
      break
    fi
    q=$((q + 1))
    sleep 2
  done
fi

echo ""
if [ "$READY" -eq 1 ]; then
  echo "TeslaMate-RS is ready!"
else
  echo "Containers started, still warming up. Check logs with:"
  echo "  cd ${INSTALL_DIR} && docker compose logs -f teslamate-rs"
fi

EFF_DOMAIN="${DOMAIN:-$(read_env_var "$ENV_FILE" "TESLAMATE_DOMAIN")}"
if [ "$WANT_CADDY" -eq 1 ] && [ -n "$EFF_DOMAIN" ]; then
  echo "  Public URL  : https://${EFF_DOMAIN}/ (Caddy auto-HTTPS)"
  echo "  Local probe : http://${PROBE_HOST}:${CHECK_PORT}/health/ready"
  if [ "$(uname -s)" = "Linux" ]; then
    echo "  Firewall    : Ensure TCP 80, 443 (and UDP 443) are open (e.g. sudo ufw allow 22,80,443/tcp && sudo ufw allow 443/udp && sudo ufw enable)"
  fi
elif [ "$WANT_CF" -eq 1 ]; then
  echo "  Cloudflare  : Point your Zero Trust Public Hostname to http://teslamate-rs:${CHECK_PORT}"
  echo "  Local probe : http://${PROBE_HOST}:${CHECK_PORT}/health/ready"
elif [ "$WANT_QUICK" -eq 1 ]; then
  if [ -n "$QUICK_URL" ]; then
    echo "  Quick Tunnel: ${QUICK_URL}/ (temporary URL — changes on container restart)"
  else
    echo "  Quick Tunnel: Still initializing; check URL with: cd ${INSTALL_DIR} && docker compose logs cloudflared | grep trycloudflare.com"
  fi
else
  echo "  Local URL   : http://${PROBE_HOST}:${CHECK_PORT}/"
fi

if [ -n "$AUTH_GENERATED" ]; then
  eff_auth_user=$(read_env_var "$ENV_FILE" "AUTH_USERNAME")
  echo "  Basic Auth  : user=${eff_auth_user:-admin} password=${AUTH_GENERATED}"
  echo "  (Store this Basic Auth password now — it will not be printed again.)"
fi

echo "Secrets stored in ${ENV_FILE} — back up ENCRYPTION_KEY safely!"
echo "Useful commands:"
echo "  Upgrade : curl -fsSL ${RAW_BASE}/scripts/install.sh | sh -s -- --dir ${INSTALL_DIR} --upgrade"
echo "  Status  : cd ${INSTALL_DIR} && docker compose ps"
echo "  Diagnose: curl -fsSL ${RAW_BASE}/scripts/doctor.sh | sh -s -- --dir ${INSTALL_DIR} --url http://${PROBE_HOST}:${CHECK_PORT}"
