#!/usr/bin/env sh
set -eu

# Portable PostgreSQL hot-backup & retention script for TeslaMate-RS
# Supports Docker Compose and native PostgreSQL (Linux / macOS).
# Safe to run from cron, systemd timers, or macOS launchd.

TARGET_DIR="."
OUT_DIR=""
KEEP_COUNT="14"
ENV_FILE=""
ENV_FILE_EXPLICIT=0
INCLUDE_ENV=0
TMP_FILE=""
TMP_RC_FILE=""
TMP_PGPASS=""

cleanup() {
  if [ -n "${TMP_FILE:-}" ] && [ -f "${TMP_FILE:-}" ]; then
    rm -f "$TMP_FILE"
  fi
  if [ -n "${TMP_RC_FILE:-}" ] && [ -f "${TMP_RC_FILE:-}" ]; then
    rm -f "$TMP_RC_FILE"
  fi
  if [ -n "${TMP_PGPASS:-}" ] && [ -f "${TMP_PGPASS:-}" ]; then
    rm -f "$TMP_PGPASS"
  fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

usage() {
  cat <<'EOF'
TeslaMate-RS hot-backup & retention script

Usage:
  backup.sh [options]

Options:
  --dir <path>      Deployment directory containing .env / docker-compose.yml (default: .)
  --out <path>      Backup output directory (default: <dir>/backups)
  --keep <count>    Number of recent teslamate-*.sql.gz backups to keep; 0 keeps all (default: 14)
  --env-file <path> Explicit .env file path (default: <dir>/.env or /etc/teslamate/teslamate.env)
  --include-env     Also copy .env as .env.backup (mode 600) — omitted by default for cloud-sync safety
  -h, --help        Show this help message
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --dir)
      [ "$#" -ge 2 ] || { echo "Missing value for --dir" >&2; exit 1; }
      TARGET_DIR="$2"
      shift 2
      ;;
    --out)
      [ "$#" -ge 2 ] || { echo "Missing value for --out" >&2; exit 1; }
      OUT_DIR="$2"
      shift 2
      ;;
    --keep)
      [ "$#" -ge 2 ] || { echo "Missing value for --keep" >&2; exit 1; }
      KEEP_COUNT="$2"
      shift 2
      ;;
    --env-file)
      [ "$#" -ge 2 ] || { echo "Missing value for --env-file" >&2; exit 1; }
      ENV_FILE="$2"
      ENV_FILE_EXPLICIT=1
      shift 2
      ;;
    --include-env)
      INCLUDE_ENV=1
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

case "$KEEP_COUNT" in
  ''|*[!0-9]*)
    echo "Invalid --keep value: '${KEEP_COUNT}' (expected non-negative integer)" >&2
    exit 1
    ;;
esac

if [ -z "$OUT_DIR" ]; then
  OUT_DIR="${TARGET_DIR}/backups"
fi

if [ -z "$ENV_FILE" ]; then
  if [ -f "${TARGET_DIR}/.env" ]; then
    ENV_FILE="${TARGET_DIR}/.env"
  elif [ -f "/etc/teslamate/teslamate.env" ]; then
    ENV_FILE="/etc/teslamate/teslamate.env"
  fi
elif [ "$ENV_FILE_EXPLICIT" -eq 1 ] && [ ! -f "$ENV_FILE" ]; then
  echo "Error: specified env file not found: ${ENV_FILE}" >&2
  exit 1
fi

ENV_DATABASE_URL=""
ENV_DATABASE_USER=""
ENV_DATABASE_PASS=""
ENV_DATABASE_HOST=""
ENV_DATABASE_PORT=""
ENV_DATABASE_NAME=""
ENV_POSTGRES_USER=""
ENV_POSTGRES_PASSWORD=""
ENV_POSTGRES_DB=""
ENV_PG_DUMP_BIN=""

strip_outer_quotes() {
  v="$1"
  case "$v" in
    \"*\")
      v="${v#\"}"
      v="${v%\"}"
      ;;
    \'*\')
      v="${v#\'}"
      v="${v%\'}"
      ;;
  esac
  printf '%s' "$v"
}

parse_env_file() {
  f="$1"
  while IFS= read -r raw || [ -n "$raw" ]; do
    line=$(printf '%s' "$raw" | tr -d '\r')
    line="${line#"${line%%[![:space:]]*}"}"
    case "$line" in
      ''|'#'*) continue ;;
      export\ *|export\	*)
        line="${line#export}"
        line="${line#"${line%%[![:space:]]*}"}"
        ;;
    esac
    case "$line" in
      *=*)
        k="${line%%=*}"
        v="${line#*=}"
        k="${k%"${k##*[![:space:]]}"}"
        v=$(strip_outer_quotes "$v")
        case "$k" in
          DATABASE_URL) ENV_DATABASE_URL="$v" ;;
          DATABASE_USER) ENV_DATABASE_USER="$v" ;;
          DATABASE_PASS) ENV_DATABASE_PASS="$v" ;;
          DATABASE_HOST) ENV_DATABASE_HOST="$v" ;;
          DATABASE_PORT) ENV_DATABASE_PORT="$v" ;;
          DATABASE_NAME) ENV_DATABASE_NAME="$v" ;;
          POSTGRES_USER) ENV_POSTGRES_USER="$v" ;;
          POSTGRES_PASSWORD) ENV_POSTGRES_PASSWORD="$v" ;;
          POSTGRES_DB) ENV_POSTGRES_DB="$v" ;;
          PG_DUMP_BIN) ENV_PG_DUMP_BIN="$v" ;;
        esac
        ;;
    esac
  done < "$f"
}

if [ -n "$ENV_FILE" ] && [ -f "$ENV_FILE" ]; then
  [ -r "$ENV_FILE" ] || { echo "Error: cannot read env file ${ENV_FILE}" >&2; exit 1; }
  parse_env_file "$ENV_FILE"
fi

DB_USER="${ENV_DATABASE_USER:-${ENV_POSTGRES_USER:-teslamate}}"
DB_PASS="${ENV_DATABASE_PASS:-${ENV_POSTGRES_PASSWORD:-}}"
DB_NAME="${ENV_DATABASE_NAME:-${ENV_POSTGRES_DB:-teslamate}}"
DB_HOST="${ENV_DATABASE_HOST:-127.0.0.1}"
DB_PORT="${ENV_DATABASE_PORT:-5432}"

find_pg_dump() {
  if [ -n "$ENV_PG_DUMP_BIN" ] && [ -x "$ENV_PG_DUMP_BIN" ]; then
    printf '%s\n' "$ENV_PG_DUMP_BIN"
    return
  fi
  if command -v pg_dump >/dev/null 2>&1; then
    command -v pg_dump
    return
  fi
  for v in 19 18 17 16 15; do
    for base in "/opt/homebrew/opt/postgresql@${v}/bin" "/usr/local/opt/postgresql@${v}/bin" "/usr/lib/postgresql/${v}/bin"; do
      if [ -x "${base}/pg_dump" ]; then
        printf '%s\n' "${base}/pg_dump"
        return
      fi
    done
  done
}

mkdir -p "$OUT_DIR"
STAMP=$(date +%Y%m%d-%H%M%S)
TMP_FILE="${OUT_DIR}/.teslamate-${STAMP}.sql.gz.tmp"
OUT_FILE="${OUT_DIR}/teslamate-${STAMP}.sql.gz"

BASE_COMPOSE_YML="${TARGET_DIR}/docker-compose.yml"
USE_DOCKER=0
if [ -z "$ENV_DATABASE_URL" ] && [ "$DB_HOST" = "database" ] && [ -f "$BASE_COMPOSE_YML" ] && command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
  if (unset COMPOSE_FILE; cd "$TARGET_DIR" && docker compose ps --status running --services 2>/dev/null | grep -qx "database"); then
    USE_DOCKER=1
  fi
fi

umask 077
TMP_RC_FILE=$(mktemp)
if [ "$USE_DOCKER" -eq 1 ]; then
  echo "Dumping PostgreSQL from running Docker 'database' container..."
  (
    unset COMPOSE_FILE
    cd "$TARGET_DIR"
    if docker compose exec -T database pg_dump -U "$DB_USER" "$DB_NAME"; then
      printf '0\n' > "$TMP_RC_FILE"
    else
      printf '%s\n' "$?" > "$TMP_RC_FILE"
    fi
  ) | gzip -9 > "$TMP_FILE"
else
  PG_DUMP_EXE=$(find_pg_dump || true)
  [ -n "$PG_DUMP_EXE" ] || { echo "Error: pg_dump not found (and no running Docker 'database' container)." >&2; exit 1; }
  echo "Dumping PostgreSQL via ${PG_DUMP_EXE}..."
  if [ -n "$ENV_DATABASE_URL" ]; then
    # Keep credentials out of argv (`ps`) while preserving IPv6 hosts, omitted ports,
    # percent-encoded passwords, and SSL query parameters via a mode-0600 PGPASSFILE.
    SAFE_URI="$ENV_DATABASE_URL"
    if command -v python3 >/dev/null 2>&1; then
      TMP_PGPASS=$(mktemp)
      chmod 600 "$TMP_PGPASS"
      SAFE_URI=$(PG_DUMP_URI="$ENV_DATABASE_URL" PGPASS_OUT="$TMP_PGPASS" python3 - <<'PY'
import os, urllib.parse
u = urllib.parse.urlsplit(os.environ["PG_DUMP_URI"])
if u.password is not None:
    host = u.hostname or "*"
    port = str(u.port) if u.port else "*"
    db = u.path.lstrip("/") or "*"
    user = urllib.parse.unquote(u.username or "*")
    pw = urllib.parse.unquote(u.password).replace("\\", "\\\\").replace(":", "\\:")
    with open(os.environ["PGPASS_OUT"], "w") as f:
        f.write(f"{host}:{port}:{db}:{user}:{pw}\n")
    netloc = f"{urllib.parse.quote(user, safe='')}@" if u.username else ""
    if u.hostname:
        h_fmt = f"[{u.hostname}]" if ":" in u.hostname else u.hostname
        netloc += h_fmt + (f":{u.port}" if u.port else "")
    print(urllib.parse.urlunsplit((u.scheme, netloc, u.path, u.query, u.fragment)))
else:
    print(os.environ["PG_DUMP_URI"])
PY
)
      if [ -s "$TMP_PGPASS" ]; then
        if PGPASSFILE="$TMP_PGPASS" "$PG_DUMP_EXE" "$SAFE_URI"; then
          printf '0\n' > "$TMP_RC_FILE"
        else
          printf '%s\n' "$?" > "$TMP_RC_FILE"
        fi | gzip -9 > "$TMP_FILE"
      else
        if "$PG_DUMP_EXE" "$SAFE_URI"; then
          printf '0\n' > "$TMP_RC_FILE"
        else
          printf '%s\n' "$?" > "$TMP_RC_FILE"
        fi | gzip -9 > "$TMP_FILE"
      fi
      rm -f "$TMP_PGPASS"
      TMP_PGPASS=""
    else
      if "$PG_DUMP_EXE" "$ENV_DATABASE_URL"; then
        printf '0\n' > "$TMP_RC_FILE"
      else
        printf '%s\n' "$?" > "$TMP_RC_FILE"
      fi | gzip -9 > "$TMP_FILE"
    fi
  else
    if PGPASSWORD="$DB_PASS" "$PG_DUMP_EXE" -h "$DB_HOST" -p "$DB_PORT" -U "$DB_USER" "$DB_NAME"; then
      printf '0\n' > "$TMP_RC_FILE"
    else
      printf '%s\n' "$?" > "$TMP_RC_FILE"
    fi | gzip -9 > "$TMP_FILE"
  fi
fi

DUMP_RC=$(cat "$TMP_RC_FILE" 2>/dev/null || printf '1')
rm -f "$TMP_RC_FILE"
TMP_RC_FILE=""
[ "$DUMP_RC" -eq 0 ] || { echo "Error: pg_dump failed with exit code ${DUMP_RC}." >&2; exit 1; }

gzip -t "$TMP_FILE"
[ "$(gzip -dc "$TMP_FILE" | head -c 1 | wc -c)" -gt 0 ] || { echo "Error: pg_dump produced empty SQL output." >&2; exit 1; }
chmod 600 "$TMP_FILE"
if [ "$(id -u)" -eq 0 ]; then
  _out_uid=$(stat -c '%u' "$OUT_DIR" 2>/dev/null || stat -f '%u' "$OUT_DIR" 2>/dev/null || echo "")
  if [ "$_out_uid" = "10001" ]; then
    chown 10001:10001 "$TMP_FILE" 2>/dev/null || true
  fi
fi
mv -f "$TMP_FILE" "$OUT_FILE"
TMP_FILE=""

if [ "$INCLUDE_ENV" -eq 1 ] && [ -n "$ENV_FILE" ] && [ -f "$ENV_FILE" ]; then
  cp "$ENV_FILE" "${OUT_DIR}/.env.backup"
  chmod 600 "${OUT_DIR}/.env.backup"
fi

if [ "$KEEP_COUNT" -gt 0 ]; then
  ls -1t "${OUT_DIR}"/teslamate-*.sql.gz 2>/dev/null | tail -n +"$((KEEP_COUNT + 1))" | while IFS= read -r old_f; do
    [ -n "$old_f" ] && rm -f "$old_f"
  done
fi

SIZE_DESC=$(ls -lh "$OUT_FILE" | awk '{print $5}')
echo "Backup verified: ${OUT_FILE} (${SIZE_DESC}, keep=${KEEP_COUNT})"
