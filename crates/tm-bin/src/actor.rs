use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use rust_decimal::prelude::FromPrimitive;
use sqlx::PgPool;
use tokio::sync::{RwLock, broadcast, mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{debug, error, info, warn};

use tm_core::{
    CarSettings, ChargeSnapshot, DriveSnapshot, Effect, InputEvent, StreamSnapshot,
    VehicleDataSnapshot, VehiclePhase, VehicleState, VehicleSummary, transition,
};
use tm_crypto_api::oauth::{jwt_expiry_unix, refresh_access_token};
use tm_crypto_api::owner_api::ApiVehicle;
use tm_crypto_api::streaming::run_stream_session;
use tm_crypto_api::{ApiError, OwnerApiClient, StreamEvent, TelemetrySource, Vault};
use tm_db::queries::{
    CarUpsert, cancel_update, complete_charging_process, finish_update, get_latest_position,
    get_latest_vehicle_snapshot, get_tokens, insert_charge, list_cars_with_settings,
    list_geofences, recalculate_efficiency, start_charging_process, start_drive, start_state,
    start_update, update_drive_addresses, upsert_car, upsert_tokens,
};
use tm_db::types::{CarWithSettings, GeofenceRow, NewCharge, StateStatus};
use tm_db::{CloseDriveOutcome, NewPosition, PositionBatcher, close_drive};
use tm_io::{MqttCommand, OsmGeocoder, SrtmReader, match_geofence};

use crate::cloud_backup::CloudBackupProgress;
use crate::config::AppConfig;
use crate::grafana_store::GrafanaStore;

#[derive(Clone, Debug)]
pub enum CarActorCmd {
    SuspendLogging,
    ResumeLogging,
    UpdateSettings(CarSettings),
}

pub struct AppState {
    pub config: AppConfig,
    pub pool: PgPool,
    pub vault: Option<Vault>,
    pub http: reqwest::Client,
    pub owner_api: OwnerApiClient,
    pub geocoder: Arc<OsmGeocoder>,
    pub srtm: SrtmReader,
    pub geofences: Arc<RwLock<Vec<GeofenceRow>>>,
    pub summaries: Arc<RwLock<HashMap<i16, VehicleSummary>>>,
    pub ws_tx: broadcast::Sender<String>,
    pub mqtt_tx: Option<mpsc::Sender<VehicleSummary>>,
    pub car_cmds: Arc<RwLock<HashMap<i16, mpsc::Sender<CarActorCmd>>>>,
    pub token_lock: tokio::sync::Mutex<()>,
    pub shutdown_tx: watch::Sender<bool>,
    pub import_running: Arc<AtomicBool>,
    pub import_message: Arc<RwLock<Option<String>>>,
    pub backup_running: Arc<AtomicBool>,
    pub backup_message: Arc<RwLock<Option<String>>>,
    pub cloud_progress: Arc<RwLock<CloudBackupProgress>>,
    pub grafana: Arc<GrafanaStore>,
}

impl AppState {
    pub async fn reload_geofences(&self) {
        if let Ok(list) = list_geofences(&self.pool).await {
            *self.geofences.write().await = list;
        }
    }

    pub async fn load_decrypted_tokens(&self) -> Option<(String, String)> {
        let vault = self.vault.as_ref()?;
        let row = get_tokens(&self.pool).await.ok()??;
        let access = row
            .access
            .as_deref()
            .and_then(|b| vault.decrypt(b).ok())
            .unwrap_or_default();
        let refresh = row
            .refresh
            .as_deref()
            .and_then(|b| vault.decrypt(b).ok())
            .unwrap_or_default();
        if refresh.is_empty() && access.is_empty() {
            None
        } else {
            Some((access, refresh))
        }
    }

    pub async fn get_valid_access_token(&self) -> Result<String, ApiError> {
        let _guard = self.token_lock.lock().await;
        let Some((access, refresh)) = self.load_decrypted_tokens().await else {
            return Err(ApiError::Unauthorized);
        };
        let now = Utc::now().timestamp();
        let needs_refresh = access.is_empty()
            || jwt_expiry_unix(&access).is_some_and(|exp| exp <= now + 120);
        if !needs_refresh {
            return Ok(access);
        }
        if refresh.is_empty() {
            return Err(ApiError::Unauthorized);
        }
        let vault = self
            .vault
            .as_ref()
            .ok_or_else(|| ApiError::Vault("ENCRYPTION_KEY missing".to_owned()))?;
        let pair = refresh_access_token(&self.http, &refresh, Some(&access)).await?;
        let enc_acc = vault.encrypt(&pair.access_token)?;
        let enc_ref = vault.encrypt(&pair.refresh_token)?;
        let _ = upsert_tokens(&self.pool, &enc_acc, &enc_ref).await;
        Ok(pair.access_token)
    }

    pub async fn sync_cars_from_api(&self) -> Vec<CarWithSettings> {
        if !self.config.disable_tesla_api
            && let Ok(token) = self.get_valid_access_token().await
            && let Ok(api_cars) = self.owner_api.list_vehicles(&token).await
        {
            for v in api_cars {
                let _ = upsert_car(
                    &self.pool,
                    &CarUpsert {
                        eid: v.id,
                        vid: v.vehicle_id,
                        vin: v.vin,
                        name: v.display_name,
                        model: v.vehicle_config.as_ref().and_then(|c| c.car_type.clone()),
                        trim_badging: v
                            .vehicle_config
                            .as_ref()
                            .and_then(|c| c.trim_badging.clone()),
                        marketing_name: None,
                        exterior_color: v
                            .vehicle_config
                            .as_ref()
                            .and_then(|c| c.exterior_color.clone()),
                        spoiler_type: v
                            .vehicle_config
                            .as_ref()
                            .and_then(|c| c.spoiler_type.clone()),
                        wheel_type: v
                            .vehicle_config
                            .as_ref()
                            .and_then(|c| c.wheel_type.clone()),
                    },
                )
                .await;
            }
        }
        list_cars_with_settings(&self.pool)
            .await
            .unwrap_or_default()
    }
}

pub async fn spawn_car_actors(
    state: Arc<AppState>,
    mut mqtt_cmd_rx: mpsc::Receiver<MqttCommand>,
) -> Vec<JoinHandle<()>> {
    let cars = state.sync_cars_from_api().await;
    let mut handles = Vec::new();

    for cws in cars {
        if !cws.settings.enabled {
            continue;
        }
        let (tx, rx) = mpsc::channel(32);
        state.car_cmds.write().await.insert(cws.car.id, tx);
        let st = Arc::clone(&state);
        handles.push(tokio::spawn(run_vehicle_actor(st, cws, rx)));
    }

    // Forward MQTT logging commands to target vehicle actor
    let cmd_map = Arc::clone(&state.car_cmds);
    let mut shutdown_rx = state.shutdown_tx.subscribe();
    handles.push(tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                maybe_cmd = mqtt_cmd_rx.recv() => {
                    let Some(cmd) = maybe_cmd else { break; };
                    let (car_id, actor_cmd) = match cmd {
                        MqttCommand::SuspendLogging { car_id } => (car_id, CarActorCmd::SuspendLogging),
                        MqttCommand::ResumeLogging { car_id } => (car_id, CarActorCmd::ResumeLogging),
                    };
                    if let Some(tx) = cmd_map.read().await.get(&car_id).cloned() {
                        let _ = tx.send(actor_cmd).await;
                    }
                }
            }
        }
    }));

    handles
}

async fn run_vehicle_actor(
    app: Arc<AppState>,
    cws: CarWithSettings,
    mut cmd_rx: mpsc::Receiver<CarActorCmd>,
) {
    let car = cws.car;
    let mut settings = CarSettings {
        suspend_min: cws.settings.suspend_min,
        suspend_after_idle_min: cws.settings.suspend_after_idle_min,
        req_not_unlocked: cws.settings.req_not_unlocked,
        free_supercharging: cws.settings.free_supercharging,
        use_streaming_api: cws.settings.use_streaming_api,
        lfp_battery: cws.settings.lfp_battery,
    };

    let epoch = Instant::now();
    let now_ms = || epoch.elapsed().as_millis() as u64;

    let mut machine_state = VehicleState::new(now_ms());
    let mut summary = VehicleSummary {
        car_id: car.id,
        vin: car.vin.clone(),
        display_name: car.name.clone(),
        state: "online".to_owned(),
        since_unix_ms: Utc::now().timestamp_millis(),
        healthy: true,
        model: car.model.clone(),
        trim_badging: car.trim_badging.clone(),
        exterior_color: car.exterior_color.clone(),
        wheel_type: car.wheel_type.clone(),
        spoiler_type: car.spoiler_type.clone(),
        ..Default::default()
    };

    let mut batcher = PositionBatcher::new(app.pool.clone());
    let mut last_data: Option<VehicleDataSnapshot> = None;
    let (stream_tx, mut stream_rx) = mpsc::channel::<StreamEvent>(64);
    let mut stream_task: Option<JoinHandle<()>> = None;
    let mut shutdown_rx = app.shutdown_tx.subscribe();

    let mut next_fetch_at = if app.config.disable_tesla_api {
        tokio::time::Instant::now() + Duration::from_secs(86_400 * 365)
    } else {
        tokio::time::Instant::now()
    };
    let mut store_pos_interval = tokio::time::interval(Duration::from_secs(300));
    store_pos_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut batch_tick = tokio::time::interval(Duration::from_secs(1));
    batch_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    // Hydrate summary from indexed DB snapshot so sleeping vehicles display immediately on boot
    let mut hydrated_state: Option<String> = None;
    let mut hydrated_since_ms: Option<i64> = None;
    if let Ok(Some(snap)) = get_latest_vehicle_snapshot(&app.pool, car.id).await {
        summary.latitude = snap.latitude;
        summary.longitude = snap.longitude;
        summary.battery_level = snap.battery_level;
        summary.usable_battery_level = snap.usable_battery_level;
        summary.ideal_battery_range_km = snap.ideal_battery_range_km;
        summary.rated_battery_range_km = snap.rated_battery_range_km;
        summary.est_battery_range_km = snap.est_battery_range_km;
        summary.odometer = snap.odometer;
        summary.outside_temp = snap.outside_temp;
        summary.inside_temp = snap.inside_temp;
        summary.speed = snap.speed;
        summary.power = snap.power;
        summary.elevation = snap.elevation;
        summary.tpms_pressure_fl = snap.tpms_pressure_fl;
        summary.tpms_pressure_fr = snap.tpms_pressure_fr;
        summary.tpms_pressure_rl = snap.tpms_pressure_rl;
        summary.tpms_pressure_rr = snap.tpms_pressure_rr;
        summary.version = snap
            .sw_version
            .as_deref()
            .and_then(|v| v.split(' ').next())
            .map(ToOwned::to_owned);
        if let (Some(lat), Some(lon)) = (snap.latitude, snap.longitude) {
            let gfs = app.geofences.read().await;
            summary.geofence = match_geofence(&gfs, lat, lon).map(|g| g.name.clone());
        }
        if let Some(ref st) = snap.state {
            summary.state = st.clone();
            hydrated_state = Some(st.clone());
        }
        let since = snap
            .state_since
            .map(|d| d.and_utc().timestamp_millis())
            .unwrap_or_else(|| snap.date.and_utc().timestamp_millis());
        summary.since_unix_ms = since;
        hydrated_since_ms = Some(since);
    }

    // Publish initial summary (and MQTT initial retained snapshot if online)
    app.summaries
        .write()
        .await
        .insert(car.id, summary.clone());
    if let Some(ref tx) = app.mqtt_tx {
        let _ = tx.try_send(summary.clone());
    }

    loop {
        let mut pending_events: Vec<InputEvent> = Vec::new();

        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    info!(car_id = car.id, pending = batcher.pending_len(), "flushing buffered positions before shutdown");
                    if let Err(e) = batcher.flush().await {
                        error!(car_id = car.id, error = %e, "shutdown position flush error");
                    }
                    if let Some(h) = stream_task.take() {
                        h.abort();
                    }
                    break;
                }
            }
            _ = tokio::time::sleep_until(next_fetch_at) => {
                pending_events.push(InputEvent::FetchTick);
                // Guard against tight spin if transition doesn't reschedule
                next_fetch_at = tokio::time::Instant::now() + Duration::from_secs(15);
            }
            _ = store_pos_interval.tick() => {
                pending_events.push(InputEvent::StorePositionTick);
            }
            _ = batch_tick.tick() => {
                if batcher.should_flush(Instant::now())
                    && let Err(e) = batcher.flush().await
                {
                    warn!(car_id = car.id, error = %e, "periodic position batch flush failed");
                }
            }
            Some(ev) = stream_rx.recv() => {
                match ev {
                    StreamEvent::Frame(f) => {
                        let snap = StreamSnapshot {
                            timestamp_ms: f.timestamp_ms,
                            speed_kmh: f.speed_mph.map(|m| (m * 1.60934).round() as i16),
                            odometer_km: f.odometer_mi.map(|m| m * 1.60934),
                            soc: f.soc,
                            elevation_m: f.elevation_m,
                            heading: f.heading.or(f.est_heading),
                            latitude: f.est_lat,
                            longitude: f.est_lng,
                            power_kw: f.power_kw,
                            shift_state: f.shift_state.clone(),
                            rated_range_km: f.range_mi.map(|m| m * 1.60934),
                            est_range_km: f.est_range_mi.map(|m| m * 1.60934),
                        };
                        summary.latitude = snap.latitude.or(summary.latitude);
                        summary.longitude = snap.longitude.or(summary.longitude);
                        summary.speed = snap.speed_kmh.or(summary.speed);
                        summary.power = snap.power_kw.or(summary.power);
                        summary.battery_level = snap.soc.or(summary.battery_level);
                        summary.elevation = snap.elevation_m.or(summary.elevation);
                        summary.odometer = snap.odometer_km.or(summary.odometer);
                        if let Some(ref mut d) = last_data {
                            d.drive.latitude = snap.latitude.or(d.drive.latitude);
                            d.drive.longitude = snap.longitude.or(d.drive.longitude);
                            d.drive.speed_kmh = snap.speed_kmh.or(d.drive.speed_kmh);
                            d.drive.power_kw = snap.power_kw.or(d.drive.power_kw);
                            d.drive.timestamp_ms = Some(snap.timestamp_ms);
                            d.odometer_km = snap.odometer_km.or(d.odometer_km);
                            d.charge.battery_level = snap.soc.or(d.charge.battery_level);
                        }
                        pending_events.push(InputEvent::StreamFrame(snap));
                    }
                    StreamEvent::Inactive => {
                        stream_task = None;
                        pending_events.push(InputEvent::StreamInactive);
                    }
                    StreamEvent::Error(err) => {
                        debug!(car_id = car.id, %err, "stream frame error");
                    }
                }
            }
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    CarActorCmd::SuspendLogging => pending_events.push(InputEvent::SuspendLogging),
                    CarActorCmd::ResumeLogging => pending_events.push(InputEvent::ResumeLogging),
                    CarActorCmd::UpdateSettings(s) => settings = s,
                }
            }
        }

        // Process event queue (including immediate internal follow-up events)
        let mut idx = 0;
        while idx < pending_events.len() {
            let ev = pending_events[idx].clone();
            idx += 1;

            let prev_phase = machine_state.phase;
            let (next_state, effects) = transition(machine_state, ev, now_ms(), &settings);
            machine_state = next_state;
            if machine_state.phase != VehiclePhase::Start {
                let target_ms = if prev_phase == VehiclePhase::Start
                    && hydrated_state.as_deref() == Some(phase_name(machine_state.phase))
                {
                    hydrated_since_ms.unwrap_or_else(|| Utc::now().timestamp_millis())
                } else {
                    hydrated_state = None;
                    Utc::now().timestamp_millis()
                };
                if prev_phase != machine_state.phase || hydrated_state.is_none() {
                    summary.apply_state(&machine_state, target_ms);
                }
            }

            for eff in effects {
                match eff {
                    Effect::ScheduleFetch { after_ms } => {
                        next_fetch_at =
                            tokio::time::Instant::now() + Duration::from_millis(after_ms);
                    }
                    Effect::PollVehicleSummary => {
                        // Safety: NEVER calls vehicle_data!
                        match app.get_valid_access_token().await {
                            Ok(tok) => match app.owner_api.get_vehicle(&tok, car.eid).await {
                                Ok(v) => {
                                    if let Some(ref name) = v.display_name {
                                        summary.display_name = Some(name.clone());
                                    }
                                    pending_events.push(InputEvent::VehicleSummary {
                                        api_state: v.state,
                                        display_name: v.display_name,
                                    });
                                }
                                Err(e) => {
                                    pending_events.push(map_api_err(e));
                                }
                            },
                            Err(_) => {
                                next_fetch_at =
                                    tokio::time::Instant::now() + Duration::from_secs(60);
                            }
                        }
                    }
                    Effect::FetchVehicleData => {
                        match app.get_valid_access_token().await {
                            Ok(tok) => match app.owner_api.get_vehicle_data(&tok, car.eid).await {
                                Ok(v) => {
                                    if v.state != "online" {
                                        pending_events.push(InputEvent::VehicleSummary {
                                            api_state: v.state,
                                            display_name: v.display_name,
                                        });
                                    } else {
                                        let snap = api_vehicle_to_snapshot(&v);
                                        summary.apply_vehicle_data(&snap);
                                        if let (Some(lat), Some(lon)) =
                                            (summary.latitude, summary.longitude)
                                        {
                                            let gfs = app.geofences.read().await;
                                            summary.geofence =
                                                match_geofence(&gfs, lat, lon).map(|g| g.name.clone());
                                            summary.elevation = app.srtm.elevation(lat, lon);
                                        }
                                        last_data = Some(snap.clone());
                                        pending_events.push(InputEvent::VehicleData(Box::new(snap)));
                                    }
                                }
                                Err(ApiError::VehicleUnavailable) => {
                                    match app.owner_api.get_vehicle(&tok, car.eid).await {
                                        Ok(v) => pending_events.push(InputEvent::VehicleSummary {
                                            api_state: v.state,
                                            display_name: v.display_name,
                                        }),
                                        Err(e) => pending_events.push(map_api_err(e)),
                                    }
                                }
                                Err(e) => {
                                    pending_events.push(map_api_err(e));
                                }
                            },
                            Err(_) => {
                                next_fetch_at =
                                    tokio::time::Instant::now() + Duration::from_secs(60);
                            }
                        }
                    }
                    Effect::ConnectStream => {
                        if stream_task.is_none()
                            && let Ok(tok) = app.get_valid_access_token().await
                        {
                            let tag = if app.config.tesla_wss_use_vin {
                                car.vin.clone()
                            } else {
                                car.vid.to_string()
                            };
                            let tx_clone = stream_tx.clone();
                            stream_task = Some(tokio::spawn(async move {
                                let _ = run_stream_session(
                                    "wss://streaming.tesla.com/streaming/",
                                    tok,
                                    tag,
                                    tx_clone,
                                )
                                .await;
                            }));
                        }
                    }
                    Effect::DisconnectStream => {
                        if let Some(h) = stream_task.take() {
                            h.abort();
                        }
                    }
                    Effect::RecordDbState { status, ts_ms } => {
                        let db_st = match status {
                            tm_core::types::DbStateKind::Online => StateStatus::Online,
                            tm_core::types::DbStateKind::Asleep => StateStatus::Asleep,
                            tm_core::types::DbStateKind::Offline => StateStatus::Offline,
                        };
                        let dt = ts_ms_to_naive(ts_ms);
                        let _ = start_state(&app.pool, car.id, db_st, dt).await;
                    }
                    Effect::StartDrive { ts_ms } => {
                        let dt = ts_ms_to_naive(ts_ms);
                        if let Ok(did) = start_drive(&app.pool, car.id, dt).await {
                            machine_state.active_drive_id = Some(did);
                            if let Some(pos) = build_position(car.id, Some(did), &last_data, &app.srtm) {
                                let _ = batcher.enqueue(pos).await;
                            }
                        }
                    }
                    Effect::RecordPosition { drive_id } => {
                        if let Some(pos) = build_position(car.id, drive_id, &last_data, &app.srtm) {
                            let _ = batcher.enqueue(pos).await;
                        }
                    }
                    Effect::FlushPositions => {
                        let _ = batcher.flush().await;
                    }
                    Effect::CloseDrive { drive_id } => {
                        let _ = batcher.flush().await;
                        if let Ok(CloseDriveOutcome::Closed(d)) = close_drive(&app.pool, drive_id).await
                            && let (Some(sp), Some(ep)) = (d.start_position_id, d.end_position_id)
                        {
                            let pool = app.pool.clone();
                            let geo = Arc::clone(&app.geocoder);
                            tokio::spawn(async move {
                                let start_addr = lookup_pos_addr(&pool, &geo, sp).await;
                                let end_addr = lookup_pos_addr(&pool, &geo, ep).await;
                                let _ = update_drive_addresses(&pool, drive_id, start_addr, end_addr).await;
                            });
                        }
                    }
                    Effect::StartCharging { ts_ms } => {
                        let _ = batcher.flush().await;
                        if let Some(pos) = build_position(car.id, None, &last_data, &app.srtm)
                            && let Ok(pos_id) = batcher.insert_immediate(pos.clone()).await
                        {
                            let lat_f = pos.latitude.to_string().parse::<f64>().unwrap_or(0.0);
                            let lon_f = pos.longitude.to_string().parse::<f64>().unwrap_or(0.0);
                            let gf_id = {
                                let gfs = app.geofences.read().await;
                                match_geofence(&gfs, lat_f, lon_f).map(|g| g.id)
                            };
                            let addr_id = app
                                .geocoder
                                .find_or_lookup_address(&app.pool, pos.latitude, pos.longitude, "en")
                                .await;
                            let dt = ts_ms_to_naive(ts_ms);
                            if let Ok(cp) = start_charging_process(&app.pool, car.id, pos_id, dt, addr_id, gf_id).await {
                                machine_state.active_charging_id = Some(cp.id);
                                if let Some(ref d) = last_data
                                    && let Some(nc) = build_charge(d)
                                {
                                    let _ = insert_charge(&app.pool, cp.id, &nc).await;
                                }
                            }
                        }
                    }
                    Effect::RecordCharge { charging_id } => {
                        if let Some(ref d) = last_data
                            && let Some(nc) = build_charge(d)
                        {
                            let _ = insert_charge(&app.pool, charging_id, &nc).await;
                        }
                    }
                    Effect::CompleteCharging { charging_id } => {
                        if let Some(ref d) = last_data
                            && let Some(nc) = build_charge(d)
                        {
                            let _ = insert_charge(&app.pool, charging_id, &nc).await;
                        }
                        if complete_charging_process(&app.pool, charging_id).await.is_ok() {
                            let _ = recalculate_efficiency(&app.pool, car.id).await;
                        }
                    }
                    Effect::RecordOfflineCharge {
                        start_snapshot,
                        end_snapshot,
                    } => {
                        let _ = batcher.flush().await;
                        let pos_id_opt = if let Some(pos) =
                            build_position(car.id, None, &Some(*start_snapshot.clone()), &app.srtm)
                        {
                            batcher.insert_immediate(pos).await.ok()
                        } else {
                            None
                        };
                        let resolved_pos = if let Some(pid) = pos_id_opt {
                            Some((
                                pid,
                                start_snapshot.drive.latitude,
                                start_snapshot.drive.longitude,
                                ts_ms_to_naive(start_snapshot.timestamp_ms),
                            ))
                        } else if let Ok(Some(lp)) = get_latest_position(&app.pool, car.id).await {
                            let lat_f = lp.latitude.to_string().parse::<f64>().ok();
                            let lon_f = lp.longitude.to_string().parse::<f64>().ok();
                            let pos_dt = lp.date;
                            if let Some(pos) = build_position_at(
                                car.id,
                                None,
                                lat_f,
                                lon_f,
                                pos_dt,
                                &start_snapshot,
                                &app.srtm,
                            ) {
                                batcher
                                    .insert_immediate(pos)
                                    .await
                                    .ok()
                                    .map(|pid| (pid, lat_f, lon_f, pos_dt))
                            } else {
                                None
                            }
                        } else {
                            None
                        };

                        if let Some((pos_id, lat_opt, lon_opt, pos_dt)) = resolved_pos {
                            let gf_id = match (lat_opt, lon_opt) {
                                (Some(lat), Some(lon)) => {
                                    let gfs = app.geofences.read().await;
                                    match_geofence(&gfs, lat, lon).map(|g| g.id)
                                }
                                _ => None,
                            };
                            let addr_id = match (
                                to_dec(lat_opt, 6),
                                to_dec(lon_opt, 6),
                            ) {
                                (Some(lat_d), Some(lon_d)) => {
                                    app.geocoder
                                        .find_or_lookup_address(&app.pool, lat_d, lon_d, "en")
                                        .await
                                }
                                _ => None,
                            };
                            if let Ok(cp) = start_charging_process(
                                &app.pool,
                                car.id,
                                pos_id,
                                pos_dt,
                                addr_id,
                                gf_id,
                            )
                            .await
                            {
                                if let Some(mut first_nc) = build_charge(&start_snapshot) {
                                    if first_nc.date < pos_dt {
                                        first_nc.date = pos_dt;
                                    }
                                    let _ = insert_charge(&app.pool, cp.id, &first_nc).await;
                                }
                                if let Some(mut end_nc) = build_charge(&end_snapshot) {
                                    if end_nc.date < pos_dt {
                                        end_nc.date = pos_dt;
                                    }
                                    let _ = insert_charge(&app.pool, cp.id, &end_nc).await;
                                }
                                if let Ok(done) = complete_charging_process(&app.pool, cp.id).await {
                                    info!(
                                        car_id = car.id,
                                        added_kwh = ?done.charge_energy_added,
                                        "recorded inferred offline charging process"
                                    );
                                    let _ = recalculate_efficiency(&app.pool, car.id).await;
                                }
                            }
                        }
                    }
                    Effect::StartUpdate { ts_ms } => {
                        if let Ok(u) = start_update(&app.pool, car.id, ts_ms_to_naive(ts_ms)).await {
                            machine_state.active_update_id = Some(u.id);
                        }
                    }
                    Effect::FinishUpdate {
                        update_id,
                        version,
                        ts_ms,
                    } => {
                        let ver = version.unwrap_or_default();
                        let _ = finish_update(&app.pool, update_id, &ver, ts_ms_to_naive(ts_ms)).await;
                    }
                    Effect::CancelUpdate { update_id } => {
                        let _ = cancel_update(&app.pool, update_id).await;
                    }
                    Effect::BroadcastSummary => {
                        app.summaries
                            .write()
                            .await
                            .insert(car.id, summary.clone());
                        if let Ok(json) = serde_json::to_string(&summary) {
                            let _ = app.ws_tx.send(json);
                        }
                        if let Some(ref tx) = app.mqtt_tx {
                            let _ = tx.try_send(summary.clone());
                        }
                    }
                }
            }
        }

        // Prevent unbounded sleep if vehicle was just put into a transient fetch
        if machine_state.phase == VehiclePhase::Start && pending_events.is_empty() {
            // normal wait
        }
    }
}

fn map_api_err(err: ApiError) -> InputEvent {
    match err {
        ApiError::TooManyRequests(sec) => InputEvent::ApiError {
            retry_after_sec: Some(sec),
            in_service: false,
            unauthorized: false,
        },
        ApiError::VehicleInService => InputEvent::ApiError {
            retry_after_sec: None,
            in_service: true,
            unauthorized: false,
        },
        ApiError::Unauthorized => InputEvent::ApiError {
            retry_after_sec: None,
            in_service: false,
            unauthorized: true,
        },
        _ => InputEvent::ApiError {
            retry_after_sec: None,
            in_service: false,
            unauthorized: false,
        },
    }
}

async fn lookup_pos_addr(pool: &PgPool, geo: &OsmGeocoder, pos_id: i32) -> Option<i32> {
    let coords: Option<(Decimal, Decimal)> =
        sqlx::query_as("SELECT latitude, longitude FROM public.positions WHERE id = $1")
            .bind(pos_id)
            .fetch_optional(pool)
            .await
            .ok()?;
    let (lat, lon) = coords?;
    geo.find_or_lookup_address(pool, lat, lon, "en").await
}

fn ts_ms_to_naive(ts_ms: Option<i64>) -> NaiveDateTime {
    ts_ms
        .and_then(DateTime::from_timestamp_millis)
        .unwrap_or_else(Utc::now)
        .naive_utc()
}

fn to_dec(val: Option<f64>, scale: u32) -> Option<Decimal> {
    val.and_then(|v| {
        if !v.is_finite() {
            return None;
        }
        let s = format!("{v:.*}", scale as usize);
        Decimal::from_str(&s).ok().or_else(|| Decimal::from_f64(v))
    })
}

fn phase_name(phase: VehiclePhase) -> &'static str {
    match phase {
        VehiclePhase::Start | VehiclePhase::Online => "online",
        VehiclePhase::Driving => "driving",
        VehiclePhase::Charging => "charging",
        VehiclePhase::Updating => "updating",
        VehiclePhase::Suspended => "suspended",
        VehiclePhase::Asleep => "asleep",
        VehiclePhase::Offline => "offline",
    }
}

fn build_position_at(
    car_id: i16,
    drive_id: Option<i32>,
    lat: Option<f64>,
    lon: Option<f64>,
    date: NaiveDateTime,
    d: &VehicleDataSnapshot,
    srtm: &SrtmReader,
) -> Option<NewPosition> {
    let lat = lat?;
    let lon = lon?;
    Some(NewPosition {
        date,
        latitude: to_dec(Some(lat), 6)?,
        longitude: to_dec(Some(lon), 6)?,
        speed: d.drive.speed_kmh,
        power: d.drive.power_kw,
        odometer: d.odometer_km,
        ideal_battery_range_km: to_dec(d.charge.ideal_battery_range_km, 2),
        battery_level: d.charge.battery_level,
        outside_temp: to_dec(d.outside_temp, 1),
        elevation: srtm.elevation(lat, lon),
        fan_status: d.fan_status,
        driver_temp_setting: to_dec(d.driver_temp_setting, 1),
        passenger_temp_setting: to_dec(d.passenger_temp_setting, 1),
        is_climate_on: d.is_climate_on,
        is_rear_defroster_on: d.is_rear_defroster_on,
        is_front_defroster_on: d.is_front_defroster_on,
        car_id,
        drive_id,
        inside_temp: to_dec(d.inside_temp, 1),
        battery_heater: d.battery_heater,
        battery_heater_on: d.charge.battery_heater_on,
        battery_heater_no_power: d.battery_heater_no_power,
        est_battery_range_km: to_dec(d.charge.est_battery_range_km, 2),
        rated_battery_range_km: to_dec(d.charge.rated_battery_range_km, 2),
        usable_battery_level: d.charge.usable_battery_level,
        tpms_pressure_fl: to_dec(d.tpms_pressure_fl, 1),
        tpms_pressure_fr: to_dec(d.tpms_pressure_fr, 1),
        tpms_pressure_rl: to_dec(d.tpms_pressure_rl, 1),
        tpms_pressure_rr: to_dec(d.tpms_pressure_rr, 1),
    })
}

fn build_position(
    car_id: i16,
    drive_id: Option<i32>,
    snap_opt: &Option<VehicleDataSnapshot>,
    srtm: &SrtmReader,
) -> Option<NewPosition> {
    let d = snap_opt.as_ref()?;
    let date = ts_ms_to_naive(d.drive.timestamp_ms.or(d.timestamp_ms));
    build_position_at(car_id, drive_id, d.drive.latitude, d.drive.longitude, date, d, srtm)
}

fn build_charge(d: &VehicleDataSnapshot) -> Option<NewCharge> {
    let added = to_dec(d.charge.charge_energy_added.or(Some(0.0)), 2)?;
    let ideal = to_dec(d.charge.ideal_battery_range_km.or(Some(0.0)), 2)?;
    Some(NewCharge {
        date: ts_ms_to_naive(d.timestamp_ms),
        battery_heater_on: d.charge.battery_heater_on,
        battery_level: d.charge.battery_level,
        usable_battery_level: d.charge.usable_battery_level,
        charge_energy_added: added,
        charger_actual_current: d.charge.charger_actual_current,
        charger_phases: d.charge.charger_phases,
        charger_pilot_current: d.charge.charger_pilot_current,
        charger_power: d.charge.charger_power.unwrap_or(0),
        charger_voltage: d.charge.charger_voltage,
        fast_charger_present: d.charge.fast_charger_present,
        conn_charge_cable: d.charge.conn_charge_cable.clone(),
        fast_charger_brand: d.charge.fast_charger_brand.clone(),
        fast_charger_type: d.charge.fast_charger_type.clone(),
        ideal_battery_range_km: ideal,
        rated_battery_range_km: to_dec(d.charge.rated_battery_range_km, 2),
        not_enough_power_to_heat: d.charge.not_enough_power_to_heat,
        outside_temp: to_dec(d.outside_temp, 1),
        battery_heater: d.battery_heater,
        battery_heater_no_power: d.battery_heater_no_power,
    })
}

fn api_vehicle_to_snapshot(v: &ApiVehicle) -> VehicleDataSnapshot {
    let ds = v.drive_state.as_ref();
    let cs = v.charge_state.as_ref();
    let cl = v.climate_state.as_ref();
    let vs = v.vehicle_state.as_ref();

    let doors_open = vs.is_some_and(|s| {
        s.df.unwrap_or(0) > 0
            || s.dr.unwrap_or(0) > 0
            || s.pf.unwrap_or(0) > 0
            || s.pr.unwrap_or(0) > 0
    });
    let windows_open = vs.is_some_and(|s| {
        s.fd_window.unwrap_or(0) > 0
            || s.rd_window.unwrap_or(0) > 0
            || s.fp_window.unwrap_or(0) > 0
            || s.rp_window.unwrap_or(0) > 0
    });

    VehicleDataSnapshot {
        display_name: v.display_name.clone(),
        timestamp_ms: ds.and_then(|d| d.timestamp).or_else(|| vs.and_then(|s| s.timestamp)),
        odometer_km: vs.and_then(|s| s.odometer).map(|m| m * 1.60934),
        outside_temp: cl.and_then(|c| c.outside_temp),
        inside_temp: cl.and_then(|c| c.inside_temp),
        is_climate_on: cl.and_then(|c| c.is_climate_on),
        is_preconditioning: cl.and_then(|c| c.is_preconditioning),
        is_rear_defroster_on: cl.and_then(|c| c.is_rear_defroster_on),
        is_front_defroster_on: cl.and_then(|c| c.is_front_defroster_on),
        fan_status: cl.and_then(|c| c.fan_status),
        driver_temp_setting: cl.and_then(|c| c.driver_temp_setting),
        passenger_temp_setting: cl.and_then(|c| c.passenger_temp_setting),
        battery_heater: cl.and_then(|c| c.battery_heater),
        battery_heater_no_power: cl.and_then(|c| c.battery_heater_no_power),
        climate_keeper_mode: cl.and_then(|c| c.climate_keeper_mode.clone()),
        locked: vs.and_then(|s| s.locked),
        sentry_mode: vs.and_then(|s| s.sentry_mode),
        is_user_present: vs.and_then(|s| s.is_user_present),
        doors_open,
        trunk_open: vs.is_some_and(|s| s.rt.unwrap_or(0) > 0),
        frunk_open: vs.is_some_and(|s| s.ft.unwrap_or(0) > 0),
        windows_open,
        driver_front_door_open: vs.and_then(|s| s.df.map(|x| x > 0)),
        driver_rear_door_open: vs.and_then(|s| s.dr.map(|x| x > 0)),
        passenger_front_door_open: vs.and_then(|s| s.pf.map(|x| x > 0)),
        passenger_rear_door_open: vs.and_then(|s| s.pr.map(|x| x > 0)),
        driver_front_window_open: vs.and_then(|s| s.fd_window.map(|x| x > 0)),
        driver_rear_window_open: vs.and_then(|s| s.rd_window.map(|x| x > 0)),
        passenger_front_window_open: vs.and_then(|s| s.fp_window.map(|x| x > 0)),
        passenger_rear_window_open: vs.and_then(|s| s.rp_window.map(|x| x > 0)),
        service_mode: vs.and_then(|s| s.service_mode),
        center_display_state: vs.and_then(|s| s.center_display_state),
        car_version: vs.and_then(|s| s.car_version.clone()),
        update_status: vs.and_then(|s| s.software_update.as_ref().and_then(|u| u.status.clone())),
        update_version: vs.and_then(|s| s.software_update.as_ref().and_then(|u| u.version.clone())),
        download_perc: vs.and_then(|s| s.software_update.as_ref().and_then(|u| u.download_perc)),
        install_perc: vs.and_then(|s| s.software_update.as_ref().and_then(|u| u.install_perc)),
        tpms_pressure_fl: vs.and_then(|s| s.tpms_pressure_fl),
        tpms_pressure_fr: vs.and_then(|s| s.tpms_pressure_fr),
        tpms_pressure_rl: vs.and_then(|s| s.tpms_pressure_rl),
        tpms_pressure_rr: vs.and_then(|s| s.tpms_pressure_rr),
        tpms_soft_warning_fl: vs.and_then(|s| s.tpms_soft_warning_fl),
        tpms_soft_warning_fr: vs.and_then(|s| s.tpms_soft_warning_fr),
        tpms_soft_warning_rl: vs.and_then(|s| s.tpms_soft_warning_rl),
        tpms_soft_warning_rr: vs.and_then(|s| s.tpms_soft_warning_rr),
        drive: DriveSnapshot {
            timestamp_ms: ds.and_then(|d| d.timestamp),
            latitude: ds.and_then(|d| d.latitude),
            longitude: ds.and_then(|d| d.longitude),
            speed_kmh: ds.and_then(|d| d.speed).map(|m| (m * 1.60934).round() as i16),
            power_kw: ds.and_then(|d| d.power).map(|p| p.round() as i16),
            heading: ds.and_then(|d| d.heading),
            shift_state: ds.and_then(|d| d.shift_state.clone()),
            active_route_destination: ds.and_then(|d| d.active_route_destination.clone()),
            active_route_latitude: ds.and_then(|d| d.active_route_latitude),
            active_route_longitude: ds.and_then(|d| d.active_route_longitude),
            active_route_energy_at_arrival: ds.and_then(|d| d.active_route_energy_at_arrival),
            active_route_miles_to_arrival: ds.and_then(|d| d.active_route_miles_to_arrival),
            active_route_minutes_to_arrival: ds.and_then(|d| d.active_route_minutes_to_arrival),
            active_route_traffic_minutes_delay: ds.and_then(|d| d.active_route_traffic_minutes_delay),
        },
        charge: ChargeSnapshot {
            charging_state: cs.and_then(|c| c.charging_state.clone()),
            battery_level: cs.and_then(|c| c.battery_level),
            usable_battery_level: cs.and_then(|c| c.usable_battery_level),
            ideal_battery_range_km: cs.and_then(|c| c.ideal_battery_range).map(|m| m * 1.60934),
            est_battery_range_km: cs.and_then(|c| c.est_battery_range).map(|m| m * 1.60934),
            rated_battery_range_km: cs.and_then(|c| c.battery_range).map(|m| m * 1.60934),
            charge_energy_added: cs.and_then(|c| c.charge_energy_added),
            charger_power: cs.and_then(|c| c.charger_power).map(|p| p.round() as i16),
            charger_actual_current: cs.and_then(|c| c.charger_actual_current),
            charger_phases: cs.and_then(|c| c.charger_phases),
            charger_pilot_current: cs.and_then(|c| c.charger_pilot_current),
            charger_voltage: cs.and_then(|c| c.charger_voltage),
            fast_charger_present: cs.and_then(|c| c.fast_charger_present),
            conn_charge_cable: cs.and_then(|c| c.conn_charge_cable.clone()),
            fast_charger_brand: cs.and_then(|c| c.fast_charger_brand.clone()),
            fast_charger_type: cs.and_then(|c| c.fast_charger_type.clone()),
            not_enough_power_to_heat: cs.and_then(|c| c.not_enough_power_to_heat),
            battery_heater_on: cs.and_then(|c| c.battery_heater_on),
            charge_port_door_open: cs.and_then(|c| c.charge_port_door_open),
            charge_limit_soc: cs.and_then(|c| c.charge_limit_soc),
            charge_current_request: cs.and_then(|c| c.charge_current_request),
            charge_current_request_max: cs.and_then(|c| c.charge_current_request_max),
            scheduled_charging_start_time: cs.and_then(|c| c.scheduled_charging_start_time),
            time_to_full_charge: cs.and_then(|c| c.time_to_full_charge),
        },
    }
}
