<div align="center">

<img src="web/public/favicon.svg" width="64" height="64" alt="TeslaMate-RS" />

# TeslaMate-RS

**Ultra-lean single-binary Rust rewrite of [TeslaMate](https://github.com/teslamate-org/teslamate)** — eliminates the Elixir BEAM VM, Phoenix LiveView, and external Grafana container while staying **100% bidirectionally compatible** with the official PostgreSQL schema (`public.schema_migrations`) and encrypted `private.tokens` (`AES.GCM.V1`).

**English** | [简体中文](README.zh-CN.md)

[![CI](https://github.com/elvin-li/teslamate-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/elvin-li/teslamate-rs/actions/workflows/ci.yml)
[![Release Containers & HA Add-on](https://github.com/elvin-li/teslamate-rs/actions/workflows/release-addon.yml/badge.svg)](https://github.com/elvin-li/teslamate-rs/actions/workflows/release-addon.yml)
[![Version](https://img.shields.io/badge/version-v0.7.3-blue)](https://github.com/elvin-li/teslamate-rs/releases/tag/v0.7.3)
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

## Official TeslaMate vs. TeslaMate-RS

Verified against a production PostgreSQL 17 database (`11.18M+` rows in `positions`, `4.4M+` rows in a 1-year window):

| Dimension | Official TeslaMate (Elixir + Grafana) | TeslaMate-RS (`v0.7.3`) |
| --- | --- | --- |
| **Runtime & Binary** | Elixir BEAM VM + Phoenix + external Grafana container | **`7.6 MB`** static/native Rust binary (`rustls`, zero OpenSSL, 2-worker Tokio runtime w/ `512 KiB` stack) |
| **Frontend Stack & Size** | Phoenix LiveView + standalone Grafana (`~300 MB+`) | Compile-time Brotli-11 embedded **Preact 10 + Bulma 1.0 + ECharts 6 + Leaflet 1.9** SPA (**`~420 KB`**, `430,254 bytes`, ECharts strictly lazy-loaded) |
| **Memory Footprint** | `~550–650 MB` RSS across containers | **`4.1 MB`** idle / **`11.0 MB`** under heavy 1y dashboard load (`vmmap` measured) |
| **Idle DB Connections** | Persistent BEAM/Grafana connection pools | **Scale-to-zero** PG pool (`min_connections = 0`, `idle_timeout = 60s` → **`0`** connections while sleeping) |
| **Disk Write IOPS** | Per-frame `positions` inserts | `PositionBatcher` **`UNNEST` micro-batches** (15 frames / 5s / state change / `SIGTERM` → **`85%+` fewer write txns**) |
| **1-Year Analytics Speed** | Grafana panel-by-panel SQL queries (`12,358 ms` on 1y Drive Details) | Built-in engine in `BEGIN TRANSACTION READ ONLY` + gzip cache (`124 ms` 1y `Drive Details`, `135 ms` `Drive Stats`, `136 ms` `Projected Range`, `286 ms` `Charge Level`, **`1.1 ms`** cached repeats) |
| **Schema & Token Symbiosis** | Upstream owner (`public.schema_migrations` + `Cloak.Ciphers.AES.GCM`) | **100% bidirectional**: runs `109` Ecto migrations directly (no `_sqlx_migrations`), decrypts `private.tokens` (`AES.GCM.V1`) with zero re-login |
| **UI Localization & Themes** | English-only Grafana UI | Bilingual **English / 简体中文**, **5 curated Light + Dark themes**, zero-overflow mobile layout (`390×844`) |

---

## Screenshots & Theme Gallery

Alongside the **Classic Blue (`default`)** Light & Dark theme shown in the hero preview above, TeslaMate-RS ships **4 redesigned curated palettes** in both Light and Dark modes (with automatic migration from older theme IDs):

<table>
  <tr>
    <td align="center" width="50%">
      <strong>Graphite Mono · Dark (简体中文)</strong><br /><br />
      <img src="docs/screenshots/overview-dark-graphite.webp" alt="Graphite Mono Dark Chinese Overview" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>Deep Ocean · Dark (English)</strong><br /><br />
      <img src="docs/screenshots/overview-dark-ocean.webp" alt="Deep Ocean Dark English Overview" width="100%" />
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <strong>Pine Forest · Dark (English)</strong><br /><br />
      <img src="docs/screenshots/overview-dark-forest.webp" alt="Pine Forest Dark English Overview" width="100%" />
    </td>
    <td align="center" width="50%">
      <strong>Warm Terracotta · Light (简体中文)</strong><br /><br />
      <img src="docs/screenshots/overview-light-sunset.webp" alt="Warm Terracotta Light Chinese Overview" width="100%" />
    </td>
  </tr>
</table>

<table>
  <tr>
    <td align="center" width="72%">
      <strong>Battery Health Analytics (180 ms server query)</strong><br /><br />
      <img src="docs/screenshots/battery-health.webp" alt="Battery Health Dashboard" width="100%" />
    </td>
    <td align="center" width="28%">
      <strong>Mobile Cockpit (390×844 · 0px overflow)</strong><br /><br />
      <img src="docs/screenshots/mobile-overview.webp" alt="Mobile Overview 390x844" width="100%" />
    </td>
  </tr>
</table>

---

## Key Features

### 1. Built-In Web Cockpit & All 24 Official Dashboards
- **No external Grafana required**: Parses and executes all **24 official TeslaMate Grafana JSON dashboards** plus a native **Monthly Report** directly against PostgreSQL using read-only transactions and columnar DataFrames, plus supports importing custom Grafana JSON dashboards under **Settings → Advanced**.
- **Two Navigation Modes**: Switch anytime between the high-efficiency **Collapsible Sidebar** (all 24 dashboards one click away) and the **Classic Top Navbar** layout.
- **Interactive Telemetry**: Live WebSocket (`ws/live`) vehicle card with centered 4-tire TPMS readout, range projection, synced **ECharts 6 + Leaflet Canvas** telemetry scrubber on Drive Details (`Period Aggregate` or `Single Drive`), and inline per-session cost/kWh editing on Charges.

<details>
<summary><strong>All 24 Built-In Official Dashboards + Monthly Report (Click to expand)</strong></summary>

| Group | Dashboards (`dashboards_builtin/`) | UID |
| --- | --- | --- |
| **Cockpit & Reports** | Monthly Report (built-in), Home (`internal/home.json`) | `monthly-report`, `be2m9kga7b8qoc` |
| **Live & Driving** | Overview (`overview.json`) | `kOuP_Fggz` |
| | Drives (`drives.json`) | `Y8upc6ZRk` |
| | Drive Stats (`drive-stats.json`) | `_7WkNSyWk` |
| | Trip (`trip.json`) | `FkUpJpQZk` |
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
| | Locations (`locations.json`) | `ZzhF-aRWz` |
| | Visited (`visited.json`) | `RG_DxSmgk` |
| **Fleet & System** | Mileage (`mileage.json`) | `NjtMTFggz` |
| | Statistics (`statistics.json`) | `1EZnXszMk` |
| | Updates (`updates.json`) | `IiC07mgWz` |
| | Drives - Dutch tax (`reports/dutch-tax.json`) | `lBIoQIggk` |
| | Database Information (`database-info.json`) | `jchmDbInfo` |

</details>

### 2. Zero Vampire Drain & Crash-Safe Telemetry
- **Pure-Function Anti-Wakeup State Machine (`tm-core`)**: During `TryingToSleep` (`suspended`), `Asleep`, and `Offline` windows, TeslaMate-RS never calls wake-inducing `vehicle_data` endpoints and respects sentry mode, preconditioning, unlocked doors, OTA updates, and user-configured sleep timers.
- **Restart Continuity**: Adopts open `drives` and `charging_processes` on restart, flushes buffered `positions` cleanly on `SIGINT` / `SIGTERM`, and reads SRTM `.hgt` elevation tiles via **8-byte `read_exact_at`** offsets (**0 bytes** heap resident).

### 3. Backups, FastCDC Encrypted Cloud Sync & History Merge
All backup and cleanup tools live together under **Settings → Advanced · Data & Cloud Backup**:
- **Content-Defined Incremental Cloud Backup**: FastCDC rolling-hash chunker (`SHA-256` deduplication + gzip + optional `AES-256-GCM` encryption via `ENCRYPTION_KEY`) uploads only changed chunks to **Google Cloud Storage**, **Google Drive**, **S3-Compatible** storage, or **WebDAV**.
- **Local PostgreSQL Backups**: On-demand `pg_dump` gzip snapshots with Gzip CRC verification and retention pruning (automatic scheduled backups default to **OFF**, `BACKUP_SCHEDULE_HOURS=0`).
- **History Merge & Orphan Cleanup**: Merge split adjacent drives or charging sessions (recomputing continuous energy curves via `close_drive`, `complete_charging_process`, and `recalculate_efficiency`), clean micro/empty drive fragments, or consolidate records across car IDs.

### 4. Home Assistant MQTT & Multi-Account Support
- **Full MQTT Contract Parity**: Publishes `teslamate/cars/{id}/...` topics with topic-level `FxHashMap` dirty checking, retained state sync, `command/logging` subscription control, and Home Assistant MQTT Auto-Discovery (`MQTT_HOME_ASSISTANT_DISCOVERY=true`).
- **Multi-Account & China/Global Ready**: Manage multiple Tesla accounts cleanly (`accounts` + encrypted `private.tokens`), switch between **English** and **简体中文**, use zero-API-key OpenStreetMap (`WGS-84`) tiles with optional **GCJ-02** coordinate toggle, and view realistic vehicle trim illustrations (including Model Y Juniper, Model Y L, Model 3 Highland, Model S/X, and Cybertruck).

---

## 30-Second Lossless Migration (Instant Rollback)

Because TeslaMate-RS shares the exact official Ecto schema (`public.schema_migrations`) and `Cloak.Ciphers.AES.GCM` (`AES.GCM.V1`) vault cipher, existing TeslaMate users do **not** need to log in again or migrate/convert their database:

1. **Stop** the official `teslamate` and `grafana` containers (keep your existing `database` container or PostgreSQL server running).
2. **Start `teslamate-rs`** using your exact existing `DATABASE_*` credentials and `ENCRYPTION_KEY` (e.g., via [deploy/docker-compose.external-db.yml](deploy/docker-compose.external-db.yml), the Home Assistant Add-on in `external` mode, or native binary).
3. **Open port `4000`**: Historical drives, charges, geofences, and Tesla OAuth tokens load immediately and telemetry continues uninterrupted.
4. **Rollback anytime**: Stop `teslamate-rs` and start the official container again — no incompatible migration tables (`_sqlx_migrations`) or schema changes are ever written.

---

## Deployment Options

PostgreSQL 15–17 with `contrib` extensions **`cube`** and **`earthdistance`** is required. Choose the setup that fits your environment:

### Option A: Home Assistant Add-on (`embedded` Low-RAM PG17 or `external` DB)
1. Click the **Add Repository** badge at the top or add `https://github.com/elvin-li/teslamate-rs` in **Settings → Add-ons → Add-on Store → Repositories**.
2. Install **TeslaMate-RS** and pick your mode:
   - **`database_mode: embedded`** *(default)*: Runs an isolated ultra-lean PostgreSQL 17 server (`shared_buffers=32MB`, `max_connections=20`, `jit=off`) inside `/data/pgdata` (included in HA snapshots) and auto-generates `/data/.encryption_key` and `/data/.pg_pass` if left blank.
   - **`database_mode: external`**: Skips starting embedded PostgreSQL (**0 MB** extra DB RAM) and connects directly to `core-postgres`, a NAS, or your existing TeslaMate database using your original `ENCRYPTION_KEY`.

See [teslamate-rs/DOCS.md](teslamate-rs/DOCS.md) for full add-on option descriptions.

### Option B: Ultra-Lean Docker Compose (Multi-Arch `amd64` / `arm64`)
```bash
cp .env.example .env
# Edit ENCRYPTION_KEY and POSTGRES_PASSWORD / DATABASE_PASS in .env
docker compose up -d

# Optional built-in Mosquitto MQTT broker:
docker compose --profile mqtt up -d
```
- Default [docker-compose.yml](docker-compose.yml) deploys tuned `postgres:17-alpine` (`mem_limit: 192m`, `shared_buffers=32MB`, `jit=off`) + `ghcr.io/elvin-li/teslamate-rs:latest` (`mem_limit: 64m`, `read_only: true`).
- Connecting to an existing host/NAS/official PostgreSQL server? Run:
  ```bash
  docker compose -f deploy/docker-compose.external-db.yml up -d
  ```

### Option C: One-Click PostgreSQL Setup Script (Linux / Raspberry Pi / Armbian / macOS)
Automates `postgresql` + `postgresql-contrib` installation, low-RAM tuning (`ultra-lean` for `<= 2 GB` RAM or `balanced` for `> 2 GB`), role/database creation, `cube` + `earthdistance` initialization, and `.env` generation:

```bash
chmod +x scripts/setup-postgres.sh
./scripts/setup-postgres.sh

# Non-interactive minimal setup for Raspberry Pi / Armbian:
./scripts/setup-postgres.sh --profile ultra-lean --non-interactive

# Existing PostgreSQL host (skip package installation, only configure DB & tune):
./scripts/setup-postgres.sh --skip-install --non-interactive
```

Standalone config and SQL templates: [deploy/postgres-lowmem.conf](deploy/postgres-lowmem.conf), [deploy/init-teslamate-db.sql](deploy/init-teslamate-db.sql), and [.env.example](.env.example).

> **Note on `SUPERUSER`**: Upstream migration `20240929084639_recreate_geo_extensions.sql` runs `DROP EXTENSION IF EXISTS cube CASCADE; CREATE EXTENSION earthdistance`, and `earthdistance` is non-trusted in PostgreSQL 17. After the initial migration completes, you may revoke `SUPERUSER` (`sudo -u postgres psql -c "ALTER ROLE teslamate NOSUPERUSER;"`).

### Option D: Native Source Build (macOS `launchd` / Linux `systemd`)
```bash
cd web && npm ci && npm run build && cd ..
cargo build --release --bin teslamate-rs

# macOS Apple Silicon background launch wrapper:
./deploy/run-macos.sh
```
Service templates are included in [deploy/com.teslamate.rs.plist](deploy/com.teslamate.rs.plist) (macOS) and [deploy/teslamate-rs.service](deploy/teslamate-rs.service) (Linux `systemd` with `MemoryMax=64M`).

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
| | `TZ` | `UTC` | Timezone (`Asia/Shanghai` recommended in Docker/HA examples) |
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

## Architecture & Workspace Layout

```mermaid
flowchart LR
  Tesla["Tesla Owner API / Streaming WS"] --> API["tm-crypto-api<br/>(Vault AES-GCM &amp; OAuth)"]
  API --> Core["tm-core<br/>(Pure-Function State Machine)"]
  Core --> DB["tm-db<br/>(Scale-to-Zero PG Pool, Batcher, Analytics)"]
  Core --> IO["tm-io<br/>(MQTT, SRTM 8B Reader, Geocoder)"]
  DB --> PG["PostgreSQL 15-17<br/>(Ecto Schema Compatible)"]
  IO --> Broker["MQTT Broker / Home Assistant"]
  Bin["tm-bin<br/>(2-Worker Tokio, Axum WS, Brotli SPA, Cloud Backup)"] --> Core
  Bin --> DB
  Bin --> IO
```

| Crate | Responsibility | Key Modules |
| --- | --- | --- |
| [`crates/tm-db`](crates/tm-db) | Official Ecto migration runner (`109` `.sql` files in `migrations_ecto/`), `min_connections=0` pool, `UNNEST` batcher, `close_drive`, Grafana SQL engine & columnar analytics | `migrate.rs`, `pool.rs`, `batcher.rs`, `grafana_engine.rs`, `maintenance.rs` |
| [`crates/tm-crypto-api`](crates/tm-crypto-api) | `Cloak.Ciphers.AES.GCM` (`AES.GCM.V1`) encryption/decryption, multi-account OAuth token refresh, Tesla Owner API & Streaming WS | `vault.rs`, `oauth.rs`, `owner_api.rs`, `streaming.rs` |
| [`crates/tm-core`](crates/tm-core) | Pure-function anti-wakeup vehicle state machine, unit conversions, live telemetry summary derivation | `machine.rs`, `summary.rs`, `units.rs`, `types.rs` |
| [`crates/tm-io`](crates/tm-io) | `rumqttc` MQTT publisher with `FxHashMap` dirty checking, HA Discovery, zero-heap 8-byte SRTM elevation reader, OSM geocoder, geofence matcher, CSV importer | `mqtt.rs`, `home_assistant.rs`, `srtm.rs`, `geocoder.rs`, `geofence.rs`, `importer.rs` |
| [`crates/tm-bin`](crates/tm-bin) | Bounded 2-worker Tokio entrypoint, Axum REST/WS server, compile-time Brotli-11 asset server, local `pg_dump` & FastCDC incremental cloud backup | `main.rs`, `web.rs`, `assets.rs`, `grafana_store.rs`, `backup.rs`, `cloud_backup.rs`, `config.rs` |

### Tracking Upstream TeslaMate
Baseline upstream commit metadata is tracked in [UPSTREAM_COMMIT](UPSTREAM_COMMIT) (`v4.5.0`, plus upstream Rust PR references `pr-5881-sqlx` & `pr-5955-mqtt`). Use `./scripts/sync_upstream_check.sh` and [UPSTREAM_UPGRADE_GUIDE.md](UPSTREAM_UPGRADE_GUIDE.md) to diff upstream migrations, vehicle thresholds, MQTT topics, and dashboard SQL.

---

## License

Licensed under **AGPL-3.0-or-later** ([LICENSE](LICENSE)), aligned with upstream [teslamate-org/teslamate](https://github.com/teslamate-org/teslamate).
