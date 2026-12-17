#!/usr/bin/env sh
set -eu

REPO="elvin-li/teslamate-rs"
INSTALL_DIR="./teslamate-rs"
PORT="4000"
VERSION="latest"
NO_START=0

usage() {
  cat <<'EOF'
TeslaMate-RS one-line Docker installer

Usage:
  install.sh [options]

Options:
  --dir <path>      Target directory (default: ./teslamate-rs)
  --port <port>     HTTP listen port (default: 4000)
  --version <tag>   Container image tag (default: latest, e.g. 0.8.1)
  --no-start        Download files and generate .env without starting containers
  -h, --help        Show this help message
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
      shift 2
      ;;
    --version)
      [ "$#" -ge 2 ] || { echo "Missing value for --version" >&2; exit 1; }
      VERSION="$2"
      shift 2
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
    echo "Invalid port: $PORT" >&2
    exit 1
    ;;
esac

if ! command -v docker >/dev/null 2>&1; then
  echo "Error: docker is not installed or not in PATH." >&2
  exit 1
fi

if ! docker compose version >/dev/null 2>&1; then
  echo "Error: 'docker compose' plugin is required." >&2
  exit 1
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

mkdir -p "$INSTALL_DIR" "$INSTALL_DIR/backups" "$INSTALL_DIR/import"

COMPOSE_URL="https://raw.githubusercontent.com/${REPO}/main/docker-compose.yml"
TMP_COMPOSE="${INSTALL_DIR}/docker-compose.yml.tmp"
echo "Downloading docker-compose.yml into ${INSTALL_DIR}..."
fetch_url "$COMPOSE_URL" "$TMP_COMPOSE"

if [ "$VERSION" != "latest" ]; then
  sed "s|ghcr.io/${REPO}:latest|ghcr.io/${REPO}:${VERSION}|g" "$TMP_COMPOSE" > "${INSTALL_DIR}/docker-compose.yml"
  rm -f "$TMP_COMPOSE"
else
  mv "$TMP_COMPOSE" "${INSTALL_DIR}/docker-compose.yml"
fi

ENV_FILE="${INSTALL_DIR}/.env"
if [ -f "$ENV_FILE" ]; then
  echo "Existing ${ENV_FILE} found; preserving credentials and configuration."
else
  ENC_KEY=$(gen_secret)
  DB_PASS=$(gen_secret)
  TZ_VAL="${TZ:-Asia/Shanghai}"
  cat > "$ENV_FILE" <<EOF
ENCRYPTION_KEY=${ENC_KEY}
DATABASE_USER=teslamate
DATABASE_PASS=${DB_PASS}
DATABASE_NAME=teslamate
TZ=${TZ_VAL}
PORT=${PORT}
EOF
  chmod 600 "$ENV_FILE"
  echo "Generated ${ENV_FILE} with random ENCRYPTION_KEY and DATABASE_PASS (mode 600)."
fi

if [ "$NO_START" -eq 1 ]; then
  echo ""
  echo "Prepared TeslaMate-RS in ${INSTALL_DIR} (--no-start set)."
  echo "Start later with: cd ${INSTALL_DIR} && docker compose up -d"
  exit 0
fi

echo "Starting TeslaMate-RS stack..."
(cd "$INSTALL_DIR" && docker compose pull && docker compose up -d)

echo "Waiting for http://127.0.0.1:${PORT}/health/ready ..."
READY=0
i=0
while [ "$i" -lt 30 ]; do
  if command -v curl >/dev/null 2>&1; then
    if curl -fsS "http://127.0.0.1:${PORT}/health/ready" >/dev/null 2>&1; then
      READY=1
      break
    fi
  elif command -v wget >/dev/null 2>&1; then
    if wget -qO- "http://127.0.0.1:${PORT}/health/ready" >/dev/null 2>&1; then
      READY=1
      break
    fi
  fi
  i=$((i + 1))
  sleep 2
done

echo ""
if [ "$READY" -eq 1 ]; then
  echo "TeslaMate-RS is ready at http://localhost:${PORT}/"
else
  echo "Containers started, still warming up. Check status with:"
  echo "  cd ${INSTALL_DIR} && docker compose logs -f teslamate-rs"
fi
echo "Secrets stored in ${ENV_FILE} — back up ENCRYPTION_KEY safely!"
