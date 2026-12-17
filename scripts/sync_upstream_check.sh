#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
UPSTREAM_DIR="$ROOT_DIR/.upstream_ref"
COMMIT_FILE="$ROOT_DIR/UPSTREAM_COMMIT"

if [[ ! -d "$UPSTREAM_DIR/.git" ]]; then
  echo "Cloning upstream TeslaMate reference into .upstream_ref/ ..."
  git clone --depth 1 --branch main https://github.com/teslamate-org/teslamate.git "$UPSTREAM_DIR"
fi

echo "Fetching latest upstream main & tags..."
git -C "$UPSTREAM_DIR" fetch --tags origin main --quiet || git -C "$UPSTREAM_DIR" fetch --tags origin --quiet

BASE_MAIN=""
if [[ -f "$COMMIT_FILE" ]]; then
  BASE_MAIN=$(awk '/^main:/ {print $2}' "$COMMIT_FILE")
fi
LATEST_MAIN=$(git -C "$UPSTREAM_DIR" rev-parse origin/main 2>/dev/null || git -C "$UPSTREAM_DIR" rev-parse HEAD)
LATEST_TAG=$(git -C "$UPSTREAM_DIR" tag -l 'v*' | sort -V | tail -n 1 || echo "unknown")

echo "============================================================"
echo " TeslaMate-RS Upstream Sync Check"
echo "============================================================"
echo " Recorded main : ${BASE_MAIN:-none}"
echo " Upstream main : $LATEST_MAIN"
echo " Latest tag    : $LATEST_TAG"
echo "============================================================"

if [[ -n "$BASE_MAIN" && "$BASE_MAIN" == "$LATEST_MAIN" ]]; then
  echo "[OK] Already aligned with upstream origin/main ($LATEST_TAG)."
else
  RANGE="${BASE_MAIN:-HEAD}..$LATEST_MAIN"
  if ! git -C "$UPSTREAM_DIR" cat-file -e "${BASE_MAIN:-invalid}^{commit}" 2>/dev/null; then
    echo "[WARN] Recorded commit $BASE_MAIN not in shallow clone history; fetching deeper..."
    git -C "$UPSTREAM_DIR" fetch --depth 50 origin main --quiet || true
  fi

  echo ""
  echo "1) New/Changed Ecto Migrations (elixir/priv/repo/migrations/):"
  git -C "$UPSTREAM_DIR" diff --name-status "$RANGE" -- elixir/priv/repo/migrations/ 2>/dev/null || echo "  (unable to diff range $RANGE)"

  echo ""
  echo "2) Vehicle State Machine & Tesla API Changes (elixir/lib/teslamate/vehicles/ & tesla_api/):"
  git -C "$UPSTREAM_DIR" diff --name-status "$RANGE" -- elixir/lib/teslamate/vehicles/ elixir/lib/tesla_api/ 2>/dev/null || true

  echo ""
  echo "3) MQTT Topic/Payload Changes (elixir/lib/teslamate/mqtt/):"
  git -C "$UPSTREAM_DIR" diff --name-status "$RANGE" -- elixir/lib/teslamate/mqtt/ 2>/dev/null || true

  echo ""
  echo "4) Grafana Dashboard SQL Changes (grafana/dashboards/):"
  git -C "$UPSTREAM_DIR" diff --name-status "$RANGE" -- grafana/dashboards/ 2>/dev/null || true

  echo ""
  echo "5) Upstream Official Rust Directory Changes (rust/):"
  git -C "$UPSTREAM_DIR" diff --name-status "$RANGE" -- rust/ 2>/dev/null || true
fi

echo ""
echo "Local migrations_ecto count: $(ls -1 "$ROOT_DIR/migrations_ecto"/*.sql | wc -l | tr -d ' ')"
echo "Upstream migrations count : $(git -C "$UPSTREAM_DIR" ls-tree --name-only "$LATEST_MAIN" elixir/priv/repo/migrations/ | grep -c '\.exs$')"
