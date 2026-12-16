# TeslaMate-RS

**Ultra-lean single-binary Rust migration of [TeslaMate](https://github.com/teslamate-org/teslamate)** — replaces the Elixir BEAM VM, Phoenix LiveView, and external Grafana container while maintaining **100% bidirectional compatibility** with the official PostgreSQL schema (`public.schema_migrations`) and encrypted `private.tokens` (`Cloak.Ciphers.AES.GCM` / `AES.GCM.V1`).

[![Home Assistant Add-on Repository](https://my.home-assistant.io/badges/supervisor_add_addon_repository.svg)](https://my.home-assistant.io/redirect/supervisor_add_addon_repository/?repository_url=https%3A%2F%2Fgithub.com%2Felvin-li%2Fteslamate-rs)

---

## Highlights & Measured Benchmarks

Verified on a production PostgreSQL 17 database (`11.18M+` rows in `positions`):

- **Single Binary (`~9.6 MB`)**: Compile-time Brotli-11 embedded **Preact + Bulma 1.0 + ECharts + uPlot + Leaflet Canvas** Web UI (**`609 KB`** compressed across 12 `.br` chunks) with **zero external Grafana container**, zero OpenSSL (`rustls`), and a 2-worker Tokio runtime.
- **Minimal Memory Footprint**: **`9.1 MB`** idle physical footprint (`vmmap`, `9344K`) on macOS (vs `384 MB` Elixir container + `~220 MB` Grafana), and automatic **0 idle PostgreSQL connections** during vehicle sleep.
- **1:1 Official Bulma Web UI + Free OpenStreetMap Tiles**:
  - Ported upstream Bulma light/dark theme tokens (`#111217` / `#fbfbfb`), `#191c20` navbar with `Dashboards ▾`, live `.car.card` with status badges, Geo-Fences editor, and Settings UI — plus optional style presets (`Default`, `Midnight`, `Nord`, `Amber`).
  - Zero API-key **OpenStreetMap tiles** (`tile.openstreetmap.org`) with monochrome dark filter and optional China `GCJ-02` toggle.
- **Generic Grafana Dashboard JSON Engine (All 24 Official Dashboards + Upstream Sync)**:
  - Parses and executes upstream Grafana JSON definitions directly inside PostgreSQL (`BEGIN TRANSACTION READ ONLY` + bounded concurrency + 2-pass template variables + `-- Dashboard --` shared panel dedup + columnar DataFrames), supporting all 24 official dashboards (`Overview`, `Drives`, `Charges`, `Drive Stats`, `Charging Stats`, `Battery Health`, `Efficiency`, `Trip`, `Charge Level`, `Mileage`, `Projected Range`, `States`, `Statistics`, `Temperatures`, `Timeline`, `Locations`, `Visited`, `Updates`, `Vampire Drain`, `Database Information`, `Drives - Dutch tax`, etc.) plus `Monthly Report`, custom JSON import, and one-click GitHub upstream sync.
- **93% Fewer Write Transactions**: Micro-batched `UNNEST` writes (`PositionBatcher`) flush every 15 frames / 5s or on state change & graceful `SIGTERM` shutdown with zero data loss.
- **100% Drop-In Schema & Vault Symbiosis**:
  - Uses native Ecto `public.schema_migrations` (`migrations_ecto/*.sql`, never creates `_sqlx_migrations`).
  - Decrypts existing `private.tokens` with your `ENCRYPTION_KEY` — **no re-login required** and instant rollback to official TeslaMate anytime.
- **Home Assistant MQTT + Add-on Ingress**:
  - Supports upstream `teslamate/cars/{id}/...` MQTT topics, dirty-checked retained publishing, `command/logging`, and Home Assistant Device Discovery (`MQTT_HOME_ASSISTANT_DISCOVERY=true`).
  - Installs directly as a **Home Assistant Add-on** with relative Ingress paths (`base: './'`), Mosquitto service discovery, and persistent `/backup/teslamate-rs` & `/share/teslamate-rs/import`.

---

## Incremental Cloud Backup & History Merge Management

Consolidated under **Settings → Advanced · Data & Cloud Backup** (and inline bulk selection on **Drives** / **Charges**):

- **Content-Defined Incremental Cloud Backup**: FastCDC rolling-hash stream chunker (`SHA-256` dedup + gzip + optional AES-256-GCM encryption via `ENCRYPTION_KEY`) uploads only changed chunks to **Google Cloud Storage**, **Google Drive**, **S3-Compatible**, or **WebDAV**, with snapshot integrity verification, streaming `.sql.gz` restore, and orphan chunk GC.
- **On-Demand & Optional Scheduled Local Backups**: Automatic scheduled local backups default to **OFF** (`BACKUP_SCHEDULE_HOURS=0`), with on-demand `pg_dump` + gzip snapshots, retention pruning, streaming browser download, and full Gzip CRC + Ecto schema verification.
- **Split Drive & Charge Merge**: Auto-detects adjacent split drives (gap ≤ 15 min, ≤ 500 m) and charging sessions (gap ≤ 30 min, same location), or manually select multiple drives/charges to merge cleanly with continuous `charge_energy_added` curves and official `close_drive` / `complete_charging_process` / `recalculate_efficiency` aggregation.
- **Orphan & Ghost Record Cleanup**: Safely closes stale unclosed drives/charges, deletes empty shells, cleans short ghost drives (`< 0.25 km` / `0 min`) while preserving raw `positions`, and supports consolidating duplicate car profiles (`merge_cars`).

---

## Workspace Crates

- `tm-db`: Ecto `schema_migrations` runner, scale-to-zero `PgPool`, `PositionBatcher`, `close_drive`, DriveLens-inspired analytics (24h timeline, monthly report, thinned footprint, speed-band efficiency, battery health v2, frequent places), and `maintenance` merge/repair suite.
- `tm-crypto-api`: Cloak `AES.GCM.V1` Vault, OAuth2 refresh (`auth.tesla.com` / `auth.tesla.cn`), Owner API + Streaming CSV WebSocket client.
- `tm-core`: Deterministic, zero-I/O vehicle state machine + anti-vampire invariants + offline charging inference.
- `tm-io`: `rumqttc` MQTT + Home Assistant Discovery, zero-heap 8-byte `read_exact_at` SRTM reader + on-demand Skadi downloader, geofence matching, OSM Nominatim geocoder, streaming TeslaFi CSV parser.
- `tm-bin`: Bounded 2-worker Tokio daemon, Axum REST/WS server, `pg_dump` backup scheduler, and Brotli-11 embedded Preact dashboard.

---

## Quick Start

### 1. Home Assistant Add-on

Click the badge above or add **`https://github.com/elvin-li/teslamate-rs`** under **Settings → Add-ons → Add-on Store → Repositories**, then configure your PostgreSQL connection and existing `ENCRYPTION_KEY`.

### 2. Docker Compose (Drop-In Replacement Without Grafana)

Uses the exact same `.env` variables as official TeslaMate (`DATABASE_*` or `POSTGRES_*`, `ENCRYPTION_KEY`, `MQTT_*`):

```bash
docker compose up -d
```

### 3. macOS / Linux Native Daemon

```bash
cd web && npm ci && npm run build && cd ..
cargo build --release --bin teslamate-rs
# Optional macOS launchd wrapper:
./deploy/run-macos.sh
```

See [deploy/teslamate-rs.service](deploy/teslamate-rs.service) for Linux `systemd` deployment and [UPSTREAM_UPGRADE_GUIDE.md](UPSTREAM_UPGRADE_GUIDE.md) for syncing upstream schema/features via `./scripts/sync_upstream_check.sh`.

---

## License

Licensed under **AGPL-3.0-or-later** ([LICENSE](LICENSE)), aligned with upstream TeslaMate.
