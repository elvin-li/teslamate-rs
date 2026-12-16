# TeslaMate-RS Home Assistant Add-on

Ultra-lean single-binary Rust implementation of TeslaMate with built-in Web Dashboard (Ingress), PostgreSQL Ecto compatibility (`public.schema_migrations`), Cloak `AES.GCM.V1` token decryption, automated backup & integrity verification, and historical drive/charge merge tools.

## Requirements

- An external or Supervisor-managed PostgreSQL 15–17 database (`teslamate` schema is initialized/migrated automatically, 100% bidirectionally compatible with official TeslaMate).
- Your existing `ENCRYPTION_KEY` (allows seamless takeover of existing `private.tokens` without re-authenticating).
- Optional: Mosquitto broker Add-on (auto-discovered via Supervisor `services: [mqtt:want]`).

## Features Included

- **Ingress Dashboard**: Integrated dark cockpit, live telemetry WebSocket, drive canvas maps + `uPlot` synced replay, monthly reports, thinned footprint map, speed-band efficiency, 24h day timeline, and battery health degradation curves.
- **Automated PostgreSQL Backups (`/backup/teslamate-rs`)**: Scheduled `pg_dump` gzip backups, retention pruning, one-click gzip/schema integrity verify, download, and cleanup from the UI **数据管理** tab.
- **Historical Data Merge & Cleanup**: Merge accidentally split drives or charging sessions (preserving continuous energy curves), close or purge orphan open records, clean short ghost drives, and consolidate duplicate car IDs.
- **Home Assistant MQTT Auto-Discovery**: Publishes retained MQTT device discovery config when `mqtt_home_assistant_discovery: true` is enabled.
