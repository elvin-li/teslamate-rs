use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rumqttc::{AsyncClient, Event, Incoming, MqttOptions, Outgoing, QoS, Transport};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use serde::Serialize;
use tm_core::VehicleSummary;
use tokio::sync::{RwLock, mpsc};
use tracing::{debug, info, warn};

use crate::home_assistant::{build_device_discovery_message, legacy_discovery_topics};

const OFFLINE_BUFFER_SIZE: usize = 1024;

#[derive(Clone, Debug, Serialize)]
pub struct MqttStatusSnapshot {
    pub enabled: bool,
    pub connected: bool,
    pub host: String,
    pub port: u16,
    pub discovery_enabled: bool,
    pub last_publish_unix: Option<i64>,
    pub last_error: Option<String>,
}

pub struct MqttStatus {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub discovery_enabled: bool,
    pub connected: AtomicBool,
    pub last_publish_unix: AtomicI64,
    pub last_error: RwLock<Option<String>>,
}

impl MqttStatus {
    pub fn disabled(host: String, port: u16, discovery_enabled: bool) -> Self {
        Self {
            enabled: false,
            host,
            port,
            discovery_enabled,
            connected: AtomicBool::new(false),
            last_publish_unix: AtomicI64::new(0),
            last_error: RwLock::new(None),
        }
    }

    pub fn enabled(host: String, port: u16, discovery_enabled: bool) -> Self {
        Self {
            enabled: true,
            host,
            port,
            discovery_enabled,
            connected: AtomicBool::new(false),
            last_publish_unix: AtomicI64::new(0),
            last_error: RwLock::new(None),
        }
    }

    pub fn mark_published(&self) {
        self.last_publish_unix
            .store(chrono::Utc::now().timestamp(), Ordering::Relaxed);
    }

    pub async fn snapshot(&self) -> MqttStatusSnapshot {
        let lp = self.last_publish_unix.load(Ordering::Relaxed);
        MqttStatusSnapshot {
            enabled: self.enabled,
            connected: self.connected.load(Ordering::Relaxed),
            host: self.host.clone(),
            port: self.port,
            discovery_enabled: self.discovery_enabled,
            last_publish_unix: (lp > 0).then_some(lp),
            last_error: self.last_error.read().await.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MqttConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub namespace: Option<String>,
    pub tls: bool,
    pub tls_accept_invalid_certs: bool,
    pub default_geofence: Option<String>,
    pub discovery_enabled: bool,
    pub discovery_prefix: String,
    pub unit_of_length: String,
    pub unit_of_temperature: String,
    pub unit_of_pressure: String,
}

impl Default for MqttConfig {
    fn default() -> Self {
        Self {
            host: "localhost".to_owned(),
            port: 1883,
            username: None,
            password: None,
            namespace: None,
            tls: false,
            tls_accept_invalid_certs: false,
            default_geofence: None,
            discovery_enabled: false,
            discovery_prefix: "homeassistant".to_owned(),
            unit_of_length: "km".to_owned(),
            unit_of_temperature: "C".to_owned(),
            unit_of_pressure: "bar".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MqttCommand {
    SuspendLogging { car_id: i16 },
    ResumeLogging { car_id: i16 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingMessage {
    pub topic: String,
    pub payload: String,
    pub retain: bool,
    pub qos: u8,
}

/// Topic-level value-hash dirty checker so unchanged telemetry fields never
/// trigger redundant MQTT packets on the LAN.
#[derive(Debug, Default)]
pub struct DirtyTracker {
    last_hashes: FxHashMap<String, u64>,
}

impl DirtyTracker {
    pub fn should_publish(&mut self, topic: &str, payload: &str, force_always: bool) -> bool {
        let mut h = FxHasher::default();
        payload.hash(&mut h);
        let digest = h.finish();
        if force_always {
            self.last_hashes.insert(topic.to_owned(), digest);
            return true;
        }
        match self.last_hashes.get(topic) {
            Some(&prev) if prev == digest => false,
            _ => {
                self.last_hashes.insert(topic.to_owned(), digest);
                true
            }
        }
    }

    /// Stack-formatted dirty check for `(namespace, car_id, key)`: avoids heap-allocating
    /// ~50 topic `String`s every 500ms telemetry tick when payload hashes have not changed.
    pub fn should_publish_car_key(
        &mut self,
        namespace: Option<&str>,
        car_id: i16,
        key: &str,
        payload: &str,
        force_always: bool,
    ) -> Option<String> {
        let mut ph = FxHasher::default();
        payload.hash(&mut ph);
        let digest = ph.finish();

        let ns_clean = namespace.map(str::trim).filter(|s| !s.is_empty());
        let mut stack_buf = [0u8; 160];
        let mut cursor = std::io::Cursor::new(&mut stack_buf[..]);
        let wrote_ok = {
            use std::io::Write as _;
            match ns_clean {
                Some(ns) => write!(cursor, "teslamate/{ns}/cars/{car_id}/{key}").is_ok(),
                None => write!(cursor, "teslamate/cars/{car_id}/{key}").is_ok(),
            }
        };
        if wrote_ok {
            let len = cursor.position() as usize;
            if let Ok(topic_ref) = std::str::from_utf8(&stack_buf[..len]) {
                if !force_always
                    && self.last_hashes.get(topic_ref).is_some_and(|&prev| prev == digest)
                {
                    return None;
                }
                let owned = topic_ref.to_owned();
                self.last_hashes.insert(owned.clone(), digest);
                return Some(owned);
            }
        }
        let topic = build_topic(namespace, car_id, key);
        if self.should_publish(&topic, payload, force_always) {
            Some(topic)
        } else {
            None
        }
    }

    pub fn clear(&mut self) {
        self.last_hashes.clear();
    }
}

pub fn build_topic(namespace: Option<&str>, car_id: i16, key: &str) -> String {
    match namespace.map(str::trim).filter(|s| !s.is_empty()) {
        Some(ns) => format!("teslamate/{ns}/cars/{car_id}/{key}"),
        None => format!("teslamate/cars/{car_id}/{key}"),
    }
}

pub fn build_command_subscription(namespace: Option<&str>) -> String {
    match namespace.map(str::trim).filter(|s| !s.is_empty()) {
        Some(ns) => format!("teslamate/{ns}/cars/+/command/logging"),
        None => "teslamate/cars/+/command/logging".to_owned(),
    }
}

pub fn parse_command_topic(
    namespace: Option<&str>,
    topic: &str,
    payload: &[u8],
) -> Option<MqttCommand> {
    let prefix = match namespace.map(str::trim).filter(|s| !s.is_empty()) {
        Some(ns) => format!("teslamate/{ns}/cars/"),
        None => "teslamate/cars/".to_owned(),
    };
    let rest = topic.strip_prefix(&prefix)?;
    let (car_str, suffix) = rest.split_once('/')?;
    if suffix != "command/logging" {
        return None;
    }
    let car_id: i16 = car_str.parse().ok()?;
    let cmd = std::str::from_utf8(payload).ok()?.trim();
    match cmd {
        "suspend" => Some(MqttCommand::SuspendLogging { car_id }),
        "resume" => Some(MqttCommand::ResumeLogging { car_id }),
        _ => None,
    }
}

/// Formats floats matching Elixir's `plain_float/1`: no scientific notation,
/// whole numbers keep trailing `.0`.
pub fn plain_float(val: f64) -> String {
    if !val.is_finite() {
        return String::new();
    }
    if val.fract() == 0.0 {
        format!("{val:.1}")
    } else {
        let s = format!("{val:.6}");
        let trimmed = s.trim_end_matches('0');
        if trimmed.ends_with('.') {
            format!("{trimmed}0")
        } else {
            trimmed.to_owned()
        }
    }
}

#[derive(Serialize)]
struct LocationPayload {
    latitude: f64,
    longitude: f64,
}

#[derive(Serialize)]
struct SoftwareUpdatePayload<'a> {
    installed_version: &'a str,
    latest_version: &'a str,
}

#[derive(Serialize)]
struct ActiveRouteErrorPayload {
    error: &'static str,
}

#[derive(Serialize)]
struct ActiveRoutePayload<'a> {
    destination: &'a str,
    energy_at_arrival: Option<f64>,
    miles_to_arrival: Option<f64>,
    minutes_to_arrival: Option<f64>,
    traffic_minutes_delay: Option<f64>,
    location: LocationPayload,
    error: Option<&'static str>,
}

/// Converts a `VehicleSummary` into the exact upstream MQTT topic/payload pairs
/// from `TeslaMate.Mqtt.PubSub.VehicleSubscriber`, filtered by `DirtyTracker`.
pub fn summary_to_messages(
    summary: &VehicleSummary,
    namespace: Option<&str>,
    default_geofence: Option<&str>,
    dirty: &mut DirtyTracker,
) -> Vec<OutgoingMessage> {
    let mut raw: Vec<(&str, String, bool)> = Vec::with_capacity(64);
    fn push_opt_str<'a>(raw: &mut Vec<(&'a str, String, bool)>, k: &'a str, v: &Option<String>, retain: bool) {
        if let Some(s) = v {
            raw.push((k, s.clone(), retain));
        }
    }
    fn push_opt_bool<'a>(raw: &mut Vec<(&'a str, String, bool)>, k: &'a str, v: Option<bool>) {
        if let Some(b) = v {
            raw.push((k, b.to_string(), true));
        }
    }
    fn push_opt_i16<'a>(raw: &mut Vec<(&'a str, String, bool)>, k: &'a str, v: Option<i16>) {
        if let Some(n) = v {
            raw.push((k, n.to_string(), true));
        }
    }
    fn push_opt_i32<'a>(raw: &mut Vec<(&'a str, String, bool)>, k: &'a str, v: Option<i32>) {
        if let Some(n) = v {
            raw.push((k, n.to_string(), true));
        }
    }
    fn push_opt_f64<'a>(raw: &mut Vec<(&'a str, String, bool)>, k: &'a str, v: Option<f64>) {
        if let Some(f) = v {
            raw.push((k, plain_float(f), true));
        }
    }

    raw.push(("state", summary.state.clone(), true));
    // `healthy` is never retained and always published immediately.
    raw.push(("healthy", summary.healthy.to_string(), false));
    if summary.since_unix_ms > 0
        && let Some(dt) = chrono::DateTime::from_timestamp_millis(summary.since_unix_ms)
    {
        raw.push(("since", dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true), true));
    }
    raw.push(("vin", summary.vin.clone(), true));
    raw.push((
        "trim_badging",
        summary.trim_badging.clone().unwrap_or_default(),
        true,
    ));

    push_opt_str(&mut raw, "display_name", &summary.display_name, true);
    push_opt_f64(&mut raw, "latitude", summary.latitude);
    push_opt_f64(&mut raw, "longitude", summary.longitude);
    push_opt_i32(&mut raw, "heading", summary.heading);
    push_opt_i16(&mut raw, "elevation", summary.elevation);
    push_opt_i16(&mut raw, "speed", summary.speed);
    push_opt_i16(&mut raw, "power", summary.power);
    push_opt_f64(&mut raw, "odometer", summary.odometer);
    push_opt_str(&mut raw, "shift_state", &summary.shift_state, true);
    push_opt_i16(&mut raw, "battery_level", summary.battery_level);
    push_opt_i16(&mut raw, "usable_battery_level", summary.usable_battery_level);
    push_opt_f64(&mut raw, "ideal_battery_range_km", summary.ideal_battery_range_km);
    push_opt_f64(&mut raw, "est_battery_range_km", summary.est_battery_range_km);
    push_opt_f64(&mut raw, "rated_battery_range_km", summary.rated_battery_range_km);
    push_opt_str(&mut raw, "charging_state", &summary.charging_state, true);
    push_opt_f64(&mut raw, "charge_energy_added", summary.charge_energy_added);
    push_opt_i16(&mut raw, "charger_power", summary.charger_power);
    push_opt_i16(&mut raw, "charger_phases", summary.charger_phases);
    push_opt_i16(&mut raw, "charger_actual_current", summary.charger_actual_current);
    push_opt_i16(&mut raw, "charger_voltage", summary.charger_voltage);
    push_opt_bool(&mut raw, "charge_port_door_open", summary.charge_port_door_open);
    push_opt_bool(&mut raw, "plugged_in", summary.plugged_in);
    if let Some(ts) = summary.scheduled_charging_start_time
        && let Some(dt) = chrono::DateTime::from_timestamp(ts, 0)
    {
        raw.push((
            "scheduled_charging_start_time",
            dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            true,
        ));
    }
    push_opt_i16(&mut raw, "charge_limit_soc", summary.charge_limit_soc);
    push_opt_f64(&mut raw, "time_to_full_charge", summary.time_to_full_charge);
    push_opt_i16(&mut raw, "charge_current_request", summary.charge_current_request);
    push_opt_i16(&mut raw, "charge_current_request_max", summary.charge_current_request_max);
    push_opt_f64(&mut raw, "outside_temp", summary.outside_temp);
    push_opt_f64(&mut raw, "inside_temp", summary.inside_temp);
    push_opt_bool(&mut raw, "is_climate_on", summary.is_climate_on);
    push_opt_bool(&mut raw, "is_preconditioning", summary.is_preconditioning);
    push_opt_str(&mut raw, "climate_keeper_mode", &summary.climate_keeper_mode, true);
    push_opt_bool(&mut raw, "locked", summary.locked);
    push_opt_bool(&mut raw, "sentry_mode", summary.sentry_mode);
    push_opt_bool(&mut raw, "is_user_present", summary.is_user_present);
    push_opt_bool(&mut raw, "doors_open", summary.doors_open);
    push_opt_bool(&mut raw, "driver_front_door_open", summary.driver_front_door_open);
    push_opt_bool(&mut raw, "driver_rear_door_open", summary.driver_rear_door_open);
    push_opt_bool(&mut raw, "passenger_front_door_open", summary.passenger_front_door_open);
    push_opt_bool(&mut raw, "passenger_rear_door_open", summary.passenger_rear_door_open);
    push_opt_bool(&mut raw, "windows_open", summary.windows_open);
    push_opt_bool(&mut raw, "driver_front_window_open", summary.driver_front_window_open);
    push_opt_bool(&mut raw, "driver_rear_window_open", summary.driver_rear_window_open);
    push_opt_bool(&mut raw, "passenger_front_window_open", summary.passenger_front_window_open);
    push_opt_bool(&mut raw, "passenger_rear_window_open", summary.passenger_rear_window_open);
    push_opt_bool(&mut raw, "trunk_open", summary.trunk_open);
    push_opt_bool(&mut raw, "frunk_open", summary.frunk_open);
    push_opt_bool(&mut raw, "service_mode", summary.service_mode);
    push_opt_i32(&mut raw, "center_display_state", summary.center_display_state);
    push_opt_str(&mut raw, "version", &summary.version, true);
    push_opt_bool(&mut raw, "update_available", summary.update_available);
    push_opt_str(&mut raw, "update_version", &summary.update_version, true);
    push_opt_i16(&mut raw, "download_perc", summary.download_perc);
    push_opt_i16(&mut raw, "install_perc", summary.install_perc);
    push_opt_f64(&mut raw, "tpms_pressure_fl", summary.tpms_pressure_fl);
    push_opt_f64(&mut raw, "tpms_pressure_fr", summary.tpms_pressure_fr);
    push_opt_f64(&mut raw, "tpms_pressure_rl", summary.tpms_pressure_rl);
    push_opt_f64(&mut raw, "tpms_pressure_rr", summary.tpms_pressure_rr);
    push_opt_bool(&mut raw, "tpms_soft_warning_fl", summary.tpms_soft_warning_fl);
    push_opt_bool(&mut raw, "tpms_soft_warning_fr", summary.tpms_soft_warning_fr);
    push_opt_bool(&mut raw, "tpms_soft_warning_rl", summary.tpms_soft_warning_rl);
    push_opt_bool(&mut raw, "tpms_soft_warning_rr", summary.tpms_soft_warning_rr);
    push_opt_str(&mut raw, "model", &summary.model, true);
    push_opt_str(&mut raw, "exterior_color", &summary.exterior_color, true);
    push_opt_str(&mut raw, "wheel_type", &summary.wheel_type, true);
    push_opt_str(&mut raw, "spoiler_type", &summary.spoiler_type, true);

    if let (Some(lat), Some(lon)) = (summary.latitude, summary.longitude)
        && let Ok(json) = serde_json::to_string(&LocationPayload {
            latitude: lat,
            longitude: lon,
        })
    {
        raw.push(("location", json, true));
    }

    if let Some(ref ver) = summary.version {
        let latest = summary
            .update_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && summary.update_available == Some(true))
            .unwrap_or(ver.as_str());
        if let Ok(json) = serde_json::to_string(&SoftwareUpdatePayload {
            installed_version: ver,
            latest_version: latest,
        }) {
            raw.push(("software_update", json, true));
        }
    }

    if let Some(ref gf) = summary.geofence {
        raw.push(("geofence", gf.clone(), true));
    } else if let Some(def) = default_geofence {
        raw.push(("geofence", def.to_owned(), true));
    } else if summary.latitude.is_some() {
        raw.push(("geofence", String::new(), true));
    }

    if let Some(ref dest) = summary.active_route_destination
        && let (Some(alat), Some(alon)) =
            (summary.active_route_latitude, summary.active_route_longitude)
    {
        raw.push(("active_route_destination", dest.clone(), true));
        raw.push(("active_route_latitude", plain_float(alat), true));
        raw.push(("active_route_longitude", plain_float(alon), true));
        if let Ok(json) = serde_json::to_string(&ActiveRoutePayload {
            destination: dest,
            energy_at_arrival: summary.active_route_energy_at_arrival,
            miles_to_arrival: summary.active_route_miles_to_arrival,
            minutes_to_arrival: summary.active_route_minutes_to_arrival,
            traffic_minutes_delay: summary.active_route_traffic_minutes_delay,
            location: LocationPayload {
                latitude: alat,
                longitude: alon,
            },
            error: None,
        }) {
            raw.push(("active_route", json, true));
        }
    } else {
        raw.push(("active_route_destination", "nil".to_owned(), true));
        raw.push(("active_route_latitude", "nil".to_owned(), true));
        raw.push(("active_route_longitude", "nil".to_owned(), true));
        if let Ok(json) = serde_json::to_string(&ActiveRouteErrorPayload {
            error: "No active route available",
        }) {
            raw.push(("active_route", json, true));
        }
    }

    let mut out = Vec::new();
    for (key, payload, retain) in raw {
        let force = key == "healthy";
        if let Some(topic) =
            dirty.should_publish_car_key(namespace, summary.car_id, key, &payload, force)
        {
            out.push(OutgoingMessage {
                topic,
                payload,
                retain,
                qos: 1,
            });
        }
    }
    out
}

/// Spawns the `rumqttc` MQTT client loop with:
/// - Topic dirty-check publishing
/// - Retained `healthy` cleanup on connect
/// - Offline bounded queue
/// - `command/logging` subscription (`suspend` / `resume`)
/// - Graceful shutdown disconnect
pub fn spawn_mqtt_client(
    cfg: MqttConfig,
    car_ids: Vec<i16>,
    summary_rx: mpsc::Receiver<VehicleSummary>,
    cmd_tx: mpsc::Sender<MqttCommand>,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
    status: Arc<MqttStatus>,
) -> tokio::task::JoinHandle<()> {
    spawn_mqtt_client_with_units(cfg, car_ids, summary_rx, cmd_tx, shutdown_rx, status, None)
}

pub fn spawn_mqtt_client_with_units(
    mut cfg: MqttConfig,
    car_ids: Vec<i16>,
    mut summary_rx: mpsc::Receiver<VehicleSummary>,
    cmd_tx: mpsc::Sender<MqttCommand>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    status: Arc<MqttStatus>,
    mut units_rx: Option<tokio::sync::watch::Receiver<(String, String, String)>>,
) -> tokio::task::JoinHandle<()> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let client_id = format!("teslamate-rs-{}-{:08x}", std::process::id(), nanos);
    let mut opts = MqttOptions::new(client_id, &cfg.host, cfg.port);
    opts.set_keep_alive(Duration::from_secs(30));
    opts.set_max_packet_size(1024 * 1024, 1024 * 1024);

    if let Some(u) = cfg.username.as_deref().filter(|s| !s.is_empty()) {
        opts.set_credentials(u, cfg.password.as_deref().unwrap_or(""));
    }
    if cfg.tls {
        if cfg.tls_accept_invalid_certs {
            warn!(
                host = %cfg.host,
                port = cfg.port,
                "MQTT TLS certificate verification disabled (MQTT_TLS_ACCEPT_INVALID_CERTS=true)"
            );
            opts.set_transport(build_insecure_tls_transport());
        } else {
            opts.set_transport(build_verified_tls_transport());
        }
    }

    let (client, mut event_loop) = AsyncClient::new(opts, 128);

    tokio::spawn(async move {
        let mut dirty = DirtyTracker::default();
        let mut discovery_dirty = DirtyTracker::default();
        let mut legacy_cleared: FxHashSet<i16> = FxHashSet::default();
        let mut last_summaries: FxHashMap<i16, VehicleSummary> = FxHashMap::default();
        let mut discovery_keys: FxHashMap<i16, Vec<Option<String>>> = FxHashMap::default();
        let mut offline_buf: VecDeque<OutgoingMessage> = VecDeque::new();
        let mut connected = false;
        let sub_topic = build_command_subscription(cfg.namespace.as_deref());

        loop {
            tokio::select! {
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        status.connected.store(false, Ordering::Relaxed);
                        if client.try_disconnect().is_ok() {
                            let _ = tokio::time::timeout(Duration::from_millis(250), async {
                                while let Ok(ev) = event_loop.poll().await {
                                    if matches!(ev, Event::Outgoing(Outgoing::Disconnect)) {
                                        break;
                                    }
                                }
                            })
                            .await;
                        }
                        info!("MQTT client disconnected gracefully");
                        break;
                    }
                }
                units_res = async {
                    match units_rx.as_mut() {
                        Some(rx) => rx.changed().await,
                        None => std::future::pending().await,
                    }
                } => {
                    if units_res.is_err() {
                        units_rx = None;
                    } else if let Some(ref rx) = units_rx {
                        let (len_u, temp_u, press_u) = rx.borrow().clone();
                        if cfg.unit_of_length != len_u
                            || cfg.unit_of_temperature != temp_u
                            || cfg.unit_of_pressure != press_u
                        {
                            cfg.unit_of_length = len_u;
                            cfg.unit_of_temperature = temp_u;
                            cfg.unit_of_pressure = press_u;
                            discovery_dirty.clear();
                            discovery_keys.clear();
                            if cfg.discovery_enabled {
                                for summary in last_summaries.values() {
                                    let (topic, payload) = build_device_discovery_message(&cfg, summary);
                                    if discovery_dirty.should_publish(&topic, &payload, false) {
                                        let msg = OutgoingMessage {
                                            topic,
                                            payload,
                                            retain: true,
                                            qos: 1,
                                        };
                                        if publish_or_queue(&client, &mut offline_buf, connected, msg) {
                                            status.mark_published();
                                        }
                                    }
                                }
                                if connected && !offline_buf.is_empty() {
                                    drain_offline(&client, &mut offline_buf, &status, 16);
                                }
                            }
                        }
                    }
                }
                ev = event_loop.poll() => {
                    match ev {
                        Ok(Event::Incoming(Incoming::ConnAck(_))) => {
                            info!(host = %cfg.host, port = cfg.port, "MQTT connected");
                            connected = true;
                            status.connected.store(true, Ordering::Relaxed);
                            *status.last_error.write().await = None;
                            dirty.clear();
                            discovery_dirty.clear();
                            discovery_keys.clear();
                            if let Err(e) = client.try_subscribe(&sub_topic, QoS::AtLeastOnce) {
                                warn!(topic = %sub_topic, error = %e, "MQTT try_subscribe failed");
                            }
                            // Clear stale retained `healthy` topics upon connect
                            for &cid in &car_ids {
                                let t = build_topic(cfg.namespace.as_deref(), cid, "healthy");
                                if let Err(e) = client.try_publish(t, QoS::AtLeastOnce, true, "") {
                                    warn!(car_id = cid, error = %e, "MQTT try_publish clear healthy failed");
                                }
                            }
                            if cfg.discovery_enabled {
                                for summary in last_summaries.values() {
                                    let (topic, payload) = build_device_discovery_message(&cfg, summary);
                                    if discovery_dirty.should_publish(&topic, &payload, false) {
                                        let msg = OutgoingMessage {
                                            topic,
                                            payload,
                                            retain: true,
                                            qos: 1,
                                        };
                                        if publish_or_queue(&client, &mut offline_buf, connected, msg) {
                                            status.mark_published();
                                        }
                                    }
                                }
                            }
                            drain_offline(&client, &mut offline_buf, &status, 32);
                        }
                        Ok(Event::Incoming(Incoming::Publish(pub_msg))) => {
                            if pub_msg.retain {
                                debug!(topic = %pub_msg.topic, "ignoring retained MQTT message");
                            } else if let Some(cmd) = parse_command_topic(cfg.namespace.as_deref(), &pub_msg.topic, &pub_msg.payload) {
                                debug!(?cmd, "received MQTT command");
                                if let Err(e) = cmd_tx.try_send(cmd) {
                                    warn!(topic = %pub_msg.topic, error = %e, "failed to forward MQTT command to supervisor");
                                }
                            }
                        }
                        Ok(_) => {
                            if connected && !offline_buf.is_empty() {
                                drain_offline(&client, &mut offline_buf, &status, 8);
                            }
                        }
                        Err(e) => {
                            if connected {
                                warn!(error = %e, "MQTT connection error");
                            }
                            connected = false;
                            status.connected.store(false, Ordering::Relaxed);
                            *status.last_error.write().await = Some(e.to_string());
                            tokio::select! {
                                res = shutdown_rx.changed() => {
                                    if res.is_err() || *shutdown_rx.borrow() {
                                        break;
                                    }
                                }
                                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                            }
                        }
                    }
                }
                maybe_summary = summary_rx.recv() => {
                    let Some(summary) = maybe_summary else {
                        break;
                    };
                    if cfg.discovery_enabled {
                        if legacy_cleared.insert(summary.car_id) {
                            for topic in legacy_discovery_topics(&cfg, summary.car_id) {
                                let msg = OutgoingMessage {
                                    topic,
                                    payload: String::new(),
                                    retain: true,
                                    qos: 1,
                                };
                                if publish_or_queue(&client, &mut offline_buf, connected, msg) {
                                    status.mark_published();
                                }
                            }
                        }
                        let fp = vec![
                            summary.display_name.clone(),
                            summary.model.clone(),
                            summary.trim_badging.clone(),
                            summary.exterior_color.clone(),
                            summary.wheel_type.clone(),
                            summary.spoiler_type.clone(),
                            summary.version.clone(),
                            Some(summary.vin.clone()),
                        ];
                        if discovery_keys.get(&summary.car_id) != Some(&fp) {
                            let (topic, payload) = build_device_discovery_message(&cfg, &summary);
                            if discovery_dirty.should_publish(&topic, &payload, false) {
                                let msg = OutgoingMessage {
                                    topic,
                                    payload,
                                    retain: true,
                                    qos: 1,
                                };
                                if publish_or_queue(&client, &mut offline_buf, connected, msg) {
                                    status.mark_published();
                                }
                            }
                            discovery_keys.insert(summary.car_id, fp);
                            last_summaries.insert(summary.car_id, summary.clone());
                        }
                    }

                    let msgs = summary_to_messages(
                        &summary,
                        cfg.namespace.as_deref(),
                        cfg.default_geofence.as_deref(),
                        &mut dirty,
                    );
                    for msg in msgs {
                        if publish_or_queue(&client, &mut offline_buf, connected, msg) {
                            status.mark_published();
                        }
                    }
                    if connected && !offline_buf.is_empty() {
                        drain_offline(&client, &mut offline_buf, &status, 16);
                    }
                }
            }
        }
    })
}

fn drain_offline(
    client: &AsyncClient,
    offline_buf: &mut VecDeque<OutgoingMessage>,
    status: &MqttStatus,
    max_batch: usize,
) {
    let mut sent = 0usize;
    while sent < max_batch {
        let Some(msg) = offline_buf.pop_front() else {
            break;
        };
        if client
            .try_publish(&msg.topic, QoS::AtLeastOnce, msg.retain, msg.payload.as_bytes())
            .is_err()
        {
            offline_buf.push_front(msg);
            break;
        }
        status.mark_published();
        sent += 1;
    }
}

fn publish_or_queue(
    client: &AsyncClient,
    offline_buf: &mut VecDeque<OutgoingMessage>,
    connected: bool,
    msg: OutgoingMessage,
) -> bool {
    if !connected || !offline_buf.is_empty() {
        push_offline(offline_buf, msg);
        return false;
    }
    if client
        .try_publish(&msg.topic, QoS::AtLeastOnce, msg.retain, msg.payload.as_bytes())
        .is_err()
    {
        push_offline(offline_buf, msg);
        false
    } else {
        true
    }
}

fn push_offline(buf: &mut VecDeque<OutgoingMessage>, msg: OutgoingMessage) {
    if buf.len() >= OFFLINE_BUFFER_SIZE {
        buf.pop_front();
    }
    buf.push_back(msg);
}


#[allow(deprecated)]
fn build_insecure_tls_transport() -> Transport {
    use rumqttc::tokio_rustls::rustls::client::danger::{
        HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
    };
    use rumqttc::tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rumqttc::tokio_rustls::rustls::{ClientConfig, DigitallySignedStruct, Error, SignatureScheme};

    #[derive(Debug)]
    struct InsecureCertVerifier;

    impl ServerCertVerifier for InsecureCertVerifier {
        fn verify_server_cert(
            &self,
            _end_entity: &CertificateDer<'_>,
            _intermediates: &[CertificateDer<'_>],
            _server_name: &ServerName<'_>,
            _ocsp_response: &[u8],
            _now: UnixTime,
        ) -> Result<ServerCertVerified, Error> {
            Ok(ServerCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn verify_tls13_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![
                SignatureScheme::RSA_PKCS1_SHA256,
                SignatureScheme::RSA_PKCS1_SHA384,
                SignatureScheme::RSA_PKCS1_SHA512,
                SignatureScheme::ECDSA_NISTP256_SHA256,
                SignatureScheme::ECDSA_NISTP384_SHA384,
                SignatureScheme::ECDSA_NISTP521_SHA512,
                SignatureScheme::RSA_PSS_SHA256,
                SignatureScheme::RSA_PSS_SHA384,
                SignatureScheme::RSA_PSS_SHA512,
                SignatureScheme::ED25519,
            ]
        }
    }

    let provider = rumqttc::tokio_rustls::rustls::crypto::ring::default_provider();
    if let Ok(builder) = ClientConfig::builder_with_provider(std::sync::Arc::new(provider))
        .with_safe_default_protocol_versions()
    {
        let cfg = builder
            .dangerous()
            .with_custom_certificate_verifier(std::sync::Arc::new(InsecureCertVerifier))
            .with_no_client_auth();
        Transport::tls_with_config(cfg.into())
    } else {
        build_verified_tls_transport()
    }
}

/// Builds a verified TLS 1.2/1.3 transport backed by Mozilla `webpki-roots` and `ring`
/// instead of `Transport::tls_with_default_config()`, avoiding panics in headless/sandboxed
/// macOS environments where `SecTrustSettingsCopyCertificates` has no Keychain (-25291).
#[allow(deprecated)]
pub fn build_verified_tls_transport() -> Transport {
    use rumqttc::tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::ring};

    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = std::sync::Arc::new(ring::default_provider());
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports TLS 1.2 and 1.3")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Transport::tls_with_config(cfg.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_check_suppresses_unchanged_topics_but_always_publishes_healthy() {
        let mut dirty = DirtyTracker::default();
        let mut summary = VehicleSummary {
            car_id: 1,
            vin: "5YJ3E1EA7MF000001".to_owned(),
            state: "online".to_owned(),
            healthy: true,
            since_unix_ms: 1_700_000_000_000,
            battery_level: Some(80),
            speed: Some(0),
            ..Default::default()
        };

        let first = summary_to_messages(&summary, None, None, &mut dirty);
        assert!(first.iter().any(|m| m.topic == "teslamate/cars/1/battery_level" && m.payload == "80" && m.retain));
        assert!(first.iter().any(|m| m.topic == "teslamate/cars/1/healthy" && !m.retain));

        // Second identical summary: battery_level suppressed, healthy still emitted
        let second = summary_to_messages(&summary, None, None, &mut dirty);
        assert!(!second.iter().any(|m| m.topic == "teslamate/cars/1/battery_level"));
        assert!(second.iter().any(|m| m.topic == "teslamate/cars/1/healthy"));

        // Change battery_level -> published again
        summary.battery_level = Some(79);
        let third = summary_to_messages(&summary, Some("home"), None, &mut dirty);
        assert!(third.iter().any(|m| m.topic == "teslamate/home/cars/1/battery_level" && m.payload == "79"));
    }

    #[test]
    fn parses_command_logging_topics() {
        assert_eq!(
            parse_command_topic(None, "teslamate/cars/2/command/logging", b"suspend"),
            Some(MqttCommand::SuspendLogging { car_id: 2 })
        );
        assert_eq!(
            parse_command_topic(Some("fleet"), "teslamate/fleet/cars/3/command/logging", b"resume"),
            Some(MqttCommand::ResumeLogging { car_id: 3 })
        );
        assert_eq!(
            parse_command_topic(None, "teslamate/cars/1/command/logging", b"invalid"),
            None
        );
    }

    #[test]
    fn mqtt_tls_default_config_builds_with_ring_provider() {
        let _ = build_verified_tls_transport();
        let _ = build_insecure_tls_transport();
    }

    #[test]
    fn software_update_clears_stale_latest_version_when_no_update_available() {
        let mut dirty = DirtyTracker::default();
        let summary = VehicleSummary {
            car_id: 1,
            version: Some("2026.26.300.12".to_owned()),
            update_available: Some(false),
            update_version: Some("2026.30.1".to_owned()),
            ..Default::default()
        };
        let msgs = summary_to_messages(&summary, None, None, &mut dirty);
        let upd = msgs
            .iter()
            .find(|m| m.topic == "teslamate/cars/1/software_update")
            .expect("software_update topic should be published");
        assert!(upd.payload.contains("\"installed_version\":\"2026.26.300.12\""));
        assert!(upd.payload.contains("\"latest_version\":\"2026.26.300.12\""));
    }

    #[test]
    fn clears_retained_geofence_and_active_route_and_rejects_malformed_commands() {
        let mut dirty = DirtyTracker::default();
        let summary = VehicleSummary {
            car_id: 1,
            latitude: Some(31.2),
            longitude: Some(121.4),
            geofence: None,
            active_route_destination: None,
            ..Default::default()
        };
        let msgs = summary_to_messages(&summary, None, None, &mut dirty);
        assert!(
            msgs.iter()
                .any(|m| m.topic == "teslamate/cars/1/geofence" && m.payload.is_empty() && m.retain)
        );
        assert!(
            msgs.iter()
                .any(|m| m.topic == "teslamate/cars/1/active_route_destination" && m.payload == "nil" && m.retain)
        );
        assert_eq!(
            parse_command_topic(None, "teslamate/cars/1/command/logging", &[0xff, 0xfe]),
            None
        );
        assert_eq!(
            parse_command_topic(None, "teslamate/cars/notanint/command/logging", b"suspend"),
            None
        );
    }
}
