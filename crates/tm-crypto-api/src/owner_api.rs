use serde::{Deserialize, Serialize};

use crate::error::{ApiError, Result};
use crate::oauth::owner_base_for_token;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DriveState {
    pub timestamp: Option<i64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub speed: Option<f64>,
    pub power: Option<f64>,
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChargeState {
    pub timestamp: Option<i64>,
    pub charging_state: Option<String>,
    pub battery_level: Option<i16>,
    pub usable_battery_level: Option<i16>,
    pub ideal_battery_range: Option<f64>,
    pub est_battery_range: Option<f64>,
    pub battery_range: Option<f64>,
    pub charge_energy_added: Option<f64>,
    pub charger_power: Option<f64>,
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ClimateState {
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
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SoftwareUpdate {
    pub status: Option<String>,
    pub version: Option<String>,
    pub download_perc: Option<i16>,
    pub install_perc: Option<i16>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VehicleState {
    pub timestamp: Option<i64>,
    pub odometer: Option<f64>,
    pub locked: Option<bool>,
    pub sentry_mode: Option<bool>,
    pub is_user_present: Option<bool>,
    pub car_version: Option<String>,
    pub center_display_state: Option<i32>,
    pub service_mode: Option<bool>,
    pub df: Option<i32>,
    pub dr: Option<i32>,
    pub pf: Option<i32>,
    pub pr: Option<i32>,
    pub ft: Option<i32>,
    pub rt: Option<i32>,
    pub fd_window: Option<i32>,
    pub rd_window: Option<i32>,
    pub fp_window: Option<i32>,
    pub rp_window: Option<i32>,
    pub sun_roof_state: Option<String>,
    pub sun_roof_percent_open: Option<i32>,
    pub tpms_pressure_fl: Option<f64>,
    pub tpms_pressure_fr: Option<f64>,
    pub tpms_pressure_rl: Option<f64>,
    pub tpms_pressure_rr: Option<f64>,
    pub tpms_soft_warning_fl: Option<bool>,
    pub tpms_soft_warning_fr: Option<bool>,
    pub tpms_soft_warning_rl: Option<bool>,
    pub tpms_soft_warning_rr: Option<bool>,
    pub software_update: Option<SoftwareUpdate>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VehicleConfig {
    pub car_type: Option<String>,
    pub trim_badging: Option<String>,
    pub exterior_color: Option<String>,
    pub wheel_type: Option<String>,
    pub spoiler_type: Option<String>,
    pub sun_roof_installed: Option<i32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ApiVehicle {
    pub id: i64,
    pub vehicle_id: i64,
    pub vin: String,
    pub display_name: Option<String>,
    pub state: String,
    #[serde(default)]
    pub in_service: bool,
    pub drive_state: Option<DriveState>,
    pub charge_state: Option<ChargeState>,
    pub climate_state: Option<ClimateState>,
    pub vehicle_state: Option<VehicleState>,
    pub vehicle_config: Option<VehicleConfig>,
}

#[derive(Deserialize)]
struct ApiResponse<T> {
    response: T,
}

/// Abstract telemetry source trait (Issue #5921): supports Owner API polling,
/// Streaming WS, and future Fleet Telemetry implementations cleanly.
pub trait TelemetrySource: Send + Sync {
    fn list_vehicles(
        &self,
        access_token: &str,
    ) -> impl std::future::Future<Output = Result<Vec<ApiVehicle>>> + Send;

    /// Lightweight non-waking poll (`/api/1/vehicles/{eid}`).
    fn get_vehicle(
        &self,
        access_token: &str,
        eid: i64,
    ) -> impl std::future::Future<Output = Result<ApiVehicle>> + Send;

    /// Full vehicle_data poll (`/api/1/vehicles/{eid}/vehicle_data`).
    /// Must ONLY be called when `tm-core` permits it.
    fn get_vehicle_data(
        &self,
        access_token: &str,
        eid: i64,
    ) -> impl std::future::Future<Output = Result<ApiVehicle>> + Send;
}

#[derive(Clone)]
pub struct OwnerApiClient {
    http: reqwest::Client,
    base_url_override: Option<String>,
}

impl OwnerApiClient {
    pub fn new(http: reqwest::Client, base_url_override: Option<String>) -> Self {
        Self {
            http,
            base_url_override,
        }
    }

    fn base_url<'a>(&'a self, token: &str) -> &'a str {
        self.base_url_override
            .as_deref()
            .unwrap_or_else(|| owner_base_for_token(token))
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        access_token: &str,
        path: &str,
    ) -> Result<T> {
        let url = format!("{}{}", self.base_url(access_token), path);
        let resp = self
            .http
            .get(&url)
            .bearer_auth(access_token)
            .header(reqwest::header::USER_AGENT, "TeslaMate-RS/0.1")
            .send()
            .await?;

        let status = resp.status();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(60);

        match status.as_u16() {
            200..=299 => {
                let wrapped: ApiResponse<T> = resp.json().await?;
                Ok(wrapped.response)
            }
            401 => Err(ApiError::Unauthorized),
            404 => Err(ApiError::VehicleNotFound),
            405 => Err(ApiError::VehicleInService),
            408 => Err(ApiError::VehicleUnavailable),
            429 => Err(ApiError::TooManyRequests(retry_after)),
            code => {
                let body = resp.text().await.unwrap_or_default();
                Err(ApiError::Unexpected { status: code, body })
            }
        }
    }
}

impl TelemetrySource for OwnerApiClient {
    async fn list_vehicles(&self, access_token: &str) -> Result<Vec<ApiVehicle>> {
        self.get_json(access_token, "/api/1/vehicles").await
    }

    async fn get_vehicle(&self, access_token: &str, eid: i64) -> Result<ApiVehicle> {
        let v: ApiVehicle = self
            .get_json(access_token, &format!("/api/1/vehicles/{eid}"))
            .await?;
        if v.in_service {
            return Err(ApiError::VehicleInService);
        }
        Ok(v)
    }

    async fn get_vehicle_data(&self, access_token: &str, eid: i64) -> Result<ApiVehicle> {
        let v: ApiVehicle = self
            .get_json(
                access_token,
                &format!(
                    "/api/1/vehicles/{eid}/vehicle_data?endpoints=charge_state%3Bclimate_state%3Bdrive_state%3Bvehicle_config%3Bvehicle_state"
                ),
            )
            .await?;
        if v.in_service {
            return Err(ApiError::VehicleInService);
        }
        Ok(v)
    }
}
