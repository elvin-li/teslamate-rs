use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, Query, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Utc};
use futures_util::stream;
use rust_decimal::Decimal;
use rust_decimal::prelude::FromPrimitive;
use serde::{Deserialize, Serialize};
use tm_core::CarSettings;
use tm_crypto_api::oauth::{jwt_expiry_unix, token_region};
use tm_db::accounts::{
    create_account, delete_account, get_account, list_accounts, list_car_account_bindings,
    set_car_account_override, update_account,
};
use tm_db::analytics::{
    DrivesFilter, HomeSummaryResponse, get_battery_health_v2, get_charge_telemetry,
    get_drive_speed_bands, get_drive_telemetry, get_footprint, get_frequent_places,
    get_home_summary, get_monthly_report, list_charges, list_drives, list_drives_picker,
    list_incomplete_records, summarize_charge_rows, update_charge_cost,
};
use tm_db::maintenance::{
    MaintenanceReport, MergeCarsResult, MergeChargesResult, MergeDrivesResult, delete_charges,
    delete_drives, get_maintenance_report, merge_cars, merge_charges, merge_drives,
    repair_orphan_charges, repair_orphan_drives,
};
use tm_db::queries::{
    CarSettingsPatch, GeofenceInput, SettingsPatch, create_geofence, create_or_resume_import_run,
    delete_geofence, finish_import_run, get_global_settings, get_latest_import_run, get_tokens,
    list_cars_with_settings, list_completed_import_files, list_geofences,
    mark_import_file_checkpoint, record_import_rejection, update_car_settings, update_geofence,
    update_global_settings,
};
use tm_db::{NewPosition, PositionBatcher};
use tm_io::{list_importable_csv_files, parse_teslafi_csv_reader};

use crate::actor::{AppState, CarActorCmd};
use crate::assets;
use crate::backup::{
    BackupFileInfo, BackupVerifyResult, create_backup_blocking, delete_backup, list_backups,
    resolve_pg_dump_bin, validate_backup_filename, verify_backup_blocking,
};
use crate::cloud_backup::{
    CloudBackupConfigPatch, CloudBackupProgress, CloudSnapshotManifest, MaskedCloudBackupConfig,
    RemoteStorage, decode_chunk, load_config as load_cloud_config, run_incremental_cloud_backup,
    save_config as save_cloud_config,
};
use crate::grafana_store::DashboardListItem;
use tm_db::grafana_engine::{GrafanaQueryRequest, NormalizedDashboard};

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/bootstrap", get(bootstrap))
        .route("/api/home-summary", get(home_summary))
        .route("/api/cars/{id}/live", get(car_live))
        .route("/api/cars/{id}/sleep", post(car_sleep))
        .route("/api/cars/{id}/resume", post(car_resume))
        .route("/api/cars/{id}/settings", patch(patch_car_settings))
        .route("/api/drives", get(drives_list))
        .route("/api/drives/picker", get(drives_picker))
        .route("/api/drives/{id}", get(drive_detail))
        .route("/api/drives/{id}/speed-bands", get(drive_speed_bands))
        .route("/api/charges", get(charges_list))
        .route("/api/charges/{id}/curve", get(charge_curve))
        .route("/api/charges/{id}", patch(patch_charge_cost))
        .route("/api/battery-health", get(battery_health))
        .route("/api/report", get(monthly_report))
        .route("/api/footprint", get(monthly_footprint))
        .route("/api/places", get(frequent_places))
        .route("/api/import/status", get(import_status))
        .route("/api/import/run", post(import_run))
        .route("/api/backups", get(backups_list).post(backups_create))
        .route("/api/backups/{filename}/download", get(backups_download))
        .route("/api/backups/{filename}/verify", post(backups_verify))
        .route("/api/backups/{filename}", delete(backups_delete))
        .route("/api/maintenance/report", get(maintenance_report))
        .route("/api/maintenance/merge-drives", post(maintenance_merge_drives))
        .route("/api/maintenance/merge-charges", post(maintenance_merge_charges))
        .route("/api/maintenance/delete-drives", post(maintenance_delete_drives))
        .route("/api/maintenance/delete-charges", post(maintenance_delete_charges))
        .route("/api/maintenance/repair-orphan-drives", post(maintenance_repair_orphan_drives))
        .route("/api/maintenance/repair-orphan-charges", post(maintenance_repair_orphan_charges))
        .route("/api/maintenance/merge-cars", post(maintenance_merge_cars))
        .route("/api/incomplete", get(incomplete_records))
        .route("/api/geofences", post(post_geofence))
        .route("/api/geofences/{id}", put(put_geofence).delete(del_geofence))
        .route("/api/settings", patch(patch_settings))
        .route("/api/accounts", get(accounts_list).post(accounts_create))
        .route("/api/accounts/{id}", patch(accounts_update).delete(accounts_delete))
        .route("/api/accounts/{id}/refresh", post(accounts_refresh))
        .route("/api/accounts/{id}/sync", post(accounts_sync))
        .route("/api/cars/{id}/account", put(put_car_account))
        .route("/api/grafana/dashboards", get(grafana_dashboards_list))
        .route(
            "/api/grafana/dashboards/{uid}",
            get(grafana_dashboard_get).delete(grafana_dashboard_delete),
        )
        .route("/api/grafana/dashboards/{uid}/query", post(grafana_dashboard_query))
        .route("/api/grafana/sync-upstream", post(grafana_sync_upstream))
        .route("/api/grafana/import", post(grafana_import))
        .route("/api/cloud-backup/config", get(cloud_config_get).put(cloud_config_put))
        .route("/api/cloud-backup/test", post(cloud_test))
        .route("/api/cloud-backup/status", get(cloud_status))
        .route("/api/cloud-backup/run", post(cloud_run))
        .route("/api/cloud-backup/snapshots", get(cloud_snapshots_list))
        .route("/api/cloud-backup/snapshots/{id}/verify", post(cloud_snapshot_verify))
        .route("/api/cloud-backup/snapshots/{id}/download", get(cloud_snapshot_download))
        .route("/api/cloud-backup/snapshots/{id}", delete(cloud_snapshot_delete))
        .route("/api/cloud-backup/prune", post(cloud_prune))
        .route("/ws/live", get(ws_live))
        .fallback(assets::serve_static)
        .layer(middleware::from_fn(compress_api_json))
        .with_state(state)
}

async fn compress_api_json(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let accepts_gzip = req
        .headers()
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|enc| enc.split(',').any(|p| p.trim().starts_with("gzip")));
    let eligible = accepts_gzip && path.starts_with("/api/") && !path.ends_with("/download");

    let mut res = next.run(req).await;
    if !eligible
        || res.status() != StatusCode::OK
        || res.headers().contains_key(header::CONTENT_ENCODING)
    {
        return res;
    }

    let is_json = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("application/json"));
    if !is_json {
        return res;
    }

    let body = std::mem::replace(res.body_mut(), Body::empty());
    let Ok(raw) = axum::body::to_bytes(body, 16 * 1024 * 1024).await else {
        return res;
    };
    if raw.len() < 1024 {
        *res.body_mut() = Body::from(raw);
        return res;
    }
    if let Ok(gz) = crate::grafana_store::gzip_bytes_fast(&raw)
        && gz.len() < raw.len()
    {
        let headers = res.headers_mut();
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
        if let Ok(len_val) = HeaderValue::from_str(&gz.len().to_string()) {
            headers.insert(header::CONTENT_LENGTH, len_val);
        }
        *res.body_mut() = Body::from(gz);
    } else {
        *res.body_mut() = Body::from(raw);
    }
    res
}

type ApiRes<T> = Result<Json<T>, (StatusCode, String)>;

fn db_err(e: impl std::fmt::Display) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

#[derive(Serialize)]
struct HealthResp {
    status: &'static str,
    brotli_assets_bytes: usize,
}

async fn health() -> Json<HealthResp> {
    Json(HealthResp {
        status: "ok",
        brotli_assets_bytes: assets::TOTAL_BROTLI_BYTES,
    })
}

#[derive(Serialize)]
struct TokenStatusResp {
    has_tokens: bool,
    encryption_configured: bool,
    access_expires_unix: Option<i64>,
    updated_at: Option<String>,
}

async fn build_token_status(state: &AppState) -> TokenStatusResp {
    let row = get_tokens(&state.pool).await.ok().flatten();
    let dec = state.load_decrypted_tokens().await;
    TokenStatusResp {
        has_tokens: row.as_ref().is_some_and(|r| r.refresh.is_some()),
        encryption_configured: state.vault.is_some(),
        access_expires_unix: dec.as_ref().and_then(|(a, _)| jwt_expiry_unix(a)),
        updated_at: row.map(|r| r.updated_at.to_string()),
    }
}

#[derive(Serialize)]
struct AccountCarLink {
    car_id: i16,
    car_name: Option<String>,
    vin: Option<String>,
    remote_eid: i64,
    manual_override: bool,
    active: bool,
    last_seen_at: String,
}

#[derive(Serialize)]
struct AccountSummary {
    id: i32,
    label: String,
    region: String,
    enabled: bool,
    is_primary: bool,
    has_tokens: bool,
    access_expires_unix: Option<i64>,
    last_synced_at: Option<String>,
    last_error: Option<String>,
    updated_at: String,
    cars: Vec<AccountCarLink>,
}

async fn build_account_summaries(state: &AppState) -> Vec<AccountSummary> {
    let accounts = list_accounts(&state.pool).await.unwrap_or_default();
    let bindings = list_car_account_bindings(&state.pool).await.unwrap_or_default();
    let cars = list_cars_with_settings(&state.pool).await.unwrap_or_default();
    let active_map = state.car_bindings.read().await.clone();

    let car_info: HashMap<i16, (Option<String>, Option<String>)> = cars
        .into_iter()
        .map(|c| (c.car.id, (c.car.name, Some(c.car.vin))))
        .collect();

    let mut out = Vec::with_capacity(accounts.len());
    for acc in accounts {
        let dec = state.decrypt_account_tokens(acc.id).await;
        let cars_for_acc = bindings
            .iter()
            .filter(|b| b.account_id == acc.id)
            .map(|b| {
                let (car_name, vin) = car_info
                    .get(&b.car_id)
                    .cloned()
                    .unwrap_or((None, None));
                AccountCarLink {
                    car_id: b.car_id,
                    car_name,
                    vin,
                    remote_eid: b.remote_eid,
                    manual_override: b.manual_override,
                    active: active_map
                        .get(&b.car_id)
                        .is_some_and(|ab| ab.account_id == acc.id),
                    last_seen_at: format!("{}Z", b.last_seen_at.format("%Y-%m-%dT%H:%M:%S")),
                }
            })
            .collect();
        out.push(AccountSummary {
            id: acc.id,
            label: acc.label,
            region: acc.region,
            enabled: acc.enabled,
            is_primary: acc.is_primary,
            has_tokens: acc.refresh.is_some(),
            access_expires_unix: dec.and_then(|p| p.exp_unix),
            last_synced_at: acc
                .last_synced_at
                .map(|t| format!("{}Z", t.format("%Y-%m-%dT%H:%M:%S"))),
            last_error: acc.last_error,
            updated_at: acc.updated_at.to_string(),
            cars: cars_for_acc,
        });
    }
    out
}

async fn bootstrap(State(state): State<Arc<AppState>>) -> ApiRes<serde_json::Value> {
    let settings = get_global_settings(&state.pool).await.map_err(db_err)?;
    let cars = list_cars_with_settings(&state.pool).await.map_err(db_err)?;
    let geofences = list_geofences(&state.pool).await.map_err(db_err)?;
    let summaries_map = state.summaries.read().await.clone();
    let summaries: HashMap<String, _> = summaries_map
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    let token_status = build_token_status(&state).await;
    let accounts = build_account_summaries(&state).await;

    Ok(Json(serde_json::json!({
        "settings": settings,
        "cars": cars,
        "geofences": geofences,
        "summaries": summaries,
        "token_status": token_status,
        "accounts": accounts,
    })))
}

async fn car_live(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i16>,
) -> ApiRes<tm_core::VehicleSummary> {
    let map = state.summaries.read().await;
    let sum = map
        .get(&id)
        .cloned()
        .ok_or((StatusCode::NOT_FOUND, format!("car {id} not found")))?;
    Ok(Json(sum))
}

async fn car_sleep(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i16>,
) -> ApiRes<serde_json::Value> {
    if let Some(tx) = state.car_cmds.read().await.get(&id).cloned() {
        let _ = tx.send(CarActorCmd::SuspendLogging).await;
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn car_resume(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i16>,
) -> ApiRes<serde_json::Value> {
    if let Some(tx) = state.car_cmds.read().await.get(&id).cloned() {
        let _ = tx.send(CarActorCmd::ResumeLogging).await;
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn patch_car_settings(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i16>,
    Json(patch): Json<CarSettingsPatch>,
) -> ApiRes<tm_db::types::CarSettingsRow> {
    let updated = update_car_settings(&state.pool, id, &patch)
        .await
        .map_err(db_err)?;
    if let Some(tx) = state.car_cmds.read().await.get(&id).cloned() {
        let _ = tx
            .send(CarActorCmd::UpdateSettings(CarSettings {
                suspend_min: updated.suspend_min,
                suspend_after_idle_min: updated.suspend_after_idle_min,
                req_not_unlocked: updated.req_not_unlocked,
                free_supercharging: updated.free_supercharging,
                use_streaming_api: updated.use_streaming_api,
                lfp_battery: updated.lfp_battery,
            }))
            .await;
    }
    if patch.enabled.is_some() {
        state.reconcile_vehicles(false).await;
    }
    Ok(Json(updated))
}

#[derive(Deserialize)]
struct DrivesQuery {
    car_id: i16,
    from: Option<String>,
    to: Option<String>,
    range: Option<String>,
    geofence_id: Option<i32>,
    q: Option<String>,
    include_reduced_range: Option<bool>,
}

fn parse_dt_bound(s: &str, default_end: bool) -> Option<NaiveDateTime> {
    let trimmed = s.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.naive_utc());
    }
    if let Ok(dt) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S") {
        return Some(dt);
    }
    let date_prefix = trimmed.get(..10).unwrap_or(trimmed);
    NaiveDate::parse_from_str(date_prefix, "%Y-%m-%d")
        .ok()
        .and_then(|d| if default_end { d.and_hms_opt(23, 59, 59) } else { d.and_hms_opt(0, 0, 0) })
}

fn parse_range(from: Option<&str>, to: Option<&str>) -> (NaiveDateTime, NaiveDateTime) {
    let now = Utc::now().naive_utc();
    let start = from
        .and_then(|s| parse_dt_bound(s, false))
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(2008, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap());
    let end = to
        .and_then(|s| parse_dt_bound(s, true))
        .unwrap_or(now);
    (start, end)
}

fn parse_list_bounds(
    from: Option<&str>,
    to: Option<&str>,
    range: Option<&str>,
) -> (NaiveDateTime, NaiveDateTime) {
    if from.is_some_and(|s| !s.trim().is_empty()) || to.is_some_and(|s| !s.trim().is_empty()) {
        return parse_range(from, to);
    }
    if let Some(r) = range.filter(|s| !s.trim().is_empty()) {
        let now = Utc::now().naive_utc();
        let start = match r {
            "6h" => now - chrono::Duration::hours(6),
            "12h" => now - chrono::Duration::hours(12),
            "24h" => now - chrono::Duration::hours(24),
            "7d" => now - chrono::Duration::days(7),
            "30d" => now - chrono::Duration::days(30),
            "90d" => now - chrono::Duration::days(90),
            "6M" => now - chrono::Duration::days(180),
            "1y" => now - chrono::Duration::days(365),
            _ => NaiveDate::from_ymd_opt(2008, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap(),
        };
        return (start, now);
    }
    parse_range(None, None)
}

async fn drives_picker(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DrivesQuery>,
) -> ApiRes<Vec<tm_db::analytics::DrivePickerRow>> {
    let settings = get_global_settings(&state.pool).await.map_err(db_err)?;
    let (from, to) = parse_list_bounds(q.from.as_deref(), q.to.as_deref(), q.range.as_deref());
    let rows = list_drives_picker(&state.pool, q.car_id, from, to, settings.unit_of_length)
        .await
        .map_err(db_err)?;
    Ok(Json(rows))
}

async fn drives_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DrivesQuery>,
) -> ApiRes<Vec<tm_db::analytics::DriveListRow>> {
    let settings = get_global_settings(&state.pool).await.map_err(db_err)?;
    let (from, to) = parse_list_bounds(q.from.as_deref(), q.to.as_deref(), q.range.as_deref());
    let rows = list_drives(
        &state.pool,
        &DrivesFilter {
            car_id: q.car_id,
            from,
            to,
            length_unit: settings.unit_of_length,
            temperature_unit: settings.unit_of_temperature,
            preferred_range: settings.preferred_range,
            min_distance: Decimal::ZERO,
            min_speed: Decimal::ZERO,
            geofence_ids: q.geofence_id.map(|g| vec![g]),
            location: q.q.filter(|s| !s.trim().is_empty()),
            efficiency_mode: "slope-adjusted".to_owned(),
            sort_by: None,
            sort_dir: None,
            include_reduced_range: q.include_reduced_range.unwrap_or(true),
        },
    )
    .await
    .map_err(db_err)?;
    Ok(Json(rows))
}

async fn drive_detail(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<tm_db::analytics::ColumnarDriveTelemetry> {
    let data = get_drive_telemetry(&state.pool, id).await.map_err(db_err)?;
    Ok(Json(data))
}

#[derive(Deserialize)]
struct ChargesQuery {
    car_id: i16,
    from: Option<String>,
    to: Option<String>,
    range: Option<String>,
}

async fn charges_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ChargesQuery>,
) -> ApiRes<serde_json::Value> {
    let (from, to) = parse_list_bounds(q.from.as_deref(), q.to.as_deref(), q.range.as_deref());
    let items = list_charges(&state.pool, q.car_id, from, to)
        .await
        .map_err(db_err)?;
    let summary = summarize_charge_rows(&items);
    Ok(Json(serde_json::json!({ "items": items, "summary": summary })))
}

async fn charge_curve(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<tm_db::analytics::ColumnarChargeTelemetry> {
    let data = get_charge_telemetry(&state.pool, id).await.map_err(db_err)?;
    Ok(Json(data))
}

#[derive(Deserialize)]
struct PatchCostBody {
    cost: Option<Decimal>,
    cost_per_kwh: Option<Decimal>,
}

async fn patch_charge_cost(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
    Json(body): Json<PatchCostBody>,
) -> ApiRes<serde_json::Value> {
    let cost = update_charge_cost(&state.pool, id, body.cost, body.cost_per_kwh)
        .await
        .map_err(db_err)?;
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "cost": cost })))
}

#[derive(Deserialize)]
struct CarIdQuery {
    car_id: i16,
}

async fn battery_health(
    State(state): State<Arc<AppState>>,
    Query(q): Query<CarIdQuery>,
) -> ApiRes<tm_db::analytics::BatteryHealthReport> {
    let report = get_battery_health_v2(&state.pool, q.car_id)
        .await
        .map_err(db_err)?;
    Ok(Json(report))
}

async fn home_summary(
    State(state): State<Arc<AppState>>,
    Query(q): Query<CarIdQuery>,
) -> ApiRes<HomeSummaryResponse> {
    let settings = get_global_settings(&state.pool).await.map_err(db_err)?;
    let (from, to) = parse_list_bounds(None, None, Some("30d"));
    let summary = get_home_summary(
        &state.pool,
        q.car_id,
        from,
        to,
        settings.unit_of_length,
        settings.preferred_range,
    )
    .await
    .map_err(db_err)?;
    Ok(Json(summary))
}

#[derive(Deserialize)]
struct ReportQuery {
    car_id: i16,
    month: Option<String>,
    tz_offset: Option<i32>,
}

fn resolve_month_bounds(month: Option<&str>, tz_offset_mins: i32) -> (String, NaiveDateTime, NaiveDateTime) {
    let local_today = (Utc::now().naive_utc() + chrono::Duration::minutes(i64::from(tz_offset_mins))).date();
    let (year, m) = month
        .and_then(|s| {
            let b = s.trim();
            if b.len() == 7 && b.as_bytes()[4] == b'-' {
                let y = b[0..4].parse::<i32>().ok()?;
                let mo = b[5..7].parse::<u32>().ok()?;
                if (1..=12).contains(&mo) {
                    return Some((y, mo));
                }
            }
            None
        })
        .unwrap_or_else(|| (local_today.year(), local_today.month()));
    let start_local = NaiveDate::from_ymd_opt(year, m, 1)
        .unwrap_or(local_today)
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let (ny, nm) = if m == 12 { (year + 1, 1) } else { (year, m + 1) };
    let end_local = NaiveDate::from_ymd_opt(ny, nm, 1)
        .unwrap_or(local_today)
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let offset = chrono::Duration::minutes(i64::from(tz_offset_mins));
    (format!("{year:04}-{m:02}"), start_local - offset, end_local - offset)
}

async fn monthly_report(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ReportQuery>,
) -> ApiRes<tm_db::analytics::MonthlyReport> {
    let tz_offset = q.tz_offset.unwrap_or(0);
    let (month, _, _) = resolve_month_bounds(q.month.as_deref(), tz_offset);
    let res = get_monthly_report(&state.pool, q.car_id, &month, tz_offset)
        .await
        .map_err(db_err)?;
    Ok(Json(res))
}

async fn monthly_footprint(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ReportQuery>,
) -> ApiRes<tm_db::analytics::FootprintResponse> {
    let tz_offset = q.tz_offset.unwrap_or(0);
    let (_, from_utc, to_utc) = resolve_month_bounds(q.month.as_deref(), tz_offset);
    let res = get_footprint(&state.pool, q.car_id, from_utc, to_utc)
        .await
        .map_err(db_err)?;
    Ok(Json(res))
}

async fn drive_speed_bands(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<tm_db::analytics::SpeedBandsReport> {
    let res = get_drive_speed_bands(&state.pool, id)
        .await
        .map_err(db_err)?;
    Ok(Json(res))
}

#[derive(Deserialize)]
struct PlacesQuery {
    car_id: i16,
    range: Option<String>,
    month: Option<String>,
    tz_offset: Option<i32>,
    limit: Option<usize>,
}

async fn frequent_places(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PlacesQuery>,
) -> ApiRes<Vec<tm_db::analytics::FrequentPlace>> {
    let now = Utc::now().naive_utc();
    let since = if q.month.as_deref().is_some_and(|m| !m.trim().is_empty()) {
        let (_, from_utc, _) = resolve_month_bounds(q.month.as_deref(), q.tz_offset.unwrap_or(0));
        Some(from_utc)
    } else {
        match q.range.as_deref() {
            Some("7d") => Some(now - chrono::Duration::days(7)),
            Some("30d") => Some(now - chrono::Duration::days(30)),
            Some("90d") => Some(now - chrono::Duration::days(90)),
            Some("6M") => Some(now - chrono::Duration::days(180)),
            Some("1y") => Some(now - chrono::Duration::days(365)),
            _ => None,
        }
    };
    let lim = q.limit.unwrap_or(25).clamp(1, 200) as i64;
    let rows = get_frequent_places(&state.pool, q.car_id, since, lim)
        .await
        .map_err(db_err)?;
    Ok(Json(rows))
}

#[derive(Serialize)]
struct ImportStatusResp {
    enabled: bool,
    running: bool,
    import_dir: Option<String>,
    status: String,
    available_files: usize,
    completed_files: usize,
    pending_files: usize,
    latest_run: Option<tm_db::queries::ImportRunRow>,
    message: Option<String>,
}

async fn build_import_status(state: &AppState) -> ImportStatusResp {
    let import_dir = state
        .config
        .import_dir
        .as_ref()
        .map(|p| p.display().to_string());
    let files = state
        .config
        .import_dir
        .as_deref()
        .map(list_importable_csv_files)
        .unwrap_or_default();
    let latest_run = get_latest_import_run(&state.pool).await.ok().flatten();
    let completed_set: HashSet<(String, String)> = if let Some(ref r) = latest_run {
        list_completed_import_files(&state.pool, r.id)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect()
    } else {
        HashSet::new()
    };
    let completed_files = files
        .iter()
        .filter(|f| {
            let fp = format!("{}:{}", f.year * 100 + f.month as i32, f.size_bytes);
            completed_set.iter().any(|(name, fprint)| {
                name == &f.filename && (fprint == &fp || fprint == &f.size_bytes.to_string())
            })
        })
        .count();
    let running = state.import_running.load(Ordering::SeqCst);
    let status = if running {
        "running".to_owned()
    } else if let Some(ref r) = latest_run {
        r.status.clone()
    } else {
        "idle".to_owned()
    };
    let message = state.import_message.read().await.clone();

    ImportStatusResp {
        enabled: state.config.import_dir.is_some(),
        running,
        import_dir,
        status,
        available_files: files.len(),
        completed_files,
        pending_files: files.len().saturating_sub(completed_files),
        latest_run,
        message,
    }
}

async fn import_status(State(state): State<Arc<AppState>>) -> Json<ImportStatusResp> {
    Json(build_import_status(&state).await)
}

#[derive(Deserialize)]
struct ImportRunBody {
    tz_offset: Option<i32>,
}

async fn import_run(
    State(state): State<Arc<AppState>>,
    body: Option<Json<ImportRunBody>>,
) -> ApiRes<ImportStatusResp> {
    let Some(dir) = state.config.import_dir.clone() else {
        return Err((StatusCode::BAD_REQUEST, "IMPORT_DIR is not configured".to_owned()));
    };
    if state
        .import_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(Json(build_import_status(&state).await));
    }

    let tz_offset_secs = body.and_then(|b| b.tz_offset).unwrap_or(0) * 60;
    let st = Arc::clone(&state);
    tokio::spawn(async move {
        let res = execute_csv_import(&st, &dir, tz_offset_secs).await;
        match res {
            Ok(msg) => {
                *st.import_message.write().await = Some(msg);
            }
            Err(e) => {
                *st.import_message.write().await = Some(format!("Import error: {e}"));
            }
        }
        st.import_running.store(false, Ordering::SeqCst);
    });

    Ok(Json(build_import_status(&state).await))
}

async fn execute_csv_import(
    state: &AppState,
    dir: &std::path::Path,
    tz_offset_secs: i32,
) -> Result<String, String> {
    let files = list_importable_csv_files(dir);
    if files.is_empty() {
        return Ok("No TeslaFi CSV files found in IMPORT_DIR".to_owned());
    }
    let cars = list_cars_with_settings(&state.pool)
        .await
        .map_err(|e| e.to_string())?;
    let car_id = cars.first().map(|c| c.car.id);
    let source_key = dir.display().to_string();
    let tz_label = state.config.tz.clone();
    let run = create_or_resume_import_run(&state.pool, &source_key, &tz_label, car_id)
        .await
        .map_err(|e| e.to_string())?;
    let completed: HashSet<(String, String)> = list_completed_import_files(&state.pool, run.id)
        .await
        .unwrap_or_default()
        .into_iter()
        .collect();

    let mut total_rows = 0usize;
    let mut total_rejected = 0usize;
    let target_car_id = match car_id {
        Some(id) => id,
        None => {
            let _ = finish_import_run(&state.pool, run.id, "failed").await;
            return Err("No car registered in database yet".to_owned());
        }
    };

    for file_info in files {
        let fp = format!("{}:{}", file_info.year * 100 + file_info.month as i32, file_info.size_bytes);
        if completed.contains(&(file_info.filename.clone(), fp.clone())) {
            continue;
        }
        let f = File::open(&file_info.path).map_err(|e| e.to_string())?;
        let (rows, rejected) = parse_teslafi_csv_reader(BufReader::new(f), tz_offset_secs);
        for rej in rejected {
            total_rejected += 1;
            let _ = record_import_rejection(
                &state.pool,
                run.id,
                &file_info.filename,
                &fp,
                rej.row_number as i32,
                &rej.reason,
                &rej.fields,
            )
            .await;
        }
        let mut batcher = PositionBatcher::new(state.pool.clone());
        for row in rows {
            if let (Some(lat), Some(lon)) = (row.snapshot.drive.latitude, row.snapshot.drive.longitude)
                && let (Some(lat_d), Some(lon_d)) = (dec6(lat), dec6(lon))
            {
                let _ = batcher
                    .enqueue(NewPosition {
                        date: row.timestamp_utc,
                        latitude: lat_d,
                        longitude: lon_d,
                        speed: row.snapshot.drive.speed_kmh,
                        power: row.snapshot.drive.power_kw,
                        odometer: row.snapshot.odometer_km,
                        ideal_battery_range_km: dec2(row.snapshot.charge.ideal_battery_range_km),
                        battery_level: row.snapshot.charge.battery_level,
                        outside_temp: dec1(row.snapshot.outside_temp),
                        elevation: state.srtm.elevation(lat, lon),
                        fan_status: row.snapshot.fan_status,
                        driver_temp_setting: dec1(row.snapshot.driver_temp_setting),
                        passenger_temp_setting: dec1(row.snapshot.passenger_temp_setting),
                        is_climate_on: row.snapshot.is_climate_on,
                        is_rear_defroster_on: row.snapshot.is_rear_defroster_on,
                        is_front_defroster_on: row.snapshot.is_front_defroster_on,
                        car_id: target_car_id,
                        drive_id: None,
                        inside_temp: dec1(row.snapshot.inside_temp),
                        battery_heater: row.snapshot.battery_heater,
                        battery_heater_on: row.snapshot.charge.battery_heater_on,
                        battery_heater_no_power: row.snapshot.battery_heater_no_power,
                        est_battery_range_km: dec2(row.snapshot.charge.est_battery_range_km),
                        rated_battery_range_km: dec2(row.snapshot.charge.rated_battery_range_km),
                        usable_battery_level: row.snapshot.charge.usable_battery_level,
                        tpms_pressure_fl: dec1(row.snapshot.tpms_pressure_fl),
                        tpms_pressure_fr: dec1(row.snapshot.tpms_pressure_fr),
                        tpms_pressure_rl: dec1(row.snapshot.tpms_pressure_rl),
                        tpms_pressure_rr: dec1(row.snapshot.tpms_pressure_rr),
                    })
                    .await;
                total_rows += 1;
            }
        }
        let _ = batcher.flush().await;
        let _ = mark_import_file_checkpoint(&state.pool, run.id, &file_info.filename, &fp).await;
    }
    let _ = finish_import_run(&state.pool, run.id, "completed").await;
    Ok(format!(
        "Imported {total_rows} positions ({total_rejected} rejected rows)"
    ))
}

fn dec1(v: Option<f64>) -> Option<Decimal> {
    v.and_then(|x| x.is_finite().then(|| Decimal::from_f64((x * 10.0).round() / 10.0)).flatten())
}
fn dec2(v: Option<f64>) -> Option<Decimal> {
    v.and_then(|x| x.is_finite().then(|| Decimal::from_f64((x * 100.0).round() / 100.0)).flatten())
}
fn dec6(v: f64) -> Option<Decimal> {
    v.is_finite().then(|| Decimal::from_f64((v * 1_000_000.0).round() / 1_000_000.0)).flatten()
}

#[derive(Serialize)]
struct BackupsStatusResp {
    enabled: bool,
    running: bool,
    pg_dump_available: bool,
    backup_dir: Option<String>,
    schedule_hours: u64,
    retention_count: usize,
    message: Option<String>,
    files: Vec<BackupFileInfo>,
}

async fn build_backups_status(state: &AppState) -> BackupsStatusResp {
    let files = state
        .config
        .backup_dir
        .as_deref()
        .map(list_backups)
        .unwrap_or_default();
    let pg_dump_available =
        resolve_pg_dump_bin(state.config.pg_dump_bin.as_deref()).is_some();
    BackupsStatusResp {
        enabled: state.config.backup_dir.is_some(),
        running: state.backup_running.load(Ordering::SeqCst),
        pg_dump_available,
        backup_dir: state
            .config
            .backup_dir
            .as_ref()
            .map(|p| p.display().to_string()),
        schedule_hours: state.config.backup_schedule_hours,
        retention_count: state.config.backup_retention_count,
        message: state.backup_message.read().await.clone(),
        files,
    }
}

async fn backups_list(State(state): State<Arc<AppState>>) -> Json<BackupsStatusResp> {
    Json(build_backups_status(&state).await)
}

async fn backups_create(State(state): State<Arc<AppState>>) -> ApiRes<BackupsStatusResp> {
    let Some(dir) = state.config.backup_dir.clone() else {
        return Err((StatusCode::BAD_REQUEST, "BACKUP_DIR is not configured".to_owned()));
    };
    if resolve_pg_dump_bin(state.config.pg_dump_bin.as_deref()).is_none() {
        return Err((
            StatusCode::BAD_REQUEST,
            "pg_dump executable not found".to_owned(),
        ));
    }
    if state
        .backup_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(Json(build_backups_status(&state).await));
    }
    let db_cfg = state
        .config
        .to_db_config()
        .map_err(|e| {
            state.backup_running.store(false, Ordering::SeqCst);
            (StatusCode::BAD_REQUEST, e)
        })?;
    let st = Arc::clone(&state);
    tokio::spawn(async move {
        let dir_c = dir.clone();
        let pg_bin = st.config.pg_dump_bin.clone();
        let ret = st.config.backup_retention_count;
        let res = tokio::task::spawn_blocking(move || {
            create_backup_blocking(&db_cfg, &dir_c, pg_bin.as_deref(), ret)
        })
        .await;
        let msg = match res {
            Ok(Ok(done)) => format!(
                "已生成备份 {} ({:.2} MB){}",
                done.filename,
                done.size_bytes as f64 / (1024.0 * 1024.0),
                if done.pruned_count > 0 {
                    format!("，已清理 {} 份过期自动备份", done.pruned_count)
                } else {
                    String::new()
                }
            ),
            Ok(Err(e)) => format!("备份失败: {e}"),
            Err(e) => format!("备份任务异常: {e}"),
        };
        *st.backup_message.write().await = Some(msg);
        st.backup_running.store(false, Ordering::SeqCst);
    });

    Ok(Json(build_backups_status(&state).await))
}

async fn backups_download(
    State(state): State<Arc<AppState>>,
    Path(filename): Path<String>,
) -> Result<Response, (StatusCode, String)> {
    let dir = state
        .config
        .backup_dir
        .as_ref()
        .ok_or((StatusCode::BAD_REQUEST, "BACKUP_DIR is not configured".to_owned()))?;
    validate_backup_filename(&filename).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let path = dir.join(&filename);
    let meta = std::fs::metadata(&path)
        .map_err(|_| (StatusCode::NOT_FOUND, "backup file not found".to_owned()))?;
    if !meta.is_file() {
        return Err((StatusCode::NOT_FOUND, "backup file not found".to_owned()));
    }

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    tokio::task::spawn_blocking(move || {
        let Ok(mut f) = File::open(&path) else {
            return;
        };
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match std::io::Read::read(&mut f, &mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.blocking_send(Ok(Bytes::copy_from_slice(&buf[..n]))).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.blocking_send(Err(e));
                    break;
                }
            }
        }
    });

    let body_stream = stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    let ct = if filename.ends_with(".gz") {
        "application/gzip"
    } else {
        "application/sql; charset=utf-8"
    };
    let disp = format!("attachment; filename=\"{filename}\"");
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, ct)
        .header(header::CONTENT_LENGTH, meta.len().to_string())
        .header(header::CONTENT_DISPOSITION, disp)
        .body(Body::from_stream(body_stream))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn backups_verify(
    State(state): State<Arc<AppState>>,
    Path(filename): Path<String>,
) -> ApiRes<BackupVerifyResult> {
    let dir = state
        .config
        .backup_dir
        .clone()
        .ok_or((StatusCode::BAD_REQUEST, "BACKUP_DIR is not configured".to_owned()))?;
    validate_backup_filename(&filename).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let fname = filename.clone();
    let res = tokio::task::spawn_blocking(move || verify_backup_blocking(&dir, &fname))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(res))
}

async fn backups_delete(
    State(state): State<Arc<AppState>>,
    Path(filename): Path<String>,
) -> ApiRes<BackupsStatusResp> {
    let dir = state
        .config
        .backup_dir
        .as_deref()
        .ok_or((StatusCode::BAD_REQUEST, "BACKUP_DIR is not configured".to_owned()))?;
    delete_backup(dir, &filename).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    *state.backup_message.write().await = Some(format!("已删除备份 {filename}"));
    Ok(Json(build_backups_status(&state).await))
}

async fn maintenance_report(
    State(state): State<Arc<AppState>>,
    Query(q): Query<CarIdQuery>,
) -> ApiRes<MaintenanceReport> {
    let rep = get_maintenance_report(&state.pool, q.car_id)
        .await
        .map_err(db_err)?;
    Ok(Json(rep))
}

#[derive(Deserialize)]
struct DriveIdsBody {
    drive_ids: Vec<i32>,
}

async fn maintenance_merge_drives(
    State(state): State<Arc<AppState>>,
    Json(body): Json<DriveIdsBody>,
) -> ApiRes<MergeDrivesResult> {
    let res = merge_drives(&state.pool, &body.drive_ids)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    state.grafana.cache.clear().await;
    Ok(Json(res))
}

#[derive(Deserialize)]
struct ChargeIdsBody {
    charge_ids: Vec<i32>,
}

async fn maintenance_merge_charges(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ChargeIdsBody>,
) -> ApiRes<MergeChargesResult> {
    let res = merge_charges(&state.pool, &body.charge_ids)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    state.grafana.cache.clear().await;
    Ok(Json(res))
}

async fn maintenance_delete_drives(
    State(state): State<Arc<AppState>>,
    Json(body): Json<DriveIdsBody>,
) -> ApiRes<serde_json::Value> {
    let deleted = delete_drives(&state.pool, &body.drive_ids)
        .await
        .map_err(db_err)?;
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "deleted": deleted })))
}

async fn maintenance_delete_charges(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ChargeIdsBody>,
) -> ApiRes<serde_json::Value> {
    let deleted = delete_charges(&state.pool, &body.charge_ids)
        .await
        .map_err(db_err)?;
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "deleted": deleted })))
}

async fn maintenance_repair_orphan_drives(
    State(state): State<Arc<AppState>>,
    Json(body): Json<DriveIdsBody>,
) -> ApiRes<serde_json::Value> {
    let (closed, deleted) = repair_orphan_drives(&state.pool, &body.drive_ids)
        .await
        .map_err(db_err)?;
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "closed": closed, "deleted": deleted })))
}

async fn maintenance_repair_orphan_charges(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ChargeIdsBody>,
) -> ApiRes<serde_json::Value> {
    let (completed, deleted) = repair_orphan_charges(&state.pool, &body.charge_ids)
        .await
        .map_err(db_err)?;
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "completed": completed, "deleted": deleted })))
}

#[derive(Deserialize)]
struct MergeCarsBody {
    source_car_id: i16,
    target_car_id: i16,
    #[serde(default = "default_true")]
    delete_source: bool,
}

fn default_true() -> bool {
    true
}

async fn maintenance_merge_cars(
    State(state): State<Arc<AppState>>,
    Json(body): Json<MergeCarsBody>,
) -> ApiRes<MergeCarsResult> {
    let res = merge_cars(
        &state.pool,
        body.source_car_id,
        body.target_car_id,
        body.delete_source,
    )
    .await
    .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    state.grafana.cache.clear().await;
    state.reconcile_vehicles(false).await;
    Ok(Json(res))
}

async fn incomplete_records(
    State(state): State<Arc<AppState>>,
    Query(q): Query<CarIdQuery>,
) -> ApiRes<serde_json::Value> {
    let (drives, charges) = list_incomplete_records(&state.pool, q.car_id)
        .await
        .map_err(db_err)?;
    Ok(Json(serde_json::json!({ "drives": drives, "charges": charges })))
}

async fn post_geofence(
    State(state): State<Arc<AppState>>,
    Json(input): Json<GeofenceInput>,
) -> ApiRes<tm_db::types::GeofenceRow> {
    let row = create_geofence(&state.pool, &input).await.map_err(db_err)?;
    state.reload_geofences().await;
    Ok(Json(row))
}

async fn put_geofence(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
    Json(input): Json<GeofenceInput>,
) -> ApiRes<tm_db::types::GeofenceRow> {
    let row = update_geofence(&state.pool, id, &input)
        .await
        .map_err(db_err)?;
    state.reload_geofences().await;
    Ok(Json(row))
}

async fn del_geofence(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<serde_json::Value> {
    let ok = delete_geofence(&state.pool, id).await.map_err(db_err)?;
    state.reload_geofences().await;
    Ok(Json(serde_json::json!({ "ok": ok })))
}

async fn patch_settings(
    State(state): State<Arc<AppState>>,
    Json(patch): Json<SettingsPatch>,
) -> ApiRes<tm_db::types::GlobalSettings> {
    let updated = update_global_settings(&state.pool, &patch)
        .await
        .map_err(db_err)?;
    state.grafana.cache.clear().await;
    Ok(Json(updated))
}

#[derive(Deserialize)]
struct CreateAccountBody {
    label: Option<String>,
    region: Option<String>,
    access_token: String,
    refresh_token: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    is_primary: bool,
}

#[derive(Deserialize)]
struct UpdateAccountBody {
    label: Option<String>,
    region: Option<String>,
    access_token: Option<String>,
    refresh_token: Option<String>,
    enabled: Option<bool>,
    is_primary: Option<bool>,
}

#[derive(Deserialize)]
struct CarAccountBody {
    account_id: Option<i32>,
}

fn normalize_region_input(region: Option<&str>, access: &str, refresh: &str) -> String {
    match region.map(str::trim).filter(|s| !s.is_empty() && *s != "auto") {
        Some("cn") => "cn".to_owned(),
        Some("global") => "global".to_owned(),
        _ => token_region(access, refresh).to_owned(),
    }
}

async fn accounts_list(State(state): State<Arc<AppState>>) -> ApiRes<Vec<AccountSummary>> {
    Ok(Json(build_account_summaries(&state).await))
}

async fn accounts_create(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CreateAccountBody>,
) -> ApiRes<AccountSummary> {
    let vault = state.vault.as_ref().ok_or((
        StatusCode::BAD_REQUEST,
        "ENCRYPTION_KEY is not configured".to_owned(),
    ))?;
    let acc_tok = body.access_token.trim();
    let ref_tok = body.refresh_token.trim();
    if ref_tok.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "refresh_token is required".to_owned()));
    }
    let region = normalize_region_input(body.region.as_deref(), acc_tok, ref_tok);
    let label = body
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Account")
        .to_owned();
    let enc_acc = vault.encrypt(acc_tok).map_err(db_err)?;
    let enc_ref = vault.encrypt(ref_tok).map_err(db_err)?;

    let created = create_account(
        &state.pool,
        &label,
        &region,
        &enc_acc,
        &enc_ref,
        body.enabled,
        body.is_primary,
    )
    .await
    .map_err(db_err)?;

    state.invalidate_account_cache(created.id).await;
    state.reconcile_vehicles(true).await;

    build_account_summaries(&state)
        .await
        .into_iter()
        .find(|a| a.id == created.id)
        .ok_or((StatusCode::INTERNAL_SERVER_ERROR, "created account missing".to_owned()))
        .map(Json)
}

async fn accounts_update(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
    Json(body): Json<UpdateAccountBody>,
) -> ApiRes<AccountSummary> {
    let existing = get_account(&state.pool, id)
        .await
        .map_err(db_err)?
        .ok_or((StatusCode::NOT_FOUND, format!("account {id} not found")))?;

    let (enc_acc, enc_ref, computed_region) =
        if body.access_token.is_some() || body.refresh_token.is_some() {
            let vault = state.vault.as_ref().ok_or((
                StatusCode::BAD_REQUEST,
                "ENCRYPTION_KEY is not configured".to_owned(),
            ))?;
            let cur_dec = state.decrypt_account_tokens(id).await;
            let new_acc = body
                .access_token
                .as_deref()
                .map(str::trim)
                .map(str::to_owned)
                .unwrap_or_else(|| cur_dec.as_ref().map(|c| c.access.clone()).unwrap_or_default());
            let new_ref = body
                .refresh_token
                .as_deref()
                .map(str::trim)
                .map(str::to_owned)
                .unwrap_or_else(|| cur_dec.as_ref().map(|c| c.refresh.clone()).unwrap_or_default());
            let reg = normalize_region_input(body.region.as_deref(), &new_acc, &new_ref);
            let ea = vault.encrypt(&new_acc).map_err(db_err)?;
            let er = vault.encrypt(&new_ref).map_err(db_err)?;
            (Some(ea), Some(er), Some(reg))
        } else {
            let reg = body.region.as_deref().map(|r| match r.trim() {
                "cn" => "cn".to_owned(),
                "global" => "global".to_owned(),
                _ => existing.region.clone(),
            });
            (None, None, reg)
        };

    let clean_label = body.label.as_deref().map(str::trim).filter(|s| !s.is_empty());
    update_account(
        &state.pool,
        id,
        clean_label,
        computed_region.as_deref(),
        enc_acc.as_deref(),
        enc_ref.as_deref(),
        body.enabled,
        body.is_primary,
    )
    .await
    .map_err(db_err)?
    .ok_or((StatusCode::NOT_FOUND, format!("account {id} not found")))?;

    state.invalidate_account_cache(id).await;
    let needs_sync = body.access_token.is_some()
        || body.refresh_token.is_some()
        || body.enabled == Some(true);
    state.reconcile_vehicles(needs_sync).await;

    build_account_summaries(&state)
        .await
        .into_iter()
        .find(|a| a.id == id)
        .ok_or((StatusCode::NOT_FOUND, format!("account {id} not found")))
        .map(Json)
}

async fn accounts_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<Vec<AccountSummary>> {
    let deleted = delete_account(&state.pool, id).await.map_err(db_err)?;
    if !deleted {
        return Err((StatusCode::NOT_FOUND, format!("account {id} not found")));
    }
    state.invalidate_account_cache(id).await;
    state.reconcile_vehicles(false).await;
    Ok(Json(build_account_summaries(&state).await))
}

async fn accounts_refresh(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<AccountSummary> {
    if state.vault.is_none() {
        return Err((
            StatusCode::BAD_REQUEST,
            "ENCRYPTION_KEY is not configured".to_owned(),
        ));
    }
    if get_account(&state.pool, id)
        .await
        .map_err(db_err)?
        .is_none()
    {
        return Err((StatusCode::NOT_FOUND, format!("account {id} not found")));
    }
    state
        .get_valid_access_token_for_account(id, true)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    state.recompute_car_bindings().await;
    build_account_summaries(&state)
        .await
        .into_iter()
        .find(|a| a.id == id)
        .ok_or((StatusCode::NOT_FOUND, format!("account {id} not found")))
        .map(Json)
}

async fn accounts_sync(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<serde_json::Value> {
    if get_account(&state.pool, id)
        .await
        .map_err(db_err)?
        .is_none()
    {
        return Err((StatusCode::NOT_FOUND, format!("account {id} not found")));
    }
    let mut claimed = HashSet::new();
    let synced_cars = state
        .sync_single_account(id, &mut claimed)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    state.reconcile_vehicles(false).await;
    let accounts = build_account_summaries(&state).await;
    Ok(Json(serde_json::json!({
        "ok": true,
        "synced_cars": synced_cars,
        "accounts": accounts,
    })))
}

async fn put_car_account(
    State(state): State<Arc<AppState>>,
    Path(car_id): Path<i16>,
    Json(body): Json<CarAccountBody>,
) -> ApiRes<Vec<AccountSummary>> {
    set_car_account_override(&state.pool, car_id, body.account_id)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    state.reconcile_vehicles(false).await;
    Ok(Json(build_account_summaries(&state).await))
}

async fn ws_live(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

async fn handle_ws(mut socket: WebSocket, state: Arc<AppState>) {
    // Send initial snapshots immediately on connect
    let initial: Vec<String> = {
        let map = state.summaries.read().await;
        map.values()
            .filter_map(|s| serde_json::to_string(s).ok())
            .collect()
    };
    for msg in initial {
        if socket.send(Message::Text(msg.into())).await.is_err() {
            return;
        }
    }

    let mut rx = state.ws_tx.subscribe();
    let mut shutdown_rx = state.shutdown_tx.subscribe();
    let mut ping_tick = tokio::time::interval(Duration::from_secs(45));
    ping_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = ping_tick.tick() => {
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            res = rx.recv() => {
                match res {
                    Ok(json) => {
                        if socket.send(Message::Text(json.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        }
    }
}

// ============================================================================
// Generic Grafana JSON Engine Endpoints
// ============================================================================

async fn grafana_dashboards_list(
    State(state): State<Arc<AppState>>,
) -> Json<Vec<DashboardListItem>> {
    Json(state.grafana.list().await)
}

async fn grafana_dashboard_get(
    State(state): State<Arc<AppState>>,
    Path(uid): Path<String>,
) -> ApiRes<NormalizedDashboard> {
    let norm = state
        .grafana
        .get_normalized(&state.pool, &uid)
        .await
        .map_err(|e| (StatusCode::NOT_FOUND, e))?;
    Ok(Json(norm))
}

async fn grafana_dashboard_query(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(uid): Path<String>,
    Json(req): Json<GrafanaQueryRequest>,
) -> Result<Response, (StatusCode, String)> {
    let accepts_gzip = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|enc| enc.split(',').any(|p| p.trim().starts_with("gzip")));
    let (body, is_gzip) = state
        .grafana
        .query_encoded(&state.pool, &uid, &req, accepts_gzip)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))
        .header(header::VARY, HeaderValue::from_static("Accept-Encoding"))
        .header(header::CONTENT_LENGTH, body.len().to_string());
    if is_gzip {
        builder = builder.header(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    Ok(builder.body(Body::from(body)).unwrap())
}

async fn grafana_sync_upstream(
    State(state): State<Arc<AppState>>,
) -> ApiRes<serde_json::Value> {
    let synced_count = state
        .grafana
        .sync_from_upstream(&state.http)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(serde_json::json!({ "synced": synced_count })))
}

async fn grafana_import(
    State(state): State<Arc<AppState>>,
    Json(raw): Json<serde_json::Value>,
) -> ApiRes<DashboardListItem> {
    let item = state
        .grafana
        .import_json(raw)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(item))
}

async fn grafana_dashboard_delete(
    State(state): State<Arc<AppState>>,
    Path(uid): Path<String>,
) -> ApiRes<serde_json::Value> {
    state
        .grafana
        .delete_custom(&uid)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ============================================================================
// Pure-Rust Incremental Cloud Backup Endpoints
// ============================================================================

fn cloud_cfg_dir(state: &AppState) -> Result<&std::path::Path, (StatusCode, String)> {
    state.config.backup_dir.as_deref().ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "BACKUP_DIR is not configured".to_owned(),
        )
    })
}

async fn cloud_config_get(
    State(state): State<Arc<AppState>>,
) -> ApiRes<MaskedCloudBackupConfig> {
    let dir = cloud_cfg_dir(&state)?;
    let cfg = load_cloud_config(dir, state.vault.as_ref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(cfg.to_masked()))
}

async fn cloud_config_put(
    State(state): State<Arc<AppState>>,
    Json(patch): Json<CloudBackupConfigPatch>,
) -> ApiRes<MaskedCloudBackupConfig> {
    let dir = cloud_cfg_dir(&state)?;
    let mut cfg = load_cloud_config(dir, state.vault.as_ref()).unwrap_or_default();
    cfg.apply_patch(patch);
    save_cloud_config(dir, state.vault.as_ref(), &cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(cfg.to_masked()))
}

async fn connect_cloud(state: &AppState) -> Result<RemoteStorage, (StatusCode, String)> {
    let dir = cloud_cfg_dir(state)?;
    let cfg = load_cloud_config(dir, state.vault.as_ref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    RemoteStorage::connect(state.http.clone(), cfg)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn cloud_test(State(state): State<Arc<AppState>>) -> ApiRes<serde_json::Value> {
    let st = connect_cloud(&state).await?;
    let msg = st
        .test_connection()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "message": msg })))
}

async fn cloud_status(State(state): State<Arc<AppState>>) -> Json<CloudBackupProgress> {
    Json(state.cloud_progress.read().await.clone())
}

async fn cloud_run(State(state): State<Arc<AppState>>) -> ApiRes<CloudBackupProgress> {
    {
        let cur = state.cloud_progress.read().await;
        if cur.running {
            return Ok(Json(cur.clone()));
        }
    }
    let dir = cloud_cfg_dir(&state)?;
    let cfg = load_cloud_config(dir, state.vault.as_ref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let db_cfg = state
        .config
        .to_db_config()
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let storage = Arc::new(
        RemoteStorage::connect(state.http.clone(), cfg.clone())
            .await
            .map_err(|e| (StatusCode::BAD_REQUEST, e))?,
    );
    let schema_ver: Option<(i64,)> =
        sqlx::query_as("SELECT COALESCE(MAX(version), 0) FROM public.schema_migrations")
            .fetch_optional(&state.pool)
            .await
            .ok()
            .flatten();

    let enc_key = state.config.encryption_key.clone().filter(|s| !s.is_empty());
    let pg_dump = state.config.pg_dump_bin.clone();
    let prog = Arc::clone(&state.cloud_progress);
    {
        let mut p = prog.write().await;
        *p = CloudBackupProgress {
            running: true,
            phase: "starting".to_owned(),
            message: Some("Connecting to cloud storage…".to_owned()),
            ..Default::default()
        };
    }

    tokio::spawn(async move {
        if let Err(err) = run_incremental_cloud_backup(
            storage,
            db_cfg,
            pg_dump,
            cfg.encrypt,
            enc_key,
            schema_ver.map(|(v,)| v),
            Arc::clone(&prog),
        )
        .await
        {
            let mut p = prog.write().await;
            p.running = false;
            p.phase = "error".to_owned();
            p.message = Some(format!("Incremental cloud backup failed: {err}"));
        }
    });

    Ok(Json(state.cloud_progress.read().await.clone()))
}

async fn cloud_snapshots_list(
    State(state): State<Arc<AppState>>,
) -> ApiRes<Vec<CloudSnapshotManifest>> {
    let st = match connect_cloud(&state).await {
        Ok(st) => st,
        Err((StatusCode::BAD_REQUEST, _)) => return Ok(Json(Vec::new())),
        Err(e) => return Err(e),
    };
    let list = st
        .list_snapshots()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(list))
}

async fn cloud_snapshot_verify(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiRes<serde_json::Value> {
    let st = connect_cloud(&state).await?;
    let enc_key = state.config.encryption_key.as_deref().filter(|s| !s.is_empty());
    let (chunks, raw_bytes) = st
        .verify_snapshot(&id, enc_key)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "id": id,
        "chunks_verified": chunks,
        "total_raw_bytes": raw_bytes
    })))
}

async fn cloud_snapshot_download(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Response, (StatusCode, String)> {
    let st = Arc::new(connect_cloud(&state).await?);
    let (snap, gmap) = st
        .get_snapshot_by_id(&id)
        .await
        .map_err(|e| (StatusCode::NOT_FOUND, e))?;
    let enc_key = state.config.encryption_key.clone().filter(|s| !s.is_empty());

    let dir = cloud_cfg_dir(&state)?;
    let cfg = load_cloud_config(dir, state.vault.as_ref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let prefix = cfg.prefix;

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    tokio::spawn(async move {
        let mut gz_enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        for hash in &snap.chunks {
            let shard = &hash[..2.min(hash.len())];
            let rel = if prefix.is_empty() {
                format!("chunks/{shard}/{hash}.bin")
            } else {
                format!("{prefix}/chunks/{shard}/{hash}.bin")
            };
            let gid = gmap.get(&format!("{hash}.bin")).map(String::as_str);
            let blob = match st.get_object(&rel, gid).await {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx.send(Err(std::io::Error::other(e))).await;
                    return;
                }
            };
            let raw = match decode_chunk(&blob, enc_key.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(Err(std::io::Error::other(e))).await;
                    return;
                }
            };
            if std::io::Write::write_all(&mut gz_enc, &raw).is_err() {
                return;
            }
            let buf = std::mem::take(gz_enc.get_mut());
            if !buf.is_empty() && tx.send(Ok(Bytes::from(buf))).await.is_err() {
                return;
            }
        }
        if let Ok(tail) = gz_enc.finish()
            && !tail.is_empty()
        {
            let _ = tx.send(Ok(Bytes::from(tail))).await;
        }
    });

    let body_stream = stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    let disp = format!("attachment; filename=\"teslamate-{id}.sql.gz\"");
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/gzip")
        .header(header::CONTENT_DISPOSITION, disp)
        .body(Body::from_stream(body_stream))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn cloud_snapshot_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiRes<serde_json::Value> {
    let st = connect_cloud(&state).await?;
    st.delete_snapshot_by_id(&id)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn cloud_prune(State(state): State<Arc<AppState>>) -> ApiRes<serde_json::Value> {
    let st = connect_cloud(&state).await?;
    let (deleted_chunks, kept_chunks) = st
        .prune_unreferenced_chunks()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(serde_json::json!({
        "deleted_chunks": deleted_chunks,
        "kept_chunks": kept_chunks
    })))
}
