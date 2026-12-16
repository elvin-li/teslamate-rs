# Changelog

## 0.2.0

- **Original TeslaMate Web UI & Theme Parity**: Restored upstream dark (`#111217`) and light (`#fbfbfb`) CSS theme tokens, `#191c20` top navbar with official SVG wordmark, interactive `.car.card` layout with live WebSocket telemetry, `try to sleep` / `cancel sleep attempt`, Geo-Fences map editor, and Settings UI.
- **Zero API-Key OpenStreetMap Tiles**: Replaced CARTO basemaps (`API KEY REQUIRED`) everywhere with free OpenStreetMap tiles (`tile.openstreetmap.org`), upstream monochrome dark tile filter, and an optional AutoNavi `GCJ-02` switch.
- **Full Built-In Grafana Dashboard Suite (20+ Dashboards)**: Eliminated the external Grafana container by embedding all upstream dashboards in-app via ECharts + uPlot + Leaflet Canvas (`Overview`, `Drives` & 15-panel Drive Details, `Charges` & 11-panel Charge Details, `Drive Stats`, `Charging Stats` w/ 7×24 heatmap & DC curve, `Battery Health`, `Efficiency`, `Trip`, `Charge Level`, `Mileage`, `Projected Range`, `States` + 24h Day Timeline, `Statistics`, `Temperatures` w/ Candlestick, `Timeline`, `Locations`, `Visited`, `Updates`, `Vampire Drain`, `Database Information`, and DriveLens `Monthly Report`).

## 0.1.0

- Initial release of `teslamate-rs` Home Assistant Add-on with Ingress UI, MQTT Auto-Discovery, Cloak `AES.GCM.V1` Vault compatibility, Ecto `schema_migrations` compatibility, scheduled `pg_dump` backup manager, and drive/charge history merge tools.
