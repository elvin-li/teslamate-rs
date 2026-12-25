<div align="center">

<img src="web/public/favicon.svg" width="64" height="64" alt="TeslaMate-RS" />

# TeslaMate-RS

**Ultra-lean single-binary Rust drop-in replacement for [TeslaMate](https://github.com/teslamate-org/teslamate)** — eliminates the Elixir BEAM VM, Phoenix LiveView, and external Grafana container (**`4.1 MB` idle RAM**, **`~7.8–10 MB` binary**) while staying **100% bidirectionally compatible** with the official PostgreSQL schema (`public.schema_migrations`) and encrypted `private.tokens` (`AES.GCM.V1`).

**English** | [简体中文](README.zh-CN.md)

[Why TeslaMate-RS](#why-teslamate-rs) · [Performance](#why-its-so-fast) · [Screenshots](#screenshots--theme-gallery) · [Features](#key-features) · [30s Migration](#30-second-lossless-migration-instant-rollback) · [Install](#deployment-options) · [API & Env](#key-http-api-endpoints) · [FAQ](#faq) · [Security](#security--zero-trust-verification) · [Architecture](#architecture--working-principle)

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

## Official TeslaMate vs. TeslaMate-RS (`v0.9.6`)

Verified against a production PostgreSQL database (`11.27M+` rows in `positions`, `4.4M+` rows in a 1-year window):

| Dimension | Official TeslaMate (Elixir + Grafana) | TeslaMate-RS (`v0.9.6`) |
| --- | --- | --- |
| **Runtime & Binary** | Elixir BEAM VM + Phoenix + external Grafana container | **`~7.8 MB`** macOS / **`~8.4–10.0 MiB`** static Linux binary (`rustls`, zero OpenSSL, 2-worker Tokio w/ `512 KiB` stack) |
| **Frontend Stack & Size** | Phoenix LiveView + standalone Grafana (`~300 MB+`) | Compile-time Brotli-11 embedded **Preact 10 + Bulma 1.0 (PurgeCSS) + ECharts 6 + Leaflet 1.9** SPA (**`452.9 KiB`**, `463,787 bytes`, lazy-loaded ECharts 6 + code-split Leaflet 1.9) |
| **Memory Footprint** | `~550–650 MB` RSS across containers | **`4.1 MB`** idle / **`11.0 MB`** under heavy 1y dashboard load (`vmmap` measured) |
| **Idle DB Connections** | Persistent BEAM/Grafana connection pools | **Scale-to-zero** PG pool (`min_connections = 0`, `idle_timeout = 60s` → **`0`** active connections while sleeping) |
| **Disk Write IOPS** | Per-frame `positions` inserts | `PositionBatcher` **`UNNEST` micro-batches** (15 frames / 5s / state change / `SIGTERM` → **`85%+` fewer write txns**) |
| **1-Year Analytics Speed** | Grafana panel-by-panel SQL (`12,358 ms` on 1y Drive Details) | Built-in `BEGIN TRANSACTION READ ONLY` + `ETag`/gzip engine (`124 ms` 1y `Drive Details`, `135 ms` `Drive Stats`, `136 ms` `Projected Range`, **`1.1 ms`** cached) |
| **PostgreSQL & Schema** | PG 15–17 (`public.schema_migrations` + `AES.GCM.V1`) | **PG 15–19** (`109` Ecto migrations directly, zero `_sqlx_migrations`, `14` additive `tm_*` tables only: `7` in `public` + `7` in `private`; zero re-login) |
| **UI, Themes & Tariffs** | English-only Grafana UI, flat geofence pricing | **English / 简体中文**, **6 Light + Dark themes**, **3 density modes** (`Compact` / `Comfortable` / `Large Text`), **TOU tariffs**, **live MQTT/HA status**, **GPX/CSV export**, **toggleable Feature Modules** (24h Timeline, Journeys, Year in Review, PNG Share Cards, Re-park Collapsing, Read-Only MCP, Pure-Rust Web Push, Multi-Device Tokens) |

### Why It's So Fast

| **`~100×`** Faster 1-Year Analytics | **`~130×+`** Lower Idle RAM | **`85%+`** Fewer Disk Writes | **`0`** Idle DB Connections |
| :---: | :---: | :---: | :---: |
| **`124 ms`** cold (`1.1 ms` cached)<br />vs. `12,358 ms` (`4.4M+` pts) | **`4.1 MB`** idle · **`11.0 MB`** heavy 1y load<br />vs. `~550–650 MB` BEAM + Grafana | `PositionBatcher` **`UNNEST`** micro-batches<br />(15 frames / 5s / state change / `SIGTERM`) | `min_connections = 0`, `idle_timeout = 60s`<br />+ **`0 B`** SRTM heap (`8B` disk seeks) |

```text
1-Year Drive Details Query Latency (4.4M+ position rows)
  Official TeslaMate + Grafana  ████████████████████  12,358 ms
  TeslaMate-RS (cold query)     ▏                       124 ms  (~100x faster; Drive Stats 135 ms, Projected Range 136 ms)
  TeslaMate-RS (ETag cache hit) ▏                       1.1 ms  (304 Not Modified)

Application Resident Memory (excluding PostgreSQL)
  Official BEAM + Grafana       ████████████████████   ~600 MB  (~550-650 MB)
  TeslaMate-RS (1y heavy load)  ▍                      11.0 MB  (~50-60x smaller)
  TeslaMate-RS (idle)           ▏                       4.1 MB  (~130x+ smaller)

Frontend Payload (compressed)
  Grafana + Phoenix Assets      ████████████████████  ~300 MB+
  TeslaMate-RS Brotli-11 SPA    ▏                     452.9 KiB  (lazy-loaded ECharts 6 + code-split Leaflet 1.9 Canvas)
```

Why there is no magic — just less overhead on every path:
- **Zero IPC & Serialization Hops**: Queries run in-process inside `BEGIN TRANSACTION READ ONLY` with server-side downsampling and single-sort moving quantiles instead of passing JSON across Phoenix → HTTP → Grafana → Browser.
- **Zero-Copy Streaming & Caching**: Monotonic `ETag` + `304 Not Modified` + in-place `GrafanaStore` singleflight caching serve repeated dashboard opens in **`1.1 ms`**, while the `452.9 KiB` Brotli-11 frontend code-splits Leaflet CSS/JS and skips parsing heavy ECharts and Leaflet bundles until a chart or map enters the viewport.
- **Batched Writes (`85%+` Fewer TXNs)**: `PositionBatcher` merges high-frequency frames into single `UNNEST` array inserts instead of one PostgreSQL transaction per second, preserving SD cards and SSD endurance.
- **Scale-to-Zero & Bounded Runtime**: A fixed 2-worker Tokio runtime (`512 KiB` stack) and `rustls` (zero OpenSSL) let `min_connections = 0` drop database connections to `0` whenever the car sleeps.
- **Zero-Heap SRTM Elevation**: `8-byte` `read_exact_at` file offsets read cached `.hgt` elevation tiles directly from disk without loading multi-megabyte terrain grids into RAM.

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
- **Zero External Grafana Required**: Executes all **25 official TeslaMate Grafana JSON dashboards** (including **Tire Pressure**, `teslamate-tire-pressure`) plus a native **Monthly Report** directly against PostgreSQL inside read-only transactions, and supports importing custom Grafana dashboards by pasting raw JSON under **Settings → Advanced**.
- **Two Navigation Modes & 3 Density Scales**: Switch between the **Collapsible Sidebar** (**23** analytical/system dashboards in the sidebar plus **2** internal/report views — **25** official dashboards one click away) and **Classic Top Navbar**, and choose **Compact**, **Comfortable**, or **Large Text** readability.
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

Because TeslaMate-RS shares the exact official Ecto schema (`public.schema_migrations`) and `Cloak.Ciphers.AES.GCM` (`AES.GCM.V1`) cipher — using only 14 additive `tm_`-prefixed helper tables (`7` in `public`: `tm_manual_charge_costs`, `tm_geofence_tariffs`, `tm_feature_prefs`, `tm_journeys`, `tm_journey_drives`, `tm_place_overrides`, `tm_weather_cache`; `7` in `private`: `tm_accounts`, `tm_car_accounts`, `tm_device_tokens`, `tm_pairing_codes`, `tm_web_push_vapid`, `tm_web_push_subs`, `tm_web_push_log`) without altering any official table — existing TeslaMate users do **not** need to log in again or convert their database:

1. **Stop** the official `teslamate` and `grafana` containers (keep your existing PostgreSQL server/container running).
2. **Start `teslamate-rs`** using your existing `DATABASE_*` credentials and exact `ENCRYPTION_KEY` (e.g., via [deploy/docker-compose.external-db.yml](deploy/docker-compose.external-db.yml), the Home Assistant Add-on in `external` mode, or native binary).
3. **Open port `4000`**: Historical drives, charges, geofences, and Tesla OAuth tokens load immediately and logging continues seamlessly.
4. **Rollback anytime**: Stop `teslamate-rs` and start official TeslaMate again — no incompatible migration tables (`_sqlx_migrations`) or schema changes are ever written.

---

## Deployment Options

PostgreSQL **15–19** with `contrib` extensions **`cube`** and **`earthdistance`** is required. Pick the option that fits your setup:

### Option A: One-Line Docker & Cloud VPS Installer (`Linux` / `VPS` / `NAS`)
```bash
# Quick local/LAN install (auto-detects TZ, generates random secrets, starts low-RAM PG17 stack):
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh

# Blank cloud VPS (installs Docker Engine, Caddy auto-HTTPS for your domain, Basic Auth & Watchtower):
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- \
  --install-docker --dir /opt/teslamate-rs --domain teslamate.example.com --email you@example.com --with-watchtower

# Zero-open-port Cloudflare Tunnel (or add --quick-tunnel for instant zero-domain preview):
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- \
  --install-docker --cf-token "YOUR_CLOUDFLARE_TUNNEL_TOKEN"

# Upgrade an existing install in place (preserves .env, overlays, and volumes):
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install.sh | sh -s -- --upgrade
```
Also supports `--dir <path>` (default `./teslamate-rs`; pass `--dir .` if running inside a cloned repo), `--port <port>`, `--version <tag>` (`0.8.1` or `v0.8.1`), `--tz <zone>`, `--bind <addr>`, `--with-mqtt`, `--external-db` (`--db-host`), `--email <email>`, `--with-auth`, `--auth-user <user>`, `--auth-password <pass>`, `--no-auth`, `--status`, `--logs`, `--uninstall` (`--purge`), and `--no-start` (note: `cloudflare/cloudflared` tunnel containers require `amd64`/`arm64`).

> Launching a fresh VM on Hetzner, DigitalOcean, Vultr, Lightsail, or Oracle Cloud? See the **[Cloud & VPS Deployment Guide](docs/CLOUD_DEPLOY.md)** and zero-touch [deploy/cloud-init.yaml](deploy/cloud-init.yaml).

### Option B: Home Assistant Add-on (`embedded` Low-RAM PG17 or `external` DB)
1. Click the **Add Repository** badge at the top or add `https://github.com/elvin-li/teslamate-rs` in **Settings → Add-ons → Add-on Store → Repositories**.
2. Install **TeslaMate-RS** and pick your mode:
   - **`database_mode: embedded`** *(default)*: Runs an isolated ultra-lean PostgreSQL 17 daemon (`shared_buffers=32MB`, `max_connections=20`, `jit=off`) inside `/data/pgdata` (included in HA backups) and auto-generates `/data/.encryption_key` and `/data/.pg_pass` if left blank.
   - **`database_mode: external`**: Skips starting embedded PostgreSQL (**0 MB** extra DB RAM) and connects directly to `core-postgres`, a NAS, or your existing TeslaMate PostgreSQL 15–19 server using your original `ENCRYPTION_KEY`.

See [teslamate-rs/DOCS.md](teslamate-rs/DOCS.md) for every add-on option.

### Option C: Docker Compose (Multi-Arch `amd64` / `arm64` / `armv7`)
```bash
cp .env.example .env
# Edit ENCRYPTION_KEY, POSTGRES_PASSWORD / DATABASE_PASS, and TZ (defaults to UTC)
docker compose up -d

# Optional built-in Mosquitto MQTT broker (set DISABLE_MQTT=false in .env first; binds 127.0.0.1:1883 by default):
docker compose --profile mqtt up -d
```
- Default [docker-compose.yml](docker-compose.yml) deploys tuned `postgres:17-alpine` (`mem_limit: 192m`, `shared_buffers=32MB`, `jit=off`) + `ghcr.io/elvin-li/teslamate-rs:latest` (`mem_limit: 64m`, `read_only: true`, `./backups`, `./import`, and `./srtm` mounted with built-in `/health/ready` check).
- Composable cloud overlays under `deploy/`: [Caddy auto-HTTPS](deploy/docker-compose.caddy.yml) ([`Caddyfile.example`](deploy/Caddyfile.example)), [Cloudflare Tunnel](deploy/docker-compose.cf-tunnel.yml), [Cloudflare Quick Tunnel](deploy/docker-compose.quick-tunnel.yml), and [Watchtower app auto-update](deploy/docker-compose.watchtower.yml) (set `HTTP_BIND_ADDR=127.0.0.1` in `.env`; note `cloudflare/cloudflared` images require `amd64`/`arm64`).
- Connecting to an existing PostgreSQL server or official TeslaMate DB? Run:
  ```bash
  docker compose --env-file .env -f deploy/docker-compose.external-db.yml up -d
  ```

### Option D: Prebuilt Binaries (`Linux` / `macOS` / `Windows`) & PostgreSQL Setup Script
Install or upgrade the verified native binary on **Linux (`amd64` / `arm64` / `armv7`)** or **macOS (`arm64` Apple Silicon / `amd64` Intel)** (SHA-256 checked against [GitHub Releases](https://github.com/elvin-li/teslamate-rs/releases/latest); standalone `.exe` for Windows is also attached on Releases):
```bash
# Linux (with systemd unit & /etc/teslamate/teslamate.env):
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install-binary.sh | sh -s -- --with-systemd

# macOS Apple Silicon (/opt/homebrew/bin) — for Intel Macs, use --bin-dir /usr/local/bin:
curl -fsSL https://raw.githubusercontent.com/elvin-li/teslamate-rs/main/scripts/install-binary.sh | sh -s -- --bin-dir /opt/homebrew/bin
```

| Distribution Channel | Target / Arch | Format | Notes |
| --- | --- | --- | --- |
| **GHCR Docker Package** | `linux/amd64`, `linux/arm64`, `linux/arm/v7` | Multi-arch OCI container | Works on Linux, macOS (Docker Desktop / OrbStack), Windows WSL2; `cloudflare/cloudflared` overlay requires `amd64`/`arm64`; HA Add-on (`amd64`, `aarch64`) |
| **Linux Native (static musl)** | `linux-amd64`, `linux-arm64`, `linux-armv7` | Standalone binary + `.sha256` | Zero libc dependency (VPS, NAS, Raspberry Pi 2/3/4/5/Zero 2 W; `armv7` added in `v0.8.1+`) |
| **macOS Native** | `darwin-arm64`, `darwin-amd64` | Standalone binary + `.sha256` | Apple Silicon & Intel (`v0.8.1+`; clear quarantine via `xattr -d com.apple.quarantine teslamate-rs-*` if browser-downloaded) |
| **Windows Native** | `windows-amd64.exe` | Standalone `.exe` + `.sha256` | 64-bit Windows (`v0.8.1+`; connect to native PostgreSQL 15–19 or Docker) |

Need a tuned PostgreSQL instance on Linux, Raspberry Pi, Armbian, or macOS? Use the automated setup script:
```bash
chmod +x scripts/setup-postgres.sh
./scripts/setup-postgres.sh

# Non-interactive minimal setup for Raspberry Pi / Armbian:
./scripts/setup-postgres.sh --profile ultra-lean --non-interactive

# Existing / shared PostgreSQL host (e.g. alongside Immich/Nextcloud: create role/DB without global tuning):
./scripts/setup-postgres.sh --skip-install --no-tune --non-interactive

# Optionally drop SUPERUSER after initial Ecto migration completes (>= 109 migrations):
./scripts/setup-postgres.sh --revoke-superuser --user teslamate --db teslamate
```
Standalone config and SQL templates: [deploy/postgres-lowmem.conf](deploy/postgres-lowmem.conf), [deploy/init-teslamate-db.sql](deploy/init-teslamate-db.sql), and [.env.example](.env.example).

#### Standalone PostgreSQL 18 / 19 (Dedicated or Shared)
Bundled Docker Compose and the Home Assistant Add-on default to **`PostgreSQL 17`** for zero-setup portability (and to match the container's bundled `pg_dump 17`). When deploying **separately / natively** on bare metal, a VPS, macOS, or a NAS, **PostgreSQL 18 or 19** runs smoothly with zero container overlay overhead, shared OS page cache, optional Unix domain sockets (`DATABASE_SOCKET_DIR`), matching `pg_dump 19`, and modern PG 18/19 I/O and vacuum improvements:

- **macOS (Homebrew)**: install & initialize PG 19 cleanly in one command (`--skip-install` also auto-detects installed PG `19 / 18 / 17`):
  ```bash
  ./scripts/setup-postgres.sh --pg-version 19
  ```
- **Debian / Ubuntu (PGDG repo)**: install `postgresql-19 postgresql-contrib-19` from the official PostgreSQL APT repo (`apt.postgresql.org`), then initialize the DB & `.env` (add `--no-tune` when **sharing** one PG 19 server with Immich, Nextcloud, or other apps):
  ```bash
  ./scripts/setup-postgres.sh --skip-install --no-tune --non-interactive
  ```
- **Docker pointing at external PG 19**: run `scripts/install.sh --external-db --db-host <host>` against host PG 19 or an external `postgres:19-alpine` container.

> **PG 18/19 Notes**: (1) Never point a new PG 19 binary at an existing PG 17 data directory — migrate major versions with `pg_dump` / restore or `pg_upgrade`. (2) When Docker `teslamate-rs` (which bundles `pg_dump 17`) connects to an external PG 18/19 server, take backups using host `pg_dump 18/19` or run the native binary with `PG_DUMP_BIN`.

#### Helper Scripts Reference

| Script | Purpose |
| --- | --- |
| [`scripts/install.sh`](scripts/install.sh) | One-line Docker & Cloud VPS installer (`--dir`, `--install-docker`, `--domain`, `--email`, `--cf-token`, `--quick-tunnel`, `--with-watchtower`, `--upgrade`, `--external-db`, `--db-host`, `--with-mqtt`, `--with-auth`, `--auth-user`, `--auth-password`, `--no-auth`, `--no-start`, `--status`, `--logs`, `--uninstall`) |
| [`scripts/install-binary.sh`](scripts/install-binary.sh) | Downloads verified prebuilt binary for **Linux & macOS** (`amd64`/`arm64`/`armv7`) + optional `systemd` setup & restart |
| [`scripts/setup-postgres.sh`](scripts/setup-postgres.sh) | Installs PostgreSQL 15–19 + `contrib`, tunes low-RAM hosts (`--no-tune` for shared DBs), creates DB & `.env`, `--revoke-superuser` |
| [`scripts/backup.sh`](scripts/backup.sh) | Portable hot-backup (`pg_dump` + `gzip -t` verify + `--keep` retention pruning for Docker or native PG) |
| [`scripts/doctor.sh`](scripts/doctor.sh) | Read-only diagnostic checker (`.env`, `/health/ready`, `/api/bootstrap`, MQTT, PG extensions & migrations, `pg_dump` version, writable dirs) |
| [`scripts/audit-outbound.py`](scripts/audit-outbound.py) | CI allowlist verifier scanning every URL literal in `crates/` and `web/` plus zero inline `<script>` enforcement |
| [`scripts/generate-sbom.py`](scripts/generate-sbom.py) | Generates a CycloneDX 1.5 JSON SBOM from `Cargo.lock` and `web/package-lock.json` (Python stdlib only) |
| [`scripts/sync_upstream_check.sh`](scripts/sync_upstream_check.sh) | Compares migrations, thresholds, and dashboards against upstream [teslamate-org/teslamate](https://github.com/teslamate-org/teslamate) |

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
| | `DATABASE_POOL_SIZE` | `6` | Max pool connections (Docker Compose / `.env.example` override to `3`; idle pool scales down to `0`) |
| | `DATABASE_TIMEOUT` | `60000` | Query timeout in milliseconds |
| | `DATABASE_SSL` | `false` | TLS mode (`false`, `noverify`, or `true` requiring `DATABASE_SSL_CA_CERT_FILE`) |
| | `DATABASE_SSL_CA_CERT_FILE` | *unset* | Custom CA certificate path (required when `DATABASE_SSL=true`) |
| **Crypto & HTTP** | `ENCRYPTION_KEY` | *unset* | Key for `AES.GCM.V1` tokens & encrypted cloud backups (must match official DB when migrating) |
| | `PORT` | `4000` | HTTP/WebSocket listening port |
| | `HTTP_BINDING_ADDRESS` | `0.0.0.0` | HTTP server bind address |
| | `HTTP_UNIX_SOCKET` | *unset* | Optional Unix domain socket path for local reverse proxies |
| | `TRUST_PROXY_HEADERS` | `false` | Trust proxy-appended `X-Forwarded-*` / `X-Real-IP` headers (auto-enabled for CSRF when `HTTP_UNIX_SOCKET` is set, and enabled by default in the Home Assistant Add-on) |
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
  Yes. Stop the official container, start TeslaMate-RS against the same database and `ENCRYPTION_KEY`, and verify everything works. If you ever switch back, official TeslaMate reads `public.*` tables untouched (`tm_*` helper tables do not interfere).
- **How do I obtain a Tesla OAuth refresh token safely?**
  Generate your access/refresh token pair locally with an offline open-source tool such as [Tesla Auth](https://github.com/adriankumpf/tesla_auth) and paste it into **Settings → Accounts**. Never enter your Tesla credentials on untrusted websites.
- **Does it work with both Global and China Tesla accounts?**
  Yes. Account JWTs are auto-inspected to route between global (`owner-api.teslamotors.com`) and China (`owner-api.vn.cloud.tesla.cn`) endpoints automatically, and multiple accounts can run concurrently.
- **Do maps require an API key?**
  No. Built-in Leaflet 1.9 maps work out of the box with standard `WGS-84` OpenStreetMap tiles, with an optional `GCJ-02` coordinate toggle available in Settings.
- **Why was elevation flat or missing on a drive?**
  TeslaMate-RS decodes both `Text` and `Binary` streaming frames and falls back to local SRTM `.hgt` tiles (`SRTM_CACHE_DIR=/srtm`). Make sure `./srtm:/srtm` is mounted in Docker Compose (included by default now).
- **Why does the UI show a yellow "MQTT Disconnected" badge?**
  If you do not run an MQTT broker, set `DISABLE_MQTT=true` in `.env` and restart (enabled automatically by `install.sh` unless `--with-mqtt` is passed).
- **Can I share PostgreSQL 15–19 with other apps or drop `SUPERUSER`?**
  Yes — pass `--no-tune` to `setup-postgres.sh` on shared DB hosts, and run `./scripts/setup-postgres.sh --revoke-superuser` after first boot (`109` migrations). Note: if Docker (`pg_dump` v17) connects to external PG 18/19, run `pg_dump` on the DB host or use a native binary with `PG_DUMP_BIN`.

> Read the **[Full FAQ, Reverse Proxy (Nginx/Caddy/Traefik), Backup/Restore & Troubleshooting Guide](docs/FAQ.md)** ([简体中文](docs/FAQ.zh-CN.md)).

---

## Security & Zero-Trust Verification

**Don't trust, verify.** TeslaMate-RS contains zero telemetry, zero analytics, zero author-operated servers, and zero external CDN scripts. Every response carries a strict `script-src 'self'` / `connect-src 'self'` Content-Security-Policy (no inline scripts, no `eval`), CI enforces an automated outbound-URL allowlist and `cargo audit`, and official builds carry GitHub **SLSA Build Provenance** attestations.

```bash
# 1. Verify container image was built directly from this repo on GitHub Runners
gh attestation verify oci://ghcr.io/elvin-li/teslamate-rs:latest --owner elvin-li

# 2. Audit every outbound URL literal & verify zero inline scripts locally
python3 scripts/audit-outbound.py

# 3. Try read-only mode first with ZERO Tesla OAuth token required
DISABLE_TESLA_API=true
```

See **[SECURITY.md](SECURITY.md)** for the complete outbound domain inventory, CycloneDX 1.5 SBOM verification, credential/hardening architecture (`AES.GCM.V1`, `SHA-256` scoped tokens, default-OFF MCP/Web Push, `read_only: true` + `cap_drop: ALL`), and private vulnerability reporting.

---

## Architecture & Working Principle

### 1. Runtime Architecture & Fast Read/Write Dataflow

<img src="docs/architecture.svg" alt="TeslaMate-RS Architecture Overview" width="100%" />

### 2. Database Deployment Topology (Bundled PG 17 vs. Standalone / Shared PG 19)

```mermaid
flowchart TB
  subgraph M1["Mode 1: All-in-One (Docker / HA Add-on)"]
    A1["teslamate-rs container<br/>mem_limit: 64m · read_only: true"] -->|"Docker bridge network"| D1["Bundled PostgreSQL 17-alpine<br/>32 MB buffers · jit=off · pg_dump 17"]
  end

  subgraph M2["Mode 2: Standalone PG 18 / 19 (Peak Speed)"]
    A2["teslamate-rs native binary<br/>systemd / launchd (~4.1-11 MB RAM)"] -->|"Local TCP or Unix Domain Socket<br/>Zero container overlay"| D2["Dedicated Host PostgreSQL 18 / 19<br/>PG 19 I/O and storage gains · matching pg_dump 19"]
  end

  subgraph M3["Mode 3: Shared Single PG 19 (Multi-App)"]
    A3["teslamate-rs<br/>(--no-tune + --revoke-superuser)"] --> D3["Single Shared PostgreSQL 19 Instance<br/>db: teslamate · db: immich · db: app_db"]
    B3["Immich / VectorChord"] --> D3
    C3["Nextcloud / Other Apps"] --> D3
  end
```

| Deployment Topology | PostgreSQL Version | Best For | Key Advantage | Setup / Backup Command |
| --- | --- | --- | --- | --- |
| **All-in-One (Docker / HA Add-on)** | Bundled PG 17 | Raspberry Pi, Home Assistant, quick VPS deploy | Zero manual DB setup; isolated `/data/pgdata` or volume | `install.sh` or HA Add-on `embedded` |
| **Standalone Host PG 18 / 19** | Host PG 18 or 19 | Enthusiasts wanting max I/O speed & minimal overhead | No Docker FS overlay, Unix socket support, native `pg_dump 19` | `setup-postgres.sh --pg-version 19` + `install-binary.sh` |
| **Shared Multi-App PG 19** | Shared Host PG 19 | Home servers already running Immich, Nextcloud, etc. | One DB engine shares OS page cache & saves container RAM | `setup-postgres.sh --skip-install --no-tune` + `--revoke-superuser` |

### 3. Rust Workspace Crates & Modules

| Crate | Responsibility | Key Modules |
| --- | --- | --- |
| [`crates/tm-db`](crates/tm-db) | Official Ecto migration runner (`109` `.sql` files in `migrations_ecto/`), `min_connections=0` pool, `UNNEST` batcher, `close_drive`, Grafana SQL engine & rewrites, TOU tariffs, feature flags/journeys/weather/token storage & columnar analytics | `migrate.rs`, `pool.rs`, `batcher.rs`, `grafana_engine.rs`, `grafana_rewrites.rs`, `grafana_security.rs`, `tariffs.rs`, `extensions.rs`, `analytics.rs`, `maintenance.rs` |
| [`crates/tm-crypto-api`](crates/tm-crypto-api) | `Cloak.Ciphers.AES.GCM` (`AES.GCM.V1`) encryption/decryption, multi-account OAuth token refresh, Tesla Owner API & Streaming WS (Text + Binary JSON) | `vault.rs`, `oauth.rs`, `owner_api.rs`, `streaming.rs` |
| [`crates/tm-core`](crates/tm-core) | Pure-function anti-wakeup vehicle state machine, unit conversions, live telemetry summary derivation | `machine.rs`, `summary.rs`, `units.rs`, `types.rs` |
| [`crates/tm-io`](crates/tm-io) | `rumqttc` MQTT publisher with `FxHashMap` dirty checking + live `MqttStatus`, HA Discovery, zero-heap 8-byte SRTM elevation reader, OSM geocoder, geofence matcher, CSV importer | `mqtt.rs`, `home_assistant.rs`, `srtm.rs`, `geocoder.rs`, `geofence.rs`, `importer.rs` |
| [`crates/tm-bin`](crates/tm-bin) | Bounded 2-worker Tokio entrypoint, vehicle supervisor actors, Axum REST/WS/GPX/CSV server, Basic Auth & scoped device tokens, read-only MCP, pure-Rust Web Push (`ring 0.17`), weather cache, Brotli-11 asset server, local `pg_dump` & FastCDC cloud backup | `main.rs`, `actor.rs`, `web.rs`, `web_middleware.rs`, `web_storage.rs`, `mcp.rs`, `web_push.rs`, `device_auth.rs`, `weather.rs`, `assets.rs`, `grafana_store.rs`, `backup.rs`, `cloud_backup.rs`, `config.rs` |

### Tracking Upstream TeslaMate
Baseline upstream commit metadata is tracked in [UPSTREAM_COMMIT](UPSTREAM_COMMIT) (`v4.6.0`, including upstream PR fixes `#6126` / `#6106` / `#6100` / `#5928` / `#5742`). Use `./scripts/sync_upstream_check.sh` and [UPSTREAM_UPGRADE_GUIDE.md](UPSTREAM_UPGRADE_GUIDE.md) to diff upstream migrations, vehicle thresholds, MQTT topics, and dashboard SQL.

---

## Troubleshooting & Support

- Run the read-only health & configuration checker anytime (redacts all secrets):
  ```bash
  ./scripts/doctor.sh --dir ./teslamate-rs
  ```
- Consult the [Full FAQ & Troubleshooting Guide](docs/FAQ.md) for reverse proxy templates, manual `.sql.gz` restore commands, and common error fixes.
- Opening an issue on [GitHub Issues](https://github.com/elvin-li/teslamate-rs/issues)? Include `doctor.sh` output and container logs, and **never** attach `.env`, `ENCRYPTION_KEY`, or Tesla OAuth tokens.

---

## License

Licensed under **AGPL-3.0-or-later** ([LICENSE](LICENSE)), aligned with upstream [teslamate-org/teslamate](https://github.com/teslamate-org/teslamate).
