# TeslaMate-RS Frequently Asked Questions & Troubleshooting

**English** | [简体中文](FAQ.zh-CN.md) · [Back to README](../README.md)

Quick jump: [General & Compatibility](#1-general--compatibility) · [Battery, Sleep & Telemetry](#2-battery-sleep--telemetry) · [Dashboards, Maps & Pricing](#3-dashboards-maps--pricing) · [Security, Reverse Proxy & Networking](#4-security-reverse-proxy--networking) · [Backup, Restore & Migration](#5-backup-restore--migration) · [Troubleshooting](#6-troubleshooting)

---

## 1. General & Compatibility

<details>
<summary><strong>How does TeslaMate-RS differ from official TeslaMate?</strong></summary>

- **Single binary (`~7.8–10 MB`), zero BEAM/Grafana containers**: Replaces the Elixir BEAM VM, Phoenix LiveView, and standalone Grafana container with a compiled Rust backend and an embedded Preact + ECharts + Leaflet cockpit (`4.1 MB` idle RSS / `11.0 MB` under heavy load).
- **Drop-in PostgreSQL compatibility**: Executes the official `109` Ecto migrations directly via `public.schema_migrations` and decrypts/encrypts `private.tokens` using `Cloak.Ciphers.AES.GCM` (`AES.GCM.V1`).
- **Built-in extras**: Ships all 25 official dashboards (including `Tire Pressure`), Monthly Report, Time-of-Use (TOU) geofence tariffs, GPX 1.1 / CSV exports, FastCDC incremental encrypted cloud backup, drive/charge merge tools, and live MQTT/HA status.

</details>

<details>
<summary><strong>Does it modify my official TeslaMate database? Can I roll back safely?</strong></summary>

Yes — rollback is 100% lossless at any time. TeslaMate-RS does **not** alter any official TeslaMate table and does **not** create `_sqlx_migrations`. It only creates 14 additive `tm_*` helper tables (`7` in `public` + `7` in `private`) that official TeslaMate ignores. Simply stop `teslamate-rs` and start the official `teslamate` + `grafana` containers against the same database and `ENCRYPTION_KEY`.

</details>

<details>
<summary><strong>How do I obtain a Tesla OAuth access & refresh token?</strong></summary>

Never paste your Tesla account password into untrusted third-party websites. Generate an OAuth token pair locally on your own device using an open-source offline token tool such as [Tesla Auth](https://github.com/adriankumpf/tesla_auth) (macOS / Linux / Windows), then paste the resulting **Access Token** and **Refresh Token** into the TeslaMate-RS **Sign In** / **Accounts** page. Tokens are encrypted at rest in `private.tokens` with your `ENCRYPTION_KEY` (`AES.GCM.V1`).

</details>

<details>
<summary><strong>Are both Global and China Tesla accounts supported? What about multiple accounts?</strong></summary>

Yes. Token JWT issuers/claims are inspected automatically to route Global (`owner-api.teslamotors.com` / `streaming.vn.teslamotors.com`) and China (`owner-api.vn.cloud.tesla.cn` / `streaming.vn.cloud.tesla.cn`) endpoints without manual switches. You can also manage multiple Tesla OAuth accounts concurrently under **Settings → Accounts** with failover routing via `tm_accounts`.

</details>

<details>
<summary><strong>Which PostgreSQL versions are supported? Can it share a PostgreSQL server with Immich or Nextcloud?</strong></summary>

PostgreSQL **15–19** with `contrib` extensions `cube` and `earthdistance` is supported.

If you run a **shared** PostgreSQL instance (for example hosting Immich, Nextcloud, or other apps alongside TeslaMate-RS), run `setup-postgres.sh` with `--no-tune` so it creates the role and database without overwriting server-wide `max_connections` or `shared_buffers`:

```bash
./scripts/setup-postgres.sh --skip-install --no-tune --non-interactive
```

</details>

<details>
<summary><strong>How do I deploy TeslaMate-RS with standalone PostgreSQL 19 (dedicated or shared)?</strong></summary>

While the all-in-one Docker stack and Home Assistant Add-on default to `PostgreSQL 17` for zero-setup portability (and matching `pg_dump 17`), installing **PostgreSQL 18 or 19 separately** avoids Docker filesystem overlay overhead, allows one PG 19 server to host multiple apps (`teslamate`, `immich`, etc.) with shared OS page cache, and works over local TCP or Unix domain sockets (`DATABASE_SOCKET_DIR`):

- **macOS (Homebrew)**: run `./scripts/setup-postgres.sh --pg-version 19` (or `--skip-install` to auto-detect an already-installed PG `19 / 18 / 17`).
- **Debian / Ubuntu (PGDG repo)**: install `postgresql-19 postgresql-contrib-19` from `apt.postgresql.org`, then run `./scripts/setup-postgres.sh --skip-install --non-interactive` (add `--no-tune` if sharing the server with other apps, and `--revoke-superuser` after initial boot).
- **Alpine / External Docker**: pass `--pg-version 19` to `setup-postgres.sh` on Alpine, or run `scripts/install.sh --external-db --db-host <host>` targeting your external PG 19 instance.
- **Important PG 17 → 19 rule**: Never reuse a raw PostgreSQL 17 data directory directly with PostgreSQL 19 — migrate major versions with `pg_dump`/restore or `pg_upgrade`, and back up PG 19 with a matching `pg_dump 19` binary (`PG_DUMP_BIN`).

</details>

<details>
<summary><strong>Home Assistant Add-on: should I use embedded or external DB mode?</strong></summary>

- **`database_mode: embedded`** *(default)*: Best for new Home Assistant installations. It runs an isolated, ultra-lean PostgreSQL 17 instance (`shared_buffers=32MB`, `jit=off`) inside `/data/pgdata` so HA backups automatically protect your data.
- **`database_mode: external`**: Best if you already run `core-postgres`, a NAS PostgreSQL server, or an existing official TeslaMate database (**0 MB** extra DB overhead inside the add-on). Ingress works automatically via relative-path routing (`base: './'` with trailing slash).

</details>

<details>
<summary><strong>Which platforms have prebuilt packages? Why does GitHub Packages (GHCR) only list Linux?</strong></summary>

- **GitHub Packages (`ghcr.io/elvin-li/teslamate-rs`)** publishes **Linux multi-arch OCI container images (`linux/amd64`, `linux/arm64`, `linux/arm/v7`)** — Docker images are Linux-based by design and run natively on Linux hosts, macOS (Docker Desktop / OrbStack), and Windows (Docker Desktop / WSL2), alongside Home Assistant Add-on images (`amd64` and `aarch64`). Note that the optional `cloudflare/cloudflared` tunnel overlay requires `amd64`/`arm64`.
- **GitHub Releases** publishes standalone prebuilt native binaries (+ `.sha256` & combined `SHA256SUMS`) for **all 6 common platforms**:
  - **Linux (static musl)**: `linux-amd64`, `linux-arm64`, `linux-armv7`
  - **macOS**: `darwin-arm64` (Apple Silicon), `darwin-amd64` (Intel)
  - **Windows**: `windows-amd64.exe`
- On macOS, `./scripts/install-binary.sh` automatically clears the Gatekeeper quarantine flag. If you download the macOS binary manually in a browser, run `xattr -d com.apple.quarantine teslamate-rs-* && chmod +x teslamate-rs-*` before executing.

</details>

---

## 2. Battery, Sleep & Telemetry

<details>
<summary><strong>Will TeslaMate-RS wake my sleeping Tesla or cause vampire drain?</strong></summary>

No. `crates/tm-core/src/machine.rs` enforces strict anti-wakeup invariants:
1. During `TryingToSleep`, `Asleep`, and `Offline`, it never issues waking `vehicle_data` calls — it only polls non-waking vehicle summary metadata.
2. When a vehicle enters `Asleep` or `Offline`, active Tesla Streaming WebSocket connections are disconnected immediately.
3. On `StreamInactive` inside `Suspended` state, `retry_after` deadlines are strictly respected while sentry mode, climate preconditioning, unlocked doors, and OTA updates keep sleep eligibility accurate.

</details>

<details>
<summary><strong>Why was my drive elevation chart flat or missing? How does SRTM caching work?</strong></summary>

TeslaMate-RS collects elevation from **both** Tesla Streaming WebSocket frames (now decoding both `Text` and `Binary` JSON frames) and local SRTM `.hgt` terrain tiles (`SRTM_CACHE_DIR`):
- When streaming sends frames without elevation or goes silent for `> 60s`, it reads elevation directly from cached `.hgt` tiles using zero-heap `8-byte` disk offsets.
- When a drive closes, a background terrain worker backfills any missing elevations immediately and clears the cached dashboard response.
- **Docker note**: Make sure `./srtm:/srtm` is mounted and `SRTM_CACHE_DIR=/srtm` is set (included by default in current `docker-compose.yml` and `install.sh`). Set `DISABLE_TERRAIN=true` only if you intentionally want terrain downloads/lookups disabled.

</details>

<details>
<summary><strong>What happens if the server restarts or loses network during a drive or charge?</strong></summary>

- **Graceful shutdown**: On `SIGINT` or `SIGTERM`, `PositionBatcher` flushes all buffered telemetry rows to PostgreSQL before exiting and closes WebSockets cleanly.
- **Startup recovery**: Open `drives` and `charging_processes` are adopted on restart, and missed charge endings recover safely without invalid negative energy deltas.
- **Retroactive repair**: If a network outage split one journey into two adjacent drives or charges, you can stitch them together later under **Settings → Advanced · History Merge**.

</details>

<details>
<summary><strong>How does TeslaMate-RS protect SSDs and Raspberry Pi SD cards from write wear?</strong></summary>

- **`PositionBatcher` `UNNEST` micro-batches**: Instead of committing one database transaction per telemetry frame, frames are buffered and written atomically via `UNNEST` every 15 frames, 5 seconds, or state transition — reducing write transactions by `85%+`.
- **Scale-to-zero DB pool**: With `min_connections = 0` and a `60s` idle timeout, PostgreSQL keeps **0** idle connections while your vehicle sleeps.
- **`wal_compression = on`** and tuned `checkpoint_completion_target = 0.9` in `docker-compose.yml` / `setup-postgres.sh` minimize WAL amplification.

</details>

---

## 3. Dashboards, Maps & Pricing

<details>
<summary><strong>Can I add custom Grafana JSON dashboards or inspect all 25 built-in ones?</strong></summary>

All **25 official dashboards** plus the native **Monthly Report** are compiled into the binary and served with monotonic `ETag` / `304 Not Modified` caching. You can add custom or modified Grafana `.json` dashboards in two ways:
1. Paste the raw Grafana dashboard JSON into the import field under **Settings → Advanced**.
2. Point `GRAFANA_DASHBOARDS_DIR` (native binary or extra Docker volume) to a directory of `.json` files.

</details>

<details>
<summary><strong>How do I set Time-of-Use (TOU) overnight electricity rates (e.g., 22:00–08:00)?</strong></summary>

Open **Geo-Fences**, click a geofence (such as `Home`), add rate windows (including midnight-crossing windows like `22:00–08:00`) or use the 1-click Peak/Off-Peak preset, and click **Save & Recalculate** (`PUT /api/geofences/{id}/tariffs`). New charges inside that geofence calculate segmented costs automatically in your configured local `TZ`.

</details>

<details>
<summary><strong>Why do map coordinates look slightly shifted in mainland China?</strong></summary>

Built-in Leaflet 1.9 uses standard `WGS-84` OpenStreetMap tiles (no API key needed). In mainland China, public street map overlays use `GCJ-02`. Open **Settings** and enable the **`GCJ-02` coordinate offset** toggle so markers align cleanly with China map layers.

</details>

<details>
<summary><strong>How do I export GPX tracks, CSV spreadsheets, or merge split drives?</strong></summary>

- **GPX 1.1**: Open any drive in **Drive Details** and click **GPX** (`GET /api/drives/{id}/gpx`) to export elevation, UTC timestamps, speed, power, and SOC extensions.
- **CSV**: Click **CSV** on **Drives** or **Charges** (`UTF-8 BOM` encoded so Excel opens Chinese/Unicode street names cleanly).
- **Merge / Cleanup**: Visit **Settings → Advanced** to merge split drives or charging sessions, remove 0-distance micro-drives, or consolidate records after migrating to a new `car_id`.

</details>

---

## 4. Security, Reverse Proxy & Networking

<details>
<summary><strong>How do I enable login protection without breaking Docker / Uptime Kuma healthchecks?</strong></summary>

Set `AUTH_USERNAME` (default `admin`) and a strong `AUTH_PASSWORD` in `.env` (or install with `install.sh --with-auth`). All UI routes, APIs, and WebSockets require HTTP Basic Auth when `AUTH_PASSWORD` is non-empty, while **health probes remain exempt**:
- `/health`, `/health/ready`, `/api/health`, `/api/health/ready`

If you expose TeslaMate-RS publicly, **always** terminate TLS/HTTPS in front of it (via Nginx, Caddy, Traefik, Cloudflare Tunnel, or Tailscale). For one-command VPS setup (`--domain`, `--cf-token`, `--quick-tunnel`, `cloud-init`), see the [Cloud & VPS Deployment Guide](CLOUD_DEPLOY.md).

</details>

<details>
<summary><strong>Reverse proxy examples: Nginx, Caddy, and Traefik (with WebSocket /ws/live)</strong></summary>

All examples assume TeslaMate-RS runs locally on port `4000` for domain `teslamate.example.com`:

**Caddy (`Caddyfile`)**:
```caddyfile
teslamate.example.com {
    reverse_proxy 127.0.0.1:4000
}
```
*(Caddy forwards `Upgrade` / `Connection` WebSocket headers for `/ws/live` automatically.)*

**Nginx (`/etc/nginx/sites-available/teslamate.conf`)**:
```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl http2;
    server_name teslamate.example.com;

    # ssl_certificate / ssl_certificate_key ...

    location / {
        proxy_pass http://127.0.0.1:4000;
        proxy_http_version 1.1;
        proxy_set_header Host $http_host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-Host $http_host;
        proxy_set_header X-Forwarded-Port $server_port;

        # Required for /ws/live telemetry stream
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_read_timeout 300s;
    }
}
```

**Traefik (Docker Compose labels on `teslamate-rs`)**:
```yaml
labels:
  - "traefik.enable=true"
  - "traefik.http.routers.teslamate.rule=Host(`teslamate.example.com`)"
  - "traefik.http.routers.teslamate.entrypoints=websecure"
  - "traefik.http.routers.teslamate.tls.certresolver=letsencrypt"
  - "traefik.http.services.teslamate.loadbalancer.server.port=4000"
```

</details>

<details>
<summary><strong>Is the bundled Mosquitto MQTT broker safe to expose on the internet?</strong></summary>

No — the optional `mosquitto` service in `docker-compose.yml` uses `/mosquitto-no-auth.conf` and binds `127.0.0.1:1883` (`MQTT_BIND_ADDR=127.0.0.1`) by default so it stays strictly local to the host while containers communicate over the private Compose network. If you need remote MQTT clients, add authentication/TLS or connect over a private VPN/LAN (`MQTT_BIND_ADDR=<lan-ip>`).

</details>

---

## 5. Backup, Restore & Migration

<details>
<summary><strong>How do I migrate from official Docker TeslaMate to TeslaMate-RS?</strong></summary>

1. Record your existing `ENCRYPTION_KEY`, `DATABASE_USER`, `DATABASE_PASS` (or `POSTGRES_PASSWORD`), and `DATABASE_NAME` from your official TeslaMate setup.
2. Stop the official `teslamate` and `grafana` containers (keep your official `database` container running, or point `DATABASE_HOST` to your PostgreSQL server).
3. Run:
   ```bash
   curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- --external-db
   ```
4. Edit `.env` with your existing `ENCRYPTION_KEY` and `DATABASE_*` values (and set `DATABASE_HOST` / Compose network if connecting to another container), then run `docker compose up -d`.

</details>

<details>
<summary><strong>How do I back up and restore PostgreSQL snapshots (.sql.gz)?</strong></summary>

**Local snapshots & cloud backup (recommended)**:
- Trigger manual backups or enable FastCDC encrypted cloud sync (**Google Cloud Storage**, **Google Drive**, **S3-Compatible**, or **WebDAV**) under **Settings → Advanced · Data & Cloud Backup**.
- Note: If you connect Docker `teslamate-rs` (which bundles `pg_dump` v17) to an **external PostgreSQL 18 or 19** server, `pg_dump` 17 refuses to dump a newer server major version. Either run `pg_dump` directly on the PostgreSQL 18/19 host or install a matching native binary (`scripts/install-binary.sh`) with `PG_DUMP_BIN` pointing to `pg_dump` 18/19.

**Manual Docker Compose backup & restore**:
```bash
# Backup (gzipped SQL dump)
docker compose exec -T database pg_dump -U teslamate -d teslamate | gzip > ./backups/manual-backup.sql.gz

# Restore (STOP teslamate-rs first so no active connections remain)
docker compose stop teslamate-rs
docker compose exec -T database psql -U teslamate -d postgres -c "DROP DATABASE IF EXISTS teslamate; CREATE DATABASE teslamate OWNER teslamate;"
gunzip -c ./backups/manual-backup.sql.gz | docker compose exec -T database psql -v ON_ERROR_STOP=1 -U teslamate -d teslamate
docker compose start teslamate-rs
```

**Manual native PostgreSQL restore**:
```bash
sudo systemctl stop teslamate-rs
sudo -u postgres psql -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = 'teslamate' AND pid <> pg_backend_pid();"
sudo -u postgres psql -c "DROP DATABASE IF EXISTS teslamate; CREATE DATABASE teslamate OWNER teslamate;"
gunzip -c /var/lib/teslamate/backups/manual-backup.sql.gz | sudo -u postgres psql -v ON_ERROR_STOP=1 -d teslamate
sudo systemctl start teslamate-rs
```

</details>

<details>
<summary><strong>What happens if I lose ENCRYPTION_KEY?</strong></summary>

`ENCRYPTION_KEY` encrypts both your Tesla OAuth tokens in `private.tokens` and client-side encrypted FastCDC cloud backups. It **cannot** be recovered if lost:
- Your driving/charging/location history stays intact, and you can simply sign in again with a fresh Tesla OAuth token under **Settings → Accounts** (with your new `ENCRYPTION_KEY`).
- However, previously created client-side encrypted cloud backup snapshots cannot be decrypted without the original `ENCRYPTION_KEY`. Always back up `.env` securely outside the server!

</details>

---

## 6. Troubleshooting

<details>
<summary><strong>First step: run the read-only diagnostic script (doctor.sh)</strong></summary>

Run `./scripts/doctor.sh` (or pipe it directly without modifying anything) to verify `.env` permissions, placeholders, HTTP `/health/ready`, `/api/bootstrap`, MQTT status, PostgreSQL extensions/migrations, `pg_dump` version compatibility, and writable directories — **zero secrets are ever printed**:

```bash
./scripts/doctor.sh --dir ./teslamate-rs
# Or for systemd / custom port:
./scripts/doctor.sh --env-file /etc/teslamate/teslamate.env --url http://127.0.0.1:4000
```

</details>

<details>
<summary><strong>Error on first boot: "must be superuser to create extension earthdistance"</strong></summary>

Official Ecto migration `20240929084639_recreate_geo_extensions.sql` executes `DROP EXTENSION IF EXISTS cube CASCADE; CREATE EXTENSION earthdistance;`, which requires `SUPERUSER` during initial schema setup in PostgreSQL 15–19.

Fix on the PostgreSQL host (after ensuring `postgresql-contrib` is installed):
```bash
sudo -u postgres psql -c "ALTER ROLE teslamate WITH SUPERUSER;"
```
Start TeslaMate-RS once so `/health/ready` turns ready, then optionally harden the role back on shared servers:
```bash
./scripts/setup-postgres.sh --revoke-superuser --user teslamate --db teslamate
```

</details>

<details>
<summary><strong>UI shows yellow "MQTT Disconnected" badge or logs repeat MQTT connection refused</strong></summary>

By default `DISABLE_MQTT` is `false` unless explicitly disabled. If you do not run an MQTT broker or Home Assistant MQTT integration:
1. Add `DISABLE_MQTT=true` to `.env`.
2. Recreate the container or restart the service (`docker compose up -d`).

If you *want* the bundled Mosquitto broker, set `DISABLE_MQTT=false`, keep `MQTT_HOST=mosquitto`, and start with `docker compose --profile mqtt up -d` (or install with `install.sh --with-mqtt`).

</details>

<details>
<summary><strong>Docker container fails to write backups, exports, or .hgt files ("Permission denied")</strong></summary>

The Docker image runs hardened (`read_only: true`, `cap_drop: [ALL]`) with host bind mounts `./backups:/backups`, `./import:/import`, and `./srtm:/srtm`. Make sure those host directories exist before starting containers (`mkdir -p backups import srtm`) — if Docker auto-created them on Linux, they may be owned by `root` or have restrictive host ACLs/SELinux contexts. Check permissions with `ls -ld backups import srtm`.

</details>

<details>
<summary><strong>Container fails to start: "Set ENCRYPTION_KEY in .env" or "Set POSTGRES_PASSWORD or DATABASE_PASS in .env"</strong></summary>

Both `docker-compose.yml` and `deploy/docker-compose.external-db.yml` require non-empty secrets from `.env`. Either run `./scripts/install.sh` to auto-generate `.env`, or copy `.env.example` to `.env` and fill in `ENCRYPTION_KEY` and `DATABASE_PASS` / `POSTGRES_PASSWORD`.

</details>

<details>
<summary><strong>Resetting a forgotten AUTH_PASSWORD or fixing HTTP 401 errors</strong></summary>

- **Forgot Web UI Basic Auth password**: Update `AUTH_PASSWORD=...` in `.env` (or clear it to `AUTH_PASSWORD=` to disable Basic Auth temporarily) and restart (`docker compose up -d` or `sudo systemctl restart teslamate-rs`).
- **Tesla API `401 Unauthorized` / expired token**: Open **Settings → Accounts**, check token expiry status, and re-paste a fresh OAuth refresh/access token pair from [Tesla Auth](https://github.com/adriankumpf/tesla_auth).

</details>

<details>
<summary><strong>TCP port 4000 is already in use</strong></summary>

Change `PORT=4001` (or any free port) in `.env` and restart — both `docker-compose.yml` (`"${PORT:-4000}:${PORT:-4000}"`) and the binary read `PORT` automatically. With the one-line installer, pass `--port 4001`.

</details>
