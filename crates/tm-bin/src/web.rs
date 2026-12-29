use std::collections::HashMap;
#[cfg(test)]
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use tracing::warn;
use tm_core::CarSettings;
use tm_crypto_api::oauth::jwt_expiry_unix;
use tm_db::accounts::{list_accounts_conn, list_car_account_bindings_conn};
use tm_db::analytics::{
    DrivesFilter, HomeSummaryResponse, get_battery_health_v2, get_charge_telemetry,
    get_day_timeline, get_drive_speed_bands, get_drive_telemetry, get_efficiency_by_temp_range,
    get_footprint, get_frequent_places_ext, get_home_summary_ext, get_monthly_report_ext,
    list_charges, list_drives, list_drives_picker, summarize_charge_rows, update_charge_cost_opt,
};
use tm_db::extensions::{
    FeaturePrefs, FeaturePrefsPatch, JourneyPatch, PlaceOverrideInput,
    collapse_repark_drive_rows, create_journey, delete_journey, delete_place_override,
    get_journey_route, get_year_review, list_journeys, patch_feature_prefs,
    suggest_journeys, update_journey, upsert_place_override,
};
use tm_db::queries::{
    CarSettingsPatch, GeofenceInput, SettingsPatch, create_geofence,
    delete_geofence, get_global_settings, get_global_settings_conn,
    get_tokens_conn, list_cars_with_settings_conn,
    list_geofences_conn, update_car_settings, update_geofence, update_global_settings,
};

use crate::actor::{AppState, CarActorCmd};
use crate::assets;
#[cfg(test)]
use crate::cloud_backup::CloudBackupProgress;
use crate::grafana_store::DashboardListItem;
use tm_db::grafana_engine::GrafanaQueryRequest;

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/health/ready", get(health_ready))
        .route("/api/health", get(health))
        .route("/api/health/ready", get(health_ready))
        .route("/api/bootstrap", get(bootstrap))
        .route("/api/home-summary", get(home_summary))
        .route("/api/cars/{id}/live", get(car_live))
        .route("/api/cars/{id}/sleep", post(car_sleep))
        .route("/api/cars/{id}/resume", post(car_resume))
        .route("/api/cars/{id}/settings", patch(patch_car_settings))
        .route("/api/drives", get(drives_list))
        .route("/api/drives/export.csv", get(drives_export_csv))
        .route("/api/drives/picker", get(drives_picker))
        .route("/api/drives/{id}", get(drive_detail))
        .route("/api/drives/{id}/gpx", get(drive_gpx))
        .route("/api/drives/{id}/speed-bands", get(drive_speed_bands))
        .route("/api/charges", get(charges_list))
        .route("/api/charges/export.csv", get(charges_export_csv))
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
        .route(
            "/api/geofences/{id}/tariffs",
            get(geofence_tariffs_get).put(geofence_tariffs_put),
        )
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
        .route(
            "/api/grafana/import",
            post(grafana_import).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/api/cloud-backup/config", get(cloud_config_get).put(cloud_config_put))
        .route("/api/cloud-backup/test", post(cloud_test))
        .route("/api/cloud-backup/status", get(cloud_status))
        .route("/api/cloud-backup/run", post(cloud_run))
        .route("/api/cloud-backup/snapshots", get(cloud_snapshots_list))
        .route("/api/cloud-backup/snapshots/{id}/verify", post(cloud_snapshot_verify))
        .route("/api/cloud-backup/snapshots/{id}/download", get(cloud_snapshot_download))
        .route("/api/cloud-backup/snapshots/{id}", delete(cloud_snapshot_delete))
        .route("/api/cloud-backup/prune", post(cloud_prune))
        .route("/api/feature-prefs", get(feature_prefs_get).patch(feature_prefs_patch))
        .route("/api/timeline", get(day_timeline))
        .route("/api/efficiency-temp", get(efficiency_temp))
        .route("/api/year-review", get(year_review))
        .route("/api/journeys", get(journeys_list).post(journeys_create))
        .route("/api/journeys/suggestions", get(journeys_suggestions))
        .route(
            "/api/journeys/{id}",
            patch(journeys_update).delete(journeys_delete),
        )
        .route("/api/journeys/{id}/route", get(journeys_route))
        .route("/api/places/override", put(places_override_put))
        .route("/api/places/override/{loc_key}", delete(places_override_delete))
        .route("/api/weather", get(weather_lookup))
        .route(
            "/api/device-tokens",
            get(device_tokens_list).post(device_tokens_create),
        )
        .route("/api/device-tokens/{id}", delete(device_tokens_revoke))
        .route("/api/device-tokens/pairing-codes", post(pairing_codes_create))
        .route(
            "/api/device-tokens/pairing-codes/{id}",
            delete(pairing_codes_delete),
        )
        .route(
            "/api/auth/pair/redeem",
            post(pairing_redeem).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route("/api/push/config", get(push_config_get))
        .route("/api/push/subscribe", post(push_subscribe))
        .route("/api/push/subscriptions/{id}", delete(push_sub_delete))
        .route("/api/push/test", post(push_send_test))
        .route(
            "/mcp",
            post(crate::mcp::mcp_handler)
                .get(crate::mcp::mcp_method_not_allowed)
                .layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route("/ws/live", get(ws_live))
        .fallback(assets::serve_static)
        .layer(DefaultBodyLimit::max(512 * 1024))
        .layer(middleware::from_fn(compress_api_json))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            same_origin_csrf_guard,
        ))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            optional_basic_auth,
        ))
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

use crate::grafana_store::CacheDomain;
use crate::web_accounts::*;
use crate::web_devices::*;
use crate::web_exports::*;
use crate::web_maintenance::*;
use crate::web_middleware::*;
use crate::web_storage::*;
use crate::web_ws::*;

pub(crate) type ApiRes<T> = Result<Json<T>, (StatusCode, String)>;

pub(crate) fn db_err(e: impl std::fmt::Display) -> (StatusCode, String) {
    tracing::error!(error = %e, "database operation failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal database error".to_owned(),
    )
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

async fn health_ready(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let check = tokio::time::timeout(
        Duration::from_secs(3),
        sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&state.pool),
    )
    .await;
    match check {
        Ok(Ok(_)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "ready", "db": "ok" })),
        ),
        Ok(Err(e)) => {
            warn!(error = %e, "readiness database probe failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({
                    "status": "degraded",
                    "db": "error",
                    "error": "database unavailable",
                })),
            )
        }
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "status": "degraded",
                "db": "error",
                "error": "database readiness check timed out",
            })),
        ),
    }
}

#[derive(Serialize)]
struct TokenStatusResp {
    has_tokens: bool,
    encryption_configured: bool,
    access_expires_unix: Option<i64>,
    updated_at: Option<String>,
}



async fn bootstrap(
    State(state): State<Arc<AppState>>,
    req: Request,
) -> ApiRes<serde_json::Value> {
    let is_readonly = matches!(
        req.extensions().get::<crate::device_auth::AuthPrincipal>(),
        Some(crate::device_auth::AuthPrincipal::ReadOnlyToken { .. })
    );
    // Reuse a single pooled connection for all bootstrap metadata reads (3 queries for readonly,
    // 6 single-pass queries for admin) instead of fanning out 5 concurrent pool connections.
    let (db_res, mqtt_status) = tokio::join!(
        async {
            let mut conn = state.pool.acquire().await?;
            let settings = get_global_settings_conn(&mut conn).await?;
            let cars = list_cars_with_settings_conn(&mut conn).await?;
            let geofences = list_geofences_conn(&mut conn).await?;
            let admin_rows = if is_readonly {
                None
            } else {
                let tok_row = get_tokens_conn(&mut conn).await.ok().flatten();
                let accounts = list_accounts_conn(&mut conn).await.unwrap_or_default();
                let bindings = list_car_account_bindings_conn(&mut conn)
                    .await
                    .unwrap_or_default();
                Some((tok_row, accounts, bindings))
            };
            Ok::<_, tm_db::DbError>((settings, cars, geofences, admin_rows))
        },
        state.mqtt_status.snapshot(),
    );
    let (settings, cars, geofences, admin_rows) = db_res.map_err(db_err)?;
    let tok_acct_opt = if let Some((tok_row, account_rows, bindings)) = admin_rows {
        let active_map = state.car_bindings.read().await.clone();
        let (accts, primary_exp_unix) =
            assemble_account_summaries(&state, account_rows, &bindings, &cars, &active_map);
        let access_expires_unix = primary_exp_unix.or_else(|| {
            tok_row
                .as_ref()
                .and_then(|r| state.decrypt_legacy_token_row(r))
                .and_then(|(a, _)| jwt_expiry_unix(&a))
        });
        let tok = TokenStatusResp {
            has_tokens: tok_row.as_ref().is_some_and(|r| r.refresh.is_some())
                || accts.iter().any(|a| a.has_tokens),
            encryption_configured: state.vault.is_some(),
            access_expires_unix,
            updated_at: tok_row.map(|r| r.updated_at.to_string()),
        };
        Some((tok, accts))
    } else {
        None
    };
    let summaries_map = state.summaries.read().await.clone();
    let summaries: HashMap<String, _> = summaries_map
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    let feature_prefs = state.feature_prefs.read().await.clone();
    let (token_status, accounts, auth_role) = if let Some((tok, accts)) = tok_acct_opt {
        (
            serde_json::to_value(tok).unwrap_or_default(),
            serde_json::to_value(accts).unwrap_or_default(),
            "admin",
        )
    } else {
        (
            serde_json::json!({
                "has_tokens": false,
                "encryption_configured": false,
                "access_expires_unix": null,
                "updated_at": null
            }),
            serde_json::json!([]),
            "readonly",
        )
    };

    Ok(Json(serde_json::json!({
        "settings": settings,
        "cars": cars,
        "geofences": geofences,
        "summaries": summaries,
        "token_status": token_status,
        "accounts": accounts,
        "mqtt_status": mqtt_status,
        "feature_prefs": feature_prefs,
        "auth_role": auth_role,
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
    let tx = state
        .car_cmds
        .read()
        .await
        .get(&id)
        .cloned()
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("car {id} not active")))?;
    tx.send(CarActorCmd::SuspendLogging).await.map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            format!("car {id} actor unavailable"),
        )
    })?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn car_resume(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i16>,
) -> ApiRes<serde_json::Value> {
    let tx = state
        .car_cmds
        .read()
        .await
        .get(&id)
        .cloned()
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("car {id} not active")))?;
    tx.send(CarActorCmd::ResumeLogging).await.map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            format!("car {id} actor unavailable"),
        )
    })?;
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
    state.grafana.cache.clear().await;
    Ok(Json(updated))
}

#[derive(Deserialize)]
pub(crate) struct DrivesQuery {
    pub(crate) car_id: i16,
    pub(crate) from: Option<String>,
    pub(crate) to: Option<String>,
    pub(crate) range: Option<String>,
    pub(crate) geofence_id: Option<i32>,
    pub(crate) geofence_ids: Option<String>,
    pub(crate) q: Option<String>,
    pub(crate) min_dist: Option<Decimal>,
    pub(crate) min_speed: Option<Decimal>,
    pub(crate) efficiency: Option<String>,
    pub(crate) include_reduced_range: Option<bool>,
    pub(crate) collapse_reparks: Option<bool>,
}

fn parse_csv_i32_list(single: Option<i32>, multi: Option<&str>) -> Option<Vec<i32>> {
    let mut out = Vec::new();
    if let Some(id) = single
        && id > 0
    {
        out.push(id);
    }
    if let Some(raw) = multi {
        for tok in raw.split(',') {
            let t = tok.trim().trim_matches('\'').trim_matches('"');
            if t.is_empty() || t == "$__all" {
                continue;
            }
            if let Ok(id) = t.parse::<i32>()
                && id > 0
                && !out.contains(&id)
            {
                out.push(id);
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn all_time_epoch() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2008, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap()
}

fn parse_relative_duration(raw: &str) -> Option<chrono::Duration> {
    let s = raw.trim().strip_prefix("now-").unwrap_or(raw.trim()).trim();
    if s.len() < 2 {
        return None;
    }
    let (num_str, unit) = s.split_at(s.len() - 1);
    let n: i64 = num_str.parse().ok()?;
    if n <= 0 || n > 100_000_000 {
        return None;
    }
    match unit {
        "s" => Some(chrono::Duration::seconds(n)),
        "m" => Some(chrono::Duration::minutes(n)),
        "h" => Some(chrono::Duration::hours(n)),
        "d" => Some(chrono::Duration::days(n.min(36_500))),
        "w" => Some(chrono::Duration::days(n.saturating_mul(7).min(36_500))),
        "M" => Some(chrono::Duration::days(n.saturating_mul(30).min(36_500))),
        "y" => Some(chrono::Duration::days(n.saturating_mul(365).min(36_500))),
        _ => None,
    }
}

fn parse_dt_bound_at(s: &str, default_end: bool, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == "now" {
        return Some(now);
    }
    if trimmed == "all" {
        return Some(if default_end { now } else { all_time_epoch() });
    }
    if trimmed.starts_with("now-")
        && let Some(dur) = parse_relative_duration(trimmed)
    {
        return Some((now - dur).max(all_time_epoch()));
    }
    if (10..=14).contains(&trimmed.len())
        && trimmed
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_digit() || (i == 0 && b == b'-'))
        && let Ok(n) = trimmed.parse::<i64>()
    {
        let digits = trimmed.trim_start_matches('-').len();
        let dt = if digits <= 10 {
            DateTime::<Utc>::from_timestamp(n, 0)
        } else {
            DateTime::<Utc>::from_timestamp_millis(n)
        };
        if let Some(utc_dt) = dt {
            return Some(utc_dt.naive_utc());
        }
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.naive_utc());
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(trimmed, fmt) {
            return Some(dt);
        }
    }
    for fmt in ["%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M"] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(trimmed, fmt) {
            return Some(if default_end {
                dt + chrono::Duration::seconds(59)
            } else {
                dt
            });
        }
    }
    if trimmed.len() == 10 {
        return NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
            .ok()
            .and_then(|d| {
                if default_end {
                    d.and_hms_opt(23, 59, 59)
                } else {
                    d.and_hms_opt(0, 0, 0)
                }
            });
    }
    None
}

fn parse_list_bounds_with_default_at(
    from: Option<&str>,
    to: Option<&str>,
    range: Option<&str>,
    default_range: Option<&str>,
    now: NaiveDateTime,
) -> (NaiveDateTime, NaiveDateTime) {
    let has_from = from.is_some_and(|s| !s.trim().is_empty());
    let has_to = to.is_some_and(|s| !s.trim().is_empty());
    if has_from || has_to {
        let mut start = from
            .and_then(|s| parse_dt_bound_at(s, false, now))
            .unwrap_or_else(all_time_epoch);
        let mut end = to
            .and_then(|s| parse_dt_bound_at(s, true, now))
            .unwrap_or(now);
        if start > end {
            std::mem::swap(&mut start, &mut end);
        }
        return (start, end);
    }
    if let Some(r) = range
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(default_range)
    {
        if r == "all" {
            return (all_time_epoch(), now);
        }
        if let Some(dur) = parse_relative_duration(r) {
            return ((now - dur).max(all_time_epoch()), now);
        }
    }
    (all_time_epoch(), now)
}

pub(crate) fn parse_list_bounds(
    from: Option<&str>,
    to: Option<&str>,
    range: Option<&str>,
) -> (NaiveDateTime, NaiveDateTime) {
    parse_list_bounds_with_default_at(from, to, range, None, Utc::now().naive_utc())
}

fn parse_optional_since_at(range: Option<&str>, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let r = range?.trim();
    if r.is_empty() || r == "all" {
        return None;
    }
    if let Some(dur) = parse_relative_duration(r) {
        return Some((now - dur).max(all_time_epoch()));
    }
    parse_dt_bound_at(r, false, now)
}

async fn drives_picker(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DrivesQuery>,
) -> ApiRes<Vec<tm_db::analytics::DrivePickerRow>> {
    let settings = get_global_settings(&state.analytics_pool).await.map_err(db_err)?;
    let (from, to) = parse_list_bounds(q.from.as_deref(), q.to.as_deref(), q.range.as_deref());
    let rows = list_drives_picker(&state.analytics_pool, q.car_id, from, to, settings.unit_of_length)
        .await
        .map_err(db_err)?;
    Ok(Json(rows))
}

pub(crate) async fn fetch_drives_rows(
    state: &AppState,
    q: DrivesQuery,
) -> Result<Vec<tm_db::analytics::DriveListRow>, (StatusCode, String)> {
    let settings = get_global_settings(&state.analytics_pool).await.map_err(db_err)?;
    let (from, to) = parse_list_bounds(q.from.as_deref(), q.to.as_deref(), q.range.as_deref());
    let rows = list_drives(
        &state.analytics_pool,
        &DrivesFilter {
            car_id: q.car_id,
            from,
            to,
            length_unit: settings.unit_of_length,
            temperature_unit: settings.unit_of_temperature,
            preferred_range: settings.preferred_range,
            min_distance: q
                .min_dist
                .filter(|v| !v.is_sign_negative())
                .unwrap_or(Decimal::ZERO),
            min_speed: q
                .min_speed
                .filter(|v| !v.is_sign_negative())
                .unwrap_or(Decimal::ZERO),
            geofence_ids: parse_csv_i32_list(q.geofence_id, q.geofence_ids.as_deref()),
            location: q.q.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
            efficiency_mode: q
                .efficiency
                .filter(|s| s == "slope-adjusted" || s == "by distance")
                .unwrap_or_else(|| "slope-adjusted".to_owned()),
            sort_by: None,
            sort_dir: None,
            include_reduced_range: q.include_reduced_range.unwrap_or(true),
        },
    )
    .await
    .map_err(db_err)?;

    let prefs = state.feature_prefs.read().await.clone();
    if q.collapse_reparks != Some(false)
        && let Some((gap, km)) = prefs.repark_params()
    {
        Ok(collapse_repark_drive_rows(
            rows,
            gap,
            km,
            settings.unit_of_length,
        ))
    } else {
        Ok(rows)
    }
}

async fn drives_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DrivesQuery>,
) -> ApiRes<Vec<tm_db::analytics::DriveListRow>> {
    let rows = fetch_drives_rows(&state, q).await?;
    if rows.len() >= 128 {
        crate::grafana_store::mark_allocator_dirty();
    }
    Ok(Json(rows))
}

async fn drive_detail(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<tm_db::analytics::ColumnarDriveTelemetry> {
    let data = get_drive_telemetry(&state.analytics_pool, id).await.map_err(db_err)?;
    crate::grafana_store::mark_allocator_dirty();
    Ok(Json(data))
}

#[derive(Default, Deserialize)]
pub(crate) struct ChargesQuery {
    pub(crate) car_id: i16,
    pub(crate) from: Option<String>,
    pub(crate) to: Option<String>,
    pub(crate) range: Option<String>,
    pub(crate) geofence_id: Option<i32>,
    pub(crate) geofence_ids: Option<String>,
    pub(crate) q: Option<String>,
    pub(crate) charge_type: Option<String>,
    pub(crate) min_cost: Option<Decimal>,
    pub(crate) min_duration_min: Option<i16>,
}

pub(crate) fn filter_charge_rows(
    rows: Vec<tm_db::analytics::ChargeListRow>,
    q: &ChargesQuery,
) -> Vec<tm_db::analytics::ChargeListRow> {
    let gf_ids = parse_csv_i32_list(q.geofence_id, q.geofence_ids.as_deref());
    let loc_filter = q
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let types: Vec<String> = q
        .charge_type
        .as_deref()
        .map(|raw| {
            raw.split(',')
                .map(|s| s.trim().trim_matches('\'').trim_matches('"').to_ascii_uppercase())
                .filter(|s| !s.is_empty() && s != "$__ALL" && s != "ALL")
                .collect()
        })
        .unwrap_or_default();
    let has_ac = types.iter().any(|t| t == "AC");
    let has_dc = types.iter().any(|t| t == "DC" || t == "SUPERCHARGER");
    let filter_type = !types.is_empty() && !(has_ac && has_dc);
    let min_cost = q.min_cost.filter(|c| !c.is_sign_negative());
    let min_dur = q.min_duration_min.filter(|&d| d > 0);

    rows.into_iter()
        .filter(|r| {
            if let Some(ref ids) = gf_ids
                && !r.geofence_id.is_some_and(|g| ids.contains(&g))
            {
                return false;
            }
            if let Some(ref needle) = loc_filter {
                let loc = r.location.as_deref().unwrap_or("").to_ascii_lowercase();
                if !loc.contains(needle) {
                    return false;
                }
            }
            if filter_type {
                let matched = types.iter().any(|t| match t.as_str() {
                    "AC" => r.charger_type == "AC",
                    "DC" => r.charger_type == "DC" || r.charger_type == "Supercharger",
                    "SUPERCHARGER" => r.charger_type == "Supercharger",
                    _ => false,
                });
                if !matched {
                    return false;
                }
            }
            if let Some(mc) = min_cost
                && !r.cost.is_some_and(|c| c >= mc)
            {
                return false;
            }
            if let Some(md) = min_dur
                && !r.duration_min.is_some_and(|d| d >= md)
            {
                return false;
            }
            true
        })
        .collect()
}

async fn charges_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ChargesQuery>,
) -> ApiRes<serde_json::Value> {
    let (from, to) = parse_list_bounds(q.from.as_deref(), q.to.as_deref(), q.range.as_deref());
    let items = filter_charge_rows(
        list_charges(&state.analytics_pool, q.car_id, from, to)
            .await
            .map_err(db_err)?,
        &q,
    );
    if items.len() >= 128 {
        crate::grafana_store::mark_allocator_dirty();
    }
    let summary = summarize_charge_rows(&items);
    Ok(Json(serde_json::json!({ "items": items, "summary": summary })))
}

async fn charge_curve(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<tm_db::analytics::ColumnarChargeTelemetry> {
    let data = get_charge_telemetry(&state.analytics_pool, id).await.map_err(db_err)?;
    crate::grafana_store::mark_allocator_dirty();
    Ok(Json(data))
}

#[derive(Deserialize)]
struct PatchCostBody {
    cost: Option<Decimal>,
    cost_per_kwh: Option<Decimal>,
    #[serde(default)]
    clear: bool,
}

async fn patch_charge_cost(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
    Json(body): Json<PatchCostBody>,
) -> ApiRes<serde_json::Value> {
    let cost = update_charge_cost_opt(&state.pool, id, body.cost, body.cost_per_kwh, body.clear)
        .await
        .map_err(|e| match e {
            tm_db::DbError::Config(msg) => (StatusCode::BAD_REQUEST, msg),
            tm_db::DbError::ChargingProcessNotFound(cid) => {
                (StatusCode::NOT_FOUND, format!("Charge #{cid} not found"))
            }
            other => db_err(other),
        })?;
    state.grafana.cache.invalidate_domain(CacheDomain::Charges).await;
    Ok(Json(serde_json::json!({ "cost": cost })))
}

#[derive(Deserialize)]
pub(crate) struct CarIdQuery {
    pub(crate) car_id: i16,
}

async fn battery_health(
    State(state): State<Arc<AppState>>,
    Query(q): Query<CarIdQuery>,
) -> ApiRes<tm_db::analytics::BatteryHealthReport> {
    let report = get_battery_health_v2(&state.analytics_pool, q.car_id)
        .await
        .map_err(db_err)?;
    crate::grafana_store::mark_allocator_dirty();
    Ok(Json(report))
}

async fn home_summary(
    State(state): State<Arc<AppState>>,
    Query(q): Query<CarIdQuery>,
) -> ApiRes<HomeSummaryResponse> {
    let settings = get_global_settings(&state.analytics_pool).await.map_err(db_err)?;
    let prefs = state.feature_prefs.read().await.clone();
    let (from, to) = parse_list_bounds(None, None, Some("30d"));
    let summary = get_home_summary_ext(
        &state.analytics_pool,
        q.car_id,
        from,
        to,
        settings.unit_of_length,
        settings.preferred_range,
        prefs.repark_params(),
    )
    .await
    .map_err(db_err)?;
    crate::grafana_store::mark_allocator_dirty();
    Ok(Json(summary))
}

#[derive(Deserialize)]
struct ReportQuery {
    car_id: i16,
    month: Option<String>,
    tz_offset: Option<i32>,
}

fn resolve_month_bounds(month: Option<&str>, tz_offset_mins: i32) -> (String, NaiveDateTime, NaiveDateTime) {
    let tz_offset_mins = tz_offset_mins.clamp(-840, 840);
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
    let tz_offset = q.tz_offset.unwrap_or(0).clamp(-840, 840);
    let prefs = state.feature_prefs.read().await.clone();
    let (month, _, _) = resolve_month_bounds(q.month.as_deref(), tz_offset);
    let res = get_monthly_report_ext(
        &state.analytics_pool,
        q.car_id,
        &month,
        tz_offset,
        prefs.repark_params(),
        prefs.places_custom_enabled,
    )
    .await
    .map_err(db_err)?;
    crate::grafana_store::mark_allocator_dirty();
    Ok(Json(res))
}

async fn monthly_footprint(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ReportQuery>,
) -> ApiRes<tm_db::analytics::FootprintResponse> {
    let tz_offset = q.tz_offset.unwrap_or(0).clamp(-840, 840);
    let (_, from_utc, to_utc) = resolve_month_bounds(q.month.as_deref(), tz_offset);
    let res = get_footprint(&state.analytics_pool, q.car_id, from_utc, to_utc)
        .await
        .map_err(db_err)?;
    crate::grafana_store::mark_allocator_dirty();
    Ok(Json(res))
}

async fn drive_speed_bands(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<tm_db::analytics::SpeedBandsReport> {
    let res = get_drive_speed_bands(&state.analytics_pool, id)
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
    include_hidden: Option<bool>,
}

async fn frequent_places(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PlacesQuery>,
) -> ApiRes<Vec<tm_db::analytics::FrequentPlace>> {
    let prefs = state.feature_prefs.read().await.clone();
    let now = Utc::now().naive_utc();
    let since = if q.month.as_deref().is_some_and(|m| !m.trim().is_empty()) {
        let (_, from_utc, _) = resolve_month_bounds(q.month.as_deref(), q.tz_offset.unwrap_or(0));
        Some(from_utc)
    } else {
        parse_optional_since_at(q.range.as_deref(), now)
    };
    let lim = q.limit.unwrap_or(25).clamp(1, 200) as i64;
    let rows = get_frequent_places_ext(
        &state.analytics_pool,
        q.car_id,
        since,
        None,
        lim,
        prefs.repark_params(),
        prefs.places_custom_enabled,
        q.include_hidden.unwrap_or(false),
    )
    .await
    .map_err(db_err)?;
    Ok(Json(rows))
}

// ---------------------------------------------------------------------------
// Feature Prefs, Day Timeline, Temp Efficiency, Year Review, Journeys,
// Places Overrides, Weather, Device Tokens & Web Push Handlers
// ---------------------------------------------------------------------------

async fn feature_prefs_get(State(state): State<Arc<AppState>>) -> ApiRes<FeaturePrefs> {
    let cur = state.feature_prefs.read().await.clone();
    Ok(Json(cur))
}

async fn feature_prefs_patch(
    State(state): State<Arc<AppState>>,
    Json(patch): Json<FeaturePrefsPatch>,
) -> ApiRes<FeaturePrefs> {
    let updated = patch_feature_prefs(&state.pool, &patch)
        .await
        .map_err(db_err)?;
    *state.feature_prefs.write().await = updated.clone();
    if !updated.device_tokens_enabled {
        state.verified_tokens.clear();
        state.bump_auth_revocation();
    }
    Ok(Json(updated))
}

#[derive(Deserialize)]
struct TimelineQuery {
    car_id: i16,
    date: Option<String>,
    tz_offset: Option<i32>,
}

async fn day_timeline(
    State(state): State<Arc<AppState>>,
    Query(q): Query<TimelineQuery>,
) -> ApiRes<tm_db::analytics::DayTimeline> {
    if !state.feature_prefs.read().await.home_day_timeline_enabled {
        return Err((StatusCode::NOT_FOUND, "Day timeline is disabled".to_owned()));
    }
    let tz = q.tz_offset.unwrap_or(0).clamp(-840, 840);
    let local_today = (Utc::now().naive_utc() + chrono::Duration::minutes(i64::from(tz))).date();
    let date = q
        .date
        .as_deref()
        .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
        .unwrap_or(local_today);
    let tl = get_day_timeline(&state.analytics_pool, q.car_id, date, tz)
        .await
        .map_err(db_err)?;
    Ok(Json(tl))
}

#[derive(Deserialize)]
struct EffTempQuery {
    car_id: i16,
    range: Option<String>,
}

async fn efficiency_temp(
    State(state): State<Arc<AppState>>,
    Query(q): Query<EffTempQuery>,
) -> ApiRes<Vec<tm_db::analytics::EfficiencyTempBin>> {
    let settings = get_global_settings(&state.analytics_pool).await.map_err(db_err)?;
    let bounds = if q.range.as_deref().is_some_and(|r| r != "all") {
        Some(parse_list_bounds(None, None, q.range.as_deref()))
    } else {
        None
    };
    let bins = get_efficiency_by_temp_range(&state.analytics_pool, q.car_id, settings.preferred_range, bounds)
        .await
        .map_err(db_err)?;
    Ok(Json(bins))
}

#[derive(Deserialize)]
struct YearReviewQuery {
    car_id: i16,
    year: Option<i32>,
    tz_offset: Option<i32>,
}

async fn year_review(
    State(state): State<Arc<AppState>>,
    Query(q): Query<YearReviewQuery>,
) -> ApiRes<tm_db::extensions::YearReviewReport> {
    let prefs = state.feature_prefs.read().await.clone();
    if !prefs.year_review_enabled {
        return Err((StatusCode::NOT_FOUND, "Year in Review is disabled".to_owned()));
    }
    let rep = get_year_review(
        &state.analytics_pool,
        q.car_id,
        q.year,
        q.tz_offset.unwrap_or(0).clamp(-840, 840),
        prefs.repark_params(),
        prefs.places_custom_enabled,
    )
    .await
    .map_err(db_err)?;
    crate::grafana_store::mark_allocator_dirty();
    Ok(Json(rep))
}

async fn journeys_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<CarIdQuery>,
) -> ApiRes<Vec<tm_db::extensions::JourneySummary>> {
    if !state.feature_prefs.read().await.journeys_enabled {
        return Err((StatusCode::NOT_FOUND, "Journeys feature is disabled".to_owned()));
    }
    let settings = get_global_settings(&state.analytics_pool).await.map_err(db_err)?;
    let list = list_journeys(
        &state.analytics_pool,
        q.car_id,
        settings.unit_of_length,
        settings.preferred_range,
    )
    .await
    .map_err(db_err)?;
    Ok(Json(list))
}

#[derive(Deserialize)]
struct JourneySuggestQuery {
    car_id: i16,
    max_gap_hours: Option<u32>,
    min_total_km: Option<f64>,
}

async fn journeys_suggestions(
    State(state): State<Arc<AppState>>,
    Query(q): Query<JourneySuggestQuery>,
) -> ApiRes<Vec<tm_db::extensions::JourneySuggestion>> {
    if !state.feature_prefs.read().await.journeys_enabled {
        return Err((StatusCode::NOT_FOUND, "Journeys feature is disabled".to_owned()));
    }
    let list = suggest_journeys(
        &state.analytics_pool,
        q.car_id,
        q.max_gap_hours.unwrap_or(6),
        q.min_total_km.unwrap_or(20.0),
    )
    .await
    .map_err(db_err)?;
    Ok(Json(list))
}

#[derive(Deserialize)]
struct CreateJourneyBody {
    car_id: i16,
    title: String,
    #[serde(default)]
    notes: String,
    drive_ids: Vec<i32>,
}

async fn journeys_create(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CreateJourneyBody>,
) -> ApiRes<serde_json::Value> {
    if !state.feature_prefs.read().await.journeys_enabled {
        return Err((StatusCode::NOT_FOUND, "Journeys feature is disabled".to_owned()));
    }
    let id = create_journey(&state.pool, body.car_id, &body.title, &body.notes, &body.drive_ids)
        .await
        .map_err(|e| match e {
            tm_db::DbError::Config(m) => (StatusCode::BAD_REQUEST, m),
            other => db_err(other),
        })?;
    Ok(Json(serde_json::json!({ "id": id })))
}

async fn journeys_update(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
    Json(patch): Json<JourneyPatch>,
) -> ApiRes<serde_json::Value> {
    if !state.feature_prefs.read().await.journeys_enabled {
        return Err((StatusCode::NOT_FOUND, "Journeys feature is disabled".to_owned()));
    }
    let ok = update_journey(&state.pool, id, &patch).await.map_err(|e| match e {
        tm_db::DbError::Config(m) => (StatusCode::BAD_REQUEST, m),
        other => db_err(other),
    })?;
    if !ok {
        return Err((StatusCode::NOT_FOUND, "Journey not found".to_owned()));
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn journeys_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<serde_json::Value> {
    let ok = delete_journey(&state.pool, id).await.map_err(db_err)?;
    Ok(Json(serde_json::json!({ "ok": ok })))
}

async fn journeys_route(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<tm_db::extensions::JourneyRoute> {
    let route = get_journey_route(&state.analytics_pool, id).await.map_err(db_err)?;
    crate::grafana_store::mark_allocator_dirty();
    Ok(Json(route))
}

async fn places_override_put(
    State(state): State<Arc<AppState>>,
    Json(input): Json<PlaceOverrideInput>,
) -> ApiRes<tm_db::extensions::PlaceOverride> {
    if !state.feature_prefs.read().await.places_custom_enabled {
        return Err((StatusCode::NOT_FOUND, "Place customization is disabled".to_owned()));
    }
    let row = upsert_place_override(&state.pool, &input)
        .await
        .map_err(|e| match e {
            tm_db::DbError::Config(m) => (StatusCode::BAD_REQUEST, m),
            other => db_err(other),
        })?;
    Ok(Json(row))
}

async fn places_override_delete(
    State(state): State<Arc<AppState>>,
    Path(loc_key): Path<String>,
) -> ApiRes<serde_json::Value> {
    let ok = delete_place_override(&state.pool, &loc_key)
        .await
        .map_err(db_err)?;
    Ok(Json(serde_json::json!({ "ok": ok })))
}

async fn post_geofence(
    State(state): State<Arc<AppState>>,
    Json(input): Json<GeofenceInput>,
) -> ApiRes<tm_db::types::GeofenceRow> {
    let row = create_geofence(&state.pool, &input)
        .await
        .map_err(|e| match e {
            tm_db::DbError::Config(msg) => (StatusCode::BAD_REQUEST, msg),
            other => db_err(other),
        })?;
    state.reload_geofences().await;
    state.grafana.cache.clear().await;
    Ok(Json(row))
}

async fn put_geofence(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
    Json(input): Json<GeofenceInput>,
) -> ApiRes<tm_db::types::GeofenceRow> {
    let row = update_geofence(&state.pool, id, &input)
        .await
        .map_err(|e| match e {
            tm_db::DbError::Config(msg) => (StatusCode::BAD_REQUEST, msg),
            other => db_err(other),
        })?;
    state.reload_geofences().await;
    state.grafana.cache.clear().await;
    Ok(Json(row))
}

async fn del_geofence(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<serde_json::Value> {
    let ok = delete_geofence(&state.pool, id).await.map_err(db_err)?;
    state.reload_geofences().await;
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "ok": ok })))
}

#[derive(Deserialize)]
struct GeofenceTariffsPutBody {
    rules: Vec<tm_db::tariffs::TariffRuleInput>,
    #[serde(default)]
    recalculate: bool,
}

async fn geofence_tariffs_get(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<serde_json::Value> {
    let rules = tm_db::tariffs::list_geofence_tariffs(&state.analytics_pool, id)
        .await
        .map_err(db_err)?;
    Ok(Json(serde_json::json!({ "rules": rules })))
}

async fn geofence_tariffs_put(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
    Json(body): Json<GeofenceTariffsPutBody>,
) -> ApiRes<serde_json::Value> {
    tm_db::tariffs::validate_tou_rules(&body.rules).map_err(|e| match e {
        tm_db::DbError::Config(msg) => (StatusCode::BAD_REQUEST, msg),
        other => db_err(other),
    })?;
    let saved = tm_db::tariffs::replace_geofence_tariffs(&state.pool, id, &body.rules)
        .await
        .map_err(|e| match e {
            tm_db::DbError::Config(msg) => (StatusCode::BAD_REQUEST, msg),
            other => db_err(other),
        })?;
    let recalculated = if body.recalculate {
        tm_db::tariffs::recalculate_geofence_tou_costs_in_tz(&state.pool, id, &state.config.tz)
            .await
            .map_err(|e| match e {
                tm_db::DbError::Config(msg) => (StatusCode::BAD_REQUEST, msg),
                other => db_err(other),
            })?
    } else {
        0
    };
    if recalculated > 0 {
        state.grafana.cache.invalidate_domain(CacheDomain::Charges).await;
    }
    Ok(Json(serde_json::json!({
        "rules": saved,
        "recalculated": recalculated,
    })))
}

async fn patch_settings(
    State(state): State<Arc<AppState>>,
    Json(patch): Json<SettingsPatch>,
) -> ApiRes<tm_db::types::GlobalSettings> {
    let updated = update_global_settings(&state.pool, &patch)
        .await
        .map_err(db_err)?;
    let len_u = match updated.unit_of_length {
        tm_db::types::LengthUnit::Mi => "mi",
        tm_db::types::LengthUnit::Km => "km",
    };
    let temp_u = match updated.unit_of_temperature {
        tm_db::types::TemperatureUnit::Fahrenheit => "F",
        tm_db::types::TemperatureUnit::Celsius => "C",
    };
    let press_u = match updated.unit_of_pressure {
        tm_db::types::PressureUnit::Psi => "psi",
        tm_db::types::PressureUnit::Bar => "bar",
    };
    let _ = state
        .mqtt_units_tx
        .send((len_u.to_owned(), temp_u.to_owned(), press_u.to_owned()));
    state.grafana.cache.clear().await;
    Ok(Json(updated))
}





// ============================================================================
// Generic Grafana JSON Engine Endpoints
// ============================================================================

fn json_with_etag<T: Serialize>(
    req_headers: &HeaderMap,
    etag: String,
    payload: &T,
) -> Response {
    let etag_hdr = HeaderValue::try_from(etag.as_str()).ok();
    if let Some(inm) = req_headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        && inm
            .split(',')
            .any(|p| p.trim().trim_start_matches("W/") == etag)
    {
        let mut builder = Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::CACHE_CONTROL, "private, max-age=300");
        if let Some(hv) = etag_hdr {
            builder = builder.header(header::ETAG, hv);
        }
        return builder.body(Body::empty()).unwrap_or_else(|e| {
            (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
        });
    }

    match serde_json::to_vec(payload) {
        Ok(bytes) => {
            let mut builder = Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::CACHE_CONTROL, "private, max-age=300");
            if let Some(hv) = etag_hdr {
                builder = builder.header(header::ETAG, hv);
            }
            builder.body(Body::from(bytes)).unwrap_or_else(|e| {
                (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
            })
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn grafana_dashboards_list(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let list = state.grafana.list().await;
    let etag = format!("\"gf-list-v{}\"", state.grafana.catalog_version());
    json_with_etag(&headers, etag, &list)
}

async fn grafana_dashboard_get(
    State(state): State<Arc<AppState>>,
    Path(uid): Path<String>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let norm = state
        .grafana
        .get_normalized(&state.analytics_pool, &uid)
        .await
        .map_err(|e| (StatusCode::NOT_FOUND, e))?;
    let bytes = serde_json::to_vec(&norm).map_err(db_err)?;
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(uid.as_bytes());
    hasher.update([0u8]);
    hasher.update(&bytes);
    let digest = hasher.finalize();
    let mut short_hex = String::with_capacity(24);
    for b in &digest[..12] {
        use std::fmt::Write as _;
        let _ = write!(short_hex, "{b:02x}");
    }
    let etag = format!("\"gf-dash-v{}-{short_hex}\"", state.grafana.catalog_version());
    if let Some(inm) = headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok())
        && inm.split(',').any(|p| p.trim().trim_start_matches("W/") == etag)
    {
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::CACHE_CONTROL, "private, max-age=60, must-revalidate")
            .header(header::ETAG, etag)
            .body(Body::empty())
            .map_err(db_err);
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "private, max-age=60, must-revalidate")
        .header(header::ETAG, etag)
        .body(Body::from(bytes))
        .map_err(db_err)
}

async fn grafana_dashboard_query(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(uid): Path<String>,
    Json(req): Json<GrafanaQueryRequest>,
) -> Result<Response, (StatusCode, String)> {
    let accepts_gzip = crate::assets::header_accepts_encoding(&headers, "gzip");
    let (body, is_gzip) = state
        .grafana
        .query_encoded(&state.analytics_pool, &uid, &req, accepts_gzip)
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
    builder
        .body(Body::from(body))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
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


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use axum::http::Method;
    use clap::Parser;
    use sqlx::postgres::PgPoolOptions;
    use tokio::sync::{RwLock, broadcast, watch};
    use tower::ServiceExt;

    use crate::config::AppConfig;
    use crate::grafana_store::GrafanaStore;

    fn make_test_router() -> Router {
        make_test_router_with_auth(None)
    }

    fn make_test_router_with_auth(auth_password: Option<&str>) -> Router {
        make_test_router_with_opts(auth_password, false)
    }

    fn make_test_state(auth_password: Option<&str>, trust_proxy: bool) -> Arc<AppState> {
        let mut cfg = AppConfig::parse_from(["teslamate-rs"]);
        cfg.auth_password = auth_password.map(str::to_owned);
        cfg.trust_proxy_headers = trust_proxy;
        let pool = PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(200))
            .connect_lazy("postgres://127.0.0.1:1/teslamate")
            .expect("lazy PgPool URL should parse");
        let http = reqwest::Client::new();
        let owner_api = tm_crypto_api::OwnerApiClient::new(http.clone(), None);
        let geocoder = Arc::new(tm_io::OsmGeocoder::new(http.clone()));
        let srtm = tm_io::SrtmReader::new(None);
        let (ws_tx, _) = broadcast::channel::<Arc<str>>(8);
        let (shutdown_tx, _) = watch::channel(false);
        let (mqtt_units_tx, _) = watch::channel(("km".to_owned(), "C".to_owned(), "bar".to_owned()));
        let (car1_tx, mut car1_rx) = tokio::sync::mpsc::channel(16);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                while car1_rx.recv().await.is_some() {}
            });
        }
        let mut car_cmds_map = HashMap::new();
        car_cmds_map.insert(1_i16, car1_tx);

        let analytics_pool = pool.clone();
        Arc::new(AppState {
            config: cfg,
            pool,
            analytics_pool,
            vault: None,
            http,
            owner_api,
            geocoder,
            srtm,
            terrain_notify: Arc::new(tokio::sync::Notify::new()),
            geofences: Arc::new(RwLock::new(Vec::new())),
            summaries: Arc::new(RwLock::new(HashMap::new())),
            ws_tx,
            mqtt_tx: None,
            mqtt_units_tx,
            mqtt_status: Arc::new(tm_io::MqttStatus::disabled("localhost".to_owned(), 1883, false)),
            car_cmds: Arc::new(RwLock::new(car_cmds_map)),
            account_locks: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            token_cache: Arc::new(RwLock::new(HashMap::new())),
            failed_accounts: Arc::new(RwLock::new(HashSet::new())),
            car_bindings: Arc::new(RwLock::new(HashMap::new())),
            active_drives: Arc::new(RwLock::new(HashMap::new())),
            active_charges: Arc::new(RwLock::new(HashMap::new())),
            actor_handles: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            shutdown_tx,
            import_running: Arc::new(AtomicBool::new(false)),
            import_message: Arc::new(RwLock::new(None)),
            backup_running: Arc::new(AtomicBool::new(false)),
            backup_message: Arc::new(RwLock::new(None)),
            cloud_running: Arc::new(AtomicBool::new(false)),
            cloud_config_lock: Arc::new(tokio::sync::Mutex::new(())),
            cloud_progress: Arc::new(RwLock::new(CloudBackupProgress::default())),
            grafana: Arc::new(GrafanaStore::load(None)),
            feature_prefs: Arc::new(RwLock::new(FeaturePrefs::default())),
            pair_limiter: Arc::new(tokio::sync::Mutex::new(
                crate::device_auth::PairingRateLimiter::default(),
            )),
            verified_tokens: crate::device_auth::VerifiedTokenCache::default(),
            weather_inflight: std::sync::Mutex::new(HashMap::new()),
            reconcile_lock: Arc::new(tokio::sync::Mutex::new(())),
            ws_semaphore: Arc::new(tokio::sync::Semaphore::new(64)),
            auth_revocation_tx: tokio::sync::watch::channel(0u64).0,
        })
    }

    fn make_test_router_with_opts(auth_password: Option<&str>, trust_proxy: bool) -> Router {
        build_router(make_test_state(auth_password, trust_proxy))
    }

    #[test]
    fn build_drive_gpx_xml_emits_valid_gpx_1_1() {
        let data = tm_db::analytics::ColumnarDriveTelemetry {
            drive_id: 42,
            ts: vec![1_700_000_000_000, 1_700_000_005_000, 1_700_000_010_000],
            lat: vec![31.230401, f64::NAN, 31.231234],
            lon: vec![121.473701, 121.474, 200.0],
            elev: vec![Some(18), Some(20), Some(22)],
            speed: vec![Some(64), Some(70), Some(72)],
            power: vec![Some(15), None, Some(10)],
            soc: vec![Some(78), Some(78), Some(77)],
            ..Default::default()
        };

        let xml = build_drive_gpx_xml(&data);
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(xml.contains("<gpx version=\"1.1\" creator=\"teslamate-rs\""));
        assert!(xml.contains("<name>Drive #42</name>"));
        assert!(xml.contains("<trkpt lat=\"31.230401\" lon=\"121.473701\">"));
        assert!(xml.contains("<ele>18</ele>"));
        assert!(xml.contains("<time>2023-11-14T22:13:20Z</time>"));
        assert!(xml.contains("<tm:speed_kmh>64</tm:speed_kmh>"));
        assert!(xml.contains("<tm:power_kw>15</tm:power_kw>"));
        assert!(xml.contains("<tm:soc>78</tm:soc>"));
        // Invalid NaN / out-of-range longitude points are excluded
        assert_eq!(xml.matches("<trkpt ").count(), 1);
    }

    #[tokio::test]
    async fn health_liveness_returns_200() {
        let app = make_test_router();
        for path in ["/api/health", "/health"] {
            let req = Request::builder()
                .method(Method::GET)
                .uri(path)
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK, "path {path}");
            let bytes = axum::body::to_bytes(res.into_body(), 64 * 1024).await.unwrap();
            let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(v["status"], "ok");
        }
    }

    #[tokio::test]
    async fn health_ready_returns_503_when_db_unreachable() {
        let app = make_test_router();
        for path in ["/health/ready", "/api/health/ready"] {
            let req = Request::builder()
                .method(Method::GET)
                .uri(path)
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE, "path {path}");
            let bytes = axum::body::to_bytes(res.into_body(), 64 * 1024).await.unwrap();
            let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(v["status"], "degraded");
            assert_eq!(v["db"], "error");
        }
    }

    #[tokio::test]
    async fn spa_does_not_shadow_unknown_api_or_asset_routes() {
        let app = make_test_router();
        for path in ["/api/does-not-exist", "/assets/missing.js"] {
            let req = Request::builder()
                .method(Method::GET)
                .uri(path)
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "path {path}");
        }
    }

    #[tokio::test]
    async fn spa_client_route_falls_back_to_index_html() {
        let app = make_test_router();
        let req = Request::builder()
            .method(Method::GET)
            .uri("/dashboards/drives")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let ct = res
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(ct.contains("text/html"), "unexpected content-type: {ct}");
    }

    #[test]
    fn csv_escape_handles_commas_quotes_and_newlines() {
        assert_eq!(csv_escape("Home"), "Home");
        assert_eq!(csv_escape("Example City, Country"), "\"Example City, Country\"");
        assert_eq!(csv_escape("He said \"Hi\""), "\"He said \"\"Hi\"\"\"");
        assert_eq!(csv_escape("Line1\nLine2"), "\"Line1\nLine2\"");
        // Spreadsheet formula-injection neutralization while preserving negative numbers
        assert_eq!(csv_escape("-12.5"), "-12.5");
        assert_eq!(csv_escape("=CMD|' /C calc'!A0"), "'=CMD|' /C calc'!A0");
        assert_eq!(csv_escape("+SUM(A1:A2)"), "'+SUM(A1:A2)");
        assert_eq!(csv_escape("@IMPORTXML(A1,B1)"), "\"'@IMPORTXML(A1,B1)\"");
        assert_eq!(csv_escape("-1+1"), "'-1+1");
    }

    #[tokio::test]
    async fn grafana_dashboards_list_supports_etag_304() {
        let app = make_test_router();
        let req1 = Request::builder()
            .method(Method::GET)
            .uri("/api/grafana/dashboards")
            .body(Body::empty())
            .unwrap();
        let res1 = app.clone().oneshot(req1).await.unwrap();
        assert_eq!(res1.status(), StatusCode::OK);
        let etag = res1
            .headers()
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok())
            .expect("ETag header should be present")
            .to_owned();

        let req2 = Request::builder()
            .method(Method::GET)
            .uri("/api/grafana/dashboards")
            .header(header::IF_NONE_MATCH, etag)
            .body(Body::empty())
            .unwrap();
        let res2 = app.oneshot(req2).await.unwrap();
        assert_eq!(res2.status(), StatusCode::NOT_MODIFIED);
    }

    #[tokio::test]
    async fn basic_auth_protects_routes_but_allows_health_probes() {
        use base64::Engine as _;

        let app = make_test_router_with_auth(Some("secret123"));

        // Health probes stay exempt even when Basic Auth is enabled
        for path in ["/health", "/health/ready", "/api/health", "/api/health/ready"] {
            let req = Request::builder()
                .method(Method::GET)
                .uri(path)
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_ne!(res.status(), StatusCode::UNAUTHORIZED, "path {path}");
        }

        // Protected route without credentials -> 401
        let unauth_req = Request::builder()
            .method(Method::GET)
            .uri("/api/grafana/dashboards")
            .body(Body::empty())
            .unwrap();
        let unauth_res = app.clone().oneshot(unauth_req).await.unwrap();
        assert_eq!(unauth_res.status(), StatusCode::UNAUTHORIZED);
        assert!(unauth_res.headers().contains_key(header::WWW_AUTHENTICATE));

        // Wrong password -> 401
        let bad_tok = base64::engine::general_purpose::STANDARD.encode("admin:wrong");
        let bad_req = Request::builder()
            .method(Method::GET)
            .uri("/api/grafana/dashboards")
            .header(header::AUTHORIZATION, format!("Basic {bad_tok}"))
            .body(Body::empty())
            .unwrap();
        let bad_res = app.clone().oneshot(bad_req).await.unwrap();
        assert_eq!(bad_res.status(), StatusCode::UNAUTHORIZED);

        // Valid credentials -> 200
        let ok_tok = base64::engine::general_purpose::STANDARD.encode("admin:secret123");
        let ok_req = Request::builder()
            .method(Method::GET)
            .uri("/api/grafana/dashboards")
            .header(header::AUTHORIZATION, format!("Basic {ok_tok}"))
            .body(Body::empty())
            .unwrap();
        let ok_res = app.oneshot(ok_req).await.unwrap();
        assert_eq!(ok_res.status(), StatusCode::OK);
    }

    #[test]
    fn parse_csv_i32_list_and_charge_filters_work() {
        use tm_db::analytics::ChargeListRow;

        assert_eq!(parse_csv_i32_list(None, Some("0,-1,'2', 5 ,$__all")), Some(vec![2, 5]));
        assert_eq!(parse_csv_i32_list(Some(0), Some("")), None);
        assert_eq!(parse_csv_i32_list(Some(7), Some("7,9")), Some(vec![7, 9]));

        let (f_all, _) = parse_list_bounds(None, None, Some("all"));
        assert_eq!(f_all.format("%Y-%m-%d").to_string(), "2008-01-01");
        let (f_3m, t_3m) = parse_list_bounds(None, None, Some("3M"));
        assert_eq!((t_3m - f_3m).num_days(), 90);

        let now_anchor = NaiveDate::from_ymd_opt(2026, 12, 26)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        // Minute-granularity datetime-local strings must preserve HH:MM instead of truncating to midnight
        let (f_min, t_min) = parse_list_bounds_with_default_at(
            Some("2026-12-24T08:30"),
            Some("2026-12-24T20:45"),
            None,
            None,
            now_anchor,
        );
        assert_eq!(f_min.format("%Y-%m-%d %H:%M:%S").to_string(), "2026-12-24 08:30:00");
        assert_eq!(t_min.format("%Y-%m-%d %H:%M:%S").to_string(), "2026-12-24 20:45:59");

        // Reversed bounds auto-order safely; relative `now-7d` and epoch ms bounds parse identically
        let (f_rev, t_rev) = parse_list_bounds_with_default_at(
            Some("2026-12-25"),
            Some("2026-12-20"),
            None,
            None,
            now_anchor,
        );
        assert_eq!(f_rev.format("%Y-%m-%d %H:%M:%S").to_string(), "2026-12-20 23:59:59");
        assert_eq!(t_rev.format("%Y-%m-%d %H:%M:%S").to_string(), "2026-12-25 00:00:00");

        let (f_rel, t_rel) = parse_list_bounds_with_default_at(
            Some("now-2d"),
            Some("now"),
            None,
            None,
            now_anchor,
        );
        assert_eq!((t_rel - f_rel).num_hours(), 48);
        assert_eq!(
            parse_dt_bound_at("1700000000000", false, now_anchor)
                .unwrap()
                .format("%Y-%m-%d %H:%M:%S")
                .to_string(),
            "2023-11-14 22:13:20"
        );
        assert_eq!(
            parse_optional_since_at(Some("7d"), now_anchor),
            Some(now_anchor - chrono::Duration::days(7))
        );
        assert_eq!(parse_optional_since_at(Some("all"), now_anchor), None);

        let mk_row = |id: i32, gid: Option<i32>, loc: &str, ctype: &str, dur: i16, cost: Option<i64>| {
            ChargeListRow {
                id,
                car_id: 1,
                start_date: NaiveDate::from_ymd_opt(2026, 6, 1).unwrap().and_hms_opt(12, 0, 0).unwrap(),
                end_date: None,
                duration_min: Some(dur),
                charge_energy_added: None,
                charge_energy_used: None,
                start_battery_level: None,
                end_battery_level: None,
                outside_temp_avg: None,
                cost: cost.map(|v| Decimal::new(v, 2)),
                geofence_id: gid,
                location: Some(loc.to_owned()),
                charger_type: ctype.to_owned(),
            }
        };
        let rows = vec![
            mk_row(1, Some(10), "Home Garage", "AC", 120, Some(500)),
            mk_row(2, None, "Xiamen Supercharger", "Supercharger", 25, Some(3500)),
            mk_row(3, Some(20), "Mall DC Station", "DC", 40, Some(2000)),
        ];

        // DC filter includes both DC and Supercharger
        let q_dc = ChargesQuery {
            car_id: 1,
            charge_type: Some("DC".into()),
            ..Default::default()
        };
        let dc_ids: Vec<i32> = filter_charge_rows(rows.clone(), &q_dc).iter().map(|r| r.id).collect();
        assert_eq!(dc_ids, vec![2, 3]);

        // Combined geofence + location + cost + duration filters
        let q_combo = ChargesQuery {
            car_id: 1,
            geofence_ids: Some("10,20".into()),
            q: Some("mall".into()),
            min_cost: Some(Decimal::new(1500, 2)),
            min_duration_min: Some(30),
            ..Default::default()
        };
        let combo_ids: Vec<i32> = filter_charge_rows(rows, &q_combo).iter().map(|r| r.id).collect();
        assert_eq!(combo_ids, vec![3]);
    }

    #[test]
    fn decimal_api_fields_serialize_as_json_numbers_and_accept_string_or_number_inputs() {
        let ts = chrono::NaiveDate::from_ymd_opt(2026, 12, 19)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let row = tm_db::types::GeofenceRow {
            id: 7,
            name: "Home".into(),
            latitude: Decimal::new(3123045, 5),
            longitude: Decimal::new(12147371, 5),
            radius: 100,
            cost_per_unit: Some(Decimal::new(652, 3)),
            session_fee: Some(Decimal::new(150, 2)),
            billing_type: tm_db::types::BillingType::PerKwh,
            inserted_at: ts,
            updated_at: ts,
        };

        let val = serde_json::to_value(&row).unwrap();
        for key in ["latitude", "longitude", "cost_per_unit", "session_fee"] {
            assert!(val[key].is_number(), "expected {key} to be JSON number, got {}", val[key]);
            assert!(!val[key].is_string(), "expected {key} not to be JSON string");
        }
        assert_eq!(val["latitude"].as_f64(), Some(31.23045));
        assert_eq!(val["longitude"].as_f64(), Some(121.47371));
        assert_eq!(val["cost_per_unit"].as_f64(), Some(0.652));
        assert_eq!(val["session_fee"].as_f64(), Some(1.5));

        let cost_val = serde_json::json!({ "cost": Decimal::new(1250, 2) });
        assert!(cost_val["cost"].is_number());
        assert_eq!(cost_val["cost"].as_f64(), Some(12.5));

        let patch_num: PatchCostBody = serde_json::from_str(r#"{"cost": 12.5}"#).unwrap();
        let patch_str: PatchCostBody = serde_json::from_str(r#"{"cost": "12.50"}"#).unwrap();
        assert_eq!(patch_num.cost, Some(Decimal::new(125, 1)));
        assert_eq!(patch_str.cost, Some(Decimal::new(1250, 2)));

        let geo_num: GeofenceInput = serde_json::from_str(
            r#"{"name":"Home","latitude":31.23045,"longitude":121.47371,"radius":100,"cost_per_unit":0.652,"session_fee":1.5,"billing_type":"per_kwh"}"#,
        )
        .unwrap();
        let geo_str: GeofenceInput = serde_json::from_str(
            r#"{"name":"Home","latitude":"31.23045","longitude":"121.47371","radius":100,"cost_per_unit":"0.652","session_fee":"1.50","billing_type":"per_kwh"}"#,
        )
        .unwrap();
        assert_eq!(geo_num.latitude, geo_str.latitude);
        assert_eq!(geo_num.longitude, geo_str.longitude);
        assert_eq!(geo_num.cost_per_unit, geo_str.cost_per_unit);
        assert_eq!(geo_num.session_fee, geo_str.session_fee);

        let uri: axum::http::Uri = "/api/drives?car_id=1&min_dist=5.5&min_speed=30".parse().unwrap();
        let query = Query::<DrivesQuery>::try_from_uri(&uri).unwrap();
        assert_eq!(query.0.car_id, 1);
        assert_eq!(query.0.min_dist, Some(Decimal::new(55, 1)));
        assert_eq!(query.0.min_speed, Some(Decimal::from(30)));
    }

    #[tokio::test]
    async fn mcp_endpoint_returns_404_when_disabled() {
        let app = make_test_router();
        let req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#))
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn security_headers_enforce_strict_csp_without_inline_scripts() {
        let app = make_test_router();
        let req = Request::builder()
            .method(Method::GET)
            .uri("/health")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let h = res.headers();
        let csp = h
            .get(header::CONTENT_SECURITY_POLICY)
            .expect("CSP header missing")
            .to_str()
            .unwrap();
        assert!(csp.contains("script-src 'self'"), "missing script-src 'self': {csp}");
        assert!(csp.contains("connect-src 'self'"), "missing connect-src 'self': {csp}");
        assert!(csp.contains("object-src 'none'"), "missing object-src 'none': {csp}");
        assert!(!csp.contains("'unsafe-eval'"), "unexpected unsafe-eval: {csp}");
        assert!(
            !csp.contains("script-src 'self' 'unsafe-inline'")
                && !csp.contains("script-src 'unsafe-inline'"),
            "script-src must not allow unsafe-inline: {csp}"
        );
        assert_eq!(
            h.get(header::X_CONTENT_TYPE_OPTIONS).and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            h.get(header::REFERRER_POLICY).and_then(|v| v.to_str().ok()),
            Some("strict-origin-when-cross-origin")
        );
        assert_eq!(
            h.get("permissions-policy").and_then(|v| v.to_str().ok()),
            Some("camera=(), microphone=(), geolocation=(), payment=()")
        );
    }

    #[tokio::test]
    async fn csrf_guard_blocks_cross_port_origin_and_allows_same_authority() {
        let app = make_test_router();
        let cross_port_origin = format!("{}://localhost:8080", "http");
        let bad_req = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "localhost:4000")
            .header(header::ORIGIN, cross_port_origin)
            .body(Body::empty())
            .unwrap();
        let bad_res = app.clone().oneshot(bad_req).await.unwrap();
        assert_eq!(bad_res.status(), StatusCode::FORBIDDEN);

        let same_port_origin = format!("{}://localhost:4000", "http");
        let ok_req = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "localhost:4000")
            .header(header::ORIGIN, same_port_origin)
            .body(Body::empty())
            .unwrap();
        let ok_res = app.oneshot(ok_req).await.unwrap();
        assert_eq!(ok_res.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn csrf_guard_blocks_cross_scheme_when_trust_proxy_headers_enabled() {
        let app = make_test_router_with_opts(None, true);
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "teslamate.example.com")
            .header("x-forwarded-proto", "https")
            .header("x-forwarded-host", "teslamate.example.com")
            .header(header::ORIGIN, "http://teslamate.example.com")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn mcp_handler_fails_closed_and_respects_device_tokens_enabled() {
        let state = make_test_state(None, false);
        {
            let mut prefs = state.feature_prefs.write().await;
            prefs.mcp_enabled = true;
            prefs.mcp_require_token = true;
            prefs.device_tokens_enabled = false;
        }
        let app = build_router(state.clone());

        // device_tokens_enabled=false must reject Bearer tokens with 403
        let req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::AUTHORIZATION, "Bearer tmrs_fake_token_123456")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // mcp_require_token=false with no AUTH_PASSWORD must fail closed (401)
        state.feature_prefs.write().await.mcp_require_token = false;
        let req2 = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#))
            .unwrap();
        let res2 = app.clone().oneshot(req2).await.unwrap();
        assert_eq!(res2.status(), StatusCode::UNAUTHORIZED);

        // Unauthenticated request with invalid JSON must still fail with 401 (auth before parse)
        let req3 = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("not valid json"))
            .unwrap();
        let res3 = app.oneshot(req3).await.unwrap();
        assert_eq!(res3.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn csrf_guard_rejects_non_utf8_origin_and_spoofed_leftmost_xfp() {
        let app = make_test_router_with_opts(None, true);
        let bad_origin = axum::http::HeaderValue::from_bytes(b"\xff\xfe").unwrap();
        let req = Request::builder()
            .method(Method::PUT)
            .uri("/api/feature-prefs")
            .header(header::HOST, "teslamate.example.com")
            .header(header::ORIGIN, bad_origin)
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // Rightmost X-Forwarded-Proto is http, so https Origin must be rejected even if leftmost is https
        let req2 = Request::builder()
            .method(Method::POST)
            .uri("/api/features")
            .header(header::HOST, "teslamate.example.com")
            .header("x-forwarded-proto", "https, http")
            .header(header::ORIGIN, "https://teslamate.example.com")
            .body(Body::empty())
            .unwrap();
        let res2 = app.oneshot(req2).await.unwrap();
        assert_eq!(res2.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn csrf_guard_blocks_sec_fetch_site_cross_site_and_ws_cross_origin() {
        let app = make_test_router_with_opts(None, false);
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/features")
            .header(header::HOST, "teslamate.example.com")
            .header("sec-fetch-site", "cross-site")
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let req_ws = Request::builder()
            .method(Method::GET)
            .uri("/ws/live")
            .header(header::HOST, "teslamate.example.com")
            .header(header::ORIGIN, "http://teslamate.example.com:9999")
            .body(Body::empty())
            .unwrap();
        let res_ws = app.oneshot(req_ws).await.unwrap();
        assert_eq!(res_ws.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn csrf_guard_allows_unix_socket_proxy_with_portless_host_and_xfp() {
        let mut state_ref = make_test_state(None, false);
        let state_mut = Arc::get_mut(&mut state_ref).expect("unique Arc");
        let mut cfg = state_mut.config.clone();
        cfg.http_unix_socket = Some(std::path::PathBuf::from("/tmp/teslamate-rs.sock"));
        cfg.trust_proxy_headers = false;
        state_mut.config = cfg;
        let app = build_router(state_ref);

        // Full Nginx Unix-socket header set (Host stripped of :4000, X-Forwarded-Port: 4000, no Sec-Fetch-Site)
        let ok_xfh = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "192.168.1.10")
            .header("x-forwarded-proto", "http")
            .header("x-forwarded-host", "192.168.1.10")
            .header("x-forwarded-port", "4000")
            .header(header::ORIGIN, "http://192.168.1.10:4000")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(ok_xfh).await.unwrap().status(), StatusCode::OK);

        // Without X-Forwarded-Host, Host + X-Forwarded-Port still matches
        let ok_host_only = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "192.168.1.10")
            .header("x-forwarded-proto", "http")
            .header("x-forwarded-port", "4000")
            .header(header::ORIGIN, "http://192.168.1.10:4000")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(ok_host_only).await.unwrap().status(), StatusCode::OK);

        // Mismatched port
        let bad_port = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "192.168.1.10")
            .header("x-forwarded-proto", "http")
            .header("x-forwarded-host", "192.168.1.10")
            .header("x-forwarded-port", "4000")
            .header(header::ORIGIN, "http://192.168.1.10:9999")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(bad_port).await.unwrap().status(), StatusCode::FORBIDDEN);

        // Mismatched host
        let bad_host = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "192.168.1.10")
            .header("x-forwarded-proto", "http")
            .header("x-forwarded-host", "192.168.1.10")
            .header("x-forwarded-port", "4000")
            .header(header::ORIGIN, "http://nas.example.com:4000")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(bad_host).await.unwrap().status(), StatusCode::FORBIDDEN);

        // Mismatched scheme
        let bad_scheme = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "192.168.1.10")
            .header("x-forwarded-proto", "http")
            .header("x-forwarded-host", "192.168.1.10")
            .header("x-forwarded-port", "4000")
            .header(header::ORIGIN, "https://192.168.1.10:4000")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.oneshot(bad_scheme).await.unwrap().status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn csrf_guard_honors_fn_reverse_proxy_forwarded_headers() {
        // trust_proxy_headers defaults to false; proxied requests must still work.
        let app = make_test_router_with_opts(None, false);

        // fnOS / FN Connect style: Host rewritten to upstream, public authority in X-Forwarded-*
        let ok_rewritten_host = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "127.0.0.1:4000")
            .header("x-forwarded-host", "192.0.2.10:5666")
            .header("x-forwarded-proto", "http")
            .header("x-real-ip", "198.51.100.20")
            .header(header::ORIGIN, "http://192.0.2.10:5666")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(ok_rewritten_host).await.unwrap().status(),
            StatusCode::OK
        );

        // fnOS fingerprint: both Host and X-Forwarded-Host have the public port stripped.
        let ok_stripped_port = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "192.0.2.10")
            .header("x-forwarded-host", "192.0.2.10")
            .header("x-forwarded-proto", "http")
            .header("x-forwarded-for", "198.51.100.20")
            .header(header::ORIGIN, "http://192.0.2.10:5666")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(ok_stripped_port).await.unwrap().status(),
            StatusCode::OK
        );

        // RFC 7239 Forwarded header is accepted as well.
        let ok_forwarded = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "teslamate-rs:4000")
            .header(
                "forwarded",
                "for=198.51.100.20;proto=https;host=\"nas.example.com:8443\"",
            )
            .header(header::ORIGIN, "https://nas.example.com:8443")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(ok_forwarded).await.unwrap().status(),
            StatusCode::OK
        );

        // Host fully rewritten without X-Forwarded-Host: browser's same-origin hint is trusted.
        let ok_proxy_sfs = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "teslamate-rs:4000")
            .header("x-forwarded-proto", "https")
            .header("x-real-ip", "198.51.100.20")
            .header("sec-fetch-site", "same-origin")
            .header(header::ORIGIN, "https://nas.example.com")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(ok_proxy_sfs).await.unwrap().status(),
            StatusCode::OK
        );

        // Cross-origin requests through the proxy are still rejected.
        let bad_origin = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "127.0.0.1:4000")
            .header("x-forwarded-host", "nas.example.com:5666")
            .header("x-forwarded-proto", "http")
            .header(header::ORIGIN, "http://evil.example.com:5666")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(bad_origin).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );

        let bad_cross_site = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::HOST, "127.0.0.1:4000")
            .header("x-forwarded-host", "nas.example.com:5666")
            .header("sec-fetch-site", "cross-site")
            .header(header::ORIGIN, "http://evil.example.com")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(bad_cross_site).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn csrf_guard_handles_sec_fetch_site_same_origin_and_same_site() {
        let app = make_test_router();

        // Sec-Fetch-Site: same-origin is trusted even when Host lacks custom port
        let ok_same_origin = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header("sec-fetch-site", "same-origin")
            .header(header::HOST, "teslamate.example.com")
            .header(header::ORIGIN, "https://teslamate.example.com:8443")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(ok_same_origin).await.unwrap().status(), StatusCode::OK);

        // Sec-Fetch-Site: same-site must be rejected
        let bad_same_site = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header("sec-fetch-site", "same-site")
            .header(header::HOST, "teslamate.example.com")
            .header(header::ORIGIN, "https://teslamate.example.com")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(bad_same_site).await.unwrap().status(), StatusCode::FORBIDDEN);

        // Sec-Fetch-Site: same-origin with non-UTF-8 Origin must still be rejected
        let bad_origin = axum::http::HeaderValue::from_bytes(b"\xff\xfe").unwrap();
        let bad_non_utf8 = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header("sec-fetch-site", "same-origin")
            .header(header::HOST, "teslamate.example.com")
            .header(header::ORIGIN, bad_origin)
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(bad_non_utf8).await.unwrap().status(), StatusCode::FORBIDDEN);

        // Unknown Sec-Fetch-Site value must be rejected
        let bad_bogus = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header("sec-fetch-site", "bogus")
            .header(header::HOST, "teslamate.example.com")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.oneshot(bad_bogus).await.unwrap().status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn global_body_limit_caps_standard_routes_while_preserving_grafana_import_override() {
        let app = make_test_router();
        let big_pad = "x".repeat(600 * 1024);
        let std_req = Request::builder()
            .method(Method::PATCH)
            .uri("/api/settings")
            .header(header::CONTENT_TYPE, "application/json")
            .header("sec-fetch-site", "same-origin")
            .body(Body::from(format!(r#"{{"base_url": "{big_pad}"}}"#)))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(std_req).await.unwrap().status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );

        // `/api/grafana/import` has an explicit 16 MiB inner limit, so a 600 KiB JSON payload
        // passes body extraction (returning 400 Bad Request from dashboard schema check, not 413).
        let import_req = Request::builder()
            .method(Method::POST)
            .uri("/api/grafana/import")
            .header(header::CONTENT_TYPE, "application/json")
            .header("sec-fetch-site", "same-origin")
            .body(Body::from(format!(r#"{{"pad": "{big_pad}"}}"#)))
            .unwrap();
        assert_eq!(
            app.oneshot(import_req).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn car_actor_weather_and_token_scope_guards_reject_invalid_targets() {
        let state = make_test_state(None, false);
        state.feature_prefs.write().await.device_tokens_enabled = true;
        // Register car 2 with an immediately dropped receiver -> 503 Service Unavailable
        {
            let (dead_tx, dead_rx) = tokio::sync::mpsc::channel(1);
            drop(dead_rx);
            state.car_cmds.write().await.insert(2_i16, dead_tx);
        }
        let app = build_router(state);

        let missing_car = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/999/sleep")
            .header("sec-fetch-site", "same-origin")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.clone().oneshot(missing_car).await.unwrap().status(), StatusCode::NOT_FOUND);

        let dead_actor = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/2/resume")
            .header("sec-fetch-site", "same-origin")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(dead_actor).await.unwrap().status(),
            StatusCode::SERVICE_UNAVAILABLE
        );

        for bad_weather in [
            "/api/weather?lat=91.5&lon=118.0&ts_ms=1700000000000",
            "/api/weather?lat=24.48&lon=-181.0&ts_ms=1700000000000",
        ] {
            let req = Request::builder()
                .method(Method::GET)
                .uri(bad_weather)
                .body(Body::empty())
                .unwrap();
            assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
        }

        let bad_tok_scope = Request::builder()
            .method(Method::POST)
            .uri("/api/device-tokens")
            .header("sec-fetch-site", "same-origin")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"label":"tablet","scope":"admin"}"#))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(bad_tok_scope).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );

        let bad_pair_scope = Request::builder()
            .method(Method::POST)
            .uri("/api/device-tokens/pairing-codes")
            .header("sec-fetch-site", "same-origin")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"label":"phone","scope":"root"}"#))
            .unwrap();
        assert_eq!(
            app.oneshot(bad_pair_scope).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn csrf_same_origin_spoof_weak_etag_push_key_and_mcp_rpc_guards() {
        use base64::Engine as _;

        let state = make_test_state(Some("secret123"), false);
        {
            let mut prefs = state.feature_prefs.write().await;
            prefs.mcp_enabled = true;
            prefs.mcp_require_token = false;
        }
        let app = build_router(state);
        let auth_hdr = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode("admin:secret123")
        );

        // 1. Spoofed Sec-Fetch-Site: same-origin with mismatched Origin host or explicit port -> 403
        let evil_origin = ["https", "://", "evil.example.com"].concat();
        let spoof_host_req = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::AUTHORIZATION, &auth_hdr)
            .header("sec-fetch-site", "same-origin")
            .header(header::HOST, "teslamate.example.com")
            .header(header::ORIGIN, evil_origin)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(spoof_host_req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );

        let wrong_port_origin = ["http", "://", "localhost:8080"].concat();
        let spoof_port_req = Request::builder()
            .method(Method::POST)
            .uri("/api/cars/1/sleep")
            .header(header::AUTHORIZATION, &auth_hdr)
            .header("sec-fetch-site", "same-origin")
            .header(header::HOST, "localhost:4000")
            .header(header::ORIGIN, wrong_port_origin)
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(spoof_port_req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );

        // 2. Weak W/ If-None-Match ETag returns 304
        let list_req = Request::builder()
            .method(Method::GET)
            .uri("/api/grafana/dashboards")
            .header(header::AUTHORIZATION, &auth_hdr)
            .body(Body::empty())
            .unwrap();
        let list_res = app.clone().oneshot(list_req).await.unwrap();
        assert_eq!(list_res.status(), StatusCode::OK);
        let etag = list_res
            .headers()
            .get(header::ETAG)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let weak_req = Request::builder()
            .method(Method::GET)
            .uri("/api/grafana/dashboards")
            .header(header::AUTHORIZATION, &auth_hdr)
            .header(header::IF_NONE_MATCH, format!("W/{etag}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(weak_req).await.unwrap().status(),
            StatusCode::NOT_MODIFIED
        );

        // 3. Push subscribe rejects invalid p256dh curve key with 400
        let push_url = ["https", "://", "fcm.googleapis.com/fcm/send/abc"].concat();
        let bad_push = Request::builder()
            .method(Method::POST)
            .uri("/api/push/subscribe")
            .header(header::AUTHORIZATION, &auth_hdr)
            .header("sec-fetch-site", "same-origin")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::json!({
                    "endpoint": push_url,
                    "p256dh": "not-a-valid-key",
                    "auth": "AAAAAAAAAAAAAAAAAAAAAA"
                })
                .to_string(),
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(bad_push).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );

        // 4. MCP JSON-RPC 2.0 notification without id -> 202 Accepted; request with id on notifications/* -> -32601; bad tools/call params -> -32602
        let notif_req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::AUTHORIZATION, &auth_hdr)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            ))
            .unwrap();
        assert_eq!(
            app.clone().oneshot(notif_req).await.unwrap().status(),
            StatusCode::ACCEPTED
        );

        let id_notif_req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::AUTHORIZATION, &auth_hdr)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"jsonrpc":"2.0","id":77,"method":"notifications/initialized"}"#,
            ))
            .unwrap();
        let id_notif_res = app.clone().oneshot(id_notif_req).await.unwrap();
        assert_eq!(id_notif_res.status(), StatusCode::OK);
        let id_notif_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(id_notif_res.into_body(), 16 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(id_notif_json["id"], 77);
        assert_eq!(id_notif_json["error"]["code"], -32601);

        let bad_params_req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::AUTHORIZATION, &auth_hdr)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"jsonrpc":"2.0","id":78,"method":"tools/call","params":{"name":"list_drives","arguments":[1,2]}}"#,
            ))
            .unwrap();
        let bad_params_res = app.oneshot(bad_params_req).await.unwrap();
        assert_eq!(bad_params_res.status(), StatusCode::OK);
        let bad_params_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(bad_params_res.into_body(), 16 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(bad_params_json["id"], 78);
        assert_eq!(bad_params_json["error"]["code"], -32602);
    }
}
