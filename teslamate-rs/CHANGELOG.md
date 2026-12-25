# Changelog

## 0.9.6

- **Telemetry Integrity, Anti-Suspend Guards & Non-Blocking Actor Hot Paths**:
  - Added `sanitize_odometer_km` monotonic/bounds sanitization (`<= 0`, non-finite, `> 5,000,000 km`, and backward jumps rejected) across state machine, live summary, and DB position builders, plus a 1-poll (`2,000 ms`) `driving_shift_none_polls` debounce against transient `shift_state: None` CAN-bus drops during active drives.
  - Extended `can_fall_asleep` in `machine.rs` to block premature `Suspended` transitions on `"camp"` (Camp Mode) and `"keep"` (Keep Climate On) in addition to `"dog"` Mode so active parked HVAC consumption is never cut off.
  - Added fast `< 0.5 ms` `OsmGeocoder::find_cached_address` (`35m` DB proximity hit) and offloaded Nominatim HTTP cache misses (`1.1s` rate-limit sleep + up to `35s` HTTP timeout) in `Effect::StartCharging` and `Effect::RecordOfflineCharge` to background `tokio::spawn` tasks (`address_id IS NULL` update + Grafana cache clear), keeping 2 Hz `stream_rx` intake and shutdown non-blocking.
  - Converted `WsEnvelope` to zero-copy borrowing `WsEnvelope<'a>` (`Cow<'a, str>` + `Option<&'a RawValue>`, tolerating non-string control `"value"` fields), added stack-buffer (`[u8; 160]`) `DirtyTracker::should_publish_car_key` hash gating in `mqtt.rs` (~50 topic `String` allocations saved per 500ms tick), and added a 2-slot open file-descriptor cache (`0 B` tile RAM, invalidated on `.hgt` rename) in `SrtmReader::lookup` so steady-state elevation reads perform strictly two 4-byte `pread` syscalls.
  - Hoisted constant-time auth `ring::hmac::Key` into a `LazyLock` and switched live WebSocket broadcasts to zero-copy `broadcast::Sender<Arc<str>>` fan-out.
- **PostgreSQL 19 Query Plans, 1-RTT Transactions, Pool Isolation & `NULLIF` Zero-Division Guards**:
  - Collapsed `begin_readonly_tx`'s 3 sequential `SET LOCAL` round-trips per panel into a single `SELECT set_config(...)` round-trip (including `temp_file_limit = '64MB'`), cutting 30–45 PostgreSQL round-trips per uncached dashboard load.
  - Added whitespace/CRLF/tab-flexible partial-index SQL predicate injection (`replace_ws_flexible`), injected `AND drive_id = $drive_id` on single-drive `Drive Details` (`zm7wN6Zgz` panels `4, 6, 8, 20, 32, 39`) to hit `positions_drive_id_date_btree_idx (drive_id, date, id)` directly instead of scanning 64-page BRIN blocks while preserving 2 Hz streaming rows, combined per-pool `to_regclass` checks in `sync_all_geofence_relations`, and preserved pending `terrain_elevation_queue` SRTM backfill entries across `merge_drives`.
  - Routed all 15 remaining read-only analytics endpoints in `web.rs` and all 7 read-only tools in `mcp.rs` from `&state.pool` (real-time telemetry writer pool) onto `&state.analytics_pool`, and hardened `GrafanaStore::build_cache_key` with collision-proof length-prefixed variable encoding.
  - Guarded 9 remaining zero-distance / zero-duration / zero-energy divisions with `NULLIF(..., 0)` across `trip.json` (P2, P30), `internal/drive-details.json` (P18, P35), `efficiency.json` (P2, P4), `visited.json` (P7), and `drive-stats.json` (P36), preventing `ERROR: division by zero` on `12h` windows containing `0.0 km` micro-drives.
- **Bounded `O(N log K)` Track Geometry Simplification**:
  - Upgraded `simplifyTrackPolyline` (`web/src/lib/downsample.ts`) to a bounded binary Max-Heap Priority-Queue Ramer-Douglas-Peucker interval splitter over `Float64Array` local meter coordinates (`20,000` collinear/stationary points simplified in `~5.5 ms` vs `O(N^2)` stack recursion, preserving hierarchical parent-before-child turn selection and closed round-trip loop turnarounds), and applied it across `GeomapPanel`, `DriveDetailPanel` (`3,000` display points while retaining full-resolution ECharts hover cursor sync), and multi-leg `JourneysView` (`4,000`-point proportional budget).

## 0.9.5

- **Reverse-Proxy, Unix-Socket & Home Assistant Ingress CSRF Hotfix**:
  - Fixed `403 Cross-origin request blocked` on `POST /api/grafana/dashboards/*/query` and `/ws/live` behind Nginx (`proxy_set_header Host $host` on non-default ports), Unix-socket proxies, Cloudflare Tunnel, and Home Assistant Ingress.
  - Updated `same_origin_csrf_guard` to trust browser-enforced `Sec-Fetch-Site: same-origin` (while rejecting `same-site` and invalid tokens), automatically honor `X-Forwarded-*` (including `X-Forwarded-Port` with `Host` fallback) when `HTTP_UNIX_SOCKET` is set, and default `TRUST_PROXY_HEADERS=true` in the Home Assistant Add-on (`teslamate-rs/rootfs/run.sh`).
  - Kept `pairing_redeem` rate-limit client IP keying strictly gated on explicit `TRUST_PROXY_HEADERS`.
  - Updated Nginx FAQ snippets (`docs/FAQ.md`, `docs/FAQ.zh-CN.md`) to use `Host $http_host` alongside `X-Forwarded-Host $http_host` and `X-Forwarded-Port $server_port`, and clarified `TRUST_PROXY_HEADERS` defaults in both READMEs.
- **Page-Load, Connection-Pool & Dashboard Query Engine Optimizations**:
  - Excluded `.css` from Vite's `leaflet` `manualChunks` rule and enabled `cssCodeSplit: true` to split `leaflet.css` (`15.5 KB`) into the lazy map chunk (`44 KB gz` JS + `6.4 KB gz` CSS saved on initial load; `464,215 bytes` / `453.3 KiB` embedded Brotli-11 SPA).
  - Added `12h` (`12小时`) quick range preset to `TimeRangeBar`, switched daily/activity dashboards (`Drives`, `Charges`, `Overview`, `Trip`, `Timeline`, `States`, `Vampire Drain`, `Visited`, `Temperatures`) to default to `12h` instead of `90d`, localized CSV export range badges, and persisted per-dashboard + sticky daily time-range selections in `localStorage` (`timeRangePrefs.ts`).
  - Added module-level caches, parallel boot preloading, `IntersectionObserver` map deferral, `.gf-panel` `content-visibility: auto`, deduplicated `applyGrafanaTransformations` across mobile span layout and `memo(GrafanaPanelRenderer)`, `EChart` single-`ResizeObserver` `pixelCap` downsampling, `XyChartPanel` continuous `visualMap` + `large: true` scatter acceleration, memoized `StatPanel` sparklines, and in-place `OsmMapImpl` accent restyling without `fitBounds` resets.
  - Consolidated `/api/bootstrap` and `get_latest_vehicle_snapshot` onto a single reusable `PgConnection`, rewrote `list_cars_with_settings` as a single `cars JOIN car_settings` query, added zero-copy in-place `"cached":true` splicing + `Notify` singleflight + lock-free `AtomicU64` LRU to `GrafanaStore`, hoisted `PgTypeInfo` names out of `execute_on_conn` row loops, and offloaded synchronous `std::fs` / SRTM / token-journal disk I/O to `spawn_blocking` for the 2-worker Tokio runtime.
  - Upgraded 1-year SQL plans across `Charge Level` P2C (materialized visible-bucket pre-filter + single-sort `percentile_cont(ARRAY[...])` + 6h adaptive buckets), `Trip` P6/P8/P10/P42/P43 (single `WINDOW w`, 5-decimal GPS coordinates, 2h elevation buckets, outer `UNION ALL` bucket re-aggregation), `Temperatures` P3/P8, `Tire Pressure` P1–P4/P6 (`-- Dashboard --` shared 1-scan query), `Timeline` P2, `Visited` P1/P10, and `Drives` P2 (`p.drive_id IS NOT NULL`), plus verified IANA `$__timezone` DST support.
  - Fixed 14 backend & frontend correctness bugs (`close_drive` `>=32,768m` elevation saturation at `32767`, active-motion half-open stream 30s blind detection, post-commit `drive_last_touched` + `8,192`-point outage retention + bounded shutdown flush retry + RAII import/backup flags, `weather.rs` `Notify` singleflight + `geocoder.rs` post-mutex DB cache double-check, `merge_drives` `ORDER BY id ASC FOR UPDATE` + `CREATE INDEX CONCURRENTLY`, dashboard `NULLIF` zero-duration & `timeline.json` `end_geofence_id` fixes, regex `/g`/`/y` `lastIndex` stripping, threshold step sorting, `joinFramesByField` null isolation, numeric-string multi-column sorting, sub-minute/negative durations, and stale WebSocket `onclose` race guard).
  - Pinned CI & release toolchains to Rust `1.101.0` with a weekly/advisory `clippy-latest-stable` job, added an offline `esbuild` + `node --test` frontend test suite, a 10,000-step deterministic anti-wakeup state-machine property test, a 5,000-case adversarial SQL validator fuzz test, and PostgreSQL `EXPLAIN (FORMAT JSON)` index-usage regression assertions.

## 0.9.4

- **PostgreSQL 19 1-Year Dashboard Speedups & Zero-Wear Idle Tuning**:
  - `overview.json` panel 4 (`Battery Level`): `123.09 ms / 1,912 reads` → **`0.03 ms / 0 reads`** (`UNION ALL` + bounded subqueries).
  - `overview.json` panel 22 (`Ø Consumption (gross)`): `1,342.03 ms / 120,977 reads` → **`65.34 ms / 588 reads`** (**20.5× faster, 206× less SSD read**).
  - `trip.json` panels 10 & 43 (Distance & Cost/Mileage): `273–290 ms / ~55k reads` → **`~4.6 ms / 0 reads`** (**~59× faster**, closed-drive endpoints + open-drive fallback).
  - `trip.json` panel 42 (`Battery Level & Range`): `2,956.32 ms / 61,142 reads` (`89 MB` disk sort) → **`254.11 ms / 46,278 reads`** (**11.6× faster, 0 MB disk sort**).
  - `trip.json` panel 6 (Trip Map): `1,084.72 ms / 125,802 reads` → **`324.20 ms / 57,880 reads`** (full streaming GPS preserved on `<14d` spans).
  - `temperatures.json` panel 5: `535.97 ms / 58,329 reads` → **`281.16 ms / 46,766 reads`** (**1.9× faster**).
  - `battery-health.json` `MaxCapacity` CTE: `48.88 ms / 3,852 reads` → **`6.58 ms / 36 reads`** (**7.4× faster**).
  - `get_latest_vehicle_snapshot` `state_row`: `2.71 ms` → **`0.50 ms / 0 reads`**; parallelized `tpms_fut`, `state_fut`, `sw_fut` via `tokio::try_join!`.
  - Conditional `batcher` wakeup (eliminates idle 1s ticks), exponential terrain backoff (`6h–24h`), relaxed idle WAL writes on `tm_accounts`, and `COALESCE(efficiency, 0.15)` guards for new vehicles.
- **Frontend Bundle & Runtime Performance (`web`)**:
  - PurgeCSS `variables: true` cut `style-*.css` from `396.81 kB` (`54.96 kB` gz) to **`222.99 kB` (`37.49 kB` gz)** (**-43.8% raw / -31.8% gz**).
  - Lazy-loaded Leaflet 1.9 (`OsmMapImpl` `8.10 kB` chunk → `leaflet` `149.72 kB`) with chunk-load retry UI and restored `jumpThresh = 0.05` live-pan behavior.
  - Eliminated per-point tooltip closure allocations in `XyChartPanel.tsx`, memoized `ShareCardModal`, added race/unmount guards to `JourneysView` & `SettingsView`, fixed shared Y-axis negative value clipping in `TimeSeriesPanel`, preserved TOU drafts on geofence creation errors, formatted `JourneysView` timestamps in local timezone, and displayed imperial `ft` elevation on `HomeView`.
- **Security, Auth, Backup & Concurrency Hardening**:
  - `grafana_security.rs`: fixed `\r` line-comment smuggling, non-ASCII dollar-quote tags, non-ASCII-prefixed `E'...'` literals, `SHOW` safe allowlist, and expanded system catalog/function blocklist.
  - `mcp.rs` & `web.rs`: enforced MCP authentication and `device_tokens_enabled` **before** JSON body deserialization (`401`/`403` instead of `422`), hardened CSRF against non-UTF-8 `Origin`/`Sec-Fetch-Site` and spoofed leftmost `X-Forwarded-*`, refused to overwrite unreadable cloud backup configs on `PUT`, and verified `pairing_redeem` uses rightmost `X-Forwarded-For` across multiple headers.
  - `actor.rs`, `token_manager.rs`, `machine.rs`: added `reconcile_lock`, exponential `batch_flush_backoff_until` (eliminates 0ms busy-spin on transient DB errors), unified `spawn_stream_for_account` helper, rejected disabled/deleted accounts during emergency token journal replay while preserving `updated_at` on metadata-only updates, and emitted `CancelUpdate` on `Updating` → `Asleep`/`Offline`.
  - `backup.rs`, `cloud_backup.rs`, `analytics.rs`, `extensions.rs`, `tariffs.rs`, `srtm.rs`: TOCTOU-safe `open_regular_readonly`, `create_new(true)` temp backups, `.dump` (`PGDMP`) verify, Google Drive pagination cycle/page/byte caps, DoS year bounds, `to_regclass` guards on optional `tm_*` tables, 732-day TOU loop cap, checked `Decimal` arithmetic, and `+90/+180` SRTM floor clamp.
  - Deployment scripts: `scripts/backup.sh` & `scripts/doctor.sh` switched to mode-`0600` `PGPASSFILE` with password-stripped URIs (IPv6, Unix socket, SSL params, zero `ps` argv leak); `teslamate-rs/rootfs/run.sh` tracks temporary `SUPERUSER` until exit; read-only container default dashboards path moved to `/backups/dashboards`; `setup-postgres.sh` preserves existing `ENCRYPTION_KEY` unless `--encryption-key` is explicitly passed and comments out stale `DATABASE_URL`; `install-binary.sh` adapts `ProtectHome` & `WorkingDirectory`; `run-macos.sh` supports repo-local `.env` and `PATH` binary fallback.
- **Docs & Test Coverage**:
  - Updated `README.md`, `README.zh-CN.md`, `docs/FAQ.md`, `docs/FAQ.zh-CN.md`, and `teslamate-rs/DOCS.md` (`14` `tm_*` tables, `DATABASE_POOL_SIZE` default `6`, `HTTP_UNIX_SOCKET` / `TRUST_PROXY_HEADERS`, HA Add-on SSL/auth options, exact `460,073 B` / `449.3 KiB` Brotli-11 size).
  - Added regression tests covering SQL sandbox bypasses, MCP auth-before-parse, CSRF/WS origin guards, `VerifiedTokenCache` TTL/clear, token expiry & emergency journal roundtrip, MQTT clearing & malformed payloads, backup zero-byte/corrupt-gzip/symlink/PGDMP checks, delayed stream frames, year/TOU/SRTM bounds.

## 0.9.3

- **Upstream TeslaMate `v4.6.0` Full Parity (`UPSTREAM_COMMIT` @ `4599ea59`, 109 Ecto Migrations)**:
  - **Stream Blind, Garbled Frame & Silence Fallback (`#6106` & `#5742`)**: Added `StreamBlindKind` (`Connection`, `Garbled`, `TooManyDisconnects`, `TokensExpired`), `StreamBlindReason` (+ `Silent`), `is_stream_reliable()`, and `notice_silence`; only valid CSV telemetry frames reset the 30s deadline while unparseable `data:update` frames trip `Blind(Garbled)` at 5 frames, `Suspended` falls back to `FetchVehicleData` when `!is_stream_reliable()`, `in_service` stops streaming cleanly so online return reconnects (`#5742`), and `run_stream_supervisor` emits `Blind` on token-refresh backoff.
  - **Deterministic Same-Timestamp Drive Odometer Bounds (`#6100` & `#5881`)**: Aligned `close_drive_aggregate.sql` `odo` subquery to `first_value(p.odometer) OVER w` / `last_value(p.odometer) OVER w` ordered by `(p.date ASC, p.id ASC)` matching range and elevation windows.
  - **Built-in Dashboard SQL Sync (`#6126` & `#5928`)**: Synced `battery-health.json` (`ideal_per_rated`, `MaxRangeNew`, `CROSS JOIN LATERAL` + `NULLIF` zero-division guard), `overview.json` (panels 10/11 `CROSS JOIN LATERAL` with `'infinity'` upper bound), and `internal/charge-details.json` (`Duration` single `OFFSET 0` subquery).
- **11M+-Row PostgreSQL 19 Query Plans & Single-Tx Safety (`tm-db`)**:
  - Enforced official partial B-Tree predicates (`AND ideal_battery_range_km IS NOT NULL`) on `get_latest_position` (`0.019 ms`), `get_overview_stats` (`0.771 ms`), and a bounded `[pos.date, pos.date + 1h]` tail window + `positions_car_date_tpms_idx` Index-Only Backward Scan (`0.548 ms`, `Heap Fetches: 0`) on `get_latest_vehicle_snapshot`.
  - Added closed upper/lower `p.date` BRIN bounds across `close_drive_aggregate.sql`, `get_footprint`, `get_drive_telemetry`, `get_drive_speed_bands`, and `get_journey_route`; rewrote `list_stale_open_drive_ids` with `LEFT JOIN LATERAL` (`0.136 ms`/drive); batched `upsert_weather_batch` via single `UNNEST`; and ran `apply_tou_cost_for_charge_with_rules` on a single `&mut *tx` connection to prevent pool starvation.
  - Hardened `grafana_security.rs` to block PostgreSQL Unicode escape literals/identifiers (`U&'...'`, `U&"..."`, `UESCAPE`), `tm_cloud_backup`, `pg_current_logfile`, `pg_export_snapshot`, `pg_advisory_*`, and `*_to_xmlschema` / `cursor_to_xml*`.
- **2-Worker Tokio Zero-Blocking Offload, Scale-to-Zero & API Fixes (`tm-io`, `tm-crypto-api`, `tm-bin`)**:
  - Offloaded 25.9 MB SRTM1 `GzDecoder` streaming decompression + `sync_all()`, Grafana Brotli/JSON normalization + `>= 16 KB` Gzip, FastCDC chunk Gzip + AES-256-GCM + SHA-256 verify, and `>= 32 KB` API JSON Gzip to `tokio::task::spawn_blocking`; switched `CachedNorm` LRU timestamps to lock-free `AtomicU64`.
  - Switched `tm-io::mqtt` TLS roots to `webpki-roots` (`0.26`) with lazy offline queue allocation (`-74 KB` idle RSS), guarded Unix socket startup with active `UnixStream::connect` liveness checks, and gated monthly report push checks in memory so sleeping cars fire **0 DB queries** (`PgPool` `min_connections = 0`).
  - Applied `filter_charge_rows` on `/api/charges`, content-hashed `ETag` on `/api/grafana/dashboards/{uid}`, `-840..=840` `tz_offset` clamping, sanitized DB errors, WebSocket `Lagged` full-snapshot resync, `q=0` `Accept-Encoding` + weak `ETag` asset handling, `.json` MIME type, OAuth `400 invalid_grant` `Unauthorized` classification, and HTTP-date `Retry-After` parsing.
- **Web Cockpit Rendering, Inline TOU Geofences & Reconnect Polish (`web/`, `tm-db`)**:
  - Switched `GeofencesView` and `ChargeDetailPanel` decimal inputs (`cost_per_unit`, `session_fee`, `latitude`, `longitude`, TOU `cost_per_kwh`) to string-draft `inputMode="decimal"` controls with fullwidth `。` normalization so multi-decimal rates (`0.53`, `0.3088`, `0.50`) never lose intermediate decimal points, embedded 2-tier/3-tier **Time-of-Use (Peak/Flat/Valley)** configuration directly inside both New and Edit Geofence forms with weekday/weekend masks, and synced historical `drives`/`charging_processes` geofence links + retroactive TOU/flat cost backfill (`sync_all_geofence_relations`, `backfill_unpriced_geofence_costs_in_tz`) and `charging-stats.json` / `charges.json` cost aggregation & decimal filter guards (plus 10,080-slot weekday-minute TOU overlap validation, `00:00->00:00` 24h tariff support, `tm_manual_charge_costs` manual cost lock & clear, zero-activity `session_fee` protection, background startup geofence/TOU backfill, and live sleeping-car geofence broadcasts).
  - Vertically centered `StatPanel` KPI value blocks across Year in Review, Monthly Report, and Drive/Charge Details; switched `XyChartPanel` to lazy hover tooltip formatting + ECharts `large: true` (`largeThreshold: 2000`), quantized/debounced `TimeSeriesPanel` `ResizeObserver` (`32px` / `120ms`), decoupled `GeofencesView` from 500ms live-telemetry re-renders via `getLiveSummariesSnapshot()`, added `reqSeqRef` race guards in `DataManagementView`, and added instant `visibilitychange` foreground WebSocket reconnect.
- **Round-3 Swarm Audit Hardening & CI/Release Fixes**:
  - Guarded all 15 built-in dashboard divisions with `NULLIF(..., 0)`, fixed `format_tz_offset` POSIX sign inversion and 4-pass dependent Grafana template variables, hardened `grafana_security` (`E'...'` lexer boundary + `MERGE INTO` DML blocking while allowing `WITH merge AS` CTEs), enforced `(host, port)` CSRF authority matching, pinned DNS resolution on S3/WebDAV cloud backup endpoints against DNS-rebinding SSRF + S3 `list_existing_chunks` SigV4 query signing, wired live MQTT HA discovery unit updates (`mqtt_units_tx`), decoupled `OsmMap` static polyline mounts from 500ms live marker ticks, and removed ECharts tooltip `backdrop-filter` GPU compositing overhead.
  - Fixed `CI / db-integration` by lazily ensuring `public.tm_manual_charge_costs` exists before `sync_all_geofence_relations` / `update_charge_cost_opt` without touching `public.schema_migrations`, and migrated `darwin-arm64` release builds onto `macos-26-intel` cross-compilation (`aarch64-apple-darwin`) to eliminate hosted ARM64 runner queue starvation.

## 0.9.2

- **Automotive Cockpit UI Overhaul**: Refined 12px/8px layered design tokens across all 6 palettes (Light & OLED Dark), custom automotive battery SoC gauge with charge-limit tick & cold-lock indicator, sidebar mini SoC progress bar, frosted glass sticky headers/modals, gradient sparklines, and flexbox responsive mobile data cards.
- **Storage Performance & Zero-SSD-Wear Engine (`tm-db` & Built-in Dashboards)**:
  - Restored targeted partial B-Tree & covering indexes on `public.positions` (`positions_drive_id_date_btree_idx`, `positions_missing_elev_drive_idx`, `positions_parked_car_date_idx`, `positions_car_date_tpms_idx`) and short-circuited `get_terrain_elevation_drives` / `get_positions_without_elevation`, eliminating `15.28s` single-drive SRTM backfill scans and hourly 10-day re-scan loops.
  - Rewrote all 6 cross-column `OR` full-table-scan queries across `trip.json`, `charging-stats.json`, `efficiency.json`, and `statistics.json` into index-backed `UNION ALL` CTEs (`10.54s` / `9.08s` -> `<15ms`), added SQL-side pre-decimation to `get_footprint`, and enabled `SET LOCAL work_mem = '16MB'` in read-only analytics transactions to prevent `pgsql_tmp` SSD sort spills.
  - Separated real-time write (`pool`) and read-only analytics (`analytics_pool`) connection pools; added `ParkedPositionGate` stationary deadband coalescing, 60s `public.drives` MVCC update throttling, `IS DISTINCT FROM` no-op write suppression on `cars`/`addresses`/`tm_accounts`/`tm_car_accounts`, and `VerifiedTokenCache` + 15-minute `tm_device_tokens` touch throttling.
  - Preserved `tm_journey_drives` links during `merge_drives`, wrapped TOU tariff cost updates in `FOR NO KEY UPDATE` transactions, and guarded `drives.sql` against division-by-zero.
- **Core State Machine, Anti-Vampire-Drain & OAuth Singleflight (`tm-core`, `tm-crypto-api`, `tm-bin`)**:
  - Extracted `token_manager.rs` with `TokenRefreshMode::FailedToken` singleflight deduplication, bounded DB retry, and Cloak-encrypted `0o600` emergency journal fallback so rotated single-use Tesla `refresh_token`s are never lost.
  - Added exponential backoff for streaming `TokenExpired` events, aligned streaming `401` retry threshold (`>= 5`) with REST polling, prevented `control:hello` from prematurely promoting `PreOnlineCheck::Probing` before real telemetry frames, bounded offline `Charging`/`Updating` polling to 30 minutes, and added wall-clock future-timestamp guards.
  - Zeroized `Vault` keys on drop, enforced canonical DER TLV checks, decoupled WebSocket `Ping`/`Pong` keepalives from telemetry data timeouts, and implemented `MQTT_TLS_ACCEPT_INVALID_CERTS` + constant-memory idempotent TeslaFi CSV streaming import.
- **Security & Deployment Hardening**:
  - Extracted `grafana_security.rs` with nested `/* */` & `$tag$` SQL lexing, restricted table/superuser-function blocklist, and single-pass declared variable substitution; removed PostgreSQL `SUPERUSER` from runtime database roles.
  - Hardened `web_push.rs` with DNS-pinned redirect-disabled HTTP delivery and IPv4-mapped IPv6/CGNAT/link-local SSRF guards, isolated `PairingRateLimiter` per client, enforced strict Bearer header validation & `TRUST_PROXY_HEADERS` CSRF checks, and switched `Dockerfile` to non-root UID `10001`.

## 0.9.1

- **Supply-Chain & Zero-Trust Verification**:
  - **SLSA Build Provenance Attestations**: Signed via `actions/attest-build-provenance@v2` (GitHub OIDC) for the multi-arch GHCR container image, both Home Assistant Add-on images (`amd64`/`aarch64`), all 6 native binaries, the CycloneDX 1.5 SBOM, and `SHA256SUMS`.
  - **Downloadable CycloneDX 1.5 SBOM**: Generated from `Cargo.lock` and `web/package-lock.json` via stdlib-only `scripts/generate-sbom.py` and attached to GitHub Releases.
  - **Automated CI Outbound-URL Audit & Dependency Gate**: Added `scripts/audit-outbound.py` (enforces allowlist of all external URL literals + zero inline `<script>` tags), `cargo tree` active-graph invariants, and RustSec `cargo-audit` in `.github/workflows/ci.yml`.
  - **Bilingual `SECURITY.md`**: Added complete outbound network inventory, 10-second verification commands, zero-token read-only trial guide, and private vulnerability reporting policy.
- **Security Hardening**:
  - **Strict CSP & HTTP Security Headers**: Extracted inline theme bootstrap into `/theme-init.js` and enforced `Content-Security-Policy` (`script-src 'self'`, `connect-src 'self'`, `object-src 'none'`, zero inline scripts/no `eval`), `X-Content-Type-Options: nosniff`, `Referrer-Policy: strict-origin-when-cross-origin`, and `Permissions-Policy`.
  - **Upgraded `rumqttc` `0.24` → `0.25` (`use-rustls-no-provider`)**: Moved MQTT TLS onto `tokio-rustls 0.26` + `rustls 0.23.49` + `rustls-webpki 0.103.17` (pure `ring`, zero `aws-lc-rs`), eliminating legacy `rustls 0.22` advisories (`RUSTSEC-2026-0346`, `RUSTSEC-2026-0349`).
- **Documentation & Architecture**:
  - Added crisp English & Simplified Chinese SVG architecture overview diagrams (`docs/architecture.svg`, `docs/architecture.zh-CN.svg`).

## 0.9.0

- **Modular Feature Suite (All Independently Toggleable in Settings → Features)**:
  - **Persisted Feature Flags (`public.tm_feature_prefs`)**: Every optional module can be toggled on or off live from PostgreSQL with no restart required. Security-sensitive services (`mcp_enabled`, `web_push_enabled`) default to `false` (OFF).
  - **Re-Park / Reposition Drive Collapsing**: Fold short moves occurring shortly after parking (configurable gap minutes & max distance km) into the preceding drive/arrival count across Home, Drives list, Monthly Report, Year in Review, and Frequent Places while preserving exact totals for distance, duration, and energy.
  - **Home Cockpit Enhancements**: Interactive 24h Day Timeline drawer (state bar, wakeup counts, clickable drive/charge segments), 90-day Temperature & Efficiency summary card, TPMS low-pressure alert badge with `7d`/`30d`/`90d` history shortcuts, and customizable Bento card ordering (`↑`/`↓`).
  - **Multi-Leg Journeys & Auto-Suggestions**: Group consecutive drives into named journeys (`tm_journeys` / `tm_journey_drives`) with aggregated stats, charging totals, route map preview, edit/delete, and automatic multi-leg trip suggestions.
  - **Year in Review & Battery Degradation Forecast**: Annual recap view with active days, longest streak, 12-month charts, charging split, records, top places, and annual battery snapshot; Battery Health dashboard forecast strip showing `%/year`, `%/10k km`, 100k/200k km capacity projections, and 80% SoH estimate.
  - **Frequent Places Customizations**: Pin Home at top, hide places, rename/merge places by custom alias, and override charging category (`auto`/`home`/`supercharger`/`other`) across Monthly Report and Year in Review (`tm_place_overrides`).
  - **Cached Weather (`Open-Meteo` ~0.1° Grid)**: Fetches and caches hourly weather per rounded grid cell (`tm_weather_cache`) without sending exact coordinates.
  - **Portrait PNG Share Cards**: Pure HTML5 Canvas (`1080 × 1620`) recap cards with route silhouettes and mini bar charts for Drive Details, Journeys, Monthly Report, and Year in Review, supporting download and Web Share API.
  - **Read-Only MCP Server (`POST /mcp`)**: Stateless JSON-RPC 2.0 Streamable HTTP endpoint (default OFF) with 8 read-only tools, strict Bearer token / Basic Auth enforcement, automatic VIN and GPS coordinate stripping, and 50-item list caps.
  - **Pure-Rust Web Push Notifications**: Zero-OpenSSL VAPID ES256 + RFC 8291 `aes128gcm` push encryption (`ring 0.17`) with HTTPS/SSRF endpoint validation, minimal `sw.js` service worker, event-driven drive completion summaries, monthly report reminders on the 1st, and optional parking drain alerts.
  - **Multi-Device Read-Only Tokens & One-Time Pairing Codes**: SHA-256 hashed scoped tokens (`readonly` / `mcp`) with per-device revocation, least-privilege route enforcement, and rate-limited expiring pairing codes (`POST /api/auth/pair/redeem`).
  - **Collapsible Settings Sections**: Persistent expand/collapse state across General, Account, Features, and Advanced settings tabs.
- **API & Deployment**:
  - Serialized `rust_decimal::Decimal` API fields as JSON numbers (`serde-float`) with defensive frontend numeric coercion.
  - Added optional `--http-unix-socket` / `HTTP_UNIX_SOCKET` listener support for reverse-proxy deployments without opening a local TCP port.

## 0.8.2

- **Core & Data Integrity (`system-review.md` 10 Fixes)**:
  - **Cloud Backup Encryption & Manifest Integrity**: Isolated chunk namespaces by encryption mode and key ID (`plain__{hash}` / `enc-{kid}__{hash}`) with manifest v2 (`manifest_version`, `chunk_format`, `key_id`, `chunk_refs`, `total_sha256`; existing v1 snapshots remain readable); enforced strict chunk-count, key-check, and full-stream SHA-256 verification on verify/download and aborted `prune_unreferenced_chunks` on invalid manifests.
  - **Resilient Vehicle Supervision**: Propagated DB errors in `try_recompute_car_bindings`, `try_sync_cars_from_api`, and `try_reconcile_vehicles` so transient DB outages keep running actors/bindings intact, added exponential backoff (`30s`–`1800s`) in `start_vehicle_supervisor`, and logged `batcher.flush()` failures on `CarActorCmd::Stop`/shutdown.
  - **Active Session Orphan Guards**: Excluded active actor IDs (`AppState.active_drives` / `active_charges`) and sessions with samples inside 30 minutes from orphan reports/repairs (`*_excluding`), rechecked `FOR UPDATE` inside transactions, returned `skipped` counts, and displayed affected IDs + skipped totals in `DataManagementView`.
  - **Accurate `merge_charges`**: Replaced non-negative clamping with zero-based monotonic per-segment `charge_energy_added` normalization (`normalize_segment_energy`), pre-computed intra-segment phase-corrected `charge_energy_used` (`complete_charging_process_with_energy_used`) to eliminate idle-gap power integration, and enforced pre-commit rollback invariants.
  - **Time-of-Use Boundary Splitting & DST Zone Lookup**: Added `compute_tou_cost_spans` to split energy intervals at tariff boundaries, local midnight/weekday changes, and DST transitions via PostgreSQL `pg_timezone_names` (`apply_tou_cost_for_charge_in_tz` / `recalculate_geofence_tou_costs_in_tz`).
  - **Charge Cost Editor Safety & Validation**: Split `totalDraft`/`rateDraft` in `ChargeDetailPanel` with live total preview and disabled empty/negative saves; validated `update_charge_cost` backend inputs (HTTP `400` on empty/negative/zero-energy per-kWh).
  - **Full-Timeline Telemetry & Streaming GPX**: Removed `LIMIT 25000` from `get_drive_telemetry` and `get_charge_telemetry` using extrema-preserving sampling (`select_extrema_indices` above `20,000` pts with `total_points`/`sampled`), and rewrote `drive_gpx` to stream all points via 2,000-row keyset pagination (`fetch_drive_gpx_page`).
  - **Filter-Aligned CSV Exports**: Passed active time range (default `90d`), `geofence_ids`, location `q`, drive distance/speed/efficiency, and charge type/min-cost/min-duration filters from `GrafanaDashboardView` to `/api/drives/export.csv` and `/api/charges/export.csv`.
  - **DB Integration & CI**: Updated `db_integration.rs` poison-row test (`inserted == 2`), isolated per-test DB names + Unix-socket `PGHOST` support, added `system_review_regressions_hold`, and added a `postgres:17` `db-integration` job in `.github/workflows/ci.yml`.
- **Dashboard Accuracy, Charts & Resilience (`review.md` Fixes)**: Extracted shared extrema/null-gap compaction (`grafana_engine.rs` & `downsample.ts`), added request cancellation / stale-response guards and explicit error/retry states across `HomeView`, `DetailAndReportViews`, and `GrafanaDashboardView`, and added `LazyEChart` load-error recovery.
- **Packaging, Deploy & Docs**: Published 6-platform native release binaries (`linux-amd64/arm64/armv7`, `darwin-arm64/amd64`, `windows-amd64.exe`) and `linux/arm/v7` Docker images alongside bilingual FAQ, PG 19 architecture diagrams, and hardened deploy scripts.

## 0.8.1

- **Decode Binary Tesla Streaming WebSocket Frames (`tm-crypto-api`)**: Added `decode_ws_envelope` so `Message::Binary` telemetry frames from Tesla's Streaming API are decoded identically to `Message::Text` frames instead of being silently dropped.
- **SRTM Silence Fallback & Instant Terrain Backfill**: Added `should_use_srtm` in `actor.rs` to look up cached local SRTM `.hgt` elevations inline when streaming has been silent (`>60s` without frames), reduced startup terrain backfill delay (`30s` → `5s`) and fallback poll interval (`6h` → `1h`), woke `run_terrain_worker` immediately on drive close (`terrain_notify`), and cleared `grafana.cache` whenever backfill stores new elevations.
- **Bilingual Documentation & Screenshot Refresh**: Overhauled English-first `README.md`, synced `README.zh-CN.md`, updated `DOCS.md` and `install.sh`, and refreshed 12 WebP screenshots showcasing all 6 Light/Dark themes, `Tire Pressure`, `Battery Health`, `Database Information`, Theme/Density settings, and mobile responsiveness.

## 0.8.0

- **Time-of-Use (TOU) Geofence Tariffs (Issue #4454)**: Added non-intrusive `tm_geofence_tariffs` table (foreign-key `ON DELETE CASCADE`), overnight-capable segment billing (`crates/tm-db/src/tariffs.rs`), automatic cost application on charge completion in `actor.rs`, `GET/PUT /api/geofences/{id}/tariffs` with validation and historical recalculation, and an in-form TOU editor in `GeofencesView` (including a one-click 22:00–08:00 peak/off-peak preset).
- **Live MQTT / Home Assistant Status (Issue #5639)**: Tracked broker connectivity, host/port, HA discovery flag, last publish timestamp, and last error in `tm-io::MqttStatus`, exposed `mqtt_status` via `/api/bootstrap`, and rendered live status indicators in `SettingsView` and the sidebar footer.
- **25th Built-in Dashboard (`Tire Pressure`) & Trip Charging Stops**: Added upstream `tire-pressure.json` (PR #5867) with sidebar navigation icon and ZH/EN localization, and overlaid `⚡` charging-stop markers on the `Trip` geomap (Issue #4994).
- **Upstream Core, SQL & Geocoder Fixes**: Replaced `first_value`/`last_value` window sort in `close_drive_aggregate.sql` with `MIN`/`MAX` odometer (PR #5637); honored `retry_after` on `StreamInactive` in `Suspended` (PR #6087); clamped `RecordOfflineCharge` `start_snapshot` timestamps `>= last_stream_ts_ms` (PR #6092); added `OFFSET 0` planner fences in `charges.json` & `battery-health.json` (PR #5928); computed `Ø Speed` from `drives` in `drive-details.json` (PR #5499); normalized blank Nominatim address strings to `NULL` in `geocoder.rs` plus a frontend leading-comma guard to eliminate `, City` artifacts.
- **6 Harmonious Themes, Larger Typography & Database Info Layout**: Refined 6 cohesive Light/Dark palettes (`default`, `graphite`, `ocean` Sea Salt Mist, `forest` Matcha Mint, `sunset` Peach Macaron, plus new `lavender` Macaron Lavender), enlarged base `rem`/`--tm-fs-*` typography for `compact` and `comfortable` modes, added a 3rd `large` (Easy Reading) density mode, and re-laid out `database-info.json` (`jchmDbInfo`) with explicit titles, full-width `Indexes` & SQL statement tables, and ellipsis clipping with hover tooltips (`.gf-cell-clip`).
- **macOS Local Runner**: Updated `deploy/run-macos.sh` to prefer Homebrew `postgresql@19` and `postgresql@18` binaries ahead of `postgresql@17`.

## 0.7.5

- **GPX 1.1 & CSV Track/Record Exports**: Added `GET /api/drives/{id}/gpx` (WGS-84 track points with `<ele>`, UTC `<time>`, and `<tm:speed_kmh>`/`<tm:power_kw>`/`<tm:soc>` extensions) plus toolbar download buttons on Drive Details and native Drive views, and UTF-8 BOM RFC-4180 CSV exports (`GET /api/drives/export.csv` and `GET /api/charges/export.csv`) with toolbar buttons on Drives (`Y8upc6ZRk`) and Charges (`TSmNYvRRk`).
- **Health Probes, Graceful WS Close & Optional Basic Auth**: Added `/health` and DB-checked `/health/ready` readiness probes (503 on failure/timeout) with Docker/Compose `HEALTHCHECK`, clean WebSocket `Close` frames on shutdown, and optional HTTP Basic Auth (`AUTH_USERNAME` / `AUTH_PASSWORD`, keeping health endpoints exempt).
- **Dashboard `ETag` Caching & Asset Optimization**: Added monotonic `catalog_version` `ETag` / `304 Not Modified` negotiation on `/api/grafana/dashboards` and `/api/grafana/dashboards/{uid}`, skipped redundant Brotli compression on pre-compressed images/fonts (`.webp`/`.png`/`.jpg`/`.woff2`), enabled Bulma PurgeCSS (`453 kB` → `376.7 kB`), and lazy-loaded `SettingsView` & `GeofencesView` (`index.js` `198 kB` → `142.9 kB`).
- **Faster Multi-Arch CI, Release Binaries & One-Line Installer**: Added `cargo-chef` dependency layer caching in `Dockerfile`, switched CI `linux/arm64` builds to native `ubuntu-24.04-arm` runners (no QEMU emulation), attached prebuilt Linux `amd64`/`arm64` static binaries + `.sha256` checksums to tagged Releases, and added `scripts/install.sh`.

## 0.7.4

- **Cockpit Surface Depth & Native UI Polish**: Added subtle architectural sidebar tints and dual-layer light elevation (`web/src/styles/themes/_light.scss`), subtle top specular inner highlight on dark cards (`web/src/styles/themes/_dark.scss`), native `scrollbar-color` / `::selection`, unified `.select` chevrons, crisp `:focus-visible` outlines, tactile active press scaling, and arrow-animated `<details.box>` + blurred `<dialog>` overlays.
- **Sidebar & Mode-Aware Settings Controls**: Added hardware LED glow on the live WebSocket indicator and state dots on the sidebar vehicle switcher, fixed `64px` collapsed sidebar footer icon stacking, upgraded theme swatch cards to preview active Light/Dark colors with `✓` indicators, and unified segmented controls (`.tm-segmented`) and `.tabs.is-boxed`.
- **Refined HomeView & Activity Lists**: Replaced text-only car status with semantic `.tm-state-badge` pills (charging green, driving info-blue), added quick-action button icons and card footer divider, added corner icons on Bento KPI cards with clean loading states, and de-cluttered Recent Drives/Charges into breathable icon rows with charger badges and hover arrows.
- **Uncluttered Dashboard Header, Tables & Charts**: Collapsed custom datetime inputs behind a `Custom` / `自定义` toggle pill in `TimeRangeBar`, styled query timing as a toolbar pill, replaced Unicode map fullscreen button with crisp inline SVGs, upgraded sticky sortable table headers with `aria-sort` and `⇅`/`▲`/`▼` indicators, and enabled `tabular-nums` + backdrop blur on ECharts tooltips.

## 0.7.3

- **4.1 MB Idle Memory & Compressed Cache**: Replaced eager startup JSON parsing of all 24 built-in dashboards with a compile-time metadata catalog (`BUILTIN_DASHBOARDS`), added lazy Brotli normalization (`MAX_NORM_ENTRIES=4`, `180s` TTL), gzip-compressed `DashCache` storage, and periodic allocator memory trimming (`14.8 MB` → `4.1 MB` idle physical footprint; `11.0 MB` after 5× heavy 1-year queries).
- **API Gzip & Single-Request HomeView**: Added automatic gzip compression middleware on `/api/*` JSON responses (`Visited` wire transfer `-84.1%`) and consolidated HomeView's 4 initial requests into a single `/api/home-summary` endpoint (`~145 KB` → `2.8 KB` gzip wire, `9.6–35.6 ms` steady-state).
- **1-Year PostgreSQL Query Speedups**: Accelerated `Drive Details` (`zm7wN6Zgz`, `drive_id=all`) to `124 ms` cold (`5.5×`), `Drive Stats` (`_7WkNSyWk` P36 `drive_id IS NOT NULL` + float8) to `135 ms` (`3.2×`), `Projected Range` (`riqUfXgRz` single-pass 3-panel scan) to `136 ms` (`2.6×`, `1.1 ms` cached), and `Charge Level` (`WopVO_mgz` direct UTC binning + adaptive bucket) to `286 ms`.
- **Frontend Bundle Pruning & Strict Lazy ECharts**: Pruned unused Bulma grid/helper Sass modules (`-33.0%` raw CSS, `-19.0%` Brotli CSS) and unified `LazyEChart` so the `648 KB` ECharts chunk never loads on HomeView (`#/`).
- **UI Polish, Docs & CI Resilience**: Centered collapsed sidebar vehicle thumbnail, hid closed confirmation dialog, overhauled bilingual README with theme showcase, and routed CI Buildx/QEMU image pulls through `mirror.gcr.io`.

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
