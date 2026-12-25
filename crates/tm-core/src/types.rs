use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

pub const ASLEEP_INTERVAL_SEC: u64 = 30;
pub const DEFAULT_INTERVAL_SEC: u64 = 15;
pub const ONLINE_INTERVAL_SEC: u64 = 60;
pub const DRIVING_INTERVAL_MS: u64 = 2500;
pub const CHARGING_INTERVAL_SEC: u64 = 5;
pub const DRIVE_TIMEOUT_MIN: i64 = 15;
pub const OFFLINE_ACTIVITY_TIMEOUT_MIN: u64 = 30;
pub const STREAMING_IDLE_MIN: i64 = 3;
pub const STREAMING_SUSPEND_MIN: i64 = 10;

/// Monotonic instant represented as milliseconds since arbitrary epoch so `tm-core`
/// stays 100% deterministic, serializable, and decoupled from OS wall clock.
pub type MonoMs = u64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarSettings {
    pub suspend_min: i32,
    pub suspend_after_idle_min: i32,
    pub req_not_unlocked: bool,
    pub free_supercharging: bool,
    pub use_streaming_api: bool,
    pub lfp_battery: bool,
}

impl Default for CarSettings {
    fn default() -> Self {
        Self {
            suspend_min: 21,
            suspend_after_idle_min: 15,
            req_not_unlocked: false,
            free_supercharging: false,
            use_streaming_api: true,
            lfp_battery: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VehiclePhase {
    Start,
    Online,
    Driving,
    Charging,
    Updating,
    Suspended,
    Asleep,
    Offline,
}

impl VehiclePhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Online => "online",
            Self::Driving => "driving",
            Self::Charging => "charging",
            Self::Updating => "updating",
            Self::Suspended => "suspended",
            Self::Asleep => "asleep",
            Self::Offline => "offline",
        }
    }

    pub fn as_summary_str(self) -> &'static str {
        match self {
            Self::Start => "online",
            other => other.as_str(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PreOnlineCheck {
    #[default]
    Idle,
    Probing,
    ConfirmedFake,
    ConfirmedReal,
}

/// Reason why the streaming feed cannot currently be relied upon (upstream `#6106`).
/// `Connection` clears on the next `StreamConnected` (followed by `notice_silence`);
/// `Garbled`, `TooManyDisconnects`, `TokensExpired`, and `Silent` clear only when a
/// valid `StreamFrame` arrives or `stop_stream` stops the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamBlindReason {
    Connection,
    Garbled,
    TooManyDisconnects,
    TokensExpired,
    Silent,
}

impl StreamBlindReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connection => "connection",
            Self::Garbled => "garbled",
            Self::TooManyDisconnects => "too_many_disconnects",
            Self::TokensExpired => "tokens_expired",
            Self::Silent => "silent",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VehicleState {
    pub phase: VehiclePhase,
    pub last_used_ms: MonoMs,
    pub state_started_ms: MonoMs,
    pub asleep_interval_sec: u64,
    pub pre_online_check: PreOnlineCheck,
    pub stream_connected: bool,
    #[serde(default)]
    pub stream_active: bool,
    #[serde(default)]
    pub stream_blind: Option<StreamBlindReason>,
    #[serde(default)]
    pub stream_heard_at_ms: Option<MonoMs>,
    pub driving_offline_polls: u8,
    #[serde(default)]
    pub driving_shift_none_polls: u8,
    pub driving_offline_since_ms: Option<i64>,
    #[serde(default)]
    pub activity_offline_since_ms: Option<MonoMs>,
    pub last_driving_snapshot: Option<Box<VehicleDataSnapshot>>,
    pub last_payload_ts_ms: Option<i64>,
    pub last_poll_ts_ms: Option<i64>,
    pub last_stream_ts_ms: Option<i64>,
    pub newest_drive_pos_ts_ms: Option<i64>,
    pub retry_after_until_ms: Option<MonoMs>,
    pub suppress_stream_charge_detect: bool,
    pub last_ideal_range_km: Option<f64>,
    pub last_odometer_km: Option<f64>,
    pub active_drive_id: Option<i32>,
    pub active_charging_id: Option<i32>,
    pub active_update_id: Option<i32>,
    pub healthy: bool,
}

impl VehicleState {
    pub fn new(now_ms: MonoMs) -> Self {
        Self {
            phase: VehiclePhase::Start,
            last_used_ms: now_ms,
            state_started_ms: now_ms,
            asleep_interval_sec: ASLEEP_INTERVAL_SEC,
            pre_online_check: PreOnlineCheck::Idle,
            stream_connected: false,
            stream_active: false,
            stream_blind: None,
            stream_heard_at_ms: None,
            driving_offline_polls: 0,
            driving_shift_none_polls: 0,
            driving_offline_since_ms: None,
            activity_offline_since_ms: None,
            last_driving_snapshot: None,
            last_payload_ts_ms: None,
            last_poll_ts_ms: None,
            last_stream_ts_ms: None,
            newest_drive_pos_ts_ms: None,
            retry_after_until_ms: None,
            suppress_stream_charge_detect: false,
            last_ideal_range_km: None,
            last_odometer_km: None,
            active_drive_id: None,
            active_charging_id: None,
            active_update_id: None,
            healthy: true,
        }
    }

    /// Mirrors upstream `stream_reliable?/1` (`#6106`):
    /// true when the stream is running and neither a proven failure nor `suspend_min`
    /// silence has marked it blind.
    pub fn is_stream_reliable(&self) -> bool {
        (self.stream_active || self.stream_connected) && self.stream_blind.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DriveSnapshot {
    pub timestamp_ms: Option<i64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub speed_kmh: Option<i16>,
    pub power_kw: Option<i16>,
    pub heading: Option<i32>,
    pub shift_state: Option<String>,
    pub active_route_destination: Option<String>,
    pub active_route_latitude: Option<f64>,
    pub active_route_longitude: Option<f64>,
    pub active_route_energy_at_arrival: Option<f64>,
    pub active_route_miles_to_arrival: Option<f64>,
    pub active_route_minutes_to_arrival: Option<f64>,
    pub active_route_traffic_minutes_delay: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChargeSnapshot {
    pub timestamp_ms: Option<i64>,
    pub charging_state: Option<String>,
    pub battery_level: Option<i16>,
    pub usable_battery_level: Option<i16>,
    pub ideal_battery_range_km: Option<f64>,
    pub est_battery_range_km: Option<f64>,
    pub rated_battery_range_km: Option<f64>,
    pub charge_energy_added: Option<f64>,
    pub charger_power: Option<i16>,
    pub charger_actual_current: Option<i16>,
    pub charger_phases: Option<i16>,
    pub charger_pilot_current: Option<i16>,
    pub charger_voltage: Option<i16>,
    pub fast_charger_present: Option<bool>,
    pub conn_charge_cable: Option<String>,
    pub fast_charger_brand: Option<String>,
    pub fast_charger_type: Option<String>,
    pub not_enough_power_to_heat: Option<bool>,
    pub battery_heater_on: Option<bool>,
    pub charge_port_door_open: Option<bool>,
    pub charge_limit_soc: Option<i16>,
    pub charge_current_request: Option<i16>,
    pub charge_current_request_max: Option<i16>,
    pub scheduled_charging_start_time: Option<i64>,
    pub time_to_full_charge: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VehicleDataSnapshot {
    pub display_name: Option<String>,
    pub timestamp_ms: Option<i64>,
    pub odometer_km: Option<f64>,
    pub outside_temp: Option<f64>,
    pub inside_temp: Option<f64>,
    pub is_climate_on: Option<bool>,
    pub is_preconditioning: Option<bool>,
    pub is_rear_defroster_on: Option<bool>,
    pub is_front_defroster_on: Option<bool>,
    pub fan_status: Option<i32>,
    pub driver_temp_setting: Option<f64>,
    pub passenger_temp_setting: Option<f64>,
    pub battery_heater: Option<bool>,
    pub battery_heater_no_power: Option<bool>,
    pub climate_keeper_mode: Option<String>,
    pub locked: Option<bool>,
    pub sentry_mode: Option<bool>,
    pub is_user_present: Option<bool>,
    pub doors_open: bool,
    pub trunk_open: bool,
    pub frunk_open: bool,
    pub windows_open: bool,
    pub driver_front_door_open: Option<bool>,
    pub driver_rear_door_open: Option<bool>,
    pub passenger_front_door_open: Option<bool>,
    pub passenger_rear_door_open: Option<bool>,
    pub driver_front_window_open: Option<bool>,
    pub driver_rear_window_open: Option<bool>,
    pub passenger_front_window_open: Option<bool>,
    pub passenger_rear_window_open: Option<bool>,
    pub service_mode: Option<bool>,
    pub center_display_state: Option<i32>,
    pub car_version: Option<String>,
    pub update_status: Option<String>,
    pub update_version: Option<String>,
    pub download_perc: Option<i16>,
    pub install_perc: Option<i16>,
    pub tpms_pressure_fl: Option<f64>,
    pub tpms_pressure_fr: Option<f64>,
    pub tpms_pressure_rl: Option<f64>,
    pub tpms_pressure_rr: Option<f64>,
    pub tpms_soft_warning_fl: Option<bool>,
    pub tpms_soft_warning_fr: Option<bool>,
    pub tpms_soft_warning_rl: Option<bool>,
    pub tpms_soft_warning_rr: Option<bool>,
    pub drive: DriveSnapshot,
    pub charge: ChargeSnapshot,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StreamSnapshot {
    pub timestamp_ms: i64,
    pub speed_kmh: Option<i16>,
    pub odometer_km: Option<f64>,
    pub soc: Option<i16>,
    pub elevation_m: Option<i16>,
    pub heading: Option<i32>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub power_kw: Option<i16>,
    pub shift_state: Option<String>,
    pub rated_range_km: Option<f64>,
    pub est_range_km: Option<f64>,
}

#[derive(Clone, Debug)]
pub enum InputEvent {
    FetchTick,
    StorePositionTick,
    VehicleSummary {
        api_state: String,
        display_name: Option<String>,
    },
    VehicleData(Box<VehicleDataSnapshot>),
    IncompleteVehicleData,
    VehicleOffline,
    VehicleOnline(Box<VehicleDataSnapshot>),
    StreamConnected,
    StreamBlind(StreamBlindReason),
    StreamStopped,
    StreamFrame(StreamSnapshot),
    StreamVehicleOffline,
    StreamInactive,
    SuspendLogging,
    ResumeLogging,
    ApiError {
        retry_after_sec: Option<u64>,
        in_service: bool,
        unauthorized: bool,
    },
    DriveStarted {
        drive_id: i32,
    },
    ChargingStarted {
        charging_id: i32,
    },
    UpdateStarted {
        update_id: i32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Non-waking poll (`GET /api/1/vehicles/{eid}`).
    PollVehicleSummary,
    /// Full telemetry poll (`GET /api/1/vehicles/{eid}/vehicle_data`).
    /// NEVER emitted when state is Suspended, Asleep, or Offline (except confirmed real streaming wakeup).
    FetchVehicleData,
    ScheduleFetch { after_ms: u64 },
    ConnectStream,
    DisconnectStream,
    RecordDbState { status: DbStateKind, ts_ms: Option<i64> },
    StartDrive {
        ts_ms: Option<i64>,
        initial_frame: Option<Box<StreamSnapshot>>,
    },
    RecordPosition { drive_id: Option<i32> },
    RecordStreamPosition { drive_id: Option<i32>, frame: Box<StreamSnapshot> },
    CloseDrive { drive_id: i32 },
    RecordOfflineCharge {
        start_snapshot: Box<VehicleDataSnapshot>,
        end_snapshot: Box<VehicleDataSnapshot>,
    },
    StartCharging { ts_ms: Option<i64> },
    RecordCharge { charging_id: i32 },
    CompleteCharging { charging_id: i32 },
    StartUpdate { ts_ms: Option<i64> },
    FinishUpdate { update_id: i32, version: Option<String>, ts_ms: Option<i64> },
    CancelUpdate { update_id: i32 },
    FlushPositions,
    BroadcastSummary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbStateKind {
    Online,
    Asleep,
    Offline,
}

pub type Effects = SmallVec<[Effect; 8]>;

/// Rejects non-finite, zero/negative, out-of-range (`> 5_000_000 km`), or backward-jumping
/// (`raw + 1.0 < prev`) odometer telemetry caused by transient CAN/MCU glitches.
pub fn sanitize_odometer_km(prev: Option<f64>, raw: Option<f64>) -> Option<f64> {
    let o = raw?;
    if !o.is_finite() || o <= 0.0 || o > 5_000_000.0 {
        return None;
    }
    if let Some(last) = prev
        && last.is_finite()
        && o + 1.0 < last
    {
        return None;
    }
    Some(o)
}
