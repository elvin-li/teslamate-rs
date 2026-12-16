# Changelog

## 0.3.0

- **1:1 Official Bulma Web UI**: Replaced custom Tailwind styling with upstream Bulma 1.0.4 SCSS + light/dark themes, fixed navbar dropdown stacking order (`z-index: 1050/1060`) above isolated Leaflet map containers, removed CARTO API-key basemaps in favor of free OpenStreetMap tiles (`tile.openstreetmap.org`) with monochrome dark filtering and optional `GCJ-02` toggle, and fixed dark-mode tag contrast, `<select>` arrow alignment, and Leaflet unmount teardown.
- **Generic Official Grafana JSON Engine**: Built-in generic Grafana dashboard compiler & read-only executor (`BEGIN TRANSACTION READ ONLY` + `SET LOCAL statement_timeout`) supporting all 24 official upstream Grafana dashboard JSONs out of the box, 2-pass dependent template variable resolution, `-- Dashboard --` shared-panel dedup, columnar DataFrames, custom JSON import, and one-click GitHub upstream sync.
- **Content-Defined Incremental Cloud Backup**: Moved Data Management & Backups under **Settings → Advanced**, turned off automatic scheduled backups by default (`BACKUP_SCHEDULE_HOURS=0`), and added pure-Rust FastCDC chunking + SHA-256 content-addressed deduplication + optional AES-256-GCM encryption for **Google Cloud Storage**, **Google Drive**, **S3-Compatible**, and **WebDAV** targets (including snapshot verification, streaming `.sql.gz` restore, and orphan chunk GC).

## 0.2.0

- **Original TeslaMate Web UI & Theme Parity**: Restored upstream dark (`#111217`) and light (`#fbfbfb`) CSS theme tokens, `#191c20` top navbar with official SVG wordmark, interactive `.car.card` layout with live WebSocket telemetry, `try to sleep` / `cancel sleep attempt`, Geo-Fences map editor, and Settings UI.
- **Zero API-Key OpenStreetMap Tiles**: Replaced CARTO basemaps (`API KEY REQUIRED`) everywhere with free OpenStreetMap tiles (`tile.openstreetmap.org`), upstream monochrome dark tile filter, and an optional AutoNavi `GCJ-02` switch.
- **Full Built-In Grafana Dashboard Suite (20+ Dashboards)**: Eliminated the external Grafana container by embedding all upstream dashboards in-app via ECharts + uPlot + Leaflet Canvas (`Overview`, `Drives` & 15-panel Drive Details, `Charges` & 11-panel Charge Details, `Drive Stats`, `Charging Stats` w/ 7×24 heatmap & DC curve, `Battery Health`, `Efficiency`, `Trip`, `Charge Level`, `Mileage`, `Projected Range`, `States` + 24h Day Timeline, `Statistics`, `Temperatures` w/ Candlestick, `Timeline`, `Locations`, `Visited`, `Updates`, `Vampire Drain`, `Database Information`, and DriveLens `Monthly Report`).

## 0.1.0

- Initial release of `teslamate-rs` Home Assistant Add-on with Ingress UI, MQTT Auto-Discovery, Cloak `AES.GCM.V1` Vault compatibility, Ecto `schema_migrations` compatibility, scheduled `pg_dump` backup manager, and drive/charge history merge tools.
