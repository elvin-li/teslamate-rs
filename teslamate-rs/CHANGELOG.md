# Changelog

## 0.3.1

- **Full Simplified Chinese (`简体中文`) / English (`EN`) Localization**: Added `settings.language`-persisted bilingual i18n across Home, Navbar (`中文`/`EN` toggle), Settings, Geo-Fences, Data Management, Time Range presets, and all built-in Grafana dashboard titles, stat labels, and table columns.
- **Disabled Vehicle Filtering & Smart Default Selection**: Matched upstream `CarLive.Index` by hiding disabled (`enabled = false`) cars from the Home dashboard while keeping them accessible (sorted after active cars with a `Disabled` tag) in Settings and Dashboards; fixed `App` state so dashboards and settings always default to the first active enabled vehicle rather than hardcoded car ID `1`.
- **Grafana Engine & Display Fixes**:
  - Fixed `-- Dashboard --` shared-panel lookup (`computed.get().cloned()`) in `grafana_engine.rs` so `Visited` (`Countries`/`Cities`) and `Overview` (`Inside Temp`) receive shared query frames reliably.
  - Upgraded `grafanaTransforms.ts` and `GrafanaPanelRenderer.tsx` with `configFromData` pre-merge extraction, `filterFieldsByName` regex matching, `groupBy` aggregations, `byName`/`byRegexp`/`byFrameRefID` overrides, hidden internal columns, 38 Grafana units + value mappings, light/dark high-contrast threshold colors, multi-tile stat grids, ECharts legend non-overlap spacing, and compact `i` description popovers.
  - Hardened transient `502`/`503`/`504` HTTP retries and error formatting in `api.ts`, fixed broken Home shortcut UIDs (`Charges`, `Battery Health`), fixed `textbox` template variable inputs, and made navbar dropdown menus 100% opaque.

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
