#!/usr/bin/env sh
set -eu

# Read-only diagnostic tool for TeslaMate-RS (Docker Compose or native binary).
# Never prints ENCRYPTION_KEY, DB passwords, MQTT passwords, or Basic Auth passwords.

TARGET_DIR="."
ENV_FILE=""
COMPOSE_FILE=""
URL=""
NO_DB=0
TMP_CURL_CFG=""

PASS_CNT=0
WARN_CNT=0
FAIL_CNT=0

cleanup() {
  rm -f "${TMP_CURL_CFG:-}"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

usage() {
  cat <<'EOF'
TeslaMate-RS read-only diagnostic check

Usage:
  doctor.sh [options]

Options:
  --dir <path>           Deployment directory containing .env / docker-compose.yml (default: .)
  --env-file <path>      Explicit .env file path (default: <dir>/.env or /etc/teslamate/teslamate.env)
  --compose-file <path>  Explicit docker-compose.yml path (default: <dir>/docker-compose.yml)
  --url <url>            Base URL to probe (default: http://127.0.0.1:<PORT:-4000>)
  --no-db                Skip direct PostgreSQL psql/pg_dump checks
  -h, --help             Show this help message
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --dir)
      [ "$#" -ge 2 ] || { echo "Missing value for --dir" >&2; exit 1; }
      TARGET_DIR="$2"
      shift 2
      ;;
    --env-file)
      [ "$#" -ge 2 ] || { echo "Missing value for --env-file" >&2; exit 1; }
      ENV_FILE="$2"
      shift 2
      ;;
    --compose-file)
      [ "$#" -ge 2 ] || { echo "Missing value for --compose-file" >&2; exit 1; }
      COMPOSE_FILE="$2"
      shift 2
      ;;
    --url)
      [ "$#" -ge 2 ] || { echo "Missing value for --url" >&2; exit 1; }
      URL="$2"
      shift 2
      ;;
    --no-db)
      NO_DB=1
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

pass() { PASS_CNT=$((PASS_CNT + 1)); printf '[PASS] %s\n' "$*"; }
warn() { WARN_CNT=$((WARN_CNT + 1)); printf '[WARN] %s\n' "$*"; }
fail() { FAIL_CNT=$((FAIL_CNT + 1)); printf '[FAIL] %s\n' "$*"; }
info() { printf '[INFO] %s\n' "$*"; }

if [ -z "$ENV_FILE" ]; then
  if [ -f "${TARGET_DIR}/.env" ]; then
    ENV_FILE="${TARGET_DIR}/.env"
  elif [ -f "/etc/teslamate/teslamate.env" ]; then
    ENV_FILE="/etc/teslamate/teslamate.env"
  fi
fi

if [ -z "$COMPOSE_FILE" ] && [ -f "${TARGET_DIR}/docker-compose.yml" ]; then
  COMPOSE_FILE="${TARGET_DIR}/docker-compose.yml"
fi

# Allowlisted defaults
ENV_ENCRYPTION_KEY=""
ENV_DATABASE_URL=""
ENV_DATABASE_USER=""
ENV_DATABASE_PASS=""
ENV_DATABASE_HOST=""
ENV_DATABASE_PORT=""
ENV_DATABASE_NAME=""
ENV_POSTGRES_USER=""
ENV_POSTGRES_PASSWORD=""
ENV_POSTGRES_DB=""
ENV_DISABLE_MQTT=""
ENV_MQTT_HOST=""
ENV_MQTT_PORT=""
ENV_DISABLE_TERRAIN=""
ENV_DISABLE_TESLA_API=""
ENV_BACKUP_DIR=""
ENV_IMPORT_DIR=""
ENV_SRTM_CACHE_DIR=""
ENV_TZ=""
ENV_PORT=""
ENV_HTTP_BIND_ADDR=""
ENV_PG_DUMP_BIN=""
ENV_AUTH_USERNAME=""
ENV_AUTH_PASSWORD=""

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
    # Trim leading whitespace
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
        # Trim trailing whitespace on key
        k="${k%"${k##*[![:space:]]}"}"
        v=$(strip_outer_quotes "$v")
        case "$k" in
          ENCRYPTION_KEY) ENV_ENCRYPTION_KEY="$v" ;;
          DATABASE_URL) ENV_DATABASE_URL="$v" ;;
          DATABASE_USER) ENV_DATABASE_USER="$v" ;;
          DATABASE_PASS) ENV_DATABASE_PASS="$v" ;;
          DATABASE_HOST) ENV_DATABASE_HOST="$v" ;;
          DATABASE_PORT) ENV_DATABASE_PORT="$v" ;;
          DATABASE_NAME) ENV_DATABASE_NAME="$v" ;;
          POSTGRES_USER) ENV_POSTGRES_USER="$v" ;;
          POSTGRES_PASSWORD) ENV_POSTGRES_PASSWORD="$v" ;;
          POSTGRES_DB) ENV_POSTGRES_DB="$v" ;;
          DISABLE_MQTT) ENV_DISABLE_MQTT="$v" ;;
          MQTT_HOST) ENV_MQTT_HOST="$v" ;;
          MQTT_PORT) ENV_MQTT_PORT="$v" ;;
          DISABLE_TERRAIN) ENV_DISABLE_TERRAIN="$v" ;;
          DISABLE_TESLA_API) ENV_DISABLE_TESLA_API="$v" ;;
          BACKUP_DIR) ENV_BACKUP_DIR="$v" ;;
          IMPORT_DIR) ENV_IMPORT_DIR="$v" ;;
          SRTM_CACHE_DIR) ENV_SRTM_CACHE_DIR="$v" ;;
          TZ) ENV_TZ="$v" ;;
          PORT) ENV_PORT="$v" ;;
          HTTP_BIND_ADDR|HTTP_BINDING_ADDRESS) ENV_HTTP_BIND_ADDR="$v" ;;
          PG_DUMP_BIN) ENV_PG_DUMP_BIN="$v" ;;
          AUTH_USERNAME) ENV_AUTH_USERNAME="$v" ;;
          AUTH_PASSWORD) ENV_AUTH_PASSWORD="$v" ;;
        esac
        ;;
    esac
  done < "$f"
}

get_file_mode() {
  f="$1"
  if stat -f '%Lp' "$f" >/dev/null 2>&1; then
    stat -f '%Lp' "$f"
  elif stat -c '%a' "$f" >/dev/null 2>&1; then
    stat -c '%a' "$f"
  else
    printf 'unknown'
  fi
}

echo "=== TeslaMate-RS Doctor ==="

# 1. Environment file checks
if [ -n "$ENV_FILE" ] && [ -f "$ENV_FILE" ]; then
  if [ -r "$ENV_FILE" ]; then
    parse_env_file "$ENV_FILE"
    mode=$(get_file_mode "$ENV_FILE")
    if [ "$mode" = "600" ] || [ "$mode" = "400" ] || [ "$mode" = "640" ]; then
      pass "Env file found at ${ENV_FILE} (mode ${mode})"
    elif [ "$mode" = "unknown" ]; then
      pass "Env file found at ${ENV_FILE}"
    else
      warn "Env file ${ENV_FILE} has permissive mode ${mode}; run: chmod 600 ${ENV_FILE}"
    fi
  else
    fail "Env file ${ENV_FILE} exists but is not readable by current user"
  fi
else
  warn "No .env file found (--env-file not specified and neither ${TARGET_DIR}/.env nor /etc/teslamate/teslamate.env exists)"
fi

if [ -n "$ENV_FILE" ] && [ -r "$ENV_FILE" ]; then
  case "$ENV_ENCRYPTION_KEY" in
    '')
      fail "ENCRYPTION_KEY is empty in ${ENV_FILE}"
      ;;
    replace_with*)
      fail "ENCRYPTION_KEY still uses placeholder value in ${ENV_FILE}"
      ;;
    *)
      if [ "${#ENV_ENCRYPTION_KEY}" -lt 32 ]; then
        warn "ENCRYPTION_KEY is shorter than 32 characters (${#ENV_ENCRYPTION_KEY} chars)"
      else
        pass "ENCRYPTION_KEY is configured (length ${#ENV_ENCRYPTION_KEY})"
      fi
      ;;
  esac

  EFF_DB_USER="${ENV_DATABASE_USER:-${ENV_POSTGRES_USER:-}}"
  EFF_DB_PASS="${ENV_DATABASE_PASS:-${ENV_POSTGRES_PASSWORD:-}}"
  EFF_DB_NAME="${ENV_DATABASE_NAME:-${ENV_POSTGRES_DB:-teslamate}}"
  EFF_DB_HOST="${ENV_DATABASE_HOST:-}"
  EFF_DB_PORT="${ENV_DATABASE_PORT:-5432}"

  if [ -n "$ENV_DATABASE_URL" ]; then
    pass "DATABASE_URL is configured"
  else
    if [ -z "$EFF_DB_USER" ]; then
      warn "DATABASE_USER / POSTGRES_USER is unset (runtime defaults to postgres)"
    fi
    case "$EFF_DB_PASS" in
      '') warn "DATABASE_PASS / POSTGRES_PASSWORD is unset in ${ENV_FILE}" ;;
      replace_with*) fail "DATABASE_PASS still uses placeholder value in ${ENV_FILE}" ;;
      *) pass "Database credentials configured (user=${EFF_DB_USER:-postgres}, db=${EFF_DB_NAME}, host=${EFF_DB_HOST:-default}:${EFF_DB_PORT})" ;;
    esac
  fi

  if [ -n "$ENV_TZ" ]; then
    pass "TZ configured (${ENV_TZ})"
  else
    warn "TZ is unset in ${ENV_FILE} (runtime defaults to UTC)"
  fi

  case "$ENV_AUTH_PASSWORD" in
    '')
      info "HTTP Basic Auth disabled (AUTH_PASSWORD empty — recommended to keep behind VPN or set AUTH_PASSWORD before exposing publicly)"
      ;;
    replace_with*)
      fail "AUTH_PASSWORD still uses placeholder value in ${ENV_FILE}"
      ;;
    *)
      pass "HTTP Basic Auth enabled (user=${ENV_AUTH_USERNAME:-admin})"
      ;;
  esac

  if [ "$ENV_DISABLE_TESLA_API" = "true" ]; then
    info "DISABLE_TESLA_API=true (read-only analytics mode; Tesla API polling/streaming disabled)"
  fi
fi

# 2. Runtime & container checks
IN_DOCKER=0
COMPOSE_DIR=""
if [ -n "$COMPOSE_FILE" ] && [ -f "$COMPOSE_FILE" ] && command -v docker >/dev/null 2>&1; then
  COMPOSE_DIR=$(dirname "$COMPOSE_FILE")
  COMPOSE_ABS=$(CDPATH='' cd -- "$COMPOSE_DIR" && pwd)
  COMPOSE_BASE=$(basename "$COMPOSE_FILE")
  if docker info >/dev/null 2>&1; then
    if (cd "$COMPOSE_ABS" && docker compose -f "$COMPOSE_BASE" ps --status running --services 2>/dev/null | grep -qx "teslamate-rs"); then
      IN_DOCKER=1
      pass "Docker container 'teslamate-rs' is running (${COMPOSE_FILE})"
    elif (cd "$COMPOSE_ABS" && docker compose -f "$COMPOSE_BASE" ps -a --services 2>/dev/null | grep -qx "teslamate-rs"); then
      warn "Docker service 'teslamate-rs' exists in ${COMPOSE_FILE} but is not running (check: docker compose logs teslamate-rs)"
    else
      info "Compose file ${COMPOSE_FILE} found, no active 'teslamate-rs' container running"
    fi
  else
    warn "Docker CLI installed but daemon is unreachable or current user lacks socket permissions"
  fi
fi

if [ "$IN_DOCKER" -eq 0 ]; then
  if command -v teslamate-rs >/dev/null 2>&1; then
    pass "Native binary found: $(command -v teslamate-rs)"
  fi
  if command -v pgrep >/dev/null 2>&1 && pgrep -x teslamate-rs >/dev/null 2>&1; then
    pass "Native process 'teslamate-rs' is running"
  elif command -v systemctl >/dev/null 2>&1 && systemctl is-active --quiet teslamate-rs 2>/dev/null; then
    pass "systemd unit 'teslamate-rs' is active"
  fi
fi

# 3. HTTP health & bootstrap probes
TARGET_PORT="${ENV_PORT:-4000}"
if [ -z "$URL" ]; then
  PROBE_HOST="127.0.0.1"
  if [ -n "$ENV_HTTP_BIND_ADDR" ] && [ "$ENV_HTTP_BIND_ADDR" != "0.0.0.0" ] && [ "$ENV_HTTP_BIND_ADDR" != "::" ] && [ "$ENV_HTTP_BIND_ADDR" != "127.0.0.1" ]; then
    case "$ENV_HTTP_BIND_ADDR" in
      \[*\]) PROBE_HOST="$ENV_HTTP_BIND_ADDR" ;;
      *:*) PROBE_HOST="[${ENV_HTTP_BIND_ADDR}]" ;;
      *) PROBE_HOST="$ENV_HTTP_BIND_ADDR" ;;
    esac
  fi
  URL="http://${PROBE_HOST}:${TARGET_PORT}"
fi
URL="${URL%/}"

http_get_body() {
  target_url="$1"
  use_auth="$2"
  if command -v curl >/dev/null 2>&1; then
    if [ "$use_auth" -eq 1 ] && [ -n "$ENV_AUTH_PASSWORD" ]; then
      TMP_CURL_CFG=$(mktemp)
      chmod 600 "$TMP_CURL_CFG"
      # Escape backslashes and double quotes for curl config syntax
      esc_user=$(printf '%s' "${ENV_AUTH_USERNAME:-admin}" | sed 's/\\/\\\\/g; s/"/\\"/g')
      esc_pass=$(printf '%s' "$ENV_AUTH_PASSWORD" | sed 's/\\/\\\\/g; s/"/\\"/g')
      printf 'user = "%s:%s"\n' "$esc_user" "$esc_pass" > "$TMP_CURL_CFG"
      rc=0
      curl -sS --max-time 5 -K "$TMP_CURL_CFG" -w '\n__HTTP_CODE__:%{http_code}' "$target_url" 2>/dev/null || rc=$?
      rm -f "$TMP_CURL_CFG"
      TMP_CURL_CFG=""
      return "$rc"
    else
      curl -sS --max-time 5 -w '\n__HTTP_CODE__:%{http_code}' "$target_url" 2>/dev/null || return 1
    fi
  elif command -v wget >/dev/null 2>&1; then
    if [ "$use_auth" -eq 1 ] && [ -n "$ENV_AUTH_PASSWORD" ]; then
      return 2
    fi
    body=$(wget -qO- -T 5 "$target_url" 2>/dev/null) || return 1
    printf '%s\n__HTTP_CODE__:200' "$body"
  else
    return 3
  fi
}

HEALTH_READY_OK=0
if command -v curl >/dev/null 2>&1 || command -v wget >/dev/null 2>&1; then
  if resp=$(http_get_body "${URL}/health" 0); then
    code=$(printf '%s\n' "$resp" | sed -n 's/^__HTTP_CODE__://p' | tail -n 1)
    if [ "$code" = "200" ]; then
      pass "HTTP liveness ${URL}/health -> 200"
    else
      fail "HTTP liveness ${URL}/health -> HTTP ${code:-error}"
    fi
  else
    fail "Cannot reach ${URL}/health (is TeslaMate-RS running on this port?)"
  fi

  if resp=$(http_get_body "${URL}/health/ready" 0); then
    code=$(printf '%s\n' "$resp" | sed -n 's/^__HTTP_CODE__://p' | tail -n 1)
    body=$(printf '%s\n' "$resp" | sed '/^__HTTP_CODE__:/d')
    if [ "$code" = "200" ] && printf '%s' "$body" | grep -q '"ready"'; then
      pass "HTTP readiness ${URL}/health/ready -> 200 ready"
      HEALTH_READY_OK=1
    else
      fail "HTTP readiness ${URL}/health/ready -> HTTP ${code:-error} (${body})"
    fi
  else
    fail "Cannot reach ${URL}/health/ready"
  fi
else
  warn "Neither curl nor wget installed; skipped HTTP probes"
fi

if [ "$HEALTH_READY_OK" -eq 1 ]; then
  if resp=$(http_get_body "${URL}/api/bootstrap" 1); then
    code=$(printf '%s\n' "$resp" | sed -n 's/^__HTTP_CODE__://p' | tail -n 1)
    body=$(printf '%s\n' "$resp" | sed '/^__HTTP_CODE__:/d')
    if [ "$code" = "401" ]; then
      warn "${URL}/api/bootstrap returned 401 Unauthorized (pass --env-file with AUTH_PASSWORD to inspect bootstrap telemetry)"
    elif [ "$code" = "200" ]; then
      if command -v python3 >/dev/null 2>&1; then
        boot_summary=$(printf '%s' "$body" | python3 -c '
import json, sys
d = json.load(sys.stdin)
cars = len(d.get("cars") or [])
accs = len(d.get("accounts") or [])
ts = d.get("token_status") or {}
ms = d.get("mqtt_status") or {}
has_tok = bool(ts.get("has_tokens"))
enc_cfg = bool(ts.get("encryption_configured"))
m_state = "disabled" if not ms.get("enabled") else ("connected" if ms.get("connected") else "disconnected")
m_host = ms.get("host") or ""
m_port = ms.get("port") or ""
m_err = (ms.get("last_error") or "").replace("\n", " ").replace("|", "/")[:120]
print(f"{cars}|{accs}|{has_tok}|{enc_cfg}|{m_state}|{m_host}:{m_port}|{m_err}")
' 2>/dev/null || true)
      elif command -v jq >/dev/null 2>&1; then
        boot_summary=$(printf '%s' "$body" | jq -r '[(.cars|length), (.accounts|length), (.token_status.has_tokens//false), (.token_status.encryption_configured//false), (if (.mqtt_status.enabled|not) then "disabled" elif .mqtt_status.connected then "connected" else "disconnected" end), "\(.mqtt_status.host//"" ):\(.mqtt_status.port//"")", (.mqtt_status.last_error//"")] | join("|")' 2>/dev/null || true)
      else
        boot_summary=""
      fi

      if [ -n "$boot_summary" ]; then
        IFS='|' read -r b_cars b_accs b_tok b_enc b_mqtt b_mhost b_merr <<EOF
$boot_summary
EOF
        pass "Bootstrap API OK (cars=${b_cars}, accounts=${b_accs}, has_tokens=${b_tok}, encryption_configured=${b_enc})"
        if [ "$b_tok" = "False" ] || [ "$b_tok" = "false" ]; then
          info "No Tesla OAuth tokens stored yet — open ${URL} to sign in"
        fi
        if [ "$b_mqtt" = "disabled" ]; then
          info "MQTT publisher is disabled (DISABLE_MQTT=true)"
        elif [ "$b_mqtt" = "connected" ]; then
          pass "MQTT connected to ${b_mhost}"
        else
          warn "MQTT disconnected (broker=${b_mhost}${b_merr:+, error=${b_merr}}). Set DISABLE_MQTT=true if you do not use MQTT."
        fi
      else
        pass "Bootstrap API ${URL}/api/bootstrap -> 200 (install python3 or jq for JSON field inspection)"
      fi
    else
      warn "${URL}/api/bootstrap returned HTTP ${code}"
    fi
  else
    warn "${URL}/api/bootstrap skipped or unreachable (env MQTT: disable=${ENV_DISABLE_MQTT:-false}, broker=${ENV_MQTT_HOST:-localhost}:${ENV_MQTT_PORT:-1883})"
  fi
else
  info "Configured MQTT in .env: disable=${ENV_DISABLE_MQTT:-false}, broker=${ENV_MQTT_HOST:-localhost}:${ENV_MQTT_PORT:-1883}"
fi

# 4. PostgreSQL checks
find_psql() {
  if command -v psql >/dev/null 2>&1; then
    command -v psql
    return
  fi
  for v in 19 18 17 16 15; do
    for base in "/opt/homebrew/opt/postgresql@${v}/bin" "/usr/local/opt/postgresql@${v}/bin"; do
      if [ -x "${base}/psql" ]; then
        printf '%s\n' "${base}/psql"
        return
      fi
    done
  done
}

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

run_diag_psql() {
  sql="$1"
  if [ "$PG_MODE" = "docker" ]; then
    (cd "$COMPOSE_ABS" && docker compose -f "$COMPOSE_BASE" exec -T database psql -v ON_ERROR_STOP=1 -U "$DB_Q_USER" -d "$DB_Q_NAME" -tAc "$sql" 2>/dev/null)
  elif [ -n "$ENV_DATABASE_URL" ]; then
    if command -v python3 >/dev/null 2>&1; then
      _pgpass=$(mktemp)
      chmod 600 "$_pgpass"
      _safe_uri=$(PG_DIAG_URI="$ENV_DATABASE_URL" PGPASS_OUT="$_pgpass" python3 - <<'PY'
import os, urllib.parse
u = urllib.parse.urlsplit(os.environ["PG_DIAG_URI"])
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
    print(os.environ["PG_DIAG_URI"])
PY
)
      if [ -s "$_pgpass" ]; then
        PGPASSFILE="$_pgpass" "$PSQL_BIN" -v ON_ERROR_STOP=1 "$_safe_uri" -tAc "$sql" 2>/dev/null
      else
        "$PSQL_BIN" -v ON_ERROR_STOP=1 "$_safe_uri" -tAc "$sql" 2>/dev/null
      fi
      _rc=$?
      rm -f "$_pgpass"
      return $_rc
    fi
    "$PSQL_BIN" -v ON_ERROR_STOP=1 "$ENV_DATABASE_URL" -tAc "$sql" 2>/dev/null
  else
    PGPASSWORD="$DB_Q_PASS" "$PSQL_BIN" -v ON_ERROR_STOP=1 -h "$DB_Q_HOST" -p "$DB_Q_PORT" -U "$DB_Q_USER" -d "$DB_Q_NAME" -tAc "$sql" 2>/dev/null
  fi
}

if [ "$NO_DB" -eq 0 ]; then
  PSQL_BIN=$(find_psql || true)
  PG_DUMP_BIN=$(find_pg_dump || true)
  DB_Q_USER="${ENV_DATABASE_USER:-${ENV_POSTGRES_USER:-postgres}}"
  DB_Q_PASS="${ENV_DATABASE_PASS:-${ENV_POSTGRES_PASSWORD:-}}"
  DB_Q_NAME="${ENV_DATABASE_NAME:-${ENV_POSTGRES_DB:-teslamate}}"
  DB_Q_HOST="${ENV_DATABASE_HOST:-localhost}"
  DB_Q_PORT="${ENV_DATABASE_PORT:-5432}"
  PG_MODE=""

  if [ -n "$COMPOSE_FILE" ] && [ -f "$COMPOSE_FILE" ] && [ "$DB_Q_HOST" = "database" ] && command -v docker >/dev/null 2>&1; then
    if (cd "$COMPOSE_ABS" && docker compose -f "$COMPOSE_BASE" ps --status running --services 2>/dev/null | grep -qx "database"); then
      PG_MODE="docker"
    fi
  fi

  if [ -z "$PG_MODE" ] && [ -n "$PSQL_BIN" ] && { [ -n "$ENV_DATABASE_URL" ] || [ -n "$ENV_FILE" ]; }; then
    PG_MODE="host"
  fi

  if [ -n "$PG_MODE" ]; then
    pg_num=$(run_diag_psql "SHOW server_version_num;" || true)
    if [ -n "$pg_num" ]; then
      pg_major=$((pg_num / 10000))
      if [ "$pg_major" -ge 15 ]; then
        pass "PostgreSQL reachable (major version ${pg_major}, db=${DB_Q_NAME})"
      else
        fail "PostgreSQL major version ${pg_major} is older than supported minimum 15"
      fi

      if [ "$IN_DOCKER" -eq 1 ] && [ "$pg_major" -ge 18 ]; then
        warn "PostgreSQL server is v${pg_major}, while the teslamate-rs container bundles pg_dump 17; scheduled/UI pg_dump may fail unless you back up with scripts/backup.sh and matching host pg_dump."
      fi
      if [ -n "$PG_DUMP_BIN" ]; then
        dump_ver=$("$PG_DUMP_BIN" --version 2>/dev/null | sed -n 's/.* \([0-9][0-9]*\)\..*/\1/p' | head -n 1)
        if [ -n "$dump_ver" ] && [ "$dump_ver" -lt "$pg_major" ]; then
          warn "Local pg_dump v${dump_ver} is older than PostgreSQL server v${pg_major}; set PG_DUMP_BIN to a v${pg_major}+ binary for backups"
        fi
      fi

      ext_cnt=$(run_diag_psql "SELECT count(*) FROM pg_extension WHERE extname IN ('cube','earthdistance');" || echo 0)
      if [ "${ext_cnt:-0}" -ge 2 ]; then
        pass "Extensions cube & earthdistance installed"
      else
        warn "Extensions cube/earthdistance not yet installed in ${DB_Q_NAME} (created on first TeslaMate-RS boot; requires contrib + initial SUPERUSER)"
      fi

      has_migs=$(run_diag_psql "SELECT to_regclass('public.schema_migrations') IS NOT NULL;" || echo f)
      if [ "$has_migs" = "t" ]; then
        mig_cnt=$(run_diag_psql "SELECT count(*) FROM public.schema_migrations;" || echo 0)
        if [ "${mig_cnt:-0}" -ge 109 ]; then
          pass "Ecto schema_migrations complete (${mig_cnt} migrations)"
        else
          warn "Ecto schema_migrations count is ${mig_cnt} (expected >= 109)"
        fi
      else
        warn "public.schema_migrations table missing (schema initializes on first TeslaMate-RS startup)"
      fi

      if [ -z "$ENV_DATABASE_URL" ] && [ "$DB_Q_USER" != "postgres" ]; then
        is_super=$(run_diag_psql "SELECT rolsuper FROM pg_roles WHERE rolname = current_user;" || echo f)
        if [ "$is_super" = "t" ] && [ "${mig_cnt:-0}" -ge 109 ]; then
          info "Role '${DB_Q_USER}' still has SUPERUSER; on shared DB hosts you may drop it with: ./scripts/setup-postgres.sh --revoke-superuser --user ${DB_Q_USER} --db ${DB_Q_NAME}"
        fi
      fi
    else
      fail "Could not connect to PostgreSQL (host=${DB_Q_HOST}:${DB_Q_PORT}, user=${DB_Q_USER}, db=${DB_Q_NAME})"
    fi
  else
    info "Skipped direct PostgreSQL check (psql not found locally or Docker 'database' service not running)"
  fi
fi

# 5. Data directories & SRTM check
check_dir_writable() {
  label="$1"
  dir_path="$2"
  if [ -d "$dir_path" ]; then
    if [ -w "$dir_path" ]; then
      pass "${label} directory writable (${dir_path})"
    else
      warn "${label} directory exists but is not writable by $(id -un): ${dir_path}"
    fi
  else
    warn "${label} directory does not exist yet: ${dir_path}"
  fi
}

if [ "$IN_DOCKER" -eq 1 ]; then
  check_dir_writable "Backups" "${TARGET_DIR}/backups"
  check_dir_writable "Import" "${TARGET_DIR}/import"
  check_dir_writable "SRTM cache" "${TARGET_DIR}/srtm"
  for _d in "${TARGET_DIR}/backups" "${TARGET_DIR}/import" "${TARGET_DIR}/srtm"; do
    if [ -d "$_d" ]; then
      _uid=$(stat -c '%u' "$_d" 2>/dev/null || stat -f '%u' "$_d" 2>/dev/null || echo "")
      if [ -n "$_uid" ] && [ "$_uid" != "10001" ]; then
        _perm=$(stat -c '%a' "$_d" 2>/dev/null || stat -f '%Lp' "$_d" 2>/dev/null || echo "")
        case "$_perm" in
          *7) ;;
          *) warn "Container runs as UID 10001, but ${_d} is owned by UID ${_uid} (mode ${_perm}); run: chown -R 10001:10001 ${_d}" ;;
        esac
      fi
    fi
  done
  if [ -d "${TARGET_DIR}/srtm" ]; then
    hgt_cnt=$(find "${TARGET_DIR}/srtm" -maxdepth 1 -type f -name '*.hgt' 2>/dev/null | wc -l | tr -d ' ')
    info "Cached SRTM .hgt tiles in ${TARGET_DIR}/srtm: ${hgt_cnt}"
  fi
else
  [ -n "$ENV_BACKUP_DIR" ] && [ -d "$ENV_BACKUP_DIR" ] && check_dir_writable "BACKUP_DIR" "$ENV_BACKUP_DIR"
  [ -n "$ENV_IMPORT_DIR" ] && [ -d "$ENV_IMPORT_DIR" ] && check_dir_writable "IMPORT_DIR" "$ENV_IMPORT_DIR"
  if [ -n "$ENV_SRTM_CACHE_DIR" ]; then
    if [ -d "$ENV_SRTM_CACHE_DIR" ]; then
      check_dir_writable "SRTM_CACHE_DIR" "$ENV_SRTM_CACHE_DIR"
      hgt_cnt=$(find "$ENV_SRTM_CACHE_DIR" -maxdepth 1 -type f -name '*.hgt' 2>/dev/null | wc -l | tr -d ' ')
      info "Cached SRTM .hgt tiles in ${ENV_SRTM_CACHE_DIR}: ${hgt_cnt}"
    elif [ "$ENV_SRTM_CACHE_DIR" != "/srtm" ]; then
      warn "SRTM_CACHE_DIR does not exist: ${ENV_SRTM_CACHE_DIR}"
    fi
  elif [ "$ENV_DISABLE_TERRAIN" != "true" ]; then
    warn "SRTM_CACHE_DIR is unset (terrain elevation backfill disabled unless configured)"
  fi
fi

echo ""
echo "Summary: ${PASS_CNT} passed, ${WARN_CNT} warnings, ${FAIL_CNT} failed."
[ "$FAIL_CNT" -eq 0 ]
