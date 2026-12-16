use serde::{Deserialize, Serialize};

use crate::types::{VehicleDataSnapshot, VehiclePhase, VehicleState};

/// Complete vehicle telemetry & state snapshot broadcast to MQTT and `/ws/live`.
/// Field names match upstream `TeslaMate.Mqtt.PubSub.VehicleSubscriber` `@simple_values`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VehicleSummary {
    pub car_id: i16,
    pub vin: String,
    pub display_name: Option<String>,
    pub state: String,
    pub since_unix_ms: i64,
    pub healthy: bool,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub heading: Option<i32>,
    pub elevation: Option<i16>,
    pub speed: Option<i16>,
    pub power: Option<i16>,
    pub odometer: Option<f64>,
    pub shift_state: Option<String>,
    pub battery_level: Option<i16>,
    pub usable_battery_level: Option<i16>,
    pub ideal_battery_range_km: Option<f64>,
    pub est_battery_range_km: Option<f64>,
    pub rated_battery_range_km: Option<f64>,
    pub charging_state: Option<String>,
    pub charge_energy_added: Option<f64>,
    pub charger_power: Option<i16>,
    pub charger_phases: Option<i16>,
    pub charger_actual_current: Option<i16>,
    pub charger_voltage: Option<i16>,
    pub charge_port_door_open: Option<bool>,
    pub plugged_in: Option<bool>,
    pub scheduled_charging_start_time: Option<i64>,
    pub charge_limit_soc: Option<i16>,
    pub time_to_full_charge: Option<f64>,
    pub charge_current_request: Option<i16>,
    pub charge_current_request_max: Option<i16>,
    pub outside_temp: Option<f64>,
    pub inside_temp: Option<f64>,
    pub is_climate_on: Option<bool>,
    pub is_preconditioning: Option<bool>,
    pub climate_keeper_mode: Option<String>,
    pub locked: Option<bool>,
    pub sentry_mode: Option<bool>,
    pub is_user_present: Option<bool>,
    pub doors_open: Option<bool>,
    pub driver_front_door_open: Option<bool>,
    pub driver_rear_door_open: Option<bool>,
    pub passenger_front_door_open: Option<bool>,
    pub passenger_rear_door_open: Option<bool>,
    pub windows_open: Option<bool>,
    pub driver_front_window_open: Option<bool>,
    pub driver_rear_window_open: Option<bool>,
    pub passenger_front_window_open: Option<bool>,
    pub passenger_rear_window_open: Option<bool>,
    pub trunk_open: Option<bool>,
    pub frunk_open: Option<bool>,
    pub service_mode: Option<bool>,
    pub center_display_state: Option<i32>,
    pub version: Option<String>,
    pub update_available: Option<bool>,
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
    pub model: Option<String>,
    pub trim_badging: Option<String>,
    pub exterior_color: Option<String>,
    pub wheel_type: Option<String>,
    pub spoiler_type: Option<String>,
    pub geofence: Option<String>,
    pub active_route_destination: Option<String>,
    pub active_route_latitude: Option<f64>,
    pub active_route_longitude: Option<f64>,
    pub active_route_energy_at_arrival: Option<f64>,
    pub active_route_miles_to_arrival: Option<f64>,
    pub active_route_minutes_to_arrival: Option<f64>,
    pub active_route_traffic_minutes_delay: Option<f64>,
}

impl VehicleSummary {
    pub fn apply_state(&mut self, st: &VehicleState, now_unix_ms: i64) {
        self.state = match st.phase {
            VehiclePhase::Start | VehiclePhase::Online => "online",
            VehiclePhase::Driving => "driving",
            VehiclePhase::Charging => "charging",
            VehiclePhase::Updating => "updating",
            VehiclePhase::Suspended => "suspended",
            VehiclePhase::Asleep => "asleep",
            VehiclePhase::Offline => "offline",
        }
        .to_owned();
        self.healthy = st.healthy;
        self.since_unix_ms = now_unix_ms;
    }

    pub fn apply_vehicle_data(&mut self, d: &VehicleDataSnapshot) {
        if let Some(ref name) = d.display_name
            && !name.is_empty()
        {
            self.display_name = Some(name.clone());
        }
        self.latitude = d.drive.latitude.or(self.latitude);
        self.longitude = d.drive.longitude.or(self.longitude);
        self.heading = d.drive.heading.or(self.heading);
        self.speed = d.drive.speed_kmh.or(self.speed);
        self.power = d.drive.power_kw.or(self.power);
        self.shift_state = d.drive.shift_state.clone();
        self.odometer = d.odometer_km.or(self.odometer);

        self.battery_level = d.charge.battery_level.or(self.battery_level);
        self.usable_battery_level = d.charge.usable_battery_level.or(self.usable_battery_level);
        self.ideal_battery_range_km = d.charge.ideal_battery_range_km.or(self.ideal_battery_range_km);
        self.est_battery_range_km = d.charge.est_battery_range_km.or(self.est_battery_range_km);
        self.rated_battery_range_km = d.charge.rated_battery_range_km.or(self.rated_battery_range_km);
        self.charging_state = d.charge.charging_state.clone();
        self.charge_energy_added = d.charge.charge_energy_added.or(self.charge_energy_added);
        self.charger_power = d.charge.charger_power;
        self.charger_phases = d.charge.charger_phases;
        self.charger_actual_current = d.charge.charger_actual_current;
        self.charger_voltage = d.charge.charger_voltage;
        self.charge_port_door_open = d.charge.charge_port_door_open;
        self.plugged_in = d
            .charge
            .conn_charge_cable
            .as_deref()
            .map(|c| c != "<invalid>" && !c.is_empty())
            .or(d.charge.charge_port_door_open);
        self.scheduled_charging_start_time = d.charge.scheduled_charging_start_time;
        self.charge_limit_soc = d.charge.charge_limit_soc;
        self.time_to_full_charge = d.charge.time_to_full_charge;
        self.charge_current_request = d.charge.charge_current_request;
        self.charge_current_request_max = d.charge.charge_current_request_max;

        self.outside_temp = d.outside_temp.or(self.outside_temp);
        self.inside_temp = d.inside_temp.or(self.inside_temp);
        self.is_climate_on = d.is_climate_on;
        self.is_preconditioning = d.is_preconditioning;
        self.climate_keeper_mode = d.climate_keeper_mode.clone();

        self.locked = d.locked;
        self.sentry_mode = d.sentry_mode;
        self.is_user_present = d.is_user_present;
        self.doors_open = Some(d.doors_open);
        self.driver_front_door_open = d.driver_front_door_open;
        self.driver_rear_door_open = d.driver_rear_door_open;
        self.passenger_front_door_open = d.passenger_front_door_open;
        self.passenger_rear_door_open = d.passenger_rear_door_open;
        self.windows_open = Some(d.windows_open);
        self.driver_front_window_open = d.driver_front_window_open;
        self.driver_rear_window_open = d.driver_rear_window_open;
        self.passenger_front_window_open = d.passenger_front_window_open;
        self.passenger_rear_window_open = d.passenger_rear_window_open;
        self.trunk_open = Some(d.trunk_open);
        self.frunk_open = Some(d.frunk_open);
        self.service_mode = d.service_mode;
        self.center_display_state = d.center_display_state;

        if let Some(ref v) = d.car_version {
            self.version = v.split(' ').next().map(ToOwned::to_owned);
        }
        self.update_available = d
            .update_status
            .as_deref()
            .map(|s| matches!(s, "available" | "scheduled" | "downloading" | "installing"));
        self.update_version = d.update_version.clone();
        self.download_perc = d.download_perc;
        self.install_perc = d.install_perc;

        self.tpms_pressure_fl = d.tpms_pressure_fl.or(self.tpms_pressure_fl);
        self.tpms_pressure_fr = d.tpms_pressure_fr.or(self.tpms_pressure_fr);
        self.tpms_pressure_rl = d.tpms_pressure_rl.or(self.tpms_pressure_rl);
        self.tpms_pressure_rr = d.tpms_pressure_rr.or(self.tpms_pressure_rr);
        self.tpms_soft_warning_fl = d.tpms_soft_warning_fl;
        self.tpms_soft_warning_fr = d.tpms_soft_warning_fr;
        self.tpms_soft_warning_rl = d.tpms_soft_warning_rl;
        self.tpms_soft_warning_rr = d.tpms_soft_warning_rr;

        self.active_route_destination = d.drive.active_route_destination.clone();
        self.active_route_latitude = d.drive.active_route_latitude;
        self.active_route_longitude = d.drive.active_route_longitude;
        self.active_route_energy_at_arrival = d.drive.active_route_energy_at_arrival;
        self.active_route_miles_to_arrival = d.drive.active_route_miles_to_arrival;
        self.active_route_minutes_to_arrival = d.drive.active_route_minutes_to_arrival;
        self.active_route_traffic_minutes_delay = d.drive.active_route_traffic_minutes_delay;
    }
}
