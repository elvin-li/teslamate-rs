use serde::{Deserialize, Deserializer, Serialize};

use tracing::warn;

use crate::error::{ApiError, Result};
use crate::oauth::owner_base_for_token;

fn default_unknown_state() -> String {
    "unknown".to_owned()
}

fn deserialize_null_string_unknown<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_else(default_unknown_state))
}

fn deserialize_null_bool_false<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<bool>::deserialize(deserializer)?.unwrap_or(false))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DriveState {
    pub timestamp: Option<i64>,
    pub gps_as_of: Option<i64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub native_latitude: Option<f64>,
    pub native_longitude: Option<f64>,
    pub native_location_supported: Option<i32>,
    pub native_type: Option<String>,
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
    pub vehicle_name: Option<String>,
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
    #[serde(default = "default_unknown_state", deserialize_with = "deserialize_null_string_unknown")]
    pub state: String,
    #[serde(default, deserialize_with = "deserialize_null_bool_false")]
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

/// Abstract telemetry source trait supporting Owner API polling,
/// Streaming WS, and Fleet Telemetry implementations cleanly.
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
            .header(reqwest::header::USER_AGENT, concat!("TeslaMate-RS/", env!("CARGO_PKG_VERSION")))
            .send()
            .await?;

        let status = resp.status();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_retry_after_header)
            .unwrap_or(300);

        match status.as_u16() {
            200..=299 => {
                let wrapped: ApiResponse<T> = resp.json().await?;
                Ok(wrapped.response)
            }
            401 => Err(ApiError::Unauthorized),
            403 => {
                let body = resp.text().await.unwrap_or_default();
                if body.contains("EXCEEDED_LIMIT") {
                    Err(ApiError::TooManyRequests(900))
                } else {
                    Err(ApiError::Unexpected {
                        status: 403,
                        body: trunc_body(&body),
                    })
                }
            }
            404 => Err(ApiError::VehicleNotFound),
            405 => Err(ApiError::VehicleInService),
            408 => Err(ApiError::VehicleUnavailable),
            429 => Err(ApiError::TooManyRequests(retry_after)),
            code => {
                let body = resp.text().await.unwrap_or_default();
                Err(ApiError::Unexpected {
                    status: code,
                    body: trunc_body(&body),
                })
            }
        }
    }
}

fn parse_retry_after_header(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(secs.clamp(1, 86_400));
    }
    let target = httpdate::parse_http_date(trimmed).ok()?;
    let secs = target
        .duration_since(std::time::SystemTime::now())
        .map(|d| d.as_secs())
        .unwrap_or(1);
    Some(secs.clamp(1, 86_400))
}

fn trunc_body(s: &str) -> String {
    const MAX: usize = 512;
    if s.len() <= MAX {
        return s.to_owned();
    }
    let mut end = MAX;
    while !s.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    s[..end].to_owned()
}

pub fn parse_products_vehicles(items: Vec<serde_json::Value>) -> Vec<ApiVehicle> {
    items
        .into_iter()
        .filter(|v| v.get("vehicle_id").is_some_and(|id| !id.is_null()))
        .filter_map(|v| match serde_json::from_value::<ApiVehicle>(v) {
            Ok(car) => Some(car),
            Err(err) => {
                warn!(error = %err, "skipping unparseable vehicle entry in /api/1/products");
                None
            }
        })
        .collect()
}

impl TelemetrySource for OwnerApiClient {
    async fn list_vehicles(&self, access_token: &str) -> Result<Vec<ApiVehicle>> {
        let items: Vec<serde_json::Value> = self.get_json(access_token, "/api/1/products").await?;
        Ok(parse_products_vehicles(items))
    }

    async fn get_vehicle(&self, access_token: &str, eid: i64) -> Result<ApiVehicle> {
        self.get_json(access_token, &format!("/api/1/vehicles/{eid}"))
            .await
    }

    async fn get_vehicle_data(&self, access_token: &str, eid: i64) -> Result<ApiVehicle> {
        self.get_json(
            access_token,
            &format!(
                "/api/1/vehicles/{eid}/vehicle_data?endpoints=charge_state%3Bclimate_state%3Bclosures_state%3Bdrive_state%3Bgui_settings%3Blocation_data%3Bvehicle_config%3Bvehicle_state%3Bvehicle_data_combo"
            ),
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_products_payload_keeping_only_vehicles() {
        let raw = serde_json::json!([
            {
                "energy_site_id": 123456,
                "resource_type": "solar",
                "site_name": "Home"
            },
            {
                "id": 100000000000001_i64,
                "vehicle_id": 200000000000002_i64,
                "vin": "LRWYGCEK3SC000001",
                "display_name": "Demo Y",
                "state": "online",
                "in_service": false
            }
        ]);
        let items = raw.as_array().unwrap().clone();
        let cars = parse_products_vehicles(items);
        assert_eq!(cars.len(), 1);
        assert_eq!(cars[0].id, 100000000000001_i64);
        assert_eq!(cars[0].vehicle_id, 200000000000002_i64);
        assert_eq!(cars[0].display_name.as_deref(), Some("Demo Y"));
    }

    #[test]
    fn deserializes_drive_state_with_native_location_fields() {
        let raw = serde_json::json!({
            "timestamp": 1700000000123_i64,
            "gps_as_of": 1700000000_i64,
            "latitude": 31.2304,
            "longitude": 121.4737,
            "native_latitude": 31.2285,
            "native_longitude": 121.4782,
            "native_location_supported": 1,
            "native_type": "wgs",
            "heading": 180,
            "speed": 42.0,
            "power": 15.0,
            "shift_state": "D"
        });
        let ds: DriveState = serde_json::from_value(raw).unwrap();
        assert_eq!(ds.latitude, Some(31.2304));
        assert_eq!(ds.longitude, Some(121.4737));
        assert_eq!(ds.native_latitude, Some(31.2285));
        assert_eq!(ds.native_longitude, Some(121.4782));
        assert_eq!(ds.native_location_supported, Some(1));
        assert_eq!(ds.native_type.as_deref(), Some("wgs"));
        assert_eq!(ds.gps_as_of, Some(1700000000));
        assert_eq!(ds.heading, Some(180));
        assert_eq!(ds.shift_state.as_deref(), Some("D"));
    }

    #[test]
    fn deserializes_null_state_and_in_service_safely() {
        let raw = serde_json::json!({
            "id": 10,
            "vehicle_id": 20,
            "vin": "5YJ3E1EA1JF000001",
            "state": null,
            "in_service": null
        });
        let car: ApiVehicle = serde_json::from_value(raw).unwrap();
        assert_eq!(car.state, "unknown");
        assert!(!car.in_service);
    }
}
