//! Zero-allocation stationary telemetry deadband filter to prevent unnecessary
//! PostgreSQL WAL writes, MVCC heap growth, and SSD wear while a vehicle is
//! parked/idle (`drive_id.is_none()`), without dropping real state transitions
//! or meaningful sensor changes.

use chrono::NaiveDateTime;
use rust_decimal::Decimal;
use rustc_hash::FxHashMap;

use crate::batcher::NewPosition;

/// Minimum periodic heartbeat interval (seconds) for unchanged stationary positions.
pub const PARKED_HEARTBEAT_SECS: i64 = 300;

#[derive(Clone, Debug)]
struct ParkedBaseline {
    date: NaiveDateTime,
    latitude: Decimal,
    longitude: Decimal,
    odometer: Option<f64>,
    ideal_battery_range_km: Option<Decimal>,
    rated_battery_range_km: Option<Decimal>,
    battery_level: Option<i16>,
    usable_battery_level: Option<i16>,
    outside_temp: Option<Decimal>,
    inside_temp: Option<Decimal>,
    driver_temp_setting: Option<Decimal>,
    passenger_temp_setting: Option<Decimal>,
    fan_status: Option<i32>,
    is_climate_on: Option<bool>,
    is_rear_defroster_on: Option<bool>,
    is_front_defroster_on: Option<bool>,
    battery_heater: Option<bool>,
    battery_heater_on: Option<bool>,
    tpms_pressure_fl: Option<Decimal>,
    tpms_pressure_fr: Option<Decimal>,
    tpms_pressure_rl: Option<Decimal>,
    tpms_pressure_rr: Option<Decimal>,
}

impl ParkedBaseline {
    fn from_pos(p: &NewPosition) -> Self {
        Self {
            date: p.date,
            latitude: p.latitude,
            longitude: p.longitude,
            odometer: p.odometer,
            ideal_battery_range_km: p.ideal_battery_range_km,
            rated_battery_range_km: p.rated_battery_range_km,
            battery_level: p.battery_level,
            usable_battery_level: p.usable_battery_level,
            outside_temp: p.outside_temp,
            inside_temp: p.inside_temp,
            driver_temp_setting: p.driver_temp_setting,
            passenger_temp_setting: p.passenger_temp_setting,
            fan_status: p.fan_status,
            is_climate_on: p.is_climate_on,
            is_rear_defroster_on: p.is_rear_defroster_on,
            is_front_defroster_on: p.is_front_defroster_on,
            battery_heater: p.battery_heater,
            battery_heater_on: p.battery_heater_on,
            tpms_pressure_fl: p.tpms_pressure_fl,
            tpms_pressure_fr: p.tpms_pressure_fr,
            tpms_pressure_rl: p.tpms_pressure_rl,
            tpms_pressure_rr: p.tpms_pressure_rr,
        }
    }
}

fn dec_within(a: Option<Decimal>, b: Option<Decimal>, tol: Decimal) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => (x - y).abs() <= tol,
        _ => false,
    }
}

fn f64_within(a: Option<f64>, b: Option<f64>, tol: f64) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => (x - y).abs() <= tol,
        _ => false,
    }
}

/// Per-vehicle parked telemetry coalescer.
/// - Active drive positions (`drive_id.is_some()`) or moving positions (`speed > 0`)
///   always pass through immediately and clear the stationary baseline.
/// - Stationary positions (`drive_id.is_none()`) with no meaningful metric change
///   within `heartbeat_secs` are suppressed, avoiding redundant SSD writes during
///   Sentry Mode, Camp Mode, or pre-sleep idle windows.
#[derive(Debug)]
pub struct ParkedPositionGate {
    heartbeat_secs: i64,
    baselines: FxHashMap<i16, ParkedBaseline>,
    suppressed_count: u64,
}

impl Default for ParkedPositionGate {
    fn default() -> Self {
        Self::new(PARKED_HEARTBEAT_SECS)
    }
}

impl ParkedPositionGate {
    pub fn new(heartbeat_secs: i64) -> Self {
        Self {
            heartbeat_secs: heartbeat_secs.max(0),
            baselines: FxHashMap::default(),
            suppressed_count: 0,
        }
    }

    pub fn suppressed_count(&self) -> u64 {
        self.suppressed_count
    }

    pub fn reset_car(&mut self, car_id: i16) {
        self.baselines.remove(&car_id);
    }

    /// Returns `true` if `pos` should be written to PostgreSQL, or `false` if it
    /// is an unchanged stationary duplicate within the heartbeat window.
    pub fn should_record(&mut self, pos: &NewPosition) -> bool {
        if pos.drive_id.is_some() || pos.speed.is_some_and(|s| s > 0) {
            self.baselines.remove(&pos.car_id);
            return true;
        }
        if self.heartbeat_secs == 0 {
            return true;
        }

        // Tolerance constants: ~9m GPS jitter, 0.20 km range, 0.5 C temp, 0.05 bar TPMS
        let coord_tol = Decimal::new(80, 6); // 0.000080 deg
        let range_tol = Decimal::new(20, 2); // 0.20 km
        let temp_tol = Decimal::new(5, 1); // 0.5 C
        let tpms_tol = Decimal::new(5, 2); // 0.05 bar

        if let Some(prev) = self.baselines.get(&pos.car_id) {
            let elapsed_secs = (pos.date - prev.date).num_seconds();
            if elapsed_secs >= 0
                && elapsed_secs < self.heartbeat_secs
                && (pos.latitude - prev.latitude).abs() <= coord_tol
                && (pos.longitude - prev.longitude).abs() <= coord_tol
                && f64_within(pos.odometer, prev.odometer, 0.05)
                && pos.battery_level == prev.battery_level
                && pos.usable_battery_level == prev.usable_battery_level
                && dec_within(pos.ideal_battery_range_km, prev.ideal_battery_range_km, range_tol)
                && dec_within(pos.rated_battery_range_km, prev.rated_battery_range_km, range_tol)
                && dec_within(pos.outside_temp, prev.outside_temp, temp_tol)
                && dec_within(pos.inside_temp, prev.inside_temp, temp_tol)
                && dec_within(pos.driver_temp_setting, prev.driver_temp_setting, temp_tol)
                && dec_within(pos.passenger_temp_setting, prev.passenger_temp_setting, temp_tol)
                && pos.fan_status == prev.fan_status
                && pos.is_climate_on == prev.is_climate_on
                && pos.is_rear_defroster_on == prev.is_rear_defroster_on
                && pos.is_front_defroster_on == prev.is_front_defroster_on
                && pos.battery_heater == prev.battery_heater
                && pos.battery_heater_on == prev.battery_heater_on
                && dec_within(pos.tpms_pressure_fl, prev.tpms_pressure_fl, tpms_tol)
                && dec_within(pos.tpms_pressure_fr, prev.tpms_pressure_fr, tpms_tol)
                && dec_within(pos.tpms_pressure_rl, prev.tpms_pressure_rl, tpms_tol)
                && dec_within(pos.tpms_pressure_rr, prev.tpms_pressure_rr, tpms_tol)
            {
                self.suppressed_count = self.suppressed_count.saturating_add(1);
                return false;
            }
        }

        self.baselines.insert(pos.car_id, ParkedBaseline::from_pos(pos));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn sample_parked(sec_offset: i64, soc: i16, climate: bool) -> NewPosition {
        let base = NaiveDate::from_ymd_opt(2026, 12, 22)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap();
        NewPosition {
            date: base + chrono::Duration::seconds(sec_offset),
            latitude: Decimal::new(24479834, 6),
            longitude: Decimal::new(118089425, 6),
            speed: Some(0),
            power: Some(0),
            odometer: Some(12345.6),
            ideal_battery_range_km: Some(Decimal::new(38050, 2)),
            battery_level: Some(soc),
            outside_temp: Some(Decimal::new(220, 1)),
            elevation: Some(12),
            fan_status: Some(0),
            driver_temp_setting: Some(Decimal::new(210, 1)),
            passenger_temp_setting: Some(Decimal::new(210, 1)),
            is_climate_on: Some(climate),
            is_rear_defroster_on: Some(false),
            is_front_defroster_on: Some(false),
            car_id: 1,
            drive_id: None,
            inside_temp: Some(Decimal::new(235, 1)),
            battery_heater: Some(false),
            battery_heater_on: Some(false),
            battery_heater_no_power: None,
            est_battery_range_km: Some(Decimal::new(37000, 2)),
            rated_battery_range_km: Some(Decimal::new(38050, 2)),
            usable_battery_level: Some(soc),
            tpms_pressure_fl: Some(Decimal::new(290, 2)),
            tpms_pressure_fr: Some(Decimal::new(290, 2)),
            tpms_pressure_rl: Some(Decimal::new(290, 2)),
            tpms_pressure_rr: Some(Decimal::new(290, 2)),
        }
    }

    #[test]
    fn suppresses_unchanged_parked_samples_but_passes_changes_and_heartbeats() {
        let mut gate = ParkedPositionGate::new(300);
        assert!(gate.should_record(&sample_parked(0, 80, false)));
        // Identical 15s and 120s later -> suppressed
        assert!(!gate.should_record(&sample_parked(15, 80, false)));
        assert!(!gate.should_record(&sample_parked(120, 80, false)));
        assert_eq!(gate.suppressed_count(), 2);

        // Climate toggles on at 135s -> recorded immediately
        assert!(gate.should_record(&sample_parked(135, 80, true)));
        // Duplicate at 150s -> suppressed
        assert!(!gate.should_record(&sample_parked(150, 80, true)));
        // Fan speed or temp setting or battery_heater change -> recorded immediately
        let mut fan_chg = sample_parked(165, 80, true);
        fan_chg.fan_status = Some(4);
        assert!(gate.should_record(&fan_chg));
        let mut temp_chg = fan_chg.clone();
        temp_chg.date += chrono::Duration::seconds(10);
        temp_chg.driver_temp_setting = Some(Decimal::new(230, 1));
        assert!(gate.should_record(&temp_chg));
        let mut heater_chg = temp_chg.clone();
        heater_chg.date += chrono::Duration::seconds(10);
        heater_chg.battery_heater = Some(true);
        assert!(gate.should_record(&heater_chg));
        // 300s after 185s (485s) -> periodic heartbeat recorded
        let mut hb = heater_chg.clone();
        hb.date += chrono::Duration::seconds(300);
        assert!(gate.should_record(&hb));

        // Active drive position always recorded & clears parked baseline
        let mut driving = sample_parked(500, 80, true);
        driving.drive_id = Some(99);
        assert!(gate.should_record(&driving));
        assert!(gate.should_record(&sample_parked(505, 80, true)));
    }
}
