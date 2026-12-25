# TeslaMate-RS Home Assistant Add-on

Ultra-lean single-binary Rust drop-in implementation of TeslaMate (`~7.8 MB` macOS / `~8.4–10.0 MiB` Linux static binary, `4.1 MB` idle / `11.0 MB` active physical footprint) with compile-time Brotli-11 embedded Web Cockpit (`452.9 KiB` / `463,787 bytes` + lazy-loaded ECharts 6 & code-split Leaflet 1.9), optional **embedded ultra-lean PostgreSQL 17**, full Ecto schema compatibility (`public.schema_migrations`), Cloak `AES.GCM.V1` token decryption, Time-of-Use geofence tariffs, live MQTT/HA connection status, GPX/CSV exports, automated backup & FastCDC incremental cloud backup, and historical drive/charge merge tools.

## Database Modes (`database_mode`)

1. **`embedded` (Default — Zero Extra Setup)**
   - Starts an isolated, low-RAM PostgreSQL 17 daemon (`shared_buffers=32MB`, `max_connections=20`, `jit=off`, `wal_compression=on`) persisted inside `/data/pgdata` (backed up automatically by Home Assistant snapshots).
   - Auto-creates `cube` / `earthdistance`-capable role & database and auto-generates `/data/.encryption_key` and `/data/.pg_pass` if left blank.
   - **Important**: If you leave `encryption_key` blank in embedded mode, back up `/data/.encryption_key` (or take HA Add-on backups) before migrating elsewhere.
2. **`external` (Shared / Migrating from Official TeslaMate)**
   - Does not launch the embedded PostgreSQL process at all (**0 MB** extra database overhead inside this container).
   - Connects directly to your existing `core-postgres`, NAS, or standalone PostgreSQL **15–19** server.
   - Set `encryption_key` to your existing TeslaMate `ENCRYPTION_KEY` to decrypt `private.tokens` without re-logging in.
   - Make sure your PostgreSQL server has `contrib` (`cube` & `earthdistance`) installed; see `deploy/init-teslamate-db.sql` or `scripts/setup-postgres.sh` in the repository for one-click initialization.

## Features Included

- **Built-in 25 Official Dashboards + Ingress Cockpit**: Executes all 25 official dashboards (including **Tire Pressure**, `teslamate-tire-pressure`) plus Monthly Report directly against PostgreSQL, with `⚡` Trip charging-stop pins, interactive Leaflet 1.9 Canvas maps (`WGS-84` / optional `GCJ-02`), ECharts 6 synced 1-year drive replay (`124 ms` query engine across 4.4M+ points), **English / 简体中文** UI, **6 curated Light/Dark themes** (Classic Blue, Brushed Titanium, Sea Salt Mist, Matcha Mint, Peach Macaron, Macaron Lavender), **3 density modes** (`Compact`, `Comfortable`, `Large Text`), and zero-overflow mobile layout.
- **Time-of-Use (TOU) Geofence Tariffs & Exports**: Configure per-geofence electricity rate windows (including overnight windows) with historical cost recalculation under **Geo-Fences**, and export drives/charges via **GPX 1.1** and **UTF-8 BOM CSV**.
- **Binary Streaming & Instant SRTM Terrain**: Decodes both `Text` and `Binary` Tesla Streaming WebSocket frames, falls back to local `.hgt` reads when streaming is silent, and backfills closed drive elevations immediately.
- **Automated PostgreSQL Backups (`/backup/teslamate-rs`)**: On-demand & optional scheduled `pg_dump` gzip backups (`backup_schedule_hours: 0` disables auto-schedule by default), retention pruning, Gzip CRC verification, plus **FastCDC encrypted incremental cloud backup** (Google Cloud Storage / Google Drive / S3 / WebDAV) in **Settings → Advanced**.
- **Historical Data Merge & Cleanup**: Merge split drives or charging sessions with continuous energy curves, clean micro-drive fragments, and consolidate duplicate car IDs.
- **Home Assistant MQTT Auto-Discovery & Live Status**: Auto-discovers Supervisor's Mosquitto broker (`services: [mqtt:want]`), publishes 60+ TeslaMate MQTT sensors & discovery configs, and displays real-time MQTT/HA connection status in Settings and the sidebar footer.

## Add-on Configuration Options

| Option | Default | Description |
| --- | --- | --- |
| `database_mode` | `embedded` | `embedded` (built-in low-RAM PG17) or `external` (existing PG 15–19 DB) |
| `postgres_shared_buffers_mb` | `32` | Shared buffers for `embedded` PG17 (`16–512` MB) |
| `database_host` / `database_port` | `core-postgres` / `5432` | External PostgreSQL host and port |
| `database_name` / `database_user` / `database_pass` | `teslamate` / `teslamate` / `""` | Database name, role, and password (auto-generated if blank in `embedded`) |
| `database_ssl` | `false` | External DB TLS mode (`false`, `noverify`, or `true` requiring `database_ssl_ca_cert_file`) |
| `database_ssl_ca_cert_file` | `""` | Custom CA certificate path for `database_ssl: true` |
| `auth_password` | `""` | Optional HTTP Basic Auth password (`/health` and `/health/ready` stay exempt) |
| `encryption_key` | `""` | Vault encryption key (`AES.GCM.V1`; keep original key when migrating) |
| `mqtt_enabled` | `true` | Enable MQTT telemetry publishing |
| `mqtt_host` / `mqtt_port` / `mqtt_username` / `mqtt_password` / `mqtt_namespace` | auto / `1883` / `""` | Auto-discovered from Supervisor `mqtt` service when `mqtt_host` is blank |
| `mqtt_home_assistant_discovery` / `mqtt_home_assistant_discovery_prefix` | `true` / `homeassistant` | Publish Home Assistant MQTT Discovery entities |
| `backup_schedule_hours` | `0` | Periodic local backup interval in hours (`0` disables auto-schedule) |
| `backup_retention_count` | `14` | Maximum local `.sql.gz` backups kept (`0` keeps all) |
| `disable_terrain` | `false` | Disable SRTM elevation lookups |
| `tz` | `Asia/Shanghai` | Container timezone (e.g. `UTC`, `America/New_York`, `Europe/Berlin`, `Asia/Shanghai`) |

## Troubleshooting & FAQ

- **External PostgreSQL 18 / 19 backups**: The add-on image ships `postgresql17-client`. When connecting in `external` mode to PostgreSQL 18 or 19, take SQL snapshots directly on your PostgreSQL host with matching `pg_dump` 18/19.
- **`earthdistance` error on first boot (`external` mode)**: Grant temporary `SUPERUSER` to the PostgreSQL role before first boot so `20240929084639_recreate_geo_extensions.sql` succeeds, then optionally revoke it afterward.
- Full guides: [FAQ & Troubleshooting (English)](https://github.com/elvin-li/teslamate-rs/blob/main/docs/FAQ.md) · [常见问题与排查 (简体中文)](https://github.com/elvin-li/teslamate-rs/blob/main/docs/FAQ.zh-CN.md)
