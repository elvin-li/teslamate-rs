# TeslaMate-RS Home Assistant Add-on

Ultra-lean single-binary Rust implementation of TeslaMate (`~7.6 MB` binary, `~9–16 MB` physical footprint) with built-in Web Dashboard (Ingress), optional **embedded ultra-lean PostgreSQL 17**, full Ecto schema compatibility (`public.schema_migrations`), Cloak `AES.GCM.V1` token decryption, automated backup & FastCDC incremental cloud backup, and historical drive/charge merge tools.

## Database Modes (`database_mode`)

1. **`embedded` (Default — Zero Extra Setup)**
   - Starts an isolated, low-RAM PostgreSQL 17 daemon (`shared_buffers=32MB`, `max_connections=20`, `jit=off`, `wal_compression=on`) persisted inside `/data/pgdata` (backed up automatically by Home Assistant snapshots).
   - Auto-creates `cube` / `earthdistance`-capable role & database and auto-generates `/data/.encryption_key` and `/data/.pg_pass` if left blank.
   - **Important**: If you leave `encryption_key` blank in embedded mode, back up `/data/.encryption_key` (or take HA Add-on backups) before migrating elsewhere.
2. **`external` (Shared / Migrating from Official TeslaMate)**
   - Does not launch the embedded PostgreSQL process at all (**0 MB** extra database overhead inside this container).
   - Connects directly to your existing `core-postgres`, NAS, or standalone PostgreSQL 15–17 server.
   - Set `encryption_key` to your existing TeslaMate `ENCRYPTION_KEY` to decrypt `private.tokens` without re-logging in.
   - Make sure your PostgreSQL server has `contrib` (`cube` & `earthdistance`) installed; see `deploy/init-teslamate-db.sql` or `scripts/setup-postgres.sh` in the repository for one-click initialization.

## Features Included

- **Built-in 24 Official Dashboards + Ingress Cockpit**: Live WebSocket telemetry, interactive Leaflet Canvas maps (`GCJ-02` switch), `uPlot`/`ECharts` synced 1-year drive replay (`127 ms` query engine across 4M+ points), bilingual **简体中文 / English**, **6 Light/Dark palettes**, and high-density mobile layout.
- **Automated PostgreSQL Backups (`/backup/teslamate-rs`)**: On-demand & optional scheduled `pg_dump` gzip backups, retention pruning, Gzip CRC/schema verification, plus **FastCDC encrypted incremental cloud backup** (Google Cloud Storage / Google Drive / S3 / WebDAV) in **Settings → Advanced**.
- **Historical Data Merge & Cleanup**: Merge split drives or charging sessions with continuous energy curves, clean orphan shells, and consolidate duplicate car IDs.
- **Home Assistant MQTT Auto-Discovery**: Auto-discovers Supervisor's Mosquitto broker (`services: [mqtt:want]`) and publishes 60+ TeslaMate MQTT sensors & discovery configs.
