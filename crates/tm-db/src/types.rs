use chrono::NaiveDateTime;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "preferred_range", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum PreferredRange {
    Ideal,
    Rated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "unit_of_length", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum LengthUnit {
    Km,
    Mi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "unit_of_temperature")]
pub enum TemperatureUnit {
    #[sqlx(rename = "C")]
    #[serde(rename = "C")]
    Celsius,
    #[sqlx(rename = "F")]
    #[serde(rename = "F")]
    Fahrenheit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "unit_of_pressure", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum PressureUnit {
    Bar,
    Psi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "billing_type", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum BillingType {
    PerKwh,
    PerMinute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "states_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum StateStatus {
    Online,
    Offline,
    Asleep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct GlobalSettings {
    pub id: i64,
    pub unit_of_length: LengthUnit,
    pub unit_of_temperature: TemperatureUnit,
    pub unit_of_pressure: PressureUnit,
    pub preferred_range: PreferredRange,
    pub base_url: Option<String>,
    pub grafana_url: Option<String>,
    pub language: String,
    pub theme_mode: String,
    pub inserted_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct CarSettingsRow {
    pub id: i64,
    pub suspend_min: i32,
    pub suspend_after_idle_min: i32,
    pub req_not_unlocked: bool,
    pub free_supercharging: bool,
    pub use_streaming_api: bool,
    pub enabled: bool,
    pub lfp_battery: bool,
    pub usable_kwh_new: Option<Decimal>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct CarRow {
    pub id: i16,
    pub eid: i64,
    pub vid: i64,
    pub vin: String,
    pub name: Option<String>,
    pub model: Option<String>,
    pub efficiency: Option<f64>,
    pub trim_badging: Option<String>,
    pub marketing_name: Option<String>,
    pub exterior_color: Option<String>,
    pub spoiler_type: Option<String>,
    pub wheel_type: Option<String>,
    pub display_priority: i16,
    pub settings_id: i64,
    pub inserted_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CarWithSettings {
    pub car: CarRow,
    pub settings: CarSettingsRow,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct GeofenceRow {
    pub id: i32,
    pub name: String,
    pub latitude: Decimal,
    pub longitude: Decimal,
    pub radius: i16,
    pub cost_per_unit: Option<Decimal>,
    pub session_fee: Option<Decimal>,
    pub billing_type: BillingType,
    pub inserted_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct TokenRow {
    pub id: i32,
    pub refresh: Option<Vec<u8>>,
    pub access: Option<Vec<u8>>,
    pub inserted_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct StateRow {
    pub id: i32,
    pub state: StateStatus,
    pub start_date: NaiveDateTime,
    pub end_date: Option<NaiveDateTime>,
    pub car_id: i16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct DriveRow {
    pub id: i32,
    pub car_id: i16,
    pub start_date: NaiveDateTime,
    pub end_date: Option<NaiveDateTime>,
    pub start_position_id: Option<i32>,
    pub end_position_id: Option<i32>,
    pub start_address_id: Option<i32>,
    pub end_address_id: Option<i32>,
    pub start_geofence_id: Option<i32>,
    pub end_geofence_id: Option<i32>,
    pub outside_temp_avg: Option<Decimal>,
    pub inside_temp_avg: Option<Decimal>,
    pub speed_max: Option<i16>,
    pub power_max: Option<i16>,
    pub power_min: Option<i16>,
    pub start_ideal_range_km: Option<Decimal>,
    pub end_ideal_range_km: Option<Decimal>,
    pub start_rated_range_km: Option<Decimal>,
    pub end_rated_range_km: Option<Decimal>,
    pub start_km: Option<f64>,
    pub end_km: Option<f64>,
    pub distance: Option<f64>,
    pub duration_min: Option<i16>,
    pub ascent: Option<i16>,
    pub descent: Option<i16>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct ChargingProcessRow {
    pub id: i32,
    pub start_date: NaiveDateTime,
    pub end_date: Option<NaiveDateTime>,
    pub charge_energy_added: Option<Decimal>,
    pub charge_energy_used: Option<Decimal>,
    pub start_ideal_range_km: Option<Decimal>,
    pub end_ideal_range_km: Option<Decimal>,
    pub start_rated_range_km: Option<Decimal>,
    pub end_rated_range_km: Option<Decimal>,
    pub start_battery_level: Option<i16>,
    pub end_battery_level: Option<i16>,
    pub duration_min: Option<i16>,
    pub outside_temp_avg: Option<Decimal>,
    pub car_id: i16,
    pub position_id: i32,
    pub address_id: Option<i32>,
    pub geofence_id: Option<i32>,
    pub cost: Option<Decimal>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewCharge {
    pub date: NaiveDateTime,
    pub battery_heater_on: Option<bool>,
    pub battery_level: Option<i16>,
    pub usable_battery_level: Option<i16>,
    pub charge_energy_added: Decimal,
    pub charger_actual_current: Option<i16>,
    pub charger_phases: Option<i16>,
    pub charger_pilot_current: Option<i16>,
    pub charger_power: i16,
    pub charger_voltage: Option<i16>,
    pub fast_charger_present: Option<bool>,
    pub conn_charge_cable: Option<String>,
    pub fast_charger_brand: Option<String>,
    pub fast_charger_type: Option<String>,
    pub ideal_battery_range_km: Decimal,
    pub rated_battery_range_km: Option<Decimal>,
    pub not_enough_power_to_heat: Option<bool>,
    pub outside_temp: Option<Decimal>,
    pub battery_heater: Option<bool>,
    pub battery_heater_no_power: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct UpdateRow {
    pub id: i32,
    pub start_date: NaiveDateTime,
    pub end_date: Option<NaiveDateTime>,
    pub version: Option<String>,
    pub car_id: i16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct AddressRow {
    pub id: i32,
    pub display_name: Option<String>,
    pub latitude: Option<Decimal>,
    pub longitude: Option<Decimal>,
    pub name: Option<String>,
    pub house_number: Option<String>,
    pub road: Option<String>,
    pub neighbourhood: Option<String>,
    pub city: Option<String>,
    pub county: Option<String>,
    pub postcode: Option<String>,
    pub state: Option<String>,
    pub state_district: Option<String>,
    pub country: Option<String>,
    pub osm_id: Option<i64>,
    pub osm_type: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct AccountRow {
    pub id: i32,
    pub label: String,
    pub region: String,
    pub access: Option<Vec<u8>>,
    pub refresh: Option<Vec<u8>>,
    pub enabled: bool,
    pub is_primary: bool,
    pub last_synced_at: Option<NaiveDateTime>,
    pub last_error: Option<String>,
    pub inserted_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct CarAccountRow {
    pub car_id: i16,
    pub account_id: i32,
    pub remote_eid: i64,
    pub manual_override: bool,
    pub last_seen_at: NaiveDateTime,
}
