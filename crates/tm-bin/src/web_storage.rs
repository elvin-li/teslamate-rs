//! CSV import runner, local PostgreSQL `pg_dump` backups, and incremental cloud backup
//! routes extracted from `web.rs`.

use std::collections::HashSet;
use std::fs::File;
use std::io::BufReader;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{Json, Response};
use futures_util::stream;
use rust_decimal::Decimal;
use rust_decimal::prelude::FromPrimitive;
use serde::{Deserialize, Serialize};

use tm_db::queries::{
    create_or_resume_import_run, finish_import_run, get_latest_import_run,
    list_cars_with_settings, list_completed_import_files, mark_import_file_checkpoint,
    record_import_rejection,
};
use tm_db::{NewPosition, PositionBatcher};
use tm_io::{list_importable_csv_files, parse_teslafi_csv_streaming};

use crate::actor::AppState;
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
use crate::web::ApiRes;

#[derive(Serialize)]
pub(crate) struct ImportStatusResp {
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

pub(crate) async fn build_import_status(state: &AppState) -> ImportStatusResp {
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

pub(crate) async fn import_status(State(state): State<Arc<AppState>>) -> Json<ImportStatusResp> {
    Json(build_import_status(&state).await)
}

#[derive(Deserialize)]
pub(crate) struct ImportRunBody {
    tz_offset: Option<i32>,
}

pub(crate) async fn import_run(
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
    struct RunningFlagGuard(Arc<AtomicBool>);
    impl Drop for RunningFlagGuard {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let st = Arc::clone(&state);
    tokio::spawn(async move {
        let _running_guard = RunningFlagGuard(Arc::clone(&st.import_running));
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
    });

    Ok(Json(build_import_status(&state).await))
}

pub(crate) async fn execute_csv_import(
    state: &AppState,
    dir: &std::path::Path,
    tz_offset_secs: i32,
) -> Result<String, String> {
    let dir_owned = dir.to_path_buf();
    let files = tokio::task::spawn_blocking(move || list_importable_csv_files(&dir_owned))
        .await
        .map_err(|e| format!("import scan join failed: {e}"))?;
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
        let srtm_reader = state.srtm.clone();
        let (chunk_tx, mut chunk_rx) =
            tokio::sync::mpsc::channel::<Result<Vec<(tm_io::ImportedRow, Option<i16>)>, tm_io::RejectedImportRow>>(4);
        let parse_join = tokio::task::spawn_blocking(move || -> Result<(), String> {
            let f = File::open(&file_path).map_err(|e| e.to_string())?;
            let mut buf = Vec::with_capacity(1024);
            parse_teslafi_csv_streaming::<_, _, _, std::io::Error>(
                BufReader::new(f),
                tz_offset_secs,
                |row| {
                    let elev = match (row.snapshot.drive.latitude, row.snapshot.drive.longitude) {
                        (Some(lat), Some(lon)) => srtm_reader.elevation(lat, lon),
                        _ => None,
                    };
                    buf.push((row, elev));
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
                    for (row, precomputed_elev) in chunk {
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
                                    elevation: precomputed_elev,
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

pub(crate) fn dec1(v: Option<f64>) -> Option<Decimal> {
    v.and_then(|x| x.is_finite().then(|| Decimal::from_f64((x * 10.0).round() / 10.0)).flatten())
}
pub(crate) fn dec2(v: Option<f64>) -> Option<Decimal> {
    v.and_then(|x| x.is_finite().then(|| Decimal::from_f64((x * 100.0).round() / 100.0)).flatten())
}
pub(crate) fn dec6(v: f64) -> Option<Decimal> {
    v.is_finite().then(|| Decimal::from_f64((v * 1_000_000.0).round() / 1_000_000.0)).flatten()
}

#[derive(Serialize)]
pub(crate) struct BackupsStatusResp {
    enabled: bool,
    running: bool,
    pg_dump_available: bool,
    backup_dir: Option<String>,
    schedule_hours: u64,
    retention_count: usize,
    message: Option<String>,
    files: Vec<BackupFileInfo>,
}

pub(crate) async fn build_backups_status(state: &AppState) -> BackupsStatusResp {
    let bdir = state.config.backup_dir.clone();
    let pg_bin_cfg = state.config.pg_dump_bin.clone();
    let (files, pg_dump_available) = tokio::task::spawn_blocking(move || {
        let f = bdir.as_deref().map(list_backups).unwrap_or_default();
        let avail = resolve_pg_dump_bin(pg_bin_cfg.as_deref()).is_some();
        (f, avail)
    })
    .await
    .unwrap_or_else(|_| (Vec::new(), false));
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

pub(crate) async fn backups_list(State(state): State<Arc<AppState>>) -> Json<BackupsStatusResp> {
    Json(build_backups_status(&state).await)
}

pub(crate) async fn backups_create(State(state): State<Arc<AppState>>) -> ApiRes<BackupsStatusResp> {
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
    struct BackupFlagGuard(Arc<AtomicBool>);
    impl Drop for BackupFlagGuard {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let st = Arc::clone(&state);
    tokio::spawn(async move {
        let _running_guard = BackupFlagGuard(Arc::clone(&st.backup_running));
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
    });

    Ok(Json(build_backups_status(&state).await))
}

pub(crate) async fn backups_download(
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

pub(crate) async fn backups_verify(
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

pub(crate) async fn backups_delete(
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

// ============================================================================
// Pure-Rust Incremental Cloud Backup Endpoints
// ============================================================================

pub(crate) fn cloud_cfg_dir(state: &AppState) -> Result<&std::path::Path, (StatusCode, String)> {
    state.config.backup_dir.as_deref().ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "BACKUP_DIR is not configured".to_owned(),
        )
    })
}

pub(crate) async fn cloud_config_get(
    State(state): State<Arc<AppState>>,
) -> ApiRes<MaskedCloudBackupConfig> {
    let dir = cloud_cfg_dir(&state)?;
    let cfg = load_cloud_config(dir, state.vault.as_ref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(cfg.to_masked()))
}

pub(crate) async fn cloud_config_put(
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

pub(crate) async fn connect_cloud(state: &AppState) -> Result<RemoteStorage, (StatusCode, String)> {
    let dir = cloud_cfg_dir(state)?;
    let cfg = load_cloud_config(dir, state.vault.as_ref())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    RemoteStorage::connect(state.http.clone(), cfg)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(crate) async fn cloud_test(State(state): State<Arc<AppState>>) -> ApiRes<serde_json::Value> {
    let st = connect_cloud(&state).await?;
    let msg = st
        .test_connection()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "message": msg })))
}

pub(crate) async fn cloud_status(State(state): State<Arc<AppState>>) -> Json<CloudBackupProgress> {
    Json(state.cloud_progress.read().await.clone())
}

pub(crate) async fn cloud_run(State(state): State<Arc<AppState>>) -> ApiRes<CloudBackupProgress> {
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

pub(crate) async fn cloud_snapshots_list(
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

pub(crate) async fn cloud_snapshot_verify(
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

pub(crate) async fn cloud_snapshot_download(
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

pub(crate) async fn cloud_snapshot_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiRes<serde_json::Value> {
    let st = connect_cloud(&state).await?;
    st.delete_snapshot_by_id(&id)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub(crate) async fn cloud_prune(State(state): State<Arc<AppState>>) -> ApiRes<serde_json::Value> {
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
