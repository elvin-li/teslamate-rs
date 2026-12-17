<div align="center">

<img src="web/public/favicon.svg" width="64" height="64" alt="TeslaMate-RS" />

# TeslaMate-RS

**Ultra-lean single-binary Rust drop-in replacement for [TeslaMate](https://github.com/teslamate-org/teslamate)** — eliminates the Elixir BEAM VM, Phoenix LiveView, and external Grafana container (**`4.1 MB` idle RAM**, **`~7.8–10 MB` binary**) while staying **100% bidirectionally compatible** with the official PostgreSQL schema (`public.schema_migrations`) and encrypted `private.tokens` (`AES.GCM.V1`).

**English** | [简体中文](README.zh-CN.md)

[Why TeslaMate-RS](#why-teslamate-rs) · [Screenshots](#screenshots--theme-gallery) · [Features](#key-features) · [30s Migration](#30-second-lossless-migration-instant-rollback) · [Install](#deployment-options) · [API & Env](#key-http-api-endpoints) · [FAQ](#faq) · [Architecture](#architecture--workspace-layout)

[![CI](https://github.com/elvin-li/teslamate-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/elvin-li/teslamate-rs/actions/workflows/ci.yml)
[![Release Containers & HA Add-on](https://github.com/elvin-li/teslamate-rs/actions/workflows/release-addon.yml/badge.svg)](https://github.com/elvin-li/teslamate-rs/actions/workflows/release-addon.yml)
[![Release](https://img.shields.io/github/v/release/elvin-li/teslamate-rs?color=blue)](https://github.com/elvin-li/teslamate-rs/releases/latest)
[![Stars](https://img.shields.io/github/stars/elvin-li/teslamate-rs?style=flat)](https://github.com/elvin-li/teslamate-rs/stargazers)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-orange)](LICENSE)
[![Rust Edition 2024](https://img.shields.io/badge/rust-edition%202024-000000?logo=rust)](Cargo.toml)

[![Add Home Assistant Add-on Repository](https://my.home-assistant.io/badges/supervisor_add_addon_repository.svg)](https://my.home-assistant.io/redirect/supervisor_add_addon_repository/?repository_url=https%3A%2F%2Fgithub.com%2Felvin-li%2Fteslamate-rs)

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark-ocean.webp" />
  <img src="docs/screenshots/overview-light.webp" alt="TeslaMate-RS Overview Dashboard" width="100%" />
</picture>

</div>

---

## Why TeslaMate-RS?

- **Runs Anywhere (`4.1 MB` idle RAM)**: Comfortable on a Raspberry Pi Zero 2 W, a `512 MB` cloud VPS, Home Assistant Green, or a NAS alongside `PostgreSQL 15–19` — replacing `~550–650 MB` across BEAM + Grafana containers.
- **Zero-Grafana Single-Binary Cockpit**: All **25 built-in official TeslaMate dashboards** (including **Tire Pressure**) plus a native **Monthly Report**, **GPX 1.1 / CSV exports**, and **Time-of-Use (TOU) geofence tariffs** compile straight into one binary.
- **Drop-In Migration, Zero Re-Login**: Point TeslaMate-RS at your existing PostgreSQL database and `ENCRYPTION_KEY`. Your `109` Ecto migrations, drives, charges, and `AES.GCM.V1` OAuth tokens load immediately — and you can roll back to official TeslaMate anytime.
- **Anti-Vampire & Lossless Telemetry**: Pure-function sleep state machine never wakes a sleeping car, decodes both **Text and Binary** Tesla Streaming WebSocket frames, and reads cached SRTM `.hgt` elevation tiles with `8-byte` disk offsets.

---

## Official TeslaMate vs. TeslaMate-RS (`v0.8.1`)

Verified against a production PostgreSQL database (`11.18M+` rows in `positions`, `4.4M+` rows in a 1-year window):

| Dimension | Official TeslaMate (Elixir + Grafana) | TeslaMate-RS (`v0.8.1`) |
| --- | --- | --- |
| **Runtime & Binary** | Elixir BEAM VM + Phoenix + external Grafana container | **`~7.8 MB`** macOS / **`~8.4–10.0 MiB`** static Linux binary (`rustls`, zero OpenSSL, 2-worker Tokio w/ `512 KiB` stack) |
| **Frontend Stack & Size** | Phoenix LiveView + standalone Grafana (`~300 MB+`) | Compile-time Brotli-11 embedded **Preact 10 + Bulma 1.0 (PurgeCSS) + ECharts 6 + Leaflet 1.9** SPA (**`420.2 KB`**, `430,313 bytes`, strict lazy ECharts) |
| **Memory Footprint** | `~550–650 MB` RSS across containers | **`4.1 MB`** idle / **`11.0 MB`** under heavy 1y dashboard load (`vmmap` measured) |
| **Idle DB Connections** | Persistent BEAM/Grafana connection pools | **Scale-to-zero** PG pool (`min_connections = 0`, `idle_timeout = 60s` → **`0`** active connections while sleeping) |
| **Disk Write IOPS** | Per-frame `positions` inserts | `PositionBatcher` **`UNNEST` micro-batches** (15 frames / 5s / state change / `SIGTERM` → **`85%+` fewer write txns**) |
| **1-Year Analytics Speed** | Grafana panel-by-panel SQL (`12,358 ms` on 1y Drive Details) | Built-in `BEGIN TRANSACTION READ ONLY` + `ETag`/gzip engine (`124 ms` 1y `Drive Details`, `135 ms` `Drive Stats`, `136 ms` `Projected Range`, **`1.1 ms`** cached) |
| **PostgreSQL & Schema** | PG 15–17 (`public.schema_migrations` + `AES.GCM.V1`) | **PG 15–19** (`109` Ecto migrations directly, zero `_sqlx_migrations`, `3` small additive `tm_*` tables only; zero re-login) |
| **UI, Themes & Tariffs** | English-only Grafana UI, flat geofence pricing | **English / 简体中文**, **6 Light + Dark themes**, **3 density modes** (`Compact` / `Comfortable` / `Large Text`), **TOU tariffs**, **live MQTT/HA status**, **GPX/CSV export** |

---

## Screenshots & Theme Gallery

Alongside the **Classic Blue (`default`)** Light theme and **Sea Salt Mist (`ocean`)** Dark theme shown in the hero preview above, TeslaMate-RS ships **6 curated Light + Dark palettes** (12 combinations) and **3 typography/density modes**:

<table>
  <tr>
    <td align="center" width="50%">
      <strong>Brushed Titanium (Graphite) · Dark</strong><br /><br />
      <img src="docs/screenshots/overview-dark-graphite.webp" alt="Brushed Titanium Dark Overview" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>Sea Salt Mist (Ocean) · Dark</strong><br /><br />
      <img src="docs/screenshots/overview-dark-ocean.webp" alt="Sea Salt Mist Dark Overview" width="100%" />
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <strong>Matcha Mint (Forest) · Dark</strong><br /><br />
      <img src="docs/screenshots/overview-dark-forest.webp" alt="Matcha Mint Dark Overview" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>Peach Macaron (Sunset) · Light</strong><br /><br />
      <img src="docs/screenshots/overview-light-sunset.webp" alt="Peach Macaron Light Overview" width="100%" />
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <strong>Macaron Lavender (Lavender) · Light</strong><br /><br />
      <img src="docs/screenshots/overview-light-lavender.webp" alt="Macaron Lavender Light Overview" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>Tire Pressure Analytics (25th Dashboard)</strong><br /><br />
      <img src="docs/screenshots/tire-pressure.webp" alt="Tire Pressure Dashboard" width="100%" />
    </td>
  </tr>
</table>

<table>
  <tr>
    <td align="center" width="50%">
      <strong>Battery Health &amp; Capacity Degradation</strong><br /><br />
      <img src="docs/screenshots/battery-health.webp" alt="Battery Health Dashboard" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>Database Information (Table Sizes, Counts &amp; Indexes)</strong><br /><br />
      <img src="docs/screenshots/database-info.webp" alt="Database Information Dashboard" width="100%" />
    </td>
  </tr>
  <tr>
    <td align="center" width="72%">
      <strong>6 Theme Swatches &amp; 3 Layout Density Modes</strong><br /><br />
      <img src="docs/screenshots/settings-themes.webp" alt="Theme Palette and Density Settings" width="100%" />
    </td>
    <td align="center" width="28%">
      <strong>Mobile Cockpit (390×844)</strong><br /><br />
      <img src="docs/screenshots/mobile-overview.webp" alt="Mobile Overview 390x844" width="100%" />
    </td>
  </tr>
</table>

---

## Key Features

### 1. Built-In Web Cockpit & All 25 Official Dashboards
- **Zero External Grafana Required**: Executes all **25 official TeslaMate Grafana JSON dashboards** (including **Tire Pressure**, `teslamate-tire-pressure`) plus a native **Monthly Report** directly against PostgreSQL inside read-only transactions, and supports importing custom Grafana JSON dashboards under **Settings → Advanced**.
- **Two Navigation Modes & 3 Density Scales**: Switch between the **Collapsible Sidebar** (all 25 dashboards one click away) and **Classic Top Navbar**, and choose **Compact**, **Comfortable**, or **Large Text** readability.
- **Interactive Telemetry & Trip Charging Stops**: Live WebSocket (`ws/live`) vehicle card with centered 4-tire TPMS readout, range projection, synced **ECharts 6 + Leaflet Canvas** telemetry scrubber on Drive Details (`Period Aggregate` or `Single Drive`), `⚡` charging-stop pins on the **Trip** map, and inline per-session cost/kWh editing on Charges.

<details>
<summary><strong>All 25 Built-In Official Dashboards + Monthly Report (Click to expand)</strong></summary>

| Group | Dashboards (`dashboards_builtin/`) | UID |
| --- | --- | --- |
| **Cockpit & Reports** | Monthly Report (built-in), Home (`internal/home.json`) | `monthly-report`, `be2m9kga7b8qoc` |
| **Live & Driving** | Overview (`overview.json`) | `kOuP_Fggz` |
| | Drives (`drives.json`) | `Y8upc6ZRk` |
| | Drive Stats (`drive-stats.json`) | `_7WkNSyWk` |
| | Trip (`trip.json`, with `⚡` charging stops) | `FkUpJpQZk` |
| | Timeline (`timeline.json`) | `SUBgwtigz` |
| | States (`states.json`) | `xo4BNRkZz` |
| | Drive Details (`internal/drive-details.json`) | `zm7wN6Zgz` |
| **Charging & Battery** | Battery Health (`battery-health.json`) | `jchmRiqUfXgTM` |
| | Charge Level (`charge-level.json`) | `WopVO_mgz` |
| | Charges (`charges.json`) | `TSmNYvRRk` |
| | Charging Stats (`charging-stats.json`) | `-pkIkhmRz` |
| | Vampire Drain (`vampire-drain.json`) | `zhHx2Fggk` |
| | Projected Range (`projected-range.json`) | `riqUfXgRz` |
| | Charge Details (`internal/charge-details.json`) | `BHhxFeZRz` |
| **Efficiency & Places** | Efficiency (`efficiency.json`) | `fu4SiQgWz` |
| | Temperatures (`temperatures.json`) | `teslamate-temperatures` |
| | Tire Pressure (`tire-pressure.json`) | `teslamate-tire-pressure` |
| | Locations (`locations.json`) | `ZzhF-aRWz` |
| | Visited (`visited.json`) | `RG_DxSmgk` |
| **Fleet & System** | Mileage (`mileage.json`) | `NjtMTFggz` |
| | Statistics (`statistics.json`) | `1EZnXszMk` |
| | Updates (`updates.json`) | `IiC07mgWz` |
| | Drives - Dutch tax (`reports/dutch-tax.json`) | `lBIoQIggk` |
| | Database Information (`database-info.json`) | `jchmDbInfo` |

</details>

### 2. Time-of-Use (TOU) Geofence Tariffs
- Configure per-geofence electricity rate windows (including overnight off-peak windows such as `22:00–08:00`) in **Geo-Fences**, backed by the non-intrusive `tm_geofence_tariffs` table (`ON DELETE CASCADE`).
- Automatically computes segmented charging cost in local timezone upon charge completion (`actor.rs`), with a **1-click Peak/Off-Peak Preset** and **Recalculate past charges** action via `PUT /api/geofences/{id}/tariffs`.

### 3. Zero Vampire Drain, Binary Streaming & Instant SRTM Terrain
- **Pure-Function Anti-Wakeup State Machine (`tm-core`)**: Never calls wake-inducing `vehicle_data` during `TryingToSleep`, `Asleep`, or `Offline` (respecting `retry_after` even on `StreamInactive`), while honoring sentry mode, preconditioning, unlocked doors, OTA updates, and sleep timers.
- **Full WebSocket Streaming & Instant Elevation Backfill**: Decodes both `Text` and `Binary` Tesla Streaming WebSocket JSON frames (`tm-crypto-api`), automatically falls back to local SRTM `.hgt` reads (`8-byte` `read_exact_at` offsets, **0 bytes** heap resident) if streaming is silent (`>60s`), and wakes the terrain backfill worker immediately whenever a drive closes (clearing Grafana cache on completion).
- **Graceful Shutdown & Crash Continuity**: Adopts open `drives` and `charging_processes` on startup, flushes buffered `positions` cleanly on `SIGINT`/`SIGTERM`, and closes WebSocket clients gracefully.

### 4. GPX/CSV Exports, Health Probes & Optional Basic Auth
- **Data Exports**: Single-drive WGS-84 **GPX 1.1** tracks (`<ele>`, `<time>`, `<tm:speed_kmh>`, `<tm:power_kw>`, `<tm:soc>`) plus UTF-8 BOM RFC-4180 **CSV exports** for Drives and Charges directly from toolbar buttons.
- **Operations & Security**: Dedicated `/health` and DB-checked `/health/ready` readiness probes, `ETag`/`304` dashboard caching, automatic gzip on `/api/*` JSON responses, and optional HTTP Basic Auth (`AUTH_USERNAME` / `AUTH_PASSWORD`, keeping health probes exempt).

### 5. FastCDC Encrypted Cloud Backup & History Merge
All backup and cleanup tools live under **Settings → Advanced · Data & Cloud Backup**:
- **Content-Defined Incremental Cloud Backup**: FastCDC rolling-hash chunker (`SHA-256` deduplication + gzip + optional `AES-256-GCM` encryption via `ENCRYPTION_KEY`) uploads only changed chunks to **Google Cloud Storage**, **Google Drive**, **S3-Compatible** storage, or **WebDAV**.
- **Local PostgreSQL Backups**: On-demand `pg_dump` gzip snapshots with Gzip CRC verification and retention pruning (`BACKUP_SCHEDULE_HOURS=0` defaults auto-backups to OFF).
- **History Merge & Orphan Cleanup**: Merge split adjacent drives or charging sessions (recomputing energy/efficiency curves), repair or remove micro/empty fragments, and consolidate records across car IDs.

### 6. Live MQTT / Home Assistant Status & Multi-Account Support
- **Full MQTT Contract & Live UI Status**: Publishes `teslamate/cars/{id}/...` topics with `FxHashMap` dirty checking, `command/logging` subscription control, Home Assistant Auto-Discovery, and a **live MQTT/HA connection badge** (broker host/port, last publish timestamp, and last error) in **Settings** and the sidebar footer.
- **Multi-Account & Global/China Routing**: Manage multiple Tesla OAuth accounts cleanly (`tm_accounts` + encrypted `private.tokens`), switch between **English** and **简体中文**, use zero-API-key OpenStreetMap (`WGS-84`) tiles with optional **GCJ-02** coordinate toggle, and view trim-accurate vehicle illustrations (Model Y Juniper, Model Y L, Model 3 Highland, Model S/X, Cybertruck).

---

## 30-Second Lossless Migration (Instant Rollback)

Because TeslaMate-RS shares the exact official Ecto schema (`public.schema_migrations`) and `Cloak.Ciphers.AES.GCM` (`AES.GCM.V1`) cipher — using only three additive `tm_`-prefixed helper tables (`tm_accounts`, `tm_car_accounts`, `tm_geofence_tariffs`) without altering any official table — existing TeslaMate users do **not** need to log in again or convert their database:

1. **Stop** the official `teslamate` and `grafana` containers (keep your existing PostgreSQL server/container running).
2. **Start `teslamate-rs`** using your existing `DATABASE_*` credentials and exact `ENCRYPTION_KEY` (e.g., via [deploy/docker-compose.external-db.yml](deploy/docker-compose.external-db.yml), the Home Assistant Add-on in `external` mode, or native binary).
3. **Open port `4000`**: Historical drives, charges, geofences, and Tesla OAuth tokens load immediately and logging continues seamlessly.
4. **Rollback anytime**: Stop `teslamate-rs` and start official TeslaMate again — no incompatible migration tables (`_sqlx_migrations`) or schema changes are ever written.

---

## Deployment Options

PostgreSQL **15–19** with `contrib` extensions **`cube`** and **`earthdistance`** is required. Pick the option that fits your setup:

### Option A: One-Line Docker Installer (Linux / VPS / NAS)
```bash
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh
```
Supports `--dir <path>`, `--port <port>`, `--version <tag>`, and `--no-start` (auto-generates `.env` with secure keys and starts the low-RAM stack).

### Option B: Home Assistant Add-on (`embedded` Low-RAM PG17 or `external` DB)
1. Click the **Add Repository** badge at the top or add `https://github.com/elvin-li/teslamate-rs` in **Settings → Add-ons → Add-on Store → Repositories**.
2. Install **TeslaMate-RS** and pick your mode:
   - **`database_mode: embedded`** *(default)*: Runs an isolated ultra-lean PostgreSQL 17 daemon (`shared_buffers=32MB`, `max_connections=20`, `jit=off`) inside `/data/pgdata` (included in HA backups) and auto-generates `/data/.encryption_key` and `/data/.pg_pass` if left blank.
   - **`database_mode: external`**: Skips starting embedded PostgreSQL (**0 MB** extra DB RAM) and connects directly to `core-postgres`, a NAS, or your existing TeslaMate PostgreSQL 15–19 server using your original `ENCRYPTION_KEY`.

See [teslamate-rs/DOCS.md](teslamate-rs/DOCS.md) for every add-on option.

### Option C: Docker Compose (Multi-Arch `amd64` / `arm64`)
```bash
cp .env.example .env
# Edit ENCRYPTION_KEY, POSTGRES_PASSWORD / DATABASE_PASS, and TZ (e.g. America/New_York, Europe/Berlin, Asia/Shanghai)
docker compose up -d

# Optional built-in Mosquitto MQTT broker:
docker compose --profile mqtt up -d
```
- Default [docker-compose.yml](docker-compose.yml) deploys tuned `postgres:17-alpine` (`mem_limit: 192m`, `shared_buffers=32MB`, `jit=off`) + `ghcr.io/elvin-li/teslamate-rs:latest` (`mem_limit: 64m`, `read_only: true`, built-in `/health/ready` check).
- Connecting to an existing PostgreSQL server or official TeslaMate DB? Run:
  ```bash
  docker compose -f deploy/docker-compose.external-db.yml up -d
  ```

### Option D: Prebuilt Static Linux Binaries & PostgreSQL Setup Script
Download standalone static `teslamate-rs-v0.8.1-linux-amd64` or `teslamate-rs-v0.8.1-linux-arm64` (plus `.sha256` checksums) from the [latest GitHub Release](https://github.com/elvin-li/teslamate-rs/releases/latest).

Need a tuned PostgreSQL instance on Linux, Raspberry Pi, Armbian, or macOS? Use the automated setup script:
```bash
chmod +x scripts/setup-postgres.sh
./scripts/setup-postgres.sh

# Non-interactive minimal setup for Raspberry Pi / Armbian:
./scripts/setup-postgres.sh --profile ultra-lean --non-interactive

# Existing PostgreSQL host (skip package installation, only configure DB & tune):
./scripts/setup-postgres.sh --skip-install --non-interactive
```
Standalone config and SQL templates: [deploy/postgres-lowmem.conf](deploy/postgres-lowmem.conf), [deploy/init-teslamate-db.sql](deploy/init-teslamate-db.sql), and [.env.example](.env.example).

> **Note on `SUPERUSER`**: Upstream migration `20240929084639_recreate_geo_extensions.sql` runs `DROP EXTENSION IF EXISTS cube CASCADE; CREATE EXTENSION earthdistance`, and `earthdistance` is non-trusted in modern PostgreSQL. After the initial migration completes, you can revoke `SUPERUSER` (`sudo -u postgres psql -c "ALTER ROLE teslamate NOSUPERUSER;"`).

### Option E: Build from Source (`macOS launchd` / `Linux systemd`)
```bash
cd web && npm ci && npm run build && cd ..
cargo build --release --bin teslamate-rs

# macOS Apple Silicon background launcher (auto-detects Homebrew PG 19/18/17):
./deploy/run-macos.sh
```
Service templates are included in [deploy/com.teslamate.rs.plist](deploy/com.teslamate.rs.plist) (macOS) and [deploy/teslamate-rs.service](deploy/teslamate-rs.service) (Linux `systemd` with `MemoryMax=64M`).

---

## Key HTTP API Endpoints

| Method & Path | Purpose |
| --- | --- |
| `GET /health` · `GET /health/ready` | Liveness and DB-checked readiness probes (always exempt from Basic Auth) |
| `GET /api/bootstrap` · `GET /ws/live` | Initial UI state (`settings`, `cars`, `geofences`, `mqtt_status`, accounts) + live WebSocket stream |
| `GET /api/grafana/dashboards` (`/{uid}`) | Dashboard catalog & definitions with monotonic `ETag` / `304 Not Modified` caching |
| `GET/PUT /api/geofences/{id}/tariffs` | Manage Time-of-Use tariff windows and recalculate historical geofence charge costs |
| `GET /api/drives/{id}/gpx` | Export single drive as WGS-84 GPX 1.1 (`<ele>`, UTC `<time>`, `<tm:speed_kmh>`/`<tm:power_kw>`/`<tm:soc>`) |
| `GET /api/drives/export.csv` · `/api/charges/export.csv` | Export filtered drives or charges as UTF-8 BOM RFC-4180 CSV |

---

## Environment Variables

All environment variables are parsed by [`crates/tm-bin/src/config.rs`](crates/tm-bin/src/config.rs) and preserve official TeslaMate naming:

| Category | Variable | Default | Description |
| --- | --- | --- | --- |
| **Database** | `DATABASE_URL` | *unset* | Full Postgres URL (overrides `DATABASE_USER`/`PASS`/`HOST`/`PORT`/`NAME`) |
| | `DATABASE_USER` | `postgres` | PostgreSQL role name |
| | `DATABASE_PASS` | `postgres` | PostgreSQL password |
| | `DATABASE_HOST` | `localhost` | PostgreSQL host |
| | `DATABASE_PORT` | `5432` | PostgreSQL port |
| | `DATABASE_NAME` | `teslamate` | PostgreSQL database name |
| | `DATABASE_SOCKET_DIR` | *unset* | Unix domain socket directory (optional) |
| | `DATABASE_POOL_SIZE` | `3` | Max pool connections (idle pool still scales down to `0`) |
| | `DATABASE_TIMEOUT` | `60000` | Query timeout in milliseconds |
| | `DATABASE_SSL` | `false` | TLS mode (`false`, `true`, or `noverify`) |
| | `DATABASE_SSL_CA_CERT_FILE` | *unset* | Custom CA certificate path for Postgres TLS |
| **Crypto & HTTP** | `ENCRYPTION_KEY` | *unset* | Key for `AES.GCM.V1` tokens & encrypted cloud backups (must match official DB when migrating) |
| | `PORT` | `4000` | HTTP/WebSocket listening port |
| | `HTTP_BINDING_ADDRESS` | `0.0.0.0` | HTTP server bind address |
| | `AUTH_USERNAME` | `admin` | HTTP Basic Auth username (active when `AUTH_PASSWORD` is non-empty) |
| | `AUTH_PASSWORD` | *unset* | Optional HTTP Basic Auth password (`/health` and `/health/ready` stay exempt) |
| | `TZ` | `UTC` | Runtime timezone (e.g. `UTC`, `America/New_York`, `Europe/Berlin`, `Asia/Shanghai`) |
| **Telemetry & Data** | `IMPORT_DIR` | *unset* | TeslaFi / CSV import directory |
| | `SRTM_CACHE_DIR` | *unset* | Local `.hgt` elevation cache directory |
| | `DEFAULT_GEOFENCE` | *unset* | Fallback location label outside geofences |
| | `DISABLE_TERRAIN` | `false` | Disable SRTM terrain elevation lookups |
| | `DISABLE_TESLA_API` | `false` | Read-only UI/analytics mode (disables Tesla API polling/streaming) |
| | `TESLA_WSS_USE_VIN` | `false` | Force VIN in Tesla Streaming WebSocket handshake |
| | `GRAFANA_DASHBOARDS_DIR` | *unset* | External directory for extra/override Grafana JSON dashboards |
| **MQTT & HA** | `DISABLE_MQTT` | `false` | Disable MQTT publisher & command subscriber |
| | `MQTT_HOST` | `localhost` | MQTT broker hostname |
| | `MQTT_PORT` | `1883` | MQTT broker port |
| | `MQTT_USERNAME` / `MQTT_PASSWORD` | *unset* | MQTT broker credentials |
| | `MQTT_NAMESPACE` | *unset* | Optional MQTT topic prefix |
| | `MQTT_TLS` | `false` | Enable TLS for MQTT (`rustls`) |
| | `MQTT_TLS_ACCEPT_INVALID_CERTS` | `false` | Allow self-signed certificates on MQTT TLS |
| | `MQTT_HOME_ASSISTANT_DISCOVERY` | `false` | Publish Home Assistant MQTT Discovery entities |
| | `MQTT_HOME_ASSISTANT_DISCOVERY_PREFIX` | `homeassistant` | HA Discovery topic prefix |
| **Backups** | `BACKUP_DIR` | *unset* | Directory for local `.sql.gz` backups & cloud sync staging |
| | `BACKUP_SCHEDULE_HOURS` | `0` | Automatic local backup interval in hours (`0` disables auto-schedule) |
| | `BACKUP_RETENTION_COUNT` | `14` | Maximum local backup snapshots to keep (`0` keeps all) |
| | `PG_DUMP_BIN` | *unset* | Custom path to `pg_dump` executable |

---

## FAQ

- **Will TeslaMate-RS wake up my sleeping Tesla?**
  No. `tm-core` enforces strict anti-vampire invariants: during `TryingToSleep`, `Asleep`, and `Offline`, it only polls non-waking vehicle summary metadata, disconnects streaming on sleep/offline, and honors `retry_after` deadlines.
- **Is migrating from official TeslaMate reversible?**
  Yes. Stop the official container, start TeslaMate-RS against the same database and `ENCRYPTION_KEY`, and verify everything works. If you ever switch back, official TeslaMate will read the exact `public.*` tables without issues (`tm_*` helper tables do not interfere).
- **Does it work with both Global and China Tesla accounts?**
  Yes. Account JWTs are auto-inspected to route between global (`owner-api.teslamotors.com` / `streaming.vn.teslamotors.com`) and China (`owner-api.vn.cloud.tesla.cn` / `streaming.vn.cloud.tesla.cn`) endpoints automatically, and multiple accounts can be managed concurrently.
- **Do maps require an API key?**
  No. Built-in Leaflet 1.9 maps work out of the box with standard `WGS-84` OpenStreetMap tiles, with an optional `GCJ-02` coordinate toggle available in Settings.

---

## Architecture & Workspace Layout

```mermaid
flowchart LR
  Tesla["Tesla Owner API / Streaming WS"] --> API["tm-crypto-api<br/>(Vault AES-GCM &amp; OAuth)"]
  API --> Core["tm-core<br/>(Pure-Function State Machine)"]
  Core --> DB["tm-db<br/>(Scale-to-Zero PG Pool, Batcher, Analytics)"]
  Core --> IO["tm-io<br/>(MQTT, SRTM 8B Reader, Geocoder)"]
  DB --> PG["PostgreSQL 15-19<br/>(Ecto Schema Compatible)"]
  IO --> Broker["MQTT Broker / Home Assistant"]
  Bin["tm-bin<br/>(2-Worker Tokio, Axum WS, Brotli SPA, Cloud Backup)"] --> Core
  Bin --> DB
  Bin --> IO
```

| Crate | Responsibility | Key Modules |
| --- | --- | --- |
| [`crates/tm-db`](crates/tm-db) | Official Ecto migration runner (`109` `.sql` files in `migrations_ecto/`), `min_connections=0` pool, `UNNEST` batcher, `close_drive`, Grafana SQL engine, TOU tariffs & columnar analytics | `migrate.rs`, `pool.rs`, `batcher.rs`, `grafana_engine.rs`, `tariffs.rs`, `maintenance.rs` |
| [`crates/tm-crypto-api`](crates/tm-crypto-api) | `Cloak.Ciphers.AES.GCM` (`AES.GCM.V1`) encryption/decryption, multi-account OAuth token refresh, Tesla Owner API & Streaming WS (Text + Binary JSON) | `vault.rs`, `oauth.rs`, `owner_api.rs`, `streaming.rs` |
| [`crates/tm-core`](crates/tm-core) | Pure-function anti-wakeup vehicle state machine, unit conversions, live telemetry summary derivation | `machine.rs`, `summary.rs`, `units.rs`, `types.rs` |
| [`crates/tm-io`](crates/tm-io) | `rumqttc` MQTT publisher with `FxHashMap` dirty checking + live `MqttStatus`, HA Discovery, zero-heap 8-byte SRTM elevation reader, OSM geocoder, geofence matcher, CSV importer | `mqtt.rs`, `home_assistant.rs`, `srtm.rs`, `geocoder.rs`, `geofence.rs`, `importer.rs` |
| [`crates/tm-bin`](crates/tm-bin) | Bounded 2-worker Tokio entrypoint, Axum REST/WS/GPX/CSV server, Basic Auth, compile-time Brotli-11 asset server, local `pg_dump` & FastCDC incremental cloud backup | `main.rs`, `web.rs`, `assets.rs`, `grafana_store.rs`, `backup.rs`, `cloud_backup.rs`, `config.rs` |

### Tracking Upstream TeslaMate
Baseline upstream commit metadata is tracked in [UPSTREAM_COMMIT](UPSTREAM_COMMIT) (`v4.5.0`, plus upstream PR fixes through `#6092` / `#5867` / `#5637`). Use `./scripts/sync_upstream_check.sh` and [UPSTREAM_UPGRADE_GUIDE.md](UPSTREAM_UPGRADE_GUIDE.md) to diff upstream migrations, vehicle thresholds, MQTT topics, and dashboard SQL.

---

## License

Licensed under **AGPL-3.0-or-later** ([LICENSE](LICENSE)), aligned with upstream [teslamate-org/teslamate](https://github.com/teslamate-org/teslamate).
