use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, Query, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Utc};
use futures_util::stream;
use rust_decimal::Decimal;
use rust_decimal::prelude::FromPrimitive;
use serde::{Deserialize, Serialize};
use tracing::warn;
use tm_core::CarSettings;
use tm_crypto_api::oauth::{jwt_expiry_unix, token_region};
use tm_db::accounts::{
    create_account, delete_account, get_account, list_accounts_conn,
    list_car_account_bindings_conn, set_car_account_override, update_account,
};
use tm_db::analytics::{
    DrivesFilter, HomeSummaryResponse, fetch_drive_gpx_page, get_battery_health_v2,
    get_charge_telemetry, get_day_timeline, get_drive_gpx_meta, get_drive_speed_bands,
    get_drive_telemetry, get_efficiency_by_temp_range, get_footprint, get_frequent_places_ext,
    get_home_summary_ext, get_monthly_report_ext, list_charges, list_drives, list_drives_picker,
    list_incomplete_records, summarize_charge_rows, update_charge_cost_opt,
};
use tm_db::extensions::{
    FeaturePrefs, FeaturePrefsPatch, JourneyPatch, PlaceOverrideInput,
    collapse_repark_drive_rows, create_device_token, create_journey, create_pairing_code,
    delete_journey, delete_pairing_code, delete_place_override, delete_push_sub,
    get_journey_route, get_year_review, list_device_tokens, list_journeys, list_pairing_codes,
    list_push_subs, patch_feature_prefs, redeem_pairing_code, revoke_device_token,
    suggest_journeys, update_journey, upsert_place_override, upsert_push_sub,
};
use tm_db::maintenance::{
    MaintenanceReport, MergeCarsResult, MergeChargesResult, MergeDrivesResult, delete_charges,
    delete_drives, get_maintenance_report_excluding, merge_cars, merge_charges, merge_drives,
    repair_orphan_charges_excluding, repair_orphan_drives_excluding,
};
use tm_db::queries::{
    CarSettingsPatch, GeofenceInput, SettingsPatch, create_geofence, create_or_resume_import_run,
    delete_geofence, finish_import_run, get_global_settings, get_global_settings_conn,
    get_latest_import_run, get_tokens_conn, list_cars_with_settings, list_cars_with_settings_conn,
    list_completed_import_files, list_geofences_conn, mark_import_file_checkpoint,
    record_import_rejection, update_car_settings, update_geofence, update_global_settings,
};
use tm_db::{NewPosition, PositionBatcher};
use tm_io::{list_importable_csv_files, parse_teslafi_csv_streaming};

use crate::actor::{AppState, CarActorCmd};
use crate::assets;
use crate::backup::{
    BackupFileInfo, BackupVerifyResult, create_backup_blocking, delete_backup, list_backups,
    resolve_pg_dump_bin, validate_backup_filename, verify_backup_blocking,
};
use crate::cloud_backup::{
    CloudBackupConfigPatch, CloudBackupProgress, CloudSnapshotManifest, MaskedCloudBackupConfig,
    RemoteStorage, check_snapshot_key, chunk_rel_path_for_ref, decode_chunk_strict,
    is_valid_chunk_hash, load_config as load_cloud_config, manifest_chunk_ref,
    run_incremental_cloud_backup, save_config as save_cloud_config, sha256_hex, validate_manifest,
};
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
        .route("/api/auth/pair/redeem", post(pairing_redeem))
        .route("/api/push/config", get(push_config_get))
        .route("/api/push/subscribe", post(push_subscribe))
        .route("/api/push/subscriptions/{id}", delete(push_sub_delete))
        .route("/api/push/test", post(push_send_test))
        .route(
            "/mcp",
            post(crate::mcp::mcp_handler).get(crate::mcp::mcp_method_not_allowed),
        )
        .route("/ws/live", get(ws_live))
        .fallback(assets::serve_static)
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

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https://tile.openstreetmap.org https://*.tile.openstreetmap.org https://webrd01.is.autonavi.com https://webrd02.is.autonavi.com https://webrd03.is.autonavi.com https://webrd04.is.autonavi.com; font-src 'self' data:; connect-src 'self'; worker-src 'self'; manifest-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'";

async fn security_headers(req: Request, next: Next) -> Response {
    let mut resp = next.run(req).await;
    if resp.status() != StatusCode::SWITCHING_PROTOCOLS {
        let headers = resp.headers_mut();
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CONTENT_SECURITY_POLICY),
        );
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        headers.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        );
        headers.insert(
            axum::http::header::HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=()"),
        );
    }
    resp
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"teslamate-rs-basic-auth");
    let tag = ring::hmac::sign(&key, a);
    ring::hmac::verify(&key, b, tag.as_ref()).is_ok()
}

fn extract_header_authority(raw: &str, default_port: Option<u16>) -> Option<(String, Option<u16>)> {
    let last = raw.rsplit(',').next()?.trim();
    if last.is_empty() {
        return None;
    }
    if let Some(after_bracket) = last.strip_prefix('[') {
        let (ipv6, rest) = after_bracket.split_once(']')?;
        let port = if rest.is_empty() {
            default_port
        } else {
            let p_str = rest.strip_prefix(':')?;
            Some(p_str.trim().parse::<u16>().ok()?)
        };
        return Some((ipv6.to_ascii_lowercase(), port));
    }
    if let Some((host_part, port_part)) = last.rsplit_once(':') {
        if host_part.contains(':') {
            return Some((last.to_ascii_lowercase(), default_port));
        }
        let port = port_part.trim().parse::<u16>().ok()?;
        return Some((host_part.trim().to_ascii_lowercase(), Some(port)));
    }
    Some((last.to_ascii_lowercase(), default_port))
}

async fn same_origin_csrf_guard(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let is_state_changing = matches!(
        req.method(),
        &Method::POST | &Method::PUT | &Method::PATCH | &Method::DELETE
    );
    let is_ws = req.uri().path() == "/ws/live";
    if is_state_changing || is_ws {
        if let Some(sfs_val) = req.headers().get("sec-fetch-site") {
            let Ok(sfs) = sfs_val.to_str() else {
                return (StatusCode::FORBIDDEN, "Invalid Sec-Fetch-Site header").into_response();
            };
            match sfs.trim().to_ascii_lowercase().as_str() {
                "cross-site" => {
                    return (StatusCode::FORBIDDEN, "Cross-site request blocked").into_response();
                }
                "same-site" => {
                    return (StatusCode::FORBIDDEN, "Cross-origin request blocked").into_response();
                }
                "same-origin" => {
                    if let Some(origin_val) = req.headers().get(header::ORIGIN)
                        && origin_val.to_str().is_err()
                    {
                        return (StatusCode::FORBIDDEN, "Invalid Origin header").into_response();
                    }
                    return next.run(req).await;
                }
                "none" => {}
                _ => {
                    return (StatusCode::FORBIDDEN, "Invalid Sec-Fetch-Site header")
                        .into_response();
                }
            }
        }
        if let Some(origin_val) = req.headers().get(header::ORIGIN) {
            let Ok(origin_raw) = origin_val.to_str() else {
                return (StatusCode::FORBIDDEN, "Invalid Origin header").into_response();
            };
            let origin_parsed = url::Url::parse(origin_raw.trim()).ok().and_then(|u| {
                let host = u
                    .host_str()?
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .to_ascii_lowercase();
                let is_https = match u.scheme() {
                    "http" | "ws" => false,
                    "https" | "wss" => true,
                    _ => return None,
                };
                let default_port = if is_https { 443 } else { 80 };
                let port = u.port().or(Some(default_port));
                Some(((host, port), is_https, default_port))
            });
            let Some((origin_auth, origin_https, origin_default_port)) = origin_parsed else {
                return (StatusCode::FORBIDDEN, "Invalid Origin header").into_response();
            };
            let trust_proxy_for_csrf =
                state.config.trust_proxy_headers || state.config.http_unix_socket().is_some();
            let fwd_proto_https = if trust_proxy_for_csrf {
                req.headers()
                    .get_all("x-forwarded-proto")
                    .iter()
                    .next_back()
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.rsplit(',').next())
                    .and_then(|p| match p.trim().to_ascii_lowercase().as_str() {
                        "https" | "wss" => Some(true),
                        "http" | "ws" => Some(false),
                        _ => None,
                    })
            } else {
                None
            };
            if let Some(expected_https) = fwd_proto_https
                && origin_https != expected_https
            {
                return (StatusCode::FORBIDDEN, "Cross-scheme request blocked").into_response();
            }
            let expected_default_port = fwd_proto_https
                .map(|h| if h { 443 } else { 80 })
                .unwrap_or(origin_default_port);
            let fwd_port = if trust_proxy_for_csrf {
                req.headers()
                    .get_all("x-forwarded-port")
                    .iter()
                    .next_back()
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.rsplit(',').next())
                    .and_then(|p| p.trim().parse::<u16>().ok())
            } else {
                None
            };
            let authority_default_port = Some(fwd_port.unwrap_or(expected_default_port));
            let fwd_host_hdr = if trust_proxy_for_csrf {
                req.headers()
                    .get_all("x-forwarded-host")
                    .iter()
                    .next_back()
                    .and_then(|v| v.to_str().ok())
            } else {
                None
            };
            let fwd_auth = fwd_host_hdr
                .and_then(|h| extract_header_authority(h, authority_default_port));
            let host_auth = req
                .headers()
                .get(header::HOST)
                .and_then(|v| v.to_str().ok())
                .and_then(|h| extract_header_authority(h, authority_default_port));
            let allowed = if fwd_host_hdr.is_some() {
                fwd_auth.as_ref() == Some(&origin_auth)
            } else {
                host_auth.as_ref() == Some(&origin_auth)
            };
            if !allowed {
                return (StatusCode::FORBIDDEN, "Cross-origin request blocked").into_response();
            }
        }
    }
    next.run(req).await
}

fn unauthorized_response() -> Response {
    Response::builder()
        .status(StatusCode::UNAUTHORIZED)
        .header(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"TeslaMate-RS\", charset=\"UTF-8\""),
        )
        .body(Body::from("Unauthorized"))
        .unwrap()
}

async fn optional_basic_auth(
    State(state): State<Arc<AppState>>,
    mut req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path().to_owned();
    let method = req.method().clone();
    if matches!(
        path.as_str(),
        "/health"
            | "/health/ready"
            | "/api/health"
            | "/api/health/ready"
            | "/api/auth/pair/redeem"
            | "/mcp"
            | "/sw.js"
    ) {
        return next.run(req).await;
    }

    // Check Bearer device token first (enforced even if Basic Auth is unset)
    let auth_hdr = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if let Some(ref raw_hdr) = auth_hdr
        && crate::device_auth::has_bearer_scheme(raw_hdr)
    {
        let Some(bearer) = crate::device_auth::extract_bearer_token(raw_hdr) else {
            return unauthorized_response();
        };
        let prefs = state.feature_prefs.read().await.clone();
        if !prefs.device_tokens_enabled {
            return (StatusCode::FORBIDDEN, "Device tokens disabled").into_response();
        }
        let hash = crate::device_auth::sha256_hex(bearer.as_bytes());
        let verified = if let Some((tid, scope)) = state.verified_tokens.get(&hash) {
            Some((tid, scope))
        } else if let Ok(Some((tid, _, scope))) =
            tm_db::extensions::verify_device_token_hash(&state.pool, &hash).await
        {
            state.verified_tokens.insert(hash, tid, scope.clone());
            Some((tid, scope))
        } else {
            None
        };
        match verified {
            Some((token_id, scope)) => {
                if !crate::device_auth::is_allowed_for_token(
                    &method,
                    &path,
                    &scope,
                    prefs.mcp_enabled,
                ) {
                    return (StatusCode::FORBIDDEN, "Token scope denied").into_response();
                }
                req.extensions_mut()
                    .insert(crate::device_auth::AuthPrincipal::ReadOnlyToken {
                        token_id,
                        scope,
                    });
                return next.run(req).await;
            }
            None => return unauthorized_response(),
        }
    }

    let Some(expected_pass) = state
        .config
        .auth_password
        .as_deref()
        .filter(|s| !s.is_empty())
    else {
        req.extensions_mut()
            .insert(crate::device_auth::AuthPrincipal::Admin);
        return next.run(req).await;
    };

    let Some(auth_val) = auth_hdr.as_deref() else {
        return unauthorized_response();
    };
    if auth_val.len() < 6 || !auth_val.as_bytes()[..6].eq_ignore_ascii_case(b"basic ") {
        return unauthorized_response();
    }
    let b64 = &auth_val[6..];

    use base64::Engine as _;
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) else {
        return unauthorized_response();
    };
    let Some(colon) = decoded.iter().position(|&b| b == b':') else {
        return unauthorized_response();
    };
    let user = &decoded[..colon];
    let pass = &decoded[colon + 1..];

    let expected_user = if state.config.auth_username.trim().is_empty() {
        "admin"
    } else {
        state.config.auth_username.as_str()
    };
    let user_ok = ct_eq(user, expected_user.as_bytes());
    let pass_ok = ct_eq(pass, expected_pass.as_bytes());
    if user_ok & pass_ok {
        req.extensions_mut()
            .insert(crate::device_auth::AuthPrincipal::Admin);
        next.run(req).await
    } else {
        unauthorized_response()
    }
}

async fn compress_api_json(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let accepts_gzip = crate::assets::header_accepts_encoding(req.headers(), "gzip");
    let eligible = accepts_gzip
        && path.starts_with("/api/")
        && !path.ends_with("/download")
        && !path.ends_with("/gpx")
        && !path.ends_with(".csv");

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

    if let Some(cl) = res
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<usize>().ok())
        && cl > 16 * 1024 * 1024
    {
        return res;
    }

    const MAX_COMPRESS_BYTES: usize = 16 * 1024 * 1024;
    let body = std::mem::replace(res.body_mut(), Body::empty());
    let mut body_stream = body.into_data_stream();
    let mut buf = Vec::new();
    while let Some(chunk_res) = futures_util::StreamExt::next(&mut body_stream).await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(_) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "failed to read response body",
                )
                    .into_response();
            }
        };
        if buf.len().saturating_add(chunk.len()) > MAX_COMPRESS_BYTES {
            // Exceeds compression cap: stream the prefix + current chunk + remainder uncompressed
            // instead of returning HTTP 500 on a valid large JSON response.
            let prefix = Bytes::from(buf);
            let combined = futures_util::StreamExt::chain(
                stream::iter([Ok::<Bytes, axum::Error>(prefix), Ok(chunk)]),
                body_stream,
            );
            *res.body_mut() = Body::from_stream(combined);
            return res;
        }
        buf.extend_from_slice(&chunk);
    }
    let raw = Bytes::from(buf);
    if raw.len() < 1024 {
        *res.body_mut() = Body::from(raw);
        return res;
    }
    let gz_opt = if raw.len() >= 32 * 1024 {
        let raw_clone = raw.clone();
        tokio::task::spawn_blocking(move || crate::grafana_store::gzip_bytes_fast(&raw_clone))
            .await
            .ok()
            .and_then(Result::ok)
    } else {
        crate::grafana_store::gzip_bytes_fast(&raw).ok()
    };
    if let Some(gz) = gz_opt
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

fn assemble_account_summaries(
    state: &AppState,
    accounts: Vec<tm_db::types::AccountRow>,
    bindings: &[tm_db::types::CarAccountRow],
    cars: &[tm_db::types::CarWithSettings],
    active_map: &HashMap<i16, crate::actor::CarBinding>,
) -> (Vec<AccountSummary>, Option<i64>) {
    let car_info: HashMap<i16, (Option<String>, Option<String>)> = cars
        .iter()
        .map(|c| (c.car.id, (c.car.name.clone(), Some(c.car.vin.clone()))))
        .collect();

    let mut out = Vec::with_capacity(accounts.len());
    let mut primary_exp_unix: Option<i64> = None;
    for (idx, acc) in accounts.into_iter().enumerate() {
        let dec = state.decrypt_account_row(&acc);
        let exp_unix = dec.and_then(|p| p.exp_unix);
        if idx == 0 {
            primary_exp_unix = exp_unix;
        }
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
            access_expires_unix: exp_unix,
            last_synced_at: acc
                .last_synced_at
                .map(|t| format!("{}Z", t.format("%Y-%m-%dT%H:%M:%S"))),
            last_error: acc.last_error,
            updated_at: acc.updated_at.to_string(),
            cars: cars_for_acc,
        });
    }
    (out, primary_exp_unix)
}

async fn build_account_summaries(state: &AppState) -> Vec<AccountSummary> {
    let (accounts, bindings, cars) = match state.pool.acquire().await {
        Ok(mut conn) => (
            list_accounts_conn(&mut conn).await.unwrap_or_default(),
            list_car_account_bindings_conn(&mut conn)
                .await
                .unwrap_or_default(),
            list_cars_with_settings_conn(&mut conn)
                .await
                .unwrap_or_default(),
        ),
        Err(_) => (Vec::new(), Vec::new(), Vec::new()),
    };
    let active_map = state.car_bindings.read().await.clone();
    assemble_account_summaries(state, accounts, &bindings, &cars, &active_map).0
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
    state.grafana.cache.clear().await;
    Ok(Json(updated))
}

#[derive(Deserialize)]
struct DrivesQuery {
    car_id: i16,
    from: Option<String>,
    to: Option<String>,
    range: Option<String>,
    geofence_id: Option<i32>,
    geofence_ids: Option<String>,
    q: Option<String>,
    min_dist: Option<Decimal>,
    min_speed: Option<Decimal>,
    efficiency: Option<String>,
    include_reduced_range: Option<bool>,
    collapse_reparks: Option<bool>,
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
            "90d" | "3M" => now - chrono::Duration::days(90),
            "6M" => now - chrono::Duration::days(180),
            "1y" => now - chrono::Duration::days(365),
            "all" => NaiveDate::from_ymd_opt(2008, 1, 1)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap(),
            _ => NaiveDate::from_ymd_opt(2008, 1, 1)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap(),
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

async fn fetch_drives_rows(
    state: &AppState,
    q: DrivesQuery,
) -> Result<Vec<tm_db::analytics::DriveListRow>, (StatusCode, String)> {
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
    Ok(Json(rows))
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

fn fmt_opt_display<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map(|x| x.to_string()).unwrap_or_default()
}

fn fmt_opt_f64(v: Option<f64>, decimals: usize) -> String {
    v.map(|x| format!("{x:.decimals$}")).unwrap_or_default()
}

fn build_csv_response(filename: &str, body: String) -> Result<Response, (StatusCode, String)> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn drives_export_csv(
    State(state): State<Arc<AppState>>,
    Query(mut q): Query<DrivesQuery>,
) -> Result<Response, (StatusCode, String)> {
    use std::fmt::Write as _;

    if q.from.as_deref().is_none_or(|s| s.trim().is_empty())
        && q.to.as_deref().is_none_or(|s| s.trim().is_empty())
        && q.range.as_deref().is_none_or(|s| s.trim().is_empty())
    {
        q.range = Some("90d".to_owned());
    }
    let rows = fetch_drives_rows(&state, q).await?;
    let mut out = String::with_capacity(rows.len().saturating_mul(140).saturating_add(256));
    out.push('\u{FEFF}');
    out.push_str(
        "drive_id,start_date,duration_min,distance,speed_avg,speed_max,power_max,\
         start_battery_level,end_battery_level,outside_temp,consumption_kwh,efficiency,\
         start_address,end_address\r\n",
    );
    for r in rows {
        let start_s = r
            .start_date
            .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{}\r",
            fmt_opt_display(r.drive_id),
            csv_escape(&start_s),
            fmt_opt_display(r.duration_min),
            fmt_opt_display(r.distance),
            fmt_opt_display(r.speed_avg),
            fmt_opt_display(r.speed_max),
            fmt_opt_display(r.power_max),
            fmt_opt_display(r.start_battery_level),
            fmt_opt_display(r.end_battery_level),
            fmt_opt_display(r.outside_temp),
            fmt_opt_f64(r.consumption_kwh, 2),
            fmt_opt_f64(r.efficiency, 3),
            csv_escape(r.start_address.as_deref().unwrap_or("")),
            csv_escape(r.end_address.as_deref().unwrap_or("")),
        );
    }
    build_csv_response("teslamate-drives.csv", out)
}

async fn charges_export_csv(
    State(state): State<Arc<AppState>>,
    Query(mut q): Query<ChargesQuery>,
) -> Result<Response, (StatusCode, String)> {
    use std::fmt::Write as _;

    if q.from.as_deref().is_none_or(|s| s.trim().is_empty())
        && q.to.as_deref().is_none_or(|s| s.trim().is_empty())
        && q.range.as_deref().is_none_or(|s| s.trim().is_empty())
    {
        q.range = Some("90d".to_owned());
    }
    let (from, to) = parse_list_bounds(q.from.as_deref(), q.to.as_deref(), q.range.as_deref());
    let rows = filter_charge_rows(
        list_charges(&state.pool, q.car_id, from, to)
            .await
            .map_err(db_err)?,
        &q,
    );

    let mut out = String::with_capacity(rows.len().saturating_mul(120).saturating_add(256));
    out.push('\u{FEFF}');
    out.push_str(
        "charge_id,start_date,end_date,duration_min,charger_type,\
         charge_energy_added_kwh,charge_energy_used_kwh,start_battery_level,\
         end_battery_level,outside_temp,cost,location\r\n",
    );
    for r in rows {
        let start_s = r.start_date.format("%Y-%m-%d %H:%M:%S").to_string();
        let end_s = r
            .end_date
            .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{}\r",
            r.id,
            csv_escape(&start_s),
            csv_escape(&end_s),
            fmt_opt_display(r.duration_min),
            csv_escape(&r.charger_type),
            fmt_opt_display(r.charge_energy_added),
            fmt_opt_display(r.charge_energy_used),
            fmt_opt_display(r.start_battery_level),
            fmt_opt_display(r.end_battery_level),
            fmt_opt_display(r.outside_temp_avg),
            fmt_opt_display(r.cost),
            csv_escape(r.location.as_deref().unwrap_or("")),
        );
    }
    build_csv_response("teslamate-charges.csv", out)
}

async fn drive_detail(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<tm_db::analytics::ColumnarDriveTelemetry> {
    let data = get_drive_telemetry(&state.pool, id).await.map_err(db_err)?;
    Ok(Json(data))
}

fn is_valid_wgs84(lat: f64, lon: f64) -> bool {
    lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0
}

fn fmt_gpx_time(ts_ms: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp_millis(ts_ms)
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true))
}

const GPX_FOOTER: &str = "    </trkseg>\n  </trk>\n</gpx>\n";

fn write_gpx_header(xml: &mut String, drive_id: i32, first_ts_ms: Option<i64>) {
    use std::fmt::Write as _;

    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str(
        "<gpx version=\"1.1\" creator=\"teslamate-rs\" \
         xmlns=\"http://www.topografix.com/GPX/1/1\" \
         xmlns:tm=\"https://github.com/elvin-li/teslamate-rs/gpx/1\">\n",
    );
    xml.push_str("  <metadata>\n");
    let _ = writeln!(xml, "    <name>Drive #{drive_id}</name>");
    if let Some(first_time) = first_ts_ms.and_then(fmt_gpx_time) {
        let _ = writeln!(xml, "    <time>{first_time}</time>");
    }
    xml.push_str("  </metadata>\n");
    xml.push_str("  <trk>\n");
    let _ = writeln!(xml, "    <name>Drive #{drive_id}</name>");
    xml.push_str("    <trkseg>\n");
}

#[allow(clippy::too_many_arguments)]
fn write_gpx_trkpt(
    xml: &mut String,
    lat: f64,
    lon: f64,
    elev: Option<i16>,
    ts_ms: Option<i64>,
    spd: Option<i16>,
    pwr: Option<i16>,
    soc: Option<i16>,
) {
    use std::fmt::Write as _;

    let _ = writeln!(xml, "      <trkpt lat=\"{lat:.6}\" lon=\"{lon:.6}\">");
    if let Some(ele) = elev {
        let _ = writeln!(xml, "        <ele>{ele}</ele>");
    }
    if let Some(time_str) = ts_ms.and_then(fmt_gpx_time) {
        let _ = writeln!(xml, "        <time>{time_str}</time>");
    }
    if spd.is_some() || pwr.is_some() || soc.is_some() {
        xml.push_str("        <extensions>\n");
        if let Some(v) = spd {
            let _ = writeln!(xml, "          <tm:speed_kmh>{v}</tm:speed_kmh>");
        }
        if let Some(v) = pwr {
            let _ = writeln!(xml, "          <tm:power_kw>{v}</tm:power_kw>");
        }
        if let Some(v) = soc {
            let _ = writeln!(xml, "          <tm:soc>{v}</tm:soc>");
        }
        xml.push_str("        </extensions>\n");
    }
    xml.push_str("      </trkpt>\n");
}

#[cfg(test)]
fn build_drive_gpx_xml(data: &tm_db::analytics::ColumnarDriveTelemetry) -> String {
    let valid_indices: Vec<usize> = (0..data.ts.len())
        .filter(|&i| {
            matches!(
                (data.lat.get(i).copied(), data.lon.get(i).copied()),
                (Some(lat), Some(lon)) if is_valid_wgs84(lat, lon)
            )
        })
        .collect();

    let mut xml = String::with_capacity(valid_indices.len().saturating_mul(160) + 512);
    let first_ts_ms = valid_indices.first().and_then(|&i| data.ts.get(i).copied());
    write_gpx_header(&mut xml, data.drive_id, first_ts_ms);

    for i in valid_indices {
        write_gpx_trkpt(
            &mut xml,
            data.lat[i],
            data.lon[i],
            data.elev.get(i).copied().flatten(),
            data.ts.get(i).copied(),
            data.speed.get(i).copied().flatten(),
            data.power.get(i).copied().flatten(),
            data.soc.get(i).copied().flatten(),
        );
    }

    xml.push_str(GPX_FOOTER);
    xml
}

async fn drive_gpx(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> Result<Response, (StatusCode, String)> {
    const GPX_PAGE_SIZE: i64 = 2000;

    let Some((car_id, start_date, end_date)) = get_drive_gpx_meta(&state.pool, id).await.map_err(db_err)? else {
        return Err((
            StatusCode::NOT_FOUND,
            format!("Drive #{id} not found or has no GPS points"),
        ));
    };

    let mut cursor: Option<(NaiveDateTime, i32)> = None;
    let mut first_valid_ts: Option<i64> = None;
    let mut initial_xml = String::new();
    let mut has_more = false;

    loop {
        let page = fetch_drive_gpx_page(&state.pool, id, car_id, start_date, end_date, cursor, GPX_PAGE_SIZE)
            .await
            .map_err(db_err)?;
        if page.is_empty() {
            break;
        }
        let page_full = page.len() as i64 >= GPX_PAGE_SIZE;
        cursor = page.last().map(|p| (p.date, p.id));

        for pt in &page {
            if !is_valid_wgs84(pt.lat, pt.lon) {
                continue;
            }
            if first_valid_ts.is_none() {
                first_valid_ts = Some(pt.ts_ms);
                initial_xml.reserve(page.len().saturating_mul(160) + 512);
                write_gpx_header(&mut initial_xml, id, first_valid_ts);
            }
            write_gpx_trkpt(
                &mut initial_xml,
                pt.lat,
                pt.lon,
                pt.elev,
                Some(pt.ts_ms),
                pt.speed,
                pt.power,
                pt.soc,
            );
        }

        if first_valid_ts.is_some() {
            has_more = page_full;
            break;
        }
        if !page_full {
            break;
        }
    }

    if first_valid_ts.is_none() {
        return Err((
            StatusCode::NOT_FOUND,
            format!("Drive #{id} not found or has no GPS points"),
        ));
    }

    if !has_more {
        initial_xml.push_str(GPX_FOOTER);
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/gpx+xml; charset=utf-8")
            .header(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"teslamate-drive-{id}.gpx\""),
            )
            .header(header::CACHE_CONTROL, "private, max-age=300")
            .body(Body::from(initial_xml))
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
    }

    struct GpxStreamState {
        pool: sqlx::PgPool,
        drive_id: i32,
        car_id: i16,
        start_date: NaiveDateTime,
        end_date: Option<NaiveDateTime>,
        cursor: Option<(NaiveDateTime, i32)>,
        phase: u8, // 0 = yield initial, 1 = page DB, 2 = done
    }

    let st = GpxStreamState {
        pool: state.pool.clone(),
        drive_id: id,
        car_id,
        start_date,
        end_date,
        cursor,
        phase: 0,
    };
    let first_chunk = Some(Bytes::from(initial_xml));
    let byte_stream = stream::unfold((st, first_chunk), |(mut st, mut pending_first)| async move {
        if let Some(bytes) = pending_first.take() {
            st.phase = 1;
            return Some((Ok::<Bytes, std::io::Error>(bytes), (st, None)));
        }
        if st.phase != 1 {
            return None;
        }
        match fetch_drive_gpx_page(
            &st.pool,
            st.drive_id,
            st.car_id,
            st.start_date,
            st.end_date,
            st.cursor,
            GPX_PAGE_SIZE,
        )
        .await
        {
            Ok(page) => {
                if page.is_empty() {
                    st.phase = 2;
                    return Some((Ok(Bytes::from_static(GPX_FOOTER.as_bytes())), (st, None)));
                }
                let page_full = page.len() as i64 >= GPX_PAGE_SIZE;
                st.cursor = page.last().map(|p| (p.date, p.id));
                let mut buf = String::with_capacity(page.len().saturating_mul(160) + 32);
                for pt in &page {
                    if is_valid_wgs84(pt.lat, pt.lon) {
                        write_gpx_trkpt(
                            &mut buf,
                            pt.lat,
                            pt.lon,
                            pt.elev,
                            Some(pt.ts_ms),
                            pt.speed,
                            pt.power,
                            pt.soc,
                        );
                    }
                }
                if !page_full {
                    buf.push_str(GPX_FOOTER);
                    st.phase = 2;
                }
                Some((Ok(Bytes::from(buf)), (st, None)))
            }
            Err(e) => {
                st.phase = 2;
                Some((Err(std::io::Error::other(e.to_string())), (st, None)))
            }
        }
    });

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/gpx+xml; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"teslamate-drive-{id}.gpx\""),
        )
        .header(header::CACHE_CONTROL, "private, max-age=300")
        .body(Body::from_stream(byte_stream))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

#[derive(Default, Deserialize)]
struct ChargesQuery {
    car_id: i16,
    from: Option<String>,
    to: Option<String>,
    range: Option<String>,
    geofence_id: Option<i32>,
    geofence_ids: Option<String>,
    q: Option<String>,
    charge_type: Option<String>,
    min_cost: Option<Decimal>,
    min_duration_min: Option<i16>,
}

fn filter_charge_rows(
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
        list_charges(&state.pool, q.car_id, from, to)
            .await
            .map_err(db_err)?,
        &q,
    );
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
    let prefs = state.feature_prefs.read().await.clone();
    let (from, to) = parse_list_bounds(None, None, Some("30d"));
    let summary = get_home_summary_ext(
        &state.pool,
        q.car_id,
        from,
        to,
        settings.unit_of_length,
        settings.preferred_range,
        prefs.repark_params(),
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
    let rows = get_frequent_places_ext(
        &state.pool,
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
    let tl = get_day_timeline(&state.pool, q.car_id, date, tz)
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
    let settings = get_global_settings(&state.pool).await.map_err(db_err)?;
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
    Ok(Json(rep))
}

async fn journeys_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<CarIdQuery>,
) -> ApiRes<Vec<tm_db::extensions::JourneySummary>> {
    if !state.feature_prefs.read().await.journeys_enabled {
        return Err((StatusCode::NOT_FOUND, "Journeys feature is disabled".to_owned()));
    }
    let settings = get_global_settings(&state.pool).await.map_err(db_err)?;
    let list = list_journeys(
        &state.pool,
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
        &state.pool,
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
    state.grafana.cache.clear().await;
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
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn journeys_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<serde_json::Value> {
    let ok = delete_journey(&state.pool, id).await.map_err(db_err)?;
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "ok": ok })))
}

async fn journeys_route(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<tm_db::extensions::JourneyRoute> {
    let route = get_journey_route(&state.pool, id).await.map_err(db_err)?;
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
    state.grafana.cache.clear().await;
    Ok(Json(row))
}

async fn places_override_delete(
    State(state): State<Arc<AppState>>,
    Path(loc_key): Path<String>,
) -> ApiRes<serde_json::Value> {
    let ok = delete_place_override(&state.pool, &loc_key)
        .await
        .map_err(db_err)?;
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "ok": ok })))
}

#[derive(Deserialize)]
struct WeatherQuery {
    lat: f64,
    lon: f64,
    ts_ms: i64,
}

async fn weather_lookup(
    State(state): State<Arc<AppState>>,
    Query(q): Query<WeatherQuery>,
) -> ApiRes<Option<tm_db::extensions::WeatherPoint>> {
    let point = crate::weather::fetch_or_get_weather(&state, q.lat, q.lon, q.ts_ms).await;
    Ok(Json(point))
}

async fn device_tokens_list(State(state): State<Arc<AppState>>) -> ApiRes<serde_json::Value> {
    let tokens = list_device_tokens(&state.pool).await.map_err(db_err)?;
    let pairing_codes = list_pairing_codes(&state.pool).await.map_err(db_err)?;
    Ok(Json(serde_json::json!({
        "tokens": tokens,
        "pairing_codes": pairing_codes,
    })))
}

#[derive(Deserialize)]
struct CreateDeviceTokenBody {
    label: String,
    #[serde(default = "default_readonly_scope")]
    scope: String,
    expires_days: Option<i64>,
}

fn default_readonly_scope() -> String {
    "readonly".to_owned()
}

async fn device_tokens_create(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CreateDeviceTokenBody>,
) -> ApiRes<serde_json::Value> {
    if !state.feature_prefs.read().await.device_tokens_enabled {
        return Err((StatusCode::FORBIDDEN, "Device tokens are disabled".to_owned()));
    }
    let (plain, prefix, hash) = crate::device_auth::generate_device_token();
    let expires_at = body
        .expires_days
        .filter(|&d| d > 0 && d <= 3650)
        .map(|d| Utc::now().naive_utc() + chrono::Duration::days(d));
    let summary = create_device_token(&state.pool, &body.label, &body.scope, &prefix, &hash, expires_at)
        .await
        .map_err(db_err)?;
    Ok(Json(serde_json::json!({
        "token": plain,
        "meta": summary,
    })))
}

async fn device_tokens_revoke(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<serde_json::Value> {
    let ok = revoke_device_token(&state.pool, id).await.map_err(db_err)?;
    state.verified_tokens.clear();
    Ok(Json(serde_json::json!({ "ok": ok })))
}

#[derive(Deserialize)]
struct CreatePairingCodeBody {
    label: String,
    #[serde(default = "default_readonly_scope")]
    scope: String,
    ttl_minutes: Option<i64>,
}

async fn pairing_codes_create(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CreatePairingCodeBody>,
) -> ApiRes<serde_json::Value> {
    if !state.feature_prefs.read().await.device_tokens_enabled {
        return Err((StatusCode::FORBIDDEN, "Device tokens are disabled".to_owned()));
    }
    let (code, hash) = crate::device_auth::generate_pairing_code();
    let ttl = body.ttl_minutes.unwrap_or(15).clamp(1, 1440);
    let expires_at = Utc::now().naive_utc() + chrono::Duration::minutes(ttl);
    let meta = create_pairing_code(&state.pool, &body.label, &body.scope, &hash, expires_at)
        .await
        .map_err(db_err)?;
    Ok(Json(serde_json::json!({
        "code": code,
        "meta": meta,
    })))
}

async fn pairing_codes_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<serde_json::Value> {
    let ok = delete_pairing_code(&state.pool, id).await.map_err(db_err)?;
    Ok(Json(serde_json::json!({ "ok": ok })))
}

#[derive(Deserialize)]
struct RedeemPairingBody {
    code: String,
}

async fn pairing_redeem(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RedeemPairingBody>,
) -> ApiRes<serde_json::Value> {
    if !state.feature_prefs.read().await.device_tokens_enabled {
        return Err((StatusCode::FORBIDDEN, "Device pairing is disabled".to_owned()));
    }
    let client_key = if state.config.trust_proxy_headers {
        // Prefer proxy-supplied single-IP headers; for X-Forwarded-For take the rightmost
        // entry appended by the trusted reverse proxy (never the spoofable leftmost value).
        headers
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                headers
                    .get_all("x-forwarded-for")
                    .iter()
                    .next_back()
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.rsplit(',').next())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("direct")
    } else {
        // Without a trusted reverse proxy (and over Unix sockets), never key rate-limits
        // on attacker-controlled headers like User-Agent or X-Forwarded-For.
        "direct"
    };
    if !state.pair_limiter.lock().await.allow_for_client(client_key) {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Too many pairing attempts".to_owned()));
    }
    let norm = crate::device_auth::normalize_pairing_code(&body.code);
    if norm.len() != 8 {
        return Err((StatusCode::BAD_REQUEST, "Invalid pairing code format".to_owned()));
    }
    let chash = crate::device_auth::sha256_hex(norm.as_bytes());
    let (plain, prefix, thash) = crate::device_auth::generate_device_token();
    let Some(meta) = redeem_pairing_code(&state.pool, &chash, &prefix, &thash)
        .await
        .map_err(db_err)?
    else {
        return Err((StatusCode::UNAUTHORIZED, "Pairing code invalid or expired".to_owned()));
    };
    Ok(Json(serde_json::json!({
        "token": plain,
        "meta": meta,
    })))
}

async fn push_config_get(State(state): State<Arc<AppState>>) -> ApiRes<serde_json::Value> {
    let pub_key = crate::web_push::ensure_vapid_public_key(&state)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let subs = list_push_subs(&state.pool).await.map_err(db_err)?;
    let safe_subs: Vec<serde_json::Value> = subs
        .into_iter()
        .map(|s| {
            let host = url::Url::parse(&s.endpoint)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_else(|| "unknown".to_owned());
            serde_json::json!({
                "id": s.id,
                "endpoint_host": host,
                "label": s.label,
                "car_id": s.car_id,
                "enabled": s.enabled,
                "created_at": s.created_at,
                "last_sent_at": s.last_sent_at,
                "last_error": s.last_error,
            })
        })
        .collect();
    Ok(Json(serde_json::json!({
        "vapid_public_key": pub_key,
        "subscriptions": safe_subs,
    })))
}

#[derive(Deserialize)]
struct PushSubscribeBody {
    endpoint: String,
    p256dh: String,
    auth: String,
    #[serde(default)]
    label: String,
    car_id: Option<i16>,
}

async fn push_subscribe(
    State(state): State<Arc<AppState>>,
    Json(body): Json<PushSubscribeBody>,
) -> ApiRes<serde_json::Value> {
    crate::web_push::validate_push_endpoint(&body.endpoint)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let row = upsert_push_sub(
        &state.pool,
        &body.endpoint,
        &body.p256dh,
        &body.auth,
        &body.label,
        body.car_id,
    )
    .await
    .map_err(db_err)?;
    Ok(Json(serde_json::json!({ "id": row.id, "ok": true })))
}

async fn push_sub_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i32>,
) -> ApiRes<serde_json::Value> {
    let ok = delete_push_sub(&state.pool, id).await.map_err(db_err)?;
    Ok(Json(serde_json::json!({ "ok": ok })))
}

async fn push_send_test(State(state): State<Arc<AppState>>) -> ApiRes<serde_json::Value> {
    let payload = crate::web_push::PushPayload {
        title: "TeslaMate-RS".to_owned(),
        body: "Test Web Push notification succeeded.".to_owned(),
        url: "/#/".to_owned(),
        tag: "test-push".to_owned(),
    };
    let results = crate::web_push::send_push_to_all(&state, None, &payload, true).await;
    Ok(Json(serde_json::json!({ "results": results })))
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

    let tz_offset_secs = body
        .and_then(|b| b.tz_offset)
        .unwrap_or(0)
        .clamp(-840, 840)
        .saturating_mul(60);
    let st = Arc::clone(&state);
    tokio::spawn(async move {
        let res = execute_csv_import(&st, &dir, tz_offset_secs).await;
        match res {
            Ok(msg) => {
                st.grafana.cache.clear().await;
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
        // Stream CSV in bounded 1,024-row chunks (O(1) heap RAM) and skip timestamps already present
        // for `target_car_id` in this month's window so partial-file retries never insert duplicate rows.
        let month_start = chrono::NaiveDate::from_ymd_opt(file_info.year, file_info.month, 1)
            .and_then(|d| d.and_hms_opt(0, 0, 0));
        let mut existing_dates: HashSet<chrono::NaiveDateTime> = if let Some(ms) = month_start {
            let win_from = ms - chrono::Duration::days(2);
            let win_to = ms + chrono::Duration::days(34);
            sqlx::query_scalar::<_, chrono::NaiveDateTime>(
                "SELECT date FROM public.positions WHERE car_id = $1 AND date >= $2 AND date < $3",
            )
            .bind(target_car_id)
            .bind(win_from)
            .bind(win_to)
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect()
        } else {
            HashSet::new()
        };

        let file_path = file_info.path.clone();
        let (chunk_tx, mut chunk_rx) =
            tokio::sync::mpsc::channel::<Result<Vec<tm_io::ImportedRow>, tm_io::RejectedImportRow>>(4);
        let parse_join = tokio::task::spawn_blocking(move || -> Result<(), String> {
            let f = File::open(&file_path).map_err(|e| e.to_string())?;
            let mut buf = Vec::with_capacity(1024);
            parse_teslafi_csv_streaming::<_, _, _, std::io::Error>(
                BufReader::new(f),
                tz_offset_secs,
                |row| {
                    buf.push(row);
                    if buf.len() >= 1024 {
                        let batch = std::mem::replace(&mut buf, Vec::with_capacity(1024));
                        if chunk_tx.blocking_send(Ok(batch)).is_err() {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::BrokenPipe,
                                "import receiver closed",
                            ));
                        }
                    }
                    Ok(())
                },
                |rej| {
                    let _ = chunk_tx.blocking_send(Err(rej));
                    Ok(())
                },
            )
            .map_err(|e| e.to_string())?;
            if !buf.is_empty() {
                let _ = chunk_tx.blocking_send(Ok(buf));
            }
            Ok(())
        });

        let mut batcher = PositionBatcher::new_bulk_import(state.pool.clone());
        while let Some(item) = chunk_rx.recv().await {
            match item {
                Err(rej) => {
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
                Ok(chunk) => {
                    for row in chunk {
                        if !existing_dates.insert(row.timestamp_utc) {
                            continue;
                        }
                        if let (Some(lat), Some(lon)) =
                            (row.snapshot.drive.latitude, row.snapshot.drive.longitude)
                            && let (Some(lat_d), Some(lon_d)) = (dec6(lat), dec6(lon))
                        {
                            batcher
                                .enqueue(NewPosition {
                                    date: row.timestamp_utc,
                                    latitude: lat_d,
                                    longitude: lon_d,
                                    speed: row.snapshot.drive.speed_kmh,
                                    power: row.snapshot.drive.power_kw,
                                    odometer: row.snapshot.odometer_km,
                                    ideal_battery_range_km: dec2(
                                        row.snapshot.charge.ideal_battery_range_km,
                                    ),
                                    battery_level: row.snapshot.charge.battery_level,
                                    outside_temp: dec1(row.snapshot.outside_temp),
                                    elevation: state.srtm.elevation(lat, lon),
                                    fan_status: row.snapshot.fan_status,
                                    driver_temp_setting: dec1(row.snapshot.driver_temp_setting),
                                    passenger_temp_setting: dec1(
                                        row.snapshot.passenger_temp_setting,
                                    ),
                                    is_climate_on: row.snapshot.is_climate_on,
                                    is_rear_defroster_on: row.snapshot.is_rear_defroster_on,
                                    is_front_defroster_on: row.snapshot.is_front_defroster_on,
                                    car_id: target_car_id,
                                    drive_id: None,
                                    inside_temp: dec1(row.snapshot.inside_temp),
                                    battery_heater: row.snapshot.battery_heater,
                                    battery_heater_on: row.snapshot.charge.battery_heater_on,
                                    battery_heater_no_power: row
                                        .snapshot
                                        .battery_heater_no_power,
                                    est_battery_range_km: dec2(
                                        row.snapshot.charge.est_battery_range_km,
                                    ),
                                    rated_battery_range_km: dec2(
                                        row.snapshot.charge.rated_battery_range_km,
                                    ),
                                    usable_battery_level: row
                                        .snapshot
                                        .charge
                                        .usable_battery_level,
                                    tpms_pressure_fl: dec1(row.snapshot.tpms_pressure_fl),
                                    tpms_pressure_fr: dec1(row.snapshot.tpms_pressure_fr),
                                    tpms_pressure_rl: dec1(row.snapshot.tpms_pressure_rl),
                                    tpms_pressure_rr: dec1(row.snapshot.tpms_pressure_rr),
                                })
                                .await
                                .map_err(|e| format!("failed to write imported position batch: {e}"))?;
                            total_rows += 1;
                        }
                    }
                }
            }
        }
        parse_join
            .await
            .map_err(|e| format!("CSV parser worker join error: {e}"))??;
        batcher
            .flush()
            .await
            .map_err(|e| format!("failed to flush imported positions: {e}"))?;
        mark_import_file_checkpoint(&state.pool, run.id, &file_info.filename, &fp)
            .await
            .map_err(|e| format!("failed to record import checkpoint: {e}"))?;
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
    let mut f = crate::backup::open_regular_readonly(&path)
        .map_err(|_| (StatusCode::NOT_FOUND, "backup file not found".to_owned()))?;
    let meta = f
        .metadata()
        .map_err(|_| (StatusCode::NOT_FOUND, "backup file not found".to_owned()))?;

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    tokio::task::spawn_blocking(move || {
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
    let (act_d, act_c) = state.active_record_ids().await;
    let rep = get_maintenance_report_excluding(&state.pool, q.car_id, &act_d, &act_c)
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
    let (act_d, _) = state.active_record_ids().await;
    let (closed, deleted, skipped) = repair_orphan_drives_excluding(&state.pool, &body.drive_ids, &act_d)
        .await
        .map_err(db_err)?;
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "closed": closed, "deleted": deleted, "skipped": skipped })))
}

async fn maintenance_repair_orphan_charges(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ChargeIdsBody>,
) -> ApiRes<serde_json::Value> {
    let (_, act_c) = state.active_record_ids().await;
    let (completed, deleted, skipped) =
        repair_orphan_charges_excluding(&state.pool, &body.charge_ids, &act_c)
            .await
            .map_err(db_err)?;
    state.grafana.cache.clear().await;
    Ok(Json(serde_json::json!({ "completed": completed, "deleted": deleted, "skipped": skipped })))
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
    let rules = tm_db::tariffs::list_geofence_tariffs(&state.pool, id)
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
    state.grafana.cache.clear().await;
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
    let clean_label = body.label.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let acct_lock = state.lock_for_account(id).await;
    {
        let _guard = acct_lock.lock().await;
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
                if body
                    .refresh_token
                    .as_deref()
                    .is_some_and(|s| s.trim().is_empty())
                {
                    return Err((
                        StatusCode::BAD_REQUEST,
                        "refresh_token cannot be empty".to_owned(),
                    ));
                }
                let req_acc = body
                    .access_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let req_ref = body
                    .refresh_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let cur_dec = if req_acc.is_none() || req_ref.is_none() {
                    state.decrypt_account_tokens(id).await
                } else {
                    None
                };
                let new_acc = match req_acc {
                    Some(v) => v,
                    None => cur_dec
                        .as_ref()
                        .map(|c| c.access.clone())
                        .filter(|s| !s.is_empty())
                        .ok_or((
                            StatusCode::BAD_REQUEST,
                            "existing access_token unavailable; provide access_token explicitly"
                                .to_owned(),
                        ))?,
                };
                let new_ref = match req_ref {
                    Some(v) => v,
                    None => cur_dec
                        .as_ref()
                        .map(|c| c.refresh.clone())
                        .filter(|s| !s.is_empty())
                        .ok_or((
                            StatusCode::BAD_REQUEST,
                            "existing refresh_token unavailable; provide refresh_token explicitly"
                                .to_owned(),
                        ))?,
                };
                let reg = normalize_region_input(
                    body.region.as_deref().or(Some(existing.region.as_str())),
                    &new_acc,
                    &new_ref,
                );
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
        if body.access_token.is_some() || body.refresh_token.is_some() {
            state.remove_emergency_journal(id);
        }
    }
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
    let acct_lock = state.lock_for_account(id).await;
    {
        let _guard = acct_lock.lock().await;
        let deleted = delete_account(&state.pool, id).await.map_err(db_err)?;
        if !deleted {
            return Err((StatusCode::NOT_FOUND, format!("account {id} not found")));
        }
        state.invalidate_account_cache(id).await;
        state.remove_emergency_journal(id);
    }
    drop(acct_lock);
    state.account_locks.lock().await.remove(&id);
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
                    let _ = socket.send(Message::Close(None)).await;
                    break;
                }
            }
            _ = ping_tick.tick() => {
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            inbound = socket.recv() => {
                match inbound {
                    None | Some(Ok(Message::Close(_))) | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
            res = rx.recv() => {
                match res {
                    Ok(json) => {
                        if socket.send(Message::Text(json.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::debug!(skipped, "ws client lagged; resyncing full vehicle summaries");
                        let snapshots: Vec<String> = {
                            let map = state.summaries.read().await;
                            map.values()
                                .filter_map(|s| serde_json::to_string(s).ok())
                                .collect()
                        };
                        let mut send_failed = false;
                        for msg in snapshots {
                            if socket.send(Message::Text(msg.into())).await.is_err() {
                                send_failed = true;
                                break;
                            }
                        }
                        if send_failed {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    }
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
        && inm.split(',').any(|p| p.trim() == etag)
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
    let digest = Sha256::digest(&bytes);
    let mut short_hex = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(short_hex, "{b:02x}");
    }
    let etag = format!("\"gf-dash-{uid}-v{}-{short_hex}\"", state.grafana.catalog_version());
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
    let cfg_path = dir.join(".cloud_backup_config.enc");
    let mut cfg = if cfg_path.exists() {
        load_cloud_config(dir, state.vault.as_ref()).map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("refusing to overwrite unreadable existing cloud config: {e}"),
            )
        })?
    } else {
        load_cloud_config(dir, state.vault.as_ref()).unwrap_or_default()
    };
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
        let mut cur = state.cloud_progress.write().await;
        if cur.running {
            return Ok(Json(cur.clone()));
        }
        *cur = CloudBackupProgress {
            running: true,
            phase: "starting".to_owned(),
            message: Some("Connecting to cloud storage…".to_owned()),
            ..Default::default()
        };
    }
    let dir = match cloud_cfg_dir(&state) {
        Ok(d) => d,
        Err(e) => {
            let mut p = state.cloud_progress.write().await;
            p.running = false;
            p.phase = "error".to_owned();
            p.message = Some(e.1.clone());
            return Err(e);
        }
    };
    let cfg = match load_cloud_config(dir, state.vault.as_ref()) {
        Ok(c) => c,
        Err(e) => {
            let mut p = state.cloud_progress.write().await;
            p.running = false;
            p.phase = "error".to_owned();
            p.message = Some(e.clone());
            return Err((StatusCode::BAD_REQUEST, e));
        }
    };
    let db_cfg = match state.config.to_db_config() {
        Ok(c) => c,
        Err(e) => {
            let mut p = state.cloud_progress.write().await;
            p.running = false;
            p.phase = "error".to_owned();
            p.message = Some(e.clone());
            return Err((StatusCode::BAD_REQUEST, e));
        }
    };
    let storage = match RemoteStorage::connect(state.http.clone(), cfg.clone()).await {
        Ok(s) => Arc::new(s),
        Err(e) => {
            let mut p = state.cloud_progress.write().await;
            p.running = false;
            p.phase = "error".to_owned();
            p.message = Some(e.clone());
            return Err((StatusCode::BAD_REQUEST, e));
        }
    };
    let schema_ver: Option<(i64,)> =
        sqlx::query_as("SELECT COALESCE(MAX(version), 0) FROM public.schema_migrations")
            .fetch_optional(&state.pool)
            .await
            .ok()
            .flatten();

    let enc_key = state.config.encryption_key.clone().filter(|s| !s.is_empty());
    let pg_dump = state.config.pg_dump_bin.clone();
    let prog = Arc::clone(&state.cloud_progress);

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
    validate_manifest(&snap).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let enc_key = state.config.encryption_key.clone().filter(|s| !s.is_empty());
    check_snapshot_key(&snap, enc_key.as_deref()).map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    let dir = cloud_cfg_dir(&state)?;
    let cfg = load_cloud_config(dir, state.vault.as_ref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let prefix = cfg.prefix;

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    tokio::spawn(async move {
        use sha2::{Digest, Sha256};

        let mut gz_enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut total_bytes = 0u64;
        let mut stream_hasher = Sha256::new();
        for (idx, hash) in snap.chunks.iter().enumerate() {
            if !is_valid_chunk_hash(hash) {
                let _ = tx
                    .send(Err(std::io::Error::other(format!("invalid chunk hash '{hash}'"))))
                    .await;
                return;
            }
            let cref = manifest_chunk_ref(&snap, idx);
            let rel = match chunk_rel_path_for_ref(&prefix, cref) {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(Err(std::io::Error::other(e))).await;
                    return;
                }
            };
            let gid = gmap.get(&format!("{cref}.bin")).map(String::as_str);
            let blob = match st.get_object(&rel, gid).await {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx.send(Err(std::io::Error::other(e))).await;
                    return;
                }
            };
            let expected_hash = hash.clone();
            let is_encrypted = snap.encrypted;
            let key_clone = enc_key.clone();
            type ChunkDecodeStep = (flate2::write::GzEncoder<Vec<u8>>, Sha256, usize, Vec<u8>);
            let step = tokio::task::spawn_blocking(move || -> Result<ChunkDecodeStep, String> {
                let raw = decode_chunk_strict(&blob, is_encrypted, key_clone.as_deref())?;
                let actual_hash = sha256_hex(&raw);
                if actual_hash != expected_hash {
                    return Err(format!(
                        "chunk integrity check failed for {expected_hash} (got {actual_hash})"
                    ));
                }
                let raw_len = raw.len();
                stream_hasher.update(&raw);
                std::io::Write::write_all(&mut gz_enc, &raw)
                    .map_err(|e| format!("gzip stream write error: {e}"))?;
                let out_buf = std::mem::take(gz_enc.get_mut());
                Ok((gz_enc, stream_hasher, raw_len, out_buf))
            })
            .await;
            let (next_gz, next_hasher, raw_len, buf) = match step {
                Ok(Ok(tuple)) => tuple,
                Ok(Err(e)) => {
                    let _ = tx.send(Err(std::io::Error::other(e))).await;
                    return;
                }
                Err(e) => {
                    let _ = tx
                        .send(Err(std::io::Error::other(format!("chunk worker failed: {e}"))))
                        .await;
                    return;
                }
            };
            gz_enc = next_gz;
            stream_hasher = next_hasher;
            total_bytes += raw_len as u64;
            if !buf.is_empty() && tx.send(Ok(Bytes::from(buf))).await.is_err() {
                return;
            }
        }
        if total_bytes != snap.total_raw_bytes {
            let _ = tx
                .send(Err(std::io::Error::other(format!(
                    "snapshot {} byte count mismatch: expected {}, got {}",
                    snap.id, snap.total_raw_bytes, total_bytes
                ))))
                .await;
            return;
        }
        if let Some(expected_sha) = snap.total_sha256.as_deref() {
            let actual_sha = format!("{:x}", stream_hasher.finalize());
            if actual_sha != expected_sha {
                let _ = tx
                    .send(Err(std::io::Error::other(format!(
                        "snapshot {} digest mismatch: expected {expected_sha}, got {actual_sha}",
                        snap.id
                    ))))
                    .await;
                return;
            }
        }
        if let Ok(Ok(tail)) = tokio::task::spawn_blocking(move || gz_enc.finish()).await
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
    {
        let mut p = state.cloud_progress.write().await;
        if p.running {
            return Err((
                StatusCode::CONFLICT,
                "Another cloud backup or prune operation is already running".to_owned(),
            ));
        }
        p.running = true;
        p.phase = "pruning".to_owned();
        p.message = Some("Pruning unreferenced cloud chunks…".to_owned());
    }
    let res = async {
        let st = connect_cloud(&state).await?;
        st.prune_unreferenced_chunks()
            .await
            .map_err(|e| (StatusCode::BAD_GATEWAY, e))
    }
    .await;
    {
        let mut p = state.cloud_progress.write().await;
        p.running = false;
        match &res {
            Ok((deleted, kept)) => {
                p.phase = "completed".to_owned();
                p.message = Some(format!(
                    "Pruned {deleted} unreferenced chunks ({kept} kept)"
                ));
            }
            Err((_, e)) => {
                p.phase = "error".to_owned();
                p.message = Some(format!("Cloud prune failed: {e}"));
            }
        }
    }
    let (deleted_chunks, kept_chunks) = res?;
    Ok(Json(serde_json::json!({
        "deleted_chunks": deleted_chunks,
        "kept_chunks": kept_chunks
    })))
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
        let (ws_tx, _) = broadcast::channel(8);
        let (shutdown_tx, _) = watch::channel(false);
        let (mqtt_units_tx, _) = watch::channel(("km".to_owned(), "C".to_owned(), "bar".to_owned()));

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
            car_cmds: Arc::new(RwLock::new(HashMap::new())),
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
            cloud_progress: Arc::new(RwLock::new(CloudBackupProgress::default())),
            grafana: Arc::new(GrafanaStore::load(None)),
            feature_prefs: Arc::new(RwLock::new(FeaturePrefs::default())),
            pair_limiter: Arc::new(tokio::sync::Mutex::new(
                crate::device_auth::PairingRateLimiter::default(),
            )),
            verified_tokens: crate::device_auth::VerifiedTokenCache::default(),
            weather_inflight: std::sync::Mutex::new(HashSet::new()),
            reconcile_lock: Arc::new(tokio::sync::Mutex::new(())),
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
            .method(Method::POST)
            .uri("/api/features")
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
}
