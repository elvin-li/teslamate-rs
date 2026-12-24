#!/usr/bin/env sh
set -eu

REPO="elvin-li/teslamate-rs"
RAW_BASE="https://raw.githubusercontent.com/${REPO}/main"
VERSION="latest"
BIN_DIR="/usr/local/bin"
WITH_SYSTEMD=0
ENV_FILE="/etc/teslamate/teslamate.env"
DATA_DIR="/var/lib/teslamate"
TMP_DIR=""

cleanup() {
  if [ -n "${TMP_DIR:-}" ] && [ -d "${TMP_DIR:-}" ]; then
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

usage() {
  cat <<'EOF'
TeslaMate-RS prebuilt binary installer & updater (Linux & macOS)

Usage:
  install-binary.sh [options]

Options:
  --version <tag>     Release tag to install (default: latest, e.g. v0.8.1 or 0.8.1)
  --bin-dir <path>    Binary install directory (default: /usr/local/bin)
  --with-systemd      Linux only: create 'teslamate' system user, data dirs, env template, and systemd unit
  --env-file <path>   Environment file path for --with-systemd (default: /etc/teslamate/teslamate.env)
  --data-dir <path>   Data directory for backups/import/srtm (default: /var/lib/teslamate)
  -h, --help          Show this help message
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --version)
      [ "$#" -ge 2 ] || { echo "Missing value for --version" >&2; exit 1; }
      VERSION="$2"
      shift 2
      ;;
    --bin-dir)
      [ "$#" -ge 2 ] || { echo "Missing value for --bin-dir" >&2; exit 1; }
      BIN_DIR="$2"
      shift 2
      ;;
    --with-systemd)
      WITH_SYSTEMD=1
      shift
      ;;
    --env-file)
      [ "$#" -ge 2 ] || { echo "Missing value for --env-file" >&2; exit 1; }
      ENV_FILE="$2"
      shift 2
      ;;
    --data-dir)
      [ "$#" -ge 2 ] || { echo "Missing value for --data-dir" >&2; exit 1; }
      DATA_DIR="$2"
      shift 2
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

OS_KIND=$(uname -s)
case "$OS_KIND" in
  Linux)
    OS_TAG="linux"
    ;;
  Darwin)
    OS_TAG="darwin"
    ;;
  *)
    echo "Prebuilt binary auto-installer supports Linux and macOS (detected: ${OS_KIND})." >&2
    echo "On Windows, download teslamate-rs-<tag>-windows-amd64.exe from https://github.com/${REPO}/releases/latest" >&2
    exit 1
    ;;
esac

RAW_ARCH=$(uname -m)
case "$RAW_ARCH" in
  x86_64|amd64) ARCH="amd64" ;;
  aarch64|arm64) ARCH="arm64" ;;
  armv7l|armv8l|armv7|armhf)
    if [ "$OS_TAG" != "linux" ]; then
      echo "Unsupported CPU architecture for ${OS_KIND}: ${RAW_ARCH}" >&2
      exit 1
    fi
    ARCH="armv7"
    ;;
  *)
    echo "Unsupported CPU architecture: ${RAW_ARCH} (expected amd64, arm64, or armv7)." >&2
    exit 1
    ;;
esac

if [ "$OS_TAG" = "darwin" ] && [ "$WITH_SYSTEMD" -eq 1 ]; then
  echo "Error: --with-systemd is only supported on Linux (on macOS use deploy/com.teslamate.rs.plist or ./deploy/run-macos.sh)." >&2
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
    echo "Error: curl or wget is required." >&2
    exit 1
  fi
}

resolve_latest_tag() {
  if command -v curl >/dev/null 2>&1; then
    eff=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest" 2>/dev/null || true)
    tag="${eff##*/}"
    case "$tag" in
      v*)
        printf '%s\n' "$tag"
        return 0
        ;;
    esac
    json=$(curl -fsSL "https://api.github.com/repos/${REPO}/releases/latest" 2>/dev/null || true)
  elif command -v wget >/dev/null 2>&1; then
    json=$(wget -qO- "https://api.github.com/repos/${REPO}/releases/latest" 2>/dev/null || true)
  else
    echo "Error: curl or wget is required." >&2
    exit 1
  fi
  tag=$(printf '%s' "$json" | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
  [ -n "$tag" ] || { echo "Error: failed to resolve latest release tag from GitHub." >&2; exit 1; }
  printf '%s\n' "$tag"
}

if [ "$VERSION" = "latest" ]; then
  TAG=$(resolve_latest_tag)
else
  case "$VERSION" in
    v*) TAG="$VERSION" ;;
    *) TAG="v${VERSION}" ;;
  esac
fi

SUDO=""
if [ "$(id -u)" -ne 0 ]; then
  NEED_SUDO=0
  if [ "$WITH_SYSTEMD" -eq 1 ]; then
    NEED_SUDO=1
  else
    CHECK_DIR="$BIN_DIR"
    while [ ! -e "$CHECK_DIR" ] && [ "$CHECK_DIR" != "/" ]; do
      CHECK_DIR=$(dirname "$CHECK_DIR")
    done
    if [ ! -d "$CHECK_DIR" ] || [ ! -w "$CHECK_DIR" ]; then
      NEED_SUDO=1
    fi
  fi
  if [ "$NEED_SUDO" -eq 1 ]; then
    if command -v sudo >/dev/null 2>&1; then
      SUDO="sudo"
    else
      echo "Root or sudo privileges are required to write to ${BIN_DIR} or configure systemd." >&2
      exit 1
    fi
  fi
fi

ASSET="teslamate-rs-${TAG}-${OS_TAG}-${ARCH}"
BASE_DL="https://github.com/${REPO}/releases/download/${TAG}"
TMP_DIR=$(mktemp -d)

echo "Downloading ${ASSET} (${TAG})..."
if ! fetch_url "${BASE_DL}/${ASSET}" "${TMP_DIR}/${ASSET}" || ! fetch_url "${BASE_DL}/${ASSET}.sha256" "${TMP_DIR}/${ASSET}.sha256"; then
  if [ "$OS_TAG" = "darwin" ] || [ "$ARCH" = "armv7" ]; then
    echo "Note: prebuilt ${OS_TAG}-${ARCH} binaries are published starting in v0.8.1+ (check https://github.com/${REPO}/releases or build from source)." >&2
  fi
  exit 1
fi

echo "Verifying SHA-256 checksum..."
if command -v sha256sum >/dev/null 2>&1; then
  (cd "$TMP_DIR" && sha256sum -c "${ASSET}.sha256")
elif command -v shasum >/dev/null 2>&1; then
  (cd "$TMP_DIR" && shasum -a 256 -c "${ASSET}.sha256")
else
  echo "Error: sha256sum or shasum is required to verify binary integrity." >&2
  exit 1
fi

$SUDO install -d "$BIN_DIR"
$SUDO install -m 0755 "${TMP_DIR}/${ASSET}" "${BIN_DIR}/teslamate-rs.new"
$SUDO mv -f "${BIN_DIR}/teslamate-rs.new" "${BIN_DIR}/teslamate-rs"

if [ "$OS_TAG" = "darwin" ] && command -v xattr >/dev/null 2>&1; then
  $SUDO xattr -d com.apple.quarantine "${BIN_DIR}/teslamate-rs" 2>/dev/null || true
fi

INSTALLED_VER=$("${BIN_DIR}/teslamate-rs" --version 2>/dev/null || echo "${TAG}")
echo "Installed ${INSTALLED_VER} to ${BIN_DIR}/teslamate-rs"

detect_tz() {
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

if [ "$WITH_SYSTEMD" -eq 1 ]; then
  if ! command -v systemctl >/dev/null 2>&1; then
    echo "Error: systemctl not found (--with-systemd requires systemd)." >&2
    exit 1
  fi

  if ! getent group teslamate >/dev/null 2>&1; then
    if command -v groupadd >/dev/null 2>&1; then
      $SUDO groupadd --system teslamate
    else
      $SUDO addgroup -S teslamate
    fi
  fi
  if ! id teslamate >/dev/null 2>&1; then
    if command -v useradd >/dev/null 2>&1; then
      $SUDO useradd --system --gid teslamate --home-dir "$DATA_DIR" --shell /usr/sbin/nologin teslamate
    else
      $SUDO adduser -S -D -H -G teslamate -h "$DATA_DIR" teslamate
    fi
  fi

  $SUDO install -d -o teslamate -g teslamate -m 0750 "$DATA_DIR" "${DATA_DIR}/backups" "${DATA_DIR}/import" "${DATA_DIR}/srtm"

  ENV_DIR=$(dirname "$ENV_FILE")
  $SUDO install -d -m 0755 "$ENV_DIR"
  NEW_ENV=0
  if [ ! -f "$ENV_FILE" ]; then
    NEW_ENV=1
    ENC_KEY=$(gen_secret)
    TZ_VAL=$(detect_tz)
    cat > "${TMP_DIR}/teslamate.env" <<EOF
ENCRYPTION_KEY=${ENC_KEY}

DATABASE_USER=teslamate
DATABASE_PASS=replace_with_db_password
DATABASE_NAME=teslamate
DATABASE_HOST=127.0.0.1
DATABASE_PORT=5432
DATABASE_POOL_SIZE=3
DATABASE_SSL=false

DISABLE_MQTT=true
MQTT_HOST=127.0.0.1
MQTT_PORT=1883

BACKUP_DIR=${DATA_DIR}/backups
IMPORT_DIR=${DATA_DIR}/import
SRTM_CACHE_DIR=${DATA_DIR}/srtm
BACKUP_SCHEDULE_HOURS=0
BACKUP_RETENTION_COUNT=14

TZ=${TZ_VAL}
PORT=4000

AUTH_USERNAME=admin
AUTH_PASSWORD=
EOF
    $SUDO install -o teslamate -g teslamate -m 0600 "${TMP_DIR}/teslamate.env" "$ENV_FILE"
    echo "Created ${ENV_FILE} (mode 600). Replace DATABASE_PASS before starting."
  else
    echo "Existing ${ENV_FILE} preserved."
  fi

  UNIT_SRC=""
  if [ -f "$0" ]; then
    SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" 2>/dev/null && pwd || true)
    if [ -n "$SCRIPT_DIR" ] && [ -f "${SCRIPT_DIR}/../deploy/teslamate-rs.service" ]; then
      UNIT_SRC="${SCRIPT_DIR}/../deploy/teslamate-rs.service"
    fi
  fi
  if [ -z "$UNIT_SRC" ]; then
    fetch_url "${RAW_BASE}/deploy/teslamate-rs.service" "${TMP_DIR}/teslamate-rs.service"
    UNIT_SRC="${TMP_DIR}/teslamate-rs.service"
  fi

  sed -e "s|^EnvironmentFile=.*|EnvironmentFile=${ENV_FILE}|" \
      -e "s|^ExecStart=.*|ExecStart=${BIN_DIR}/teslamate-rs|" \
      -e "s|^WorkingDirectory=.*|WorkingDirectory=${DATA_DIR}|" \
      "$UNIT_SRC" > "${TMP_DIR}/teslamate-rs.service.rendered"

  PROTECT_HOME_MODE="true"
  case "$DATA_DIR" in
    /home/*|/root/*) PROTECT_HOME_MODE="false" ;;
  esac
  if [ "$PROTECT_HOME_MODE" = "true" ]; then
    case "$BIN_DIR" in
      /home/*|/root/*) PROTECT_HOME_MODE="read-only" ;;
    esac
  fi

  if [ "$DATA_DIR" != "/var/lib/teslamate" ] || [ "$PROTECT_HOME_MODE" != "true" ]; then
    awk -v d="$DATA_DIR" -v ph="$PROTECT_HOME_MODE" '
      /^ProtectSystem=strict$/ { print; if (d != "/var/lib/teslamate") print "ReadWritePaths=" d; next }
      /^ProtectHome=/ { print "ProtectHome=" ph; next }
      { print }
    ' "${TMP_DIR}/teslamate-rs.service.rendered" > "${TMP_DIR}/teslamate-rs.service.final"
  else
    cp "${TMP_DIR}/teslamate-rs.service.rendered" "${TMP_DIR}/teslamate-rs.service.final"
  fi

  $SUDO install -m 0644 "${TMP_DIR}/teslamate-rs.service.final" /etc/systemd/system/teslamate-rs.service
  $SUDO systemctl daemon-reload

  if $SUDO systemctl is-active --quiet teslamate-rs 2>/dev/null; then
    echo "Restarting running teslamate-rs systemd service..."
    $SUDO systemctl restart teslamate-rs
    echo "Service restarted cleanly."
  elif [ "$NEW_ENV" -eq 1 ]; then
    echo ""
    echo "systemd unit installed. Next steps:"
    echo "  1. Initialize PostgreSQL (if not already done): ./scripts/setup-postgres.sh --env-file ${ENV_FILE}"
    echo "     (or edit DATABASE_PASS and ENCRYPTION_KEY in ${ENV_FILE})"
    echo "  2. Enable and start: sudo systemctl enable --now teslamate-rs"
  else
    echo ""
    echo "systemd unit installed. Enable and start with:"
    echo "  sudo systemctl enable --now teslamate-rs"
  fi
elif command -v systemctl >/dev/null 2>&1 && systemctl is-active --quiet teslamate-rs 2>/dev/null; then
  echo "Note: teslamate-rs systemd service is currently running. Restart it to pick up the new binary:"
  echo "  sudo systemctl restart teslamate-rs"
fi
