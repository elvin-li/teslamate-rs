# Changelog

## 0.7.2

- **Design Tokens**: Unified CSS tokens for border radius, spacing scale, typography hierarchy (`tabular-nums`), and transition motion (`web/src/styles/_tokens.scss`).
- **4 Redesigned Themes**: Replaced the legacy 5 secondary palettes with curated Light + Dark themes (`Graphite`, `Ocean`, `Forest`, `Sunset`) alongside `Classic Blue` default, with automatic legacy `tm-theme-style` migration in bootstrap and React state.
- **Refined Chrome, Controls & Charts**: Polished left sidebar navigation & vehicle switcher, segmented time-range presets, sticky translucent dashboard header, consistent card shadows/headers, sticky table headers, aligned form controls, and crisp ECharts axis/sparkline styling.
- **HomeView Alignment**: Equal-height KPI summary cards, single-row aligned quick-action bar, balanced 2-column vehicle & map layout, and centered TPMS chassis widget.
- **Mobile Padding & Density**: Tightened `<=768px` viewport padding, 2-column mobile KPI packing, scrollable preset bar, and zero-overflow responsive tables.

## 0.7.1

- **Zero-Config Embedded PostgreSQL 17 Mode (`database_mode: embedded`)**: Home Assistant Add-on now ships `postgresql17` + `postgresql17-contrib` with ultra-lean defaults (`shared_buffers=32MB`, `max_connections=20`, `jit=off`), persistent `/data/pgdata`, automatic secret generation/persistence (`/data/.encryption_key` & `/data/.pg_pass`), and clean `SIGTERM` shutdown (`pg_ctl -m fast stop`), while keeping `database_mode: external` zero-overhead for existing PostgreSQL servers.
- **One-Click PostgreSQL Setup & Low-RAM Templates**: Added `scripts/setup-postgres.sh` (Debian/Ubuntu/Armbian/RPi, RHEL/Fedora, Alpine, macOS Homebrew), `deploy/postgres-lowmem.conf`, `deploy/init-teslamate-db.sql`, `.env.example`, and low-RAM `docker-compose.yml` + `deploy/docker-compose.external-db.yml`.
- **Docker Built-in Dashboards Fix**: Added missing `COPY dashboards_builtin/ ./dashboards_builtin/` in root `Dockerfile` and an empty-directory guard in `crates/tm-bin/build.rs` so container builds always embed all 24 official Grafana dashboards.
- **Bilingual Add-on UI**: Added `translations/zh-Hans.yaml` alongside updated `translations/en.yaml`.

## 0.7.0

- **1-Year Query & Elevation Acceleration**: Accelerated `Drive Details` (`1y`, `drive_id=ALL`) from `12,358 ms` to `127 ms` cold (`115–147 ms` wall) across full-year spans with concurrent bucket/PK probes; fixed `alternative_length_unit` (`m`/`ft`) sanitization so `海拔高度` (`P8`/`P20`) and `Trip` elevation render non-null.
- **Theme Harmony, HomeView Alignment & Monochrome Favicon**: Fixed HomeView row baseline alignment, replaced bright blue favicon with monochrome obsidian `#18181b` + white `T`, fixed `Charge Details` (`BHhxFeZRz`) `30d` default, harmonized semantic notifications/tags across 6 palettes × Light/Dark, fixed panel clipping/i18n/chart transforms across all 24 dashboards, and shipped 6-column mobile KPI packing.

## 0.3.1

- **Full Simplified Chinese (`简体中文`) / English (`EN`) Localization** and smart active-vehicle default selection.
- **Grafana Engine & Display Parity**: `-- Dashboard --` shared-panel lookup fix, transform pipeline upgrades, high-contrast theme thresholds, and opaque navbar menus.

## 0.3.0

- **1:1 Official Bulma Web UI**, zero API-key OpenStreetMap tiles, generic official Grafana JSON engine (all 24 official dashboards), and **Content-Defined Incremental Cloud Backup** (FastCDC + AES-256-GCM).

## 0.2.0

- **Original TeslaMate Web UI & Theme Parity** with live WebSocket telemetry and 20+ embedded dashboards.

## 0.1.0

- Initial release of `teslamate-rs` with Ingress UI, MQTT Auto-Discovery, Cloak `AES.GCM.V1` Vault compatibility, Ecto `schema_migrations` compatibility, scheduled backups, and merge tools.
