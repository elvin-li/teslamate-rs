mod actor;
mod assets;
mod backup;
mod cloud_backup;
mod config;
mod device_auth;
mod grafana_store;
mod mcp;
mod token_manager;
mod weather;
mod web;
mod web_middleware;
mod web_push;
mod web_storage;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use clap::Parser;
use tokio::sync::{RwLock, broadcast, mpsc, watch};
use tracing::{debug, error, info, warn};
use tracing_subscriber::EnvFilter;

use tm_crypto_api::{OwnerApiClient, Vault};
use tm_db::queries::{
    TerrainStatus, add_terrain_elevation, get_global_settings, get_positions_without_elevation,
    get_terrain_elevation_drives, list_geofences,
};
use tm_db::types::{LengthUnit, PressureUnit, TemperatureUnit};
use tm_db::accounts::ensure_multi_account_schema;
use tm_db::{create_isolated_pools, run_migrations};
use tm_io::{OsmGeocoder, SrtmError, SrtmReader, spawn_mqtt_client_with_units};

use crate::actor::{AppState, start_vehicle_supervisor};
use crate::cloud_backup::CloudBackupProgress;
use crate::config::AppConfig;
use crate::grafana_store::GrafanaStore;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_target(false)
        .compact()
        .init();

    let cfg = AppConfig::parse().normalized();

    // Explicit ultra-lean 2-worker Tokio runtime (avoids 8~16 OS thread stack bloat)
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(12)
        .thread_stack_size(512 * 1024)
        .enable_all()
        .build()?;

    runtime.block_on(async_main(cfg))
}

async fn async_main(cfg: AppConfig) -> Result<(), Box<dyn std::error::Error>> {
    let db_cfg = cfg.to_db_config().map_err(std::io::Error::other)?;
    let pools = create_isolated_pools(&db_cfg).await?;
    let pool = pools.write;
    let analytics_pool = pools.analytics;

    // Native Ecto schema_migrations runner (never creates _sqlx_migrations)
    run_migrations(&pool).await?;
    ensure_multi_account_schema(&pool).await?;
    tm_db::tariffs::ensure_tou_tariff_schema(&pool).await?;
    tm_db::extensions::ensure_extensions_schema(&pool).await?;

    let initial_feature_prefs = tm_db::extensions::get_feature_prefs(&pool)
        .await
        .unwrap_or_default();

    let vault = cfg
        .encryption_key
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(Vault::new)
        .or_else(|| Vault::from_env_or_files(cfg.import_dir.as_deref()));

    if vault.is_none() {
        warn!("ENCRYPTION_KEY not set and tm_encryption.key not found; token decryption disabled");
    }

    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(35))
        .build()?;
    let owner_api = OwnerApiClient::new(http.clone(), None);
    let geocoder = Arc::new(OsmGeocoder::new(http.clone()));
    let srtm = SrtmReader::new(cfg.srtm_cache_dir.clone());
    let terrain_notify = Arc::new(tokio::sync::Notify::new());
    let geofences = Arc::new(RwLock::new(
        list_geofences(&pool).await.unwrap_or_default(),
    ));

    let (ws_tx, _) = broadcast::channel::<Arc<str>>(64);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let settings = get_global_settings(&pool).await.ok();
    let (len_u, temp_u, press_u) = settings
        .as_ref()
        .map(|s| {
            let l = match s.unit_of_length {
                LengthUnit::Km => "km",
                LengthUnit::Mi => "mi",
            };
            let t = match s.unit_of_temperature {
                TemperatureUnit::Celsius => "C",
                TemperatureUnit::Fahrenheit => "F",
            };
            let p = match s.unit_of_pressure {
                PressureUnit::Bar => "bar",
                PressureUnit::Psi => "psi",
            };
            (l, t, p)
        })
        .unwrap_or(("km", "C", "bar"));

    let (mqtt_units_tx, mqtt_units_rx) = watch::channel((
        len_u.to_owned(),
        temp_u.to_owned(),
        press_u.to_owned(),
    ));
    let (mqtt_cmd_tx, mqtt_cmd_rx) = mpsc::channel(32);
    let mqtt_status = Arc::new(if cfg.disable_mqtt {
        tm_io::MqttStatus::disabled(
            cfg.mqtt_host.clone(),
            cfg.mqtt_port,
            cfg.mqtt_home_assistant_discovery,
        )
    } else {
        tm_io::MqttStatus::enabled(
            cfg.mqtt_host.clone(),
            cfg.mqtt_port,
            cfg.mqtt_home_assistant_discovery,
        )
    });
    let (mqtt_tx, mqtt_handle) = if cfg.disable_mqtt {
        (None, None)
    } else {
        let (tx, rx) = mpsc::channel(128);
        let car_ids: Vec<i16> = tm_db::queries::list_cars_with_settings(&pool)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|c| c.car.id)
            .collect();
        let h = spawn_mqtt_client_with_units(
            cfg.to_mqtt_config_with_units(len_u, temp_u, press_u),
            car_ids,
            rx,
            mqtt_cmd_tx,
            shutdown_rx.clone(),
            Arc::clone(&mqtt_status),
            Some(mqtt_units_rx),
        );
        (Some(tx), Some(h))
    };

    let grafana_dir = cfg.grafana_dashboards_dir.clone().or_else(|| {
        cfg.backup_dir.as_ref().and_then(|d| {
            // Inside containers where BACKUP_DIR=/backups on a read-only rootfs,
            // keep synced/custom dashboards under the writable /backups volume.
            if d == std::path::Path::new("/backups") {
                Some(d.join("dashboards"))
            } else {
                d.parent().map(|p| p.join("dashboards"))
            }
        })
    });
    let state = Arc::new(AppState {
        config: cfg.clone(),
        pool: pool.clone(),
        analytics_pool: analytics_pool.clone(),
        vault,
        http: http.clone(),
        owner_api,
        geocoder,
        srtm: srtm.clone(),
        terrain_notify: Arc::clone(&terrain_notify),
        geofences,
        summaries: Arc::new(RwLock::new(HashMap::new())),
        ws_tx,
        mqtt_tx,
        mqtt_units_tx,
        mqtt_status,
        car_cmds: Arc::new(RwLock::new(HashMap::new())),
        account_locks: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        token_cache: Arc::new(RwLock::new(HashMap::new())),
        failed_accounts: Arc::new(RwLock::new(HashSet::new())),
        car_bindings: Arc::new(RwLock::new(HashMap::new())),
        active_drives: Arc::new(RwLock::new(HashMap::new())),
        active_charges: Arc::new(RwLock::new(HashMap::new())),
        actor_handles: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        shutdown_tx: shutdown_tx.clone(),
        import_running: Arc::new(AtomicBool::new(false)),
        import_message: Arc::new(RwLock::new(None)),
        backup_running: Arc::new(AtomicBool::new(false)),
        backup_message: Arc::new(RwLock::new(None)),
        cloud_progress: Arc::new(RwLock::new(CloudBackupProgress::default())),
        grafana: Arc::new(GrafanaStore::load(grafana_dir)),
        feature_prefs: Arc::new(RwLock::new(initial_feature_prefs)),
        pair_limiter: Arc::new(tokio::sync::Mutex::new(
            device_auth::PairingRateLimiter::default(),
        )),
        verified_tokens: device_auth::VerifiedTokenCache::default(),
        weather_inflight: std::sync::Mutex::new(HashMap::new()),
        reconcile_lock: Arc::new(tokio::sync::Mutex::new(())),
    });

    let terrain_handle = if !cfg.disable_terrain && cfg.srtm_cache_dir.is_some() {
        let t_pool = pool.clone();
        let t_http = http.clone();
        let t_srtm = srtm.clone();
        let t_shut = shutdown_rx.clone();
        let t_notify = Arc::clone(&terrain_notify);
        let t_grafana = Arc::clone(&state.grafana);
        Some(tokio::spawn(run_terrain_worker(
            t_pool, t_http, t_srtm, t_shut, t_notify, t_grafana,
        )))
    } else {
        None
    };

    let backup_handle = if let Some(backup_dir) = cfg.backup_dir.clone()
        && cfg.backup_schedule_hours > 0
    {
        let b_state = Arc::clone(&state);
        let b_shut = shutdown_rx.clone();
        Some(tokio::spawn(run_backup_scheduler(
            b_state,
            backup_dir,
            db_cfg,
            cfg.backup_schedule_hours,
            b_shut,
        )))
    } else {
        None
    };

    let actor_handles = start_vehicle_supervisor(Arc::clone(&state), mqtt_cmd_rx).await;

    // Run retroactive geofence relation & TOU cost backfill asynchronously so HTTP/Unix socket binds immediately
    {
        let bg_state = Arc::clone(&state);
        tokio::spawn(async move {
            let mut changed = false;
            match tm_db::queries::sync_all_geofence_relations(&bg_state.pool).await {
                Ok(()) => changed = true,
                Err(e) => warn!(error = %e, "background geofence relation sync failed"),
            }
            match tm_db::tariffs::backfill_unpriced_geofence_costs_in_tz(
                &bg_state.pool,
                &bg_state.config.tz,
            )
            .await
            {
                Ok(n) if n > 0 => {
                    info!(recalculated = n, "backfilled unpriced Time-of-Use charge costs");
                    changed = true;
                }
                Ok(_) => {}
                Err(e) => warn!(error = %e, "background TOU cost backfill failed"),
            }
            if changed {
                bg_state.reload_geofences().await;
                bg_state.grafana.cache.clear().await;
            }
        });
    }

    let hk_state = Arc::clone(&state);
    let mut hk_shut = shutdown_rx.clone();
    let hk_handle = tokio::spawn(async move {
        let mut ticks: u64 = 0;
        let mut last_monthly_pushed_ym: Option<String> = None;
        let mut cached_tz_offset_mins: Option<(chrono::NaiveDate, i32)> = None;
        loop {
            tokio::select! {
                _ = hk_shut.changed() => {
                    if *hk_shut.borrow() {
                        break;
                    }
                }
                _ = tokio::time::sleep(Duration::from_secs(60)) => {
                    ticks = ticks.wrapping_add(1);
                    hk_state.grafana.evict_expired().await;
                    // Once every 24h (1440 min), prune expired pairing codes & >90d push dedup logs
                    if ticks % 1440 == 60 {
                        let _ = tm_db::extensions::prune_stale_ephemeral_rows(&hk_state.pool).await;
                    }
                    let prefs = hk_state.feature_prefs.read().await.clone();
                    if prefs.web_push_enabled && prefs.push_on_monthly_report {
                        use chrono::Datelike;
                        let utc_now = chrono::Utc::now().naive_utc();
                        // Guard PgPool scale-to-zero (`min_connections = 0`): outside the month-turn
                        // UTC window (days 28..=31 or 1..=2 covers UTC-12..UTC+14), do zero DB queries!
                        if !matches!(utc_now.day(), 1 | 2 | 28..=31) {
                            continue;
                        }
                        let tz_offset_mins = match cached_tz_offset_mins {
                            Some((d, off)) if d == utc_now.date() => off,
                            _ => {
                                let off = if let Some(fixed_secs) =
                                    tm_db::tariffs::try_fixed_tz_offset_secs(&hk_state.config.tz)
                                {
                                    fixed_secs / 60
                                } else {
                                    sqlx::query_scalar(
                                        "SELECT round(EXTRACT(EPOCH FROM ((NOW() AT TIME ZONE $1) - (NOW() AT TIME ZONE 'UTC'))) / 60.0)::int4",
                                    )
                                    .bind(hk_state.config.tz.trim())
                                    .fetch_optional(&hk_state.pool)
                                    .await
                                    .ok()
                                    .flatten()
                                    .unwrap_or(tm_db::tariffs::parse_tz_offset_secs(&hk_state.config.tz) / 60)
                                };
                                cached_tz_offset_mins = Some((utc_now.date(), off));
                                off
                            }
                        };
                        let now_local = utc_now + chrono::Duration::minutes(i64::from(tz_offset_mins));
                        let target_ym = if now_local.month() == 1 {
                            format!("{:04}-12", now_local.year() - 1)
                        } else {
                            format!("{:04}-{:02}", now_local.year(), now_local.month() - 1)
                        };
                        if now_local.day() == 1 && last_monthly_pushed_ym.as_deref() != Some(target_ym.as_str()) {
                            let (py, pm) = if now_local.month() == 1 {
                                (now_local.year() - 1, 12)
                            } else {
                                (now_local.year(), now_local.month() - 1)
                            };
                            let prev_ym = format!("{py:04}-{pm:02}");
                            let cars = tm_db::queries::list_cars_with_settings(&hk_state.pool)
                                .await
                                .unwrap_or_default();
                            for c in cars {
                                if !c.settings.enabled {
                                    continue;
                                }
                                let dedup = format!("monthly:{prev_ym}:{}", c.car.id);
                                if tm_db::extensions::claim_push_dedup(&hk_state.pool, &dedup)
                                    .await
                                    .unwrap_or(false)
                                    && let Ok(rep) = tm_db::analytics::get_monthly_report_ext(
                                        &hk_state.pool,
                                        c.car.id,
                                        &prev_ym,
                                        tz_offset_mins,
                                        prefs.repark_params(),
                                        prefs.places_custom_enabled,
                                    )
                                    .await
                                {
                                    let car_label = c.car.name.unwrap_or_else(|| format!("Car #{}", c.car.id));
                                    let payload = web_push::PushPayload {
                                        title: format!("{car_label} · {prev_ym} Report Ready"),
                                        body: format!(
                                            "{:.0} km · {} drives · {:.1} kWh added",
                                            rep.overview.distance_km,
                                            rep.overview.drive_count,
                                            rep.overview.energy_added_kwh
                                        ),
                                        url: "/#/dashboards/monthly-report".to_owned(),
                                        tag: format!("monthly-{prev_ym}-{}", c.car.id),
                                    };
                                    let _ = web_push::send_push_to_all(
                                        &hk_state,
                                        Some(c.car.id),
                                        &payload,
                                        false,
                                    )
                                    .await;
                                }
                            }
                            last_monthly_pushed_ym = Some(prev_ym);
                        }
                    }
                }
            }
        }
    });

    let router = web::build_router(Arc::clone(&state));
    let shutdown_tx_sig = shutdown_tx.clone();
    let shutdown_fut = async move {
        wait_for_shutdown_signal().await;
        info!("shutdown signal received; flushing position batches and draining connections");
        let _ = shutdown_tx_sig.send(true);
    };

    if let Some(sock_path) = cfg.http_unix_socket() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{FileTypeExt, PermissionsExt};

            if let Some(parent) = sock_path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            if let Ok(meta) = std::fs::symlink_metadata(sock_path) {
                if !meta.file_type().is_socket() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        format!(
                            "HTTP_UNIX_SOCKET path exists and is not a socket: {}",
                            sock_path.display()
                        ),
                    )
                    .into());
                }
                // Refuse to unlink an actively listening socket so a second daemon instance
                // cannot steal the socket and cause dual-polling vampire drain.
                if std::os::unix::net::UnixStream::connect(sock_path).is_ok() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::AddrInUse,
                        format!(
                            "another teslamate-rs instance is already listening on {}",
                            sock_path.display()
                        ),
                    )
                    .into());
                }
                std::fs::remove_file(sock_path)?;
            }
            unsafe extern "C" {
                fn umask(mask: u32) -> u32;
            }
            // Close TOCTOU window by creating the Unix socket directly with 0o600 (umask 0o177)
            let prev_umask = unsafe { umask(0o177) };
            let bind_res = tokio::net::UnixListener::bind(sock_path);
            unsafe {
                umask(prev_umask);
            }
            let listener = bind_res?;
            std::fs::set_permissions(sock_path, std::fs::Permissions::from_mode(0o600))?;
            info!(
                socket = %sock_path.display(),
                brotli_kb = format_args!("{:.1}", assets::TOTAL_BROTLI_BYTES as f64 / 1024.0),
                "teslamate-rs listening"
            );
            let serve_res = axum::serve(listener, router)
                .with_graceful_shutdown(shutdown_fut)
                .await;
            let _ = std::fs::remove_file(sock_path);
            serve_res?;
        }
        #[cfg(not(unix))]
        {
            let _ = (sock_path, router, shutdown_fut);
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "HTTP_UNIX_SOCKET is only supported on Unix platforms",
            )
            .into());
        }
    } else {
        let addr = cfg.http_socket_addr().map_err(std::io::Error::other)?;
        if cfg.auth_password.as_deref().unwrap_or("").is_empty() && !addr.ip().is_loopback() {
            warn!(
                %addr,
                "HTTP Basic Auth is disabled while listening on a non-loopback address; set AUTH_PASSWORD or keep behind a VPN/reverse proxy"
            );
        }
        let listener = tokio::net::TcpListener::bind(addr).await?;
        info!(
            %addr,
            brotli_kb = format_args!("{:.1}", assets::TOTAL_BROTLI_BYTES as f64 / 1024.0),
            "teslamate-rs listening"
        );
        axum::serve(listener, router)
            .with_graceful_shutdown(shutdown_fut)
            .await?;
    }

    // Ensure all dynamically spawned vehicle actors finish flushing PositionBatcher to PostgreSQL
    state.shutdown_all_actors().await;
    for h in actor_handles {
        if let Err(e) = h.await {
            error!(error = %e, "supervisor task join error during shutdown");
        }
    }
    if let Some(h) = mqtt_handle {
        let _ = h.await;
    }
    if let Some(h) = terrain_handle {
        let _ = h.await;
    }
    if let Some(h) = backup_handle {
        let _ = h.await;
    }
    let _ = hk_handle.await;
    analytics_pool.close().await;
    pool.close().await;
    info!("teslamate-rs stopped cleanly");
    Ok(())
}

async fn run_backup_scheduler(
    state: Arc<AppState>,
    backup_dir: std::path::PathBuf,
    db_cfg: tm_db::DbConfig,
    every_hours: u64,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let interval = Duration::from_secs(every_hours.max(1).saturating_mul(3600));
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = tokio::time::sleep(interval) => {}
        }
        if *shutdown_rx.borrow() {
            break;
        }
        if state
            .backup_running
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
            )
            .is_err()
        {
            continue;
        }

        let dir = backup_dir.clone();
        let db = db_cfg.clone();
        let pg_bin = state.config.pg_dump_bin.clone();
        let ret = state.config.backup_retention_count;
        let res = tokio::task::spawn_blocking(move || {
            backup::create_backup_blocking(&db, &dir, pg_bin.as_deref(), ret)
        })
        .await;

        match res {
            Ok(Ok(done)) => {
                info!(file = %done.filename, size_bytes = done.size_bytes, pruned = done.pruned_count, "scheduled database backup completed");
                *state.backup_message.write().await = Some(format!(
                    "Scheduled backup created: {} ({} B)",
                    done.filename, done.size_bytes
                ));
            }
            Ok(Err(e)) => {
                warn!(error = %e, "scheduled database backup failed");
                *state.backup_message.write().await = Some(format!("Scheduled backup failed: {e}"));
            }
            Err(e) => {
                warn!(error = %e, "scheduled database backup task panicked");
            }
        }
        state
            .backup_running
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

async fn run_terrain_worker(
    pool: sqlx::PgPool,
    http: reqwest::Client,
    srtm: SrtmReader,
    mut shutdown_rx: watch::Receiver<bool>,
    terrain_notify: Arc<tokio::sync::Notify>,
    grafana: Arc<GrafanaStore>,
) {
    tokio::select! {
        _ = shutdown_rx.changed() => {
            if *shutdown_rx.borrow() {
                return;
            }
        }
        _ = tokio::time::sleep(Duration::from_secs(5)) => {}
    }

    let mut consecutive_failures = 0u32;
    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        let outcome = run_terrain_pass(&pool, &http, &srtm, &shutdown_rx).await;
        if outcome.updated_any {
            grafana.cache.clear().await;
        }
        let sleep_secs = if outcome.had_failure {
            let secs = (3600u64 << consecutive_failures.min(5)).min(86_400);
            consecutive_failures = consecutive_failures.saturating_add(1);
            secs
        } else {
            consecutive_failures = 0;
            if outcome.updated_any { 3600 } else { 21_600 }
        };

        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = terrain_notify.notified() => {
                consecutive_failures = 0;
            }
            _ = tokio::time::sleep(Duration::from_secs(sleep_secs)) => {}
        }
    }
}

struct TerrainPassOutcome {
    updated_any: bool,
    had_failure: bool,
}

async fn run_terrain_pass(
    pool: &sqlx::PgPool,
    http: &reqwest::Client,
    srtm: &SrtmReader,
    shutdown_rx: &watch::Receiver<bool>,
) -> TerrainPassOutcome {
    let mut updated_any = false;
    let mut had_failure = false;
    let drives = match get_terrain_elevation_drives(pool, None).await {
        Ok(d) => d,
        Err(e) => {
            debug!(error = %e, "terrain backfill drive query failed");
            return TerrainPassOutcome {
                updated_any: false,
                had_failure: true,
            };
        }
    };

    for drive in drives {
        if *shutdown_rx.borrow() {
            break;
        }
        let positions = match get_positions_without_elevation(pool, drive.id).await {
            Ok(p) => p,
            Err(_) => continue,
        };
        if positions.is_empty() && !drive.queued {
            continue;
        }

        let mut elevations = Vec::with_capacity(positions.len());
        let mut hit_unavailable = false;
        let mut hit_transient_err = false;

        for pos in &positions {
            if *shutdown_rx.borrow() {
                return TerrainPassOutcome {
                    updated_any,
                    had_failure,
                };
            }
            match srtm
                .get_or_download_elevation(http, pos.latitude, pos.longitude)
                .await
            {
                Ok(Some(elev)) => elevations.push((pos.id, elev)),
                Ok(None) => {}
                Err(SrtmError::Unavailable) => {
                    hit_unavailable = true;
                    had_failure = true;
                    break;
                }
                Err(_) => {
                    hit_transient_err = true;
                    had_failure = true;
                }
            }
        }

        let status = if hit_transient_err {
            TerrainStatus::Failed
        } else if !hit_unavailable && drive.end_date.is_some() {
            TerrainStatus::Complete
        } else {
            TerrainStatus::Incomplete
        };

        if !elevations.is_empty()
            || drive.queued
            || (status == TerrainStatus::Failed && drive.end_date.is_some())
        {
            match add_terrain_elevation(pool, drive.id, &elevations, status, None).await {
                Ok(()) => {
                    if !elevations.is_empty() {
                        updated_any = true;
                        info!(
                            drive_id = drive.id,
                            points = elevations.len(),
                            ?status,
                            "backfilled drive terrain elevation"
                        );
                    }
                }
                Err(e) => {
                    debug!(drive_id = drive.id, error = %e, "failed to store terrain elevations");
                }
            }
        }

        if hit_unavailable {
            break;
        }
    }
    TerrainPassOutcome {
        updated_any,
        had_failure,
    }
}

async fn wait_for_shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
