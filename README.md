# TeslaMate-RS

**Ultra-lean single-binary Rust migration of [TeslaMate](https://github.com/teslamate-org/teslamate)** — replaces the Elixir BEAM VM, Phoenix LiveView, and external Grafana container while maintaining **100% bidirectional compatibility** with the official PostgreSQL schema (`public.schema_migrations`) and encrypted `private.tokens` (`Cloak.Ciphers.AES.GCM` / `AES.GCM.V1`).

[![Home Assistant Add-on Repository](https://my.home-assistant.io/badges/supervisor_add_addon_repository.svg)](https://my.home-assistant.io/redirect/supervisor_add_addon_repository/?repository_url=https%3A%2F%2Fgithub.com%2Felvin-li%2Fteslamate-rs)

---

## Highlights & Measured Benchmarks

Verified against a production PostgreSQL 17 database (`11.18M+` rows in `positions`, `4.4M+` rows in 1-year window):

- **Single Binary (`~7.6 MB`)**: Compile-time Brotli-11 embedded **Preact + Bulma 1.0 + ECharts + uPlot + Leaflet Canvas** Web UI (**`~427 KB`** total Brotli UI assets), **zero external Grafana container**, zero OpenSSL (`rustls`), and a bounded 2-worker Tokio runtime (`512 KiB` thread stack).
- **Minimal Memory Footprint**: **`~9–16 MB`** physical footprint (`vmmap` measured `16.2 MB` under 24-dashboard load, vs `~550–650 MB` for Elixir BEAM + Grafana), and automatic **0 idle PostgreSQL connections** (`min_connections = 0`, `idle_timeout = 60s`) while your Tesla sleeps.
- **Official Parity + High-Density Web Cockpit**:
  - 1:1 Home view, Settings, Geo-Fences, bilingual **Simplified Chinese / English**, **6 UI palettes × Light/Dark** modes, realistic Tesla trim visuals (including Model Y Juniper & Model Y L), and responsive **6-column mobile KPI packing** (`390×844` zero horizontal overflow).
  - Zero API-key **OpenStreetMap tiles** (`tile.openstreetmap.org`) with monochrome dark filter and optional China `GCJ-02` toggle.
- **Sub-Second 1-Year Analytics Engine (All 24 Official Dashboards Built-In)**:
  - Parses and executes all **24 official Grafana JSON dashboards** directly inside read-only PostgreSQL transactions (`BEGIN TRANSACTION READ ONLY` + columnar DataFrames), accelerating 1-year `Drive Details` (`drive_id=ALL`) to **`127 ms` DB elapsed** (from `12,358 ms`), `Trip` 1y to **`447 ms`**, and `Temperatures` 1y to **`234 ms`**.
- **85%+ Fewer Write Transactions & Zero Vampire Drain**:
  - Micro-batched `UNNEST` writes (`PositionBatcher`) flush every 15 frames / 5s or on state change & `SIGTERM`; seamless in-progress drive/charge adoption across restarts (`charging_processes` / `drives`); strict anti-wakeup state machine (`tm-core`); zero-heap 8-byte `read_exact_at` SRTM elevation reader.
- **100% Drop-In Schema & Vault Symbiosis**:
  - Uses native Ecto `public.schema_migrations` (never creates `_sqlx_migrations`) and decrypts existing `private.tokens` with your `ENCRYPTION_KEY` (**no re-login required**, instant rollback to official TeslaMate anytime).
- **Home Assistant MQTT + Add-on Ingress**:
  - Full `teslamate/cars/{id}/...` MQTT parity, dirty-checked retained publishing, `command/logging`, HA Device Discovery, and dual-mode **Home Assistant Add-on** (`embedded` low-RAM PG17 or `external` DB).

---

## Incremental Cloud Backup & History Merge Management

Consolidated under **Settings → Advanced · Data & Cloud Backup** and inline bulk selection on **Drives** / **Charges**:

- **Content-Defined Incremental Cloud Backup**: FastCDC rolling-hash stream chunker (`SHA-256` dedup + gzip + optional AES-256-GCM encryption via `ENCRYPTION_KEY`) uploads only changed chunks to **Google Cloud Storage**, **Google Drive**, **S3-Compatible**, or **WebDAV**.
- **On-Demand & Optional Scheduled Local Backups**: Automatic scheduled backups default to **OFF** (`BACKUP_SCHEDULE_HOURS=0`), with `pg_dump` gzip snapshots, retention pruning, and Gzip CRC verification.
- **Split Drive & Charge Merge + Orphan Cleanup**: Merge adjacent split drives/charges with continuous energy curves and official `close_drive` / `complete_charging_process` / `recalculate_efficiency` recalculation.

---

## PostgreSQL Installation & Low-RAM Setup

TeslaMate requires PostgreSQL 15–17 with `contrib` extensions **`cube`** and **`earthdistance`**. Pick whichever deployment path fits your hardware:

### Option A: One-Click PostgreSQL Setup Script (Linux / Raspberry Pi / Armbian / macOS)

Automates package installation (`postgresql` + `postgresql-contrib`), low-RAM tuning (`ultra-lean` for `<= 2 GB` RAM with `shared_buffers=32MB`, `max_connections=20`, `jit=off`; `balanced` for `> 2 GB`), role/database/permissions setup, and `.env` generation:

```bash
chmod +x scripts/setup-postgres.sh
./scripts/setup-postgres.sh
```

Useful flags:

```bash
# Minimal headless / Armbian / Raspberry Pi non-interactive setup:
./scripts/setup-postgres.sh --profile ultra-lean --non-interactive

# Existing PostgreSQL host (skip apt/brew install, just configure & tune):
./scripts/setup-postgres.sh --skip-install --non-interactive
```

Standalone low-RAM tuning & SQL references are also provided in [deploy/postgres-lowmem.conf](deploy/postgres-lowmem.conf), [deploy/init-teslamate-db.sql](deploy/init-teslamate-db.sql), and [.env.example](.env.example).

> **Why `SUPERUSER` on initial setup?** Upstream Ecto migration `20240929084639_recreate_geo_extensions.sql` runs `DROP EXTENSION IF EXISTS cube CASCADE; CREATE EXTENSION earthdistance`, and `earthdistance` is non-trusted in PostgreSQL 17. On shared database hosts you can optionally revoke `SUPERUSER` after initial migration: `sudo -u postgres psql -c "ALTER ROLE teslamate NOSUPERUSER;"`.

### Option B: Home Assistant Add-on (`embedded` Zero-Config PG17 or `external` DB)

1. Click the **Add Repository** badge at the top or add `https://github.com/elvin-li/teslamate-rs` in **Settings → Add-ons → Add-on Store → Repositories**.
2. Install **TeslaMate-RS**:
   - **`database_mode: embedded`** (default): Runs an ultra-lean built-in PostgreSQL 17 instance (`shared_buffers=32MB`, `jit=off`) inside `/data/pgdata` (included in HA backups) and auto-generates secrets if blank. Zero extra PostgreSQL add-on required.
   - **`database_mode: external`**: Skips the built-in PG process completely (0 extra RAM) to connect directly to `core-postgres`, NAS PostgreSQL, or your existing TeslaMate database using your original `ENCRYPTION_KEY`.

### Option C: Ultra-Lean Docker Compose (Grafana-Free)

```bash
cp .env.example .env
# Edit ENCRYPTION_KEY and POSTGRES_PASSWORD / DATABASE_PASS (or run ./scripts/setup-postgres.sh --skip-install)
docker compose up -d
# Optional built-in Mosquitto MQTT broker:
docker compose --profile mqtt up -d
```

- Default [docker-compose.yml](docker-compose.yml) deploys tuned `postgres:17-alpine` (`mem_limit: 192m`, `shared_buffers=32MB`, `jit=off`) + `teslamate-rs` (`mem_limit: 64m`).
- Connecting to an existing host/NAS/official TeslaMate PostgreSQL? Use [deploy/docker-compose.external-db.yml](deploy/docker-compose.external-db.yml):
  ```bash
  docker compose -f deploy/docker-compose.external-db.yml up -d
  ```

### Option D: Native Source Build (macOS / Linux systemd)

```bash
cd web && npm ci && npm run build && cd ..
cargo build --release --bin teslamate-rs
# macOS launchd wrapper:
./deploy/run-macos.sh
```

See [deploy/teslamate-rs.service](deploy/teslamate-rs.service) (`MemoryMax=64M`) for Linux `systemd` and [UPSTREAM_UPGRADE_GUIDE.md](UPSTREAM_UPGRADE_GUIDE.md) for syncing upstream schema/features via `./scripts/sync_upstream_check.sh`.

---

## License

Licensed under **AGPL-3.0-or-later** ([LICENSE](LICENSE)), aligned with upstream TeslaMate.
