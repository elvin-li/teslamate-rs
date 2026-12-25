use chrono::{NaiveDateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::error::{DbError, Result};
use crate::types::{
    AddressRow, BillingType, CarRow, CarSettingsRow, CarWithSettings, ChargingProcessRow,
    GeofenceRow, GlobalSettings, LengthUnit, NewCharge, PreferredRange, PressureUnit, StateRow,
    StateStatus, TemperatureUnit, TokenRow, UpdateRow,
};

#[derive(Clone, Debug, Deserialize)]
pub struct SettingsPatch {
    pub unit_of_length: Option<LengthUnit>,
    pub unit_of_temperature: Option<TemperatureUnit>,
    pub unit_of_pressure: Option<PressureUnit>,
    pub preferred_range: Option<PreferredRange>,
    pub base_url: Option<String>,
    pub theme_mode: Option<String>,
    pub language: Option<String>,
}

fn deserialize_double_option<'de, T, D>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CarSettingsPatch {
    pub suspend_min: Option<i32>,
    pub suspend_after_idle_min: Option<i32>,
    pub req_not_unlocked: Option<bool>,
    pub free_supercharging: Option<bool>,
    pub use_streaming_api: Option<bool>,
    pub enabled: Option<bool>,
    pub lfp_battery: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub usable_kwh_new: Option<Option<Decimal>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GeofenceInput {
    pub name: String,
    pub latitude: Decimal,
    pub longitude: Decimal,
    pub radius: i16,
    pub cost_per_unit: Option<Decimal>,
    pub session_fee: Option<Decimal>,
    pub billing_type: BillingType,
}

pub fn validate_geofence_input(input: &GeofenceInput) -> Result<()> {
    if input.name.trim().is_empty() {
        return Err(DbError::Config("geofence name cannot be empty".to_owned()));
    }
    let min_lat = Decimal::from(-90);
    let max_lat = Decimal::from(90);
    let min_lon = Decimal::from(-180);
    let max_lon = Decimal::from(180);
    if input.latitude < min_lat || input.latitude > max_lat {
        return Err(DbError::Config(
            "latitude must be between -90 and 90".to_owned(),
        ));
    }
    if input.longitude < min_lon || input.longitude > max_lon {
        return Err(DbError::Config(
            "longitude must be between -180 and 180".to_owned(),
        ));
    }
    if input.radius <= 0 {
        return Err(DbError::Config(
            "radius must be greater than 0 meters".to_owned(),
        ));
    }
    if input.cost_per_unit.is_some_and(|c| c.is_sign_negative()) {
        return Err(DbError::Config("cost_per_unit must be >= 0".to_owned()));
    }
    if input.session_fee.is_some_and(|f| f.is_sign_negative()) {
        return Err(DbError::Config("session_fee must be >= 0".to_owned()));
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CarUpsert {
    pub eid: i64,
    pub vid: i64,
    pub vin: String,
    pub name: Option<String>,
    pub model: Option<String>,
    pub trim_badging: Option<String>,
    pub marketing_name: Option<String>,
    pub exterior_color: Option<String>,
    pub spoiler_type: Option<String>,
    pub wheel_type: Option<String>,
}

#[derive(Clone, Debug)]
pub struct NewAddress {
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
    pub raw: Option<serde_json::Value>,
    pub osm_id: Option<i64>,
    pub osm_type: Option<String>,
}

pub async fn get_global_settings_conn(conn: &mut sqlx::PgConnection) -> Result<GlobalSettings> {
    let existing: Option<GlobalSettings> = sqlx::query_as(
        "SELECT id, unit_of_length, unit_of_temperature, unit_of_pressure,
                preferred_range, base_url, grafana_url, language, theme_mode,
                inserted_at, updated_at
         FROM public.settings
         ORDER BY id ASC
         LIMIT 1",
    )
    .fetch_optional(&mut *conn)
    .await?;

    if let Some(s) = existing {
        return Ok(s);
    }

    let created: GlobalSettings = sqlx::query_as(
        "INSERT INTO public.settings (inserted_at, updated_at)
         VALUES (NOW() AT TIME ZONE 'UTC', NOW() AT TIME ZONE 'UTC')
         RETURNING id, unit_of_length, unit_of_temperature, unit_of_pressure,
                   preferred_range, base_url, grafana_url, language, theme_mode,
                   inserted_at, updated_at",
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(created)
}

pub async fn get_global_settings(pool: &PgPool) -> Result<GlobalSettings> {
    let mut conn = pool.acquire().await?;
    get_global_settings_conn(&mut conn).await
}

pub async fn update_global_settings(
    pool: &PgPool,
    patch: &SettingsPatch,
) -> Result<GlobalSettings> {
    let current = get_global_settings(pool).await?;
    let row: GlobalSettings = sqlx::query_as(
        "UPDATE public.settings
         SET unit_of_length = COALESCE($2, unit_of_length),
             unit_of_temperature = COALESCE($3, unit_of_temperature),
             unit_of_pressure = COALESCE($4, unit_of_pressure),
             preferred_range = COALESCE($5, preferred_range),
             base_url = COALESCE($6, base_url),
             theme_mode = COALESCE($7, theme_mode),
             language = COALESCE($8, language),
             updated_at = NOW() AT TIME ZONE 'UTC'
         WHERE id = $1
         RETURNING id, unit_of_length, unit_of_temperature, unit_of_pressure,
                   preferred_range, base_url, grafana_url, language, theme_mode,
                   inserted_at, updated_at",
    )
    .bind(current.id)
    .bind(patch.unit_of_length)
    .bind(patch.unit_of_temperature)
    .bind(patch.unit_of_pressure)
    .bind(patch.preferred_range)
    .bind(&patch.base_url)
    .bind(&patch.theme_mode)
    .bind(&patch.language)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

#[derive(sqlx::FromRow)]
struct JoinedCarWithSettingsRow {
    id: i16,
    eid: i64,
    vid: i64,
    vin: String,
    name: Option<String>,
    model: Option<String>,
    efficiency: Option<f64>,
    trim_badging: Option<String>,
    marketing_name: Option<String>,
    exterior_color: Option<String>,
    spoiler_type: Option<String>,
    wheel_type: Option<String>,
    display_priority: i16,
    settings_id: i64,
    inserted_at: NaiveDateTime,
    updated_at: NaiveDateTime,
    cs_id: i64,
    suspend_min: i32,
    suspend_after_idle_min: i32,
    req_not_unlocked: bool,
    free_supercharging: bool,
    use_streaming_api: bool,
    enabled: bool,
    lfp_battery: bool,
    usable_kwh_new: Option<Decimal>,
}

impl From<JoinedCarWithSettingsRow> for CarWithSettings {
    fn from(r: JoinedCarWithSettingsRow) -> Self {
        Self {
            car: CarRow {
                id: r.id,
                eid: r.eid,
                vid: r.vid,
                vin: r.vin,
                name: r.name,
                model: r.model,
                efficiency: r.efficiency,
                trim_badging: r.trim_badging,
                marketing_name: r.marketing_name,
                exterior_color: r.exterior_color,
                spoiler_type: r.spoiler_type,
                wheel_type: r.wheel_type,
                display_priority: r.display_priority,
                settings_id: r.settings_id,
                inserted_at: r.inserted_at,
                updated_at: r.updated_at,
            },
            settings: CarSettingsRow {
                id: r.cs_id,
                suspend_min: r.suspend_min,
                suspend_after_idle_min: r.suspend_after_idle_min,
                req_not_unlocked: r.req_not_unlocked,
                free_supercharging: r.free_supercharging,
                use_streaming_api: r.use_streaming_api,
                enabled: r.enabled,
                lfp_battery: r.lfp_battery,
                usable_kwh_new: r.usable_kwh_new,
            },
        }
    }
}

const LIST_CARS_WITH_SETTINGS_SQL: &str =
    "SELECT c.id, c.eid, c.vid, c.vin, c.name, c.model, c.efficiency, c.trim_badging,
            c.marketing_name, c.exterior_color, c.spoiler_type, c.wheel_type,
            c.display_priority, c.settings_id, c.inserted_at, c.updated_at,
            cs.id AS cs_id, cs.suspend_min, cs.suspend_after_idle_min, cs.req_not_unlocked,
            cs.free_supercharging, cs.use_streaming_api, cs.enabled, cs.lfp_battery, cs.usable_kwh_new
     FROM public.cars c
     JOIN public.car_settings cs ON cs.id = c.settings_id
     ORDER BY c.display_priority ASC, c.id ASC";

pub async fn list_cars_with_settings_conn(
    conn: &mut sqlx::PgConnection,
) -> Result<Vec<CarWithSettings>> {
    let rows: Vec<JoinedCarWithSettingsRow> = sqlx::query_as(LIST_CARS_WITH_SETTINGS_SQL)
        .fetch_all(conn)
        .await?;
    Ok(rows.into_iter().map(CarWithSettings::from).collect())
}

pub async fn list_cars_with_settings(pool: &PgPool) -> Result<Vec<CarWithSettings>> {
    let rows: Vec<JoinedCarWithSettingsRow> = sqlx::query_as(LIST_CARS_WITH_SETTINGS_SQL)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(CarWithSettings::from).collect())
}

pub async fn upsert_car(pool: &PgPool, input: &CarUpsert) -> Result<CarWithSettings> {
    upsert_car_discovered(pool, input, true).await
}

pub async fn upsert_car_discovered(
    pool: &PgPool,
    input: &CarUpsert,
    allow_eid_update: bool,
) -> Result<CarWithSettings> {
    let existing: Option<CarRow> = sqlx::query_as(
        "SELECT id, eid, vid, vin, name, model, efficiency, trim_badging,
                marketing_name, exterior_color, spoiler_type, wheel_type,
                display_priority, settings_id, inserted_at, updated_at
         FROM public.cars
         WHERE vin = $1 OR eid = $2 OR vid = $3
         ORDER BY (vin = $1) DESC
         LIMIT 1",
    )
    .bind(&input.vin)
    .bind(input.eid)
    .bind(input.vid)
    .fetch_optional(pool)
    .await?;

    let car = if let Some(c) = existing {
        let next_eid = if allow_eid_update { input.eid } else { c.eid };
        let next_name = input.name.as_ref().or(c.name.as_ref());
        let next_model = input.model.as_ref().or(c.model.as_ref());
        let next_trim = input.trim_badging.as_ref().or(c.trim_badging.as_ref());
        let next_mkt = input.marketing_name.as_ref().or(c.marketing_name.as_ref());
        let next_color = input.exterior_color.as_ref().or(c.exterior_color.as_ref());
        let next_spoiler = input.spoiler_type.as_ref().or(c.spoiler_type.as_ref());
        let next_wheel = input.wheel_type.as_ref().or(c.wheel_type.as_ref());

        let unchanged = next_eid == c.eid
            && input.vid == c.vid
            && input.vin == c.vin
            && next_name == c.name.as_ref()
            && next_model == c.model.as_ref()
            && next_trim == c.trim_badging.as_ref()
            && next_mkt == c.marketing_name.as_ref()
            && next_color == c.exterior_color.as_ref()
            && next_spoiler == c.spoiler_type.as_ref()
            && next_wheel == c.wheel_type.as_ref();

        if unchanged {
            c
        } else {
            sqlx::query_as(
                "UPDATE public.cars
                 SET eid = CASE WHEN $12 THEN $2 ELSE eid END,
                     vid = $3,
                     vin = $4,
                     name = COALESCE($5, name),
                     model = COALESCE($6, model),
                     trim_badging = COALESCE($7, trim_badging),
                     marketing_name = COALESCE($8, marketing_name),
                     exterior_color = COALESCE($9, exterior_color),
                     spoiler_type = COALESCE($10, spoiler_type),
                     wheel_type = COALESCE($11, wheel_type),
                     updated_at = NOW() AT TIME ZONE 'UTC'
                 WHERE id = $1
                 RETURNING id, eid, vid, vin, name, model, efficiency, trim_badging,
                           marketing_name, exterior_color, spoiler_type, wheel_type,
                           display_priority, settings_id, inserted_at, updated_at",
            )
            .bind(c.id)
            .bind(input.eid)
            .bind(input.vid)
            .bind(&input.vin)
            .bind(&input.name)
            .bind(&input.model)
            .bind(&input.trim_badging)
            .bind(&input.marketing_name)
            .bind(&input.exterior_color)
            .bind(&input.spoiler_type)
            .bind(&input.wheel_type)
            .bind(allow_eid_update)
            .fetch_one(pool)
            .await?
        }
    } else {
        let mut tx = pool.begin().await?;
        let (settings_id,): (i64,) = sqlx::query_as(
            "INSERT INTO public.car_settings DEFAULT VALUES RETURNING id",
        )
        .fetch_one(&mut *tx)
        .await?;

        let car: CarRow = sqlx::query_as(
            "INSERT INTO public.cars (
                eid, vid, vin, name, model, trim_badging, marketing_name,
                exterior_color, spoiler_type, wheel_type, settings_id,
                inserted_at, updated_at
             )
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11,
                     NOW() AT TIME ZONE 'UTC', NOW() AT TIME ZONE 'UTC')
             RETURNING id, eid, vid, vin, name, model, efficiency, trim_badging,
                       marketing_name, exterior_color, spoiler_type, wheel_type,
                       display_priority, settings_id, inserted_at, updated_at",
        )
        .bind(input.eid)
        .bind(input.vid)
        .bind(&input.vin)
        .bind(&input.name)
        .bind(&input.model)
        .bind(&input.trim_badging)
        .bind(&input.marketing_name)
        .bind(&input.exterior_color)
        .bind(&input.spoiler_type)
        .bind(&input.wheel_type)
        .bind(settings_id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        car
    };

    let settings: CarSettingsRow = sqlx::query_as(
        "SELECT id, suspend_min, suspend_after_idle_min, req_not_unlocked,
                free_supercharging, use_streaming_api, enabled, lfp_battery, usable_kwh_new
         FROM public.car_settings
         WHERE id = $1",
    )
    .bind(car.settings_id)
    .fetch_one(pool)
    .await?;

    Ok(CarWithSettings { car, settings })
}

pub async fn update_car_settings(
    pool: &PgPool,
    car_id: i16,
    patch: &CarSettingsPatch,
) -> Result<CarSettingsRow> {
    let update_usable_kwh_new = patch.usable_kwh_new.is_some();
    let usable_kwh_new_val = patch.usable_kwh_new.flatten();

    let row: CarSettingsRow = sqlx::query_as(
        "UPDATE public.car_settings cs
         SET suspend_min = COALESCE($2, cs.suspend_min),
             suspend_after_idle_min = COALESCE($3, cs.suspend_after_idle_min),
             req_not_unlocked = COALESCE($4, cs.req_not_unlocked),
             free_supercharging = COALESCE($5, cs.free_supercharging),
             use_streaming_api = COALESCE($6, cs.use_streaming_api),
             enabled = COALESCE($7, cs.enabled),
             lfp_battery = COALESCE($8, cs.lfp_battery),
             usable_kwh_new = CASE WHEN $9 THEN $10 ELSE cs.usable_kwh_new END
         FROM public.cars c
         WHERE c.id = $1 AND c.settings_id = cs.id
         RETURNING cs.id, cs.suspend_min, cs.suspend_after_idle_min, cs.req_not_unlocked,
                   cs.free_supercharging, cs.use_streaming_api, cs.enabled, cs.lfp_battery, cs.usable_kwh_new",
    )
    .bind(car_id)
    .bind(patch.suspend_min)
    .bind(patch.suspend_after_idle_min)
    .bind(patch.req_not_unlocked)
    .bind(patch.free_supercharging)
    .bind(patch.use_streaming_api)
    .bind(patch.enabled)
    .bind(patch.lfp_battery)
    .bind(update_usable_kwh_new)
    .bind(usable_kwh_new_val)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

const LIST_GEOFENCES_SQL: &str =
    "SELECT id, name, latitude, longitude, radius, cost_per_unit,
            session_fee, billing_type, inserted_at, updated_at
     FROM public.geofences
     ORDER BY name ASC, id ASC";

pub async fn list_geofences_conn(conn: &mut sqlx::PgConnection) -> Result<Vec<GeofenceRow>> {
    Ok(sqlx::query_as(LIST_GEOFENCES_SQL).fetch_all(conn).await?)
}

pub async fn list_geofences(pool: &PgPool) -> Result<Vec<GeofenceRow>> {
    Ok(sqlx::query_as(LIST_GEOFENCES_SQL).fetch_all(pool).await?)
}

/// Synchronizes `drives.start_geofence_id`, `drives.end_geofence_id`, and
/// `charging_processes.geofence_id` against `public.geofences` using PK position lookups
/// (never scanning `public.positions` directly), clears non-manual stale costs on charges
/// whose geofence changed, and backfills flat-rate `cost` on completed unpriced charges.
pub async fn sync_all_geofence_relations(pool: &PgPool) -> Result<()> {
    crate::tariffs::ensure_manual_charge_costs_table(pool).await?;
    let has_geofences: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM public.geofences WHERE radius > 0)")
            .fetch_one(pool)
            .await?;

    if !has_geofences {
        sqlx::query(
            "UPDATE public.drives
             SET start_geofence_id = NULL, end_geofence_id = NULL
             WHERE start_geofence_id IS NOT NULL OR end_geofence_id IS NOT NULL",
        )
        .execute(pool)
        .await?;
        sqlx::query(
            "UPDATE public.charging_processes cp
             SET geofence_id = NULL,
                 cost = CASE
                     WHEN EXISTS (
                         SELECT 1 FROM public.tm_manual_charge_costs m
                         WHERE m.charging_process_id = cp.id
                     ) THEN cp.cost
                     ELSE NULL
                 END
             WHERE cp.geofence_id IS NOT NULL",
        )
        .execute(pool)
        .await?;
        return Ok(());
    }

    sqlx::query(
        "WITH drv_pos AS MATERIALIZED (
             SELECT
                 d.id,
                 d.start_geofence_id,
                 d.end_geofence_id,
                 sp.latitude::float8 AS slat,
                 sp.longitude::float8 AS slon,
                 ep.latitude::float8 AS elat,
                 ep.longitude::float8 AS elon
             FROM public.drives d
             LEFT JOIN public.positions sp ON sp.id = d.start_position_id
             LEFT JOIN public.positions ep ON ep.id = d.end_position_id
         ),
         resolved AS (
             SELECT
                 dp.id,
                 sg.id AS new_start_gid,
                 eg.id AS new_end_gid
             FROM drv_pos dp
             LEFT JOIN LATERAL (
                 SELECT g.id
                 FROM public.geofences g
                 WHERE dp.slat IS NOT NULL AND dp.slon IS NOT NULL
                   AND g.radius > 0
                   AND g.latitude IS NOT NULL AND g.longitude IS NOT NULL
                   AND public.earth_box(public.ll_to_earth(g.latitude::float8, g.longitude::float8), g.radius::float8)
                         @> public.ll_to_earth(dp.slat, dp.slon)
                   AND public.earth_distance(
                         public.ll_to_earth(g.latitude::float8, g.longitude::float8),
                         public.ll_to_earth(dp.slat, dp.slon)
                       ) < g.radius::float8
                 ORDER BY public.earth_distance(
                     public.ll_to_earth(g.latitude::float8, g.longitude::float8),
                     public.ll_to_earth(dp.slat, dp.slon)
                 ) ASC
                 LIMIT 1
             ) sg ON true
             LEFT JOIN LATERAL (
                 SELECT g.id
                 FROM public.geofences g
                 WHERE dp.elat IS NOT NULL AND dp.elon IS NOT NULL
                   AND g.radius > 0
                   AND g.latitude IS NOT NULL AND g.longitude IS NOT NULL
                   AND public.earth_box(public.ll_to_earth(g.latitude::float8, g.longitude::float8), g.radius::float8)
                         @> public.ll_to_earth(dp.elat, dp.elon)
                   AND public.earth_distance(
                         public.ll_to_earth(g.latitude::float8, g.longitude::float8),
                         public.ll_to_earth(dp.elat, dp.elon)
                       ) < g.radius::float8
                 ORDER BY public.earth_distance(
                     public.ll_to_earth(g.latitude::float8, g.longitude::float8),
                     public.ll_to_earth(dp.elat, dp.elon)
                 ) ASC
                 LIMIT 1
             ) eg ON true
             WHERE dp.start_geofence_id IS DISTINCT FROM sg.id
                OR dp.end_geofence_id IS DISTINCT FROM eg.id
         )
         UPDATE public.drives d
         SET start_geofence_id = r.new_start_gid,
             end_geofence_id = r.new_end_gid
         FROM resolved r
         WHERE d.id = r.id",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "WITH cp_pos AS MATERIALIZED (
             SELECT
                 cp.id,
                 cp.geofence_id,
                 p.latitude::float8 AS lat,
                 p.longitude::float8 AS lon
             FROM public.charging_processes cp
             JOIN public.positions p ON p.id = cp.position_id
         ),
         resolved AS (
             SELECT
                 cpp.id,
                 ng.id AS new_gid
             FROM cp_pos cpp
             LEFT JOIN LATERAL (
                 SELECT g.id
                 FROM public.geofences g
                 WHERE cpp.lat IS NOT NULL AND cpp.lon IS NOT NULL
                   AND g.radius > 0
                   AND g.latitude IS NOT NULL AND g.longitude IS NOT NULL
                   AND public.earth_box(public.ll_to_earth(g.latitude::float8, g.longitude::float8), g.radius::float8)
                         @> public.ll_to_earth(cpp.lat, cpp.lon)
                   AND public.earth_distance(
                         public.ll_to_earth(g.latitude::float8, g.longitude::float8),
                         public.ll_to_earth(cpp.lat, cpp.lon)
                       ) < g.radius::float8
                 ORDER BY public.earth_distance(
                     public.ll_to_earth(g.latitude::float8, g.longitude::float8),
                     public.ll_to_earth(cpp.lat, cpp.lon)
                 ) ASC
                 LIMIT 1
             ) ng ON true
             WHERE cpp.geofence_id IS DISTINCT FROM ng.id
         )
         UPDATE public.charging_processes cp
         SET geofence_id = r.new_gid,
             cost = CASE
                 WHEN EXISTS (
                     SELECT 1 FROM public.tm_manual_charge_costs m
                     WHERE m.charging_process_id = cp.id
                 ) THEN cp.cost
                 ELSE NULL
             END
         FROM resolved r
         WHERE cp.id = r.id",
    )
    .execute(pool)
    .await?;

    static HAS_GEOFENCE_TARIFFS: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    static HAS_MANUAL_COSTS: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);

    let has_geofence_tariffs: bool = if HAS_GEOFENCE_TARIFFS.load(std::sync::atomic::Ordering::Relaxed) {
        true
    } else {
        let ok: bool = sqlx::query_scalar("SELECT to_regclass('public.tm_geofence_tariffs') IS NOT NULL")
            .fetch_one(pool)
            .await?;
        if ok {
            HAS_GEOFENCE_TARIFFS.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        ok
    };
    let has_manual_costs: bool = if HAS_MANUAL_COSTS.load(std::sync::atomic::Ordering::Relaxed) {
        true
    } else {
        let ok: bool = sqlx::query_scalar("SELECT to_regclass('public.tm_manual_charge_costs') IS NOT NULL")
            .fetch_one(pool)
            .await?;
        if ok {
            HAS_MANUAL_COSTS.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        ok
    };

    let mut update_sql = String::from(
        "UPDATE public.charging_processes cp
         SET cost = CASE
             WHEN cs.free_supercharging AND EXISTS (
                 SELECT 1 FROM public.charges c
                 WHERE c.charging_process_id = cp.id
                   AND c.charger_power > 0
                   AND (c.fast_charger_brand = 'Tesla' OR c.fast_charger_type LIKE 'Tesla%')
             ) THEN 0
             WHEN g.billing_type = 'per_kwh' THEN
                 round((
                     COALESCE(COALESCE(NULLIF(cp.charge_energy_used, 0), cp.charge_energy_added) * g.cost_per_unit, 0)
                     + CASE
                           WHEN COALESCE(NULLIF(cp.charge_energy_used, 0), cp.charge_energy_added, 0) > 0
                             OR COALESCE(cp.duration_min, 0) > 0
                           THEN COALESCE(g.session_fee, 0)
                           ELSE 0
                       END
                 )::numeric, 2)
             WHEN g.billing_type = 'per_minute' THEN
                 round((
                     COALESCE(cp.duration_min::numeric * g.cost_per_unit, 0)
                     + CASE
                           WHEN COALESCE(cp.duration_min, 0) > 0
                             OR COALESCE(NULLIF(cp.charge_energy_used, 0), cp.charge_energy_added, 0) > 0
                           THEN COALESCE(g.session_fee, 0)
                           ELSE 0
                       END
                 )::numeric, 2)
             ELSE NULL
         END
         FROM public.geofences g,
              public.cars car
              JOIN public.car_settings cs ON cs.id = car.settings_id
         WHERE cp.geofence_id = g.id
           AND car.id = cp.car_id
           AND cp.end_date IS NOT NULL
           AND cp.cost IS NULL
           AND (g.cost_per_unit IS NOT NULL OR g.session_fee IS NOT NULL)",
    );
    if has_manual_costs {
        update_sql.push_str(
            "\n           AND NOT EXISTS (
               SELECT 1 FROM public.tm_manual_charge_costs m
               WHERE m.charging_process_id = cp.id
           )",
        );
    }
    if has_geofence_tariffs {
        update_sql.push_str(
            "\n           AND NOT EXISTS (
               SELECT 1 FROM public.tm_geofence_tariffs t
               WHERE t.geofence_id = g.id
           )",
        );
    }
    sqlx::query(&update_sql).execute(pool).await?;

    Ok(())
}

pub async fn create_geofence(pool: &PgPool, input: &GeofenceInput) -> Result<GeofenceRow> {
    validate_geofence_input(input)?;
    let trimmed_name = input.name.trim();
    let row: GeofenceRow = sqlx::query_as(
        "INSERT INTO public.geofences (
            name, latitude, longitude, radius, cost_per_unit, session_fee,
            billing_type, inserted_at, updated_at
         )
         VALUES ($1, $2, $3, $4, $5, $6, $7, NOW() AT TIME ZONE 'UTC', NOW() AT TIME ZONE 'UTC')
         RETURNING id, name, latitude, longitude, radius, cost_per_unit,
                   session_fee, billing_type, inserted_at, updated_at",
    )
    .bind(trimmed_name)
    .bind(input.latitude)
    .bind(input.longitude)
    .bind(input.radius)
    .bind(input.cost_per_unit)
    .bind(input.session_fee)
    .bind(input.billing_type)
    .fetch_one(pool)
    .await?;
    sync_all_geofence_relations(pool).await?;
    Ok(row)
}

pub async fn update_geofence(
    pool: &PgPool,
    id: i32,
    input: &GeofenceInput,
) -> Result<GeofenceRow> {
    validate_geofence_input(input)?;
    let trimmed_name = input.name.trim();
    let row: GeofenceRow = sqlx::query_as(
        "UPDATE public.geofences
         SET name = $2,
             latitude = $3,
             longitude = $4,
             radius = $5,
             cost_per_unit = $6,
             session_fee = $7,
             billing_type = $8,
             updated_at = NOW() AT TIME ZONE 'UTC'
         WHERE id = $1
         RETURNING id, name, latitude, longitude, radius, cost_per_unit,
                   session_fee, billing_type, inserted_at, updated_at",
    )
    .bind(id)
    .bind(trimmed_name)
    .bind(input.latitude)
    .bind(input.longitude)
    .bind(input.radius)
    .bind(input.cost_per_unit)
    .bind(input.session_fee)
    .bind(input.billing_type)
    .fetch_one(pool)
    .await?;
    sync_all_geofence_relations(pool).await?;
    Ok(row)
}

pub async fn delete_geofence(pool: &PgPool, id: i32) -> Result<bool> {
    let res = sqlx::query("DELETE FROM public.geofences WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    let deleted = res.rows_affected() > 0;
    if deleted {
        sync_all_geofence_relations(pool).await?;
    }
    Ok(deleted)
}

pub async fn find_address_near(
    pool: &PgPool,
    lat: Decimal,
    lon: Decimal,
    radius_m: f64,
) -> Result<Option<AddressRow>> {
    let row: Option<AddressRow> = sqlx::query_as(
        "SELECT id, display_name, latitude, longitude, name, house_number, road,
                neighbourhood, city, county, postcode, state, state_district,
                country, osm_id, osm_type
         FROM public.addresses
         WHERE latitude IS NOT NULL AND longitude IS NOT NULL
           AND public.earth_box(public.ll_to_earth($1::float8, $2::float8), $3::float8)
               @> public.ll_to_earth(latitude::float8, longitude::float8)
           AND public.earth_distance(
                 public.ll_to_earth($1::float8, $2::float8),
                 public.ll_to_earth(latitude::float8, longitude::float8)
               ) < $3::float8
         ORDER BY public.earth_distance(
           public.ll_to_earth($1::float8, $2::float8),
           public.ll_to_earth(latitude::float8, longitude::float8)
         ) ASC
         LIMIT 1",
    )
    .bind(lat)
    .bind(lon)
    .bind(radius_m)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn upsert_address(pool: &PgPool, addr: &NewAddress) -> Result<AddressRow> {
    if let Some(existing) = sqlx::query_as::<_, AddressRow>(
        "SELECT id, display_name, latitude, longitude, name, house_number, road,
                neighbourhood, city, county, postcode, state, state_district,
                country, osm_id, osm_type
         FROM public.addresses
         WHERE osm_id = $1 AND osm_type = $2
         LIMIT 1",
    )
    .bind(addr.osm_id)
    .bind(&addr.osm_type)
    .fetch_optional(pool)
    .await?
        && existing.display_name == addr.display_name
        && existing.latitude == addr.latitude
        && existing.longitude == addr.longitude
        && existing.name == addr.name
        && existing.house_number == addr.house_number
        && existing.road == addr.road
        && existing.neighbourhood == addr.neighbourhood
        && existing.city == addr.city
        && existing.county == addr.county
        && existing.postcode == addr.postcode
        && existing.state == addr.state
        && existing.state_district == addr.state_district
        && existing.country == addr.country
    {
        return Ok(existing);
    }

    let row: AddressRow = sqlx::query_as(
        "INSERT INTO public.addresses (
            display_name, latitude, longitude, name, house_number, road,
            neighbourhood, city, county, postcode, state, state_district,
            country, raw, osm_id, osm_type, inserted_at, updated_at
         )
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16,
                 NOW() AT TIME ZONE 'UTC', NOW() AT TIME ZONE 'UTC')
         ON CONFLICT (osm_id, osm_type) DO UPDATE SET
            display_name = EXCLUDED.display_name,
            latitude = EXCLUDED.latitude,
            longitude = EXCLUDED.longitude,
            name = EXCLUDED.name,
            house_number = EXCLUDED.house_number,
            road = EXCLUDED.road,
            neighbourhood = EXCLUDED.neighbourhood,
            city = EXCLUDED.city,
            county = EXCLUDED.county,
            postcode = EXCLUDED.postcode,
            state = EXCLUDED.state,
            state_district = EXCLUDED.state_district,
            country = EXCLUDED.country,
            raw = EXCLUDED.raw,
            updated_at = NOW() AT TIME ZONE 'UTC'
         RETURNING id, display_name, latitude, longitude, name, house_number, road,
                   neighbourhood, city, county, postcode, state, state_district,
                   country, osm_id, osm_type",
    )
    .bind(&addr.display_name)
    .bind(addr.latitude)
    .bind(addr.longitude)
    .bind(&addr.name)
    .bind(&addr.house_number)
    .bind(&addr.road)
    .bind(&addr.neighbourhood)
    .bind(&addr.city)
    .bind(&addr.county)
    .bind(&addr.postcode)
    .bind(&addr.state)
    .bind(&addr.state_district)
    .bind(&addr.country)
    .bind(&addr.raw)
    .bind(addr.osm_id)
    .bind(&addr.osm_type)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn get_current_state(pool: &PgPool, car_id: i16) -> Result<Option<StateRow>> {
    let row: Option<StateRow> = sqlx::query_as(
        "SELECT id, state, start_date, end_date, car_id
         FROM public.states
         WHERE car_id = $1 AND end_date IS NULL
         ORDER BY start_date DESC
         LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn start_state(
    pool: &PgPool,
    car_id: i16,
    state: StateStatus,
    date: NaiveDateTime,
) -> Result<StateRow> {
    let mut tx = pool.begin().await?;
    let current: Option<StateRow> = sqlx::query_as(
        "SELECT id, state, start_date, end_date, car_id
         FROM public.states
         WHERE car_id = $1 AND end_date IS NULL
         FOR UPDATE",
    )
    .bind(car_id)
    .fetch_optional(&mut *tx)
    .await?;

    if let Some(cur) = current {
        if cur.state == state {
            tx.commit().await?;
            return Ok(cur);
        }
        let close_date = if date < cur.start_date {
            cur.start_date
        } else {
            date
        };
        sqlx::query("UPDATE public.states SET end_date = $2 WHERE id = $1")
            .bind(cur.id)
            .bind(close_date)
            .execute(&mut *tx)
            .await?;
    }

    let inserted: StateRow = sqlx::query_as(
        "INSERT INTO public.states (state, start_date, car_id)
         VALUES ($1, $2, $3)
         RETURNING id, state, start_date, end_date, car_id",
    )
    .bind(state)
    .bind(date)
    .bind(car_id)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(inserted)
}

pub async fn start_drive(pool: &PgPool, car_id: i16, start_date: NaiveDateTime) -> Result<i32> {
    let (id,): (i32,) = sqlx::query_as(
        "INSERT INTO public.drives (car_id, start_date) VALUES ($1, $2) RETURNING id",
    )
    .bind(car_id)
    .bind(start_date)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

pub async fn update_drive_addresses(
    pool: &PgPool,
    drive_id: i32,
    start_address_id: Option<i32>,
    end_address_id: Option<i32>,
) -> Result<()> {
    sqlx::query(
        "UPDATE public.drives
         SET start_address_id = COALESCE($2, start_address_id),
             end_address_id = COALESCE($3, end_address_id)
         WHERE id = $1",
    )
    .bind(drive_id)
    .bind(start_address_id)
    .bind(end_address_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn start_charging_process(
    pool: &PgPool,
    car_id: i16,
    position_id: i32,
    start_date: NaiveDateTime,
    address_id: Option<i32>,
    geofence_id: Option<i32>,
) -> Result<ChargingProcessRow> {
    let row: ChargingProcessRow = sqlx::query_as(
        "INSERT INTO public.charging_processes (car_id, position_id, start_date, address_id, geofence_id)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id, start_date, end_date, charge_energy_added, charge_energy_used,
                   start_ideal_range_km, end_ideal_range_km, start_rated_range_km,
                   end_rated_range_km, start_battery_level, end_battery_level,
                   duration_min, outside_temp_avg, car_id, position_id,
                   address_id, geofence_id, cost",
    )
    .bind(car_id)
    .bind(position_id)
    .bind(start_date)
    .bind(address_id)
    .bind(geofence_id)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn insert_charge(
    pool: &PgPool,
    charging_process_id: i32,
    c: &NewCharge,
) -> Result<i32> {
    let phases = c.charger_phases.filter(|&p| p > 0);
    let (id,): (i32,) = sqlx::query_as(
        "INSERT INTO public.charges (
            charging_process_id, date, battery_heater_on, battery_level,
            usable_battery_level, charge_energy_added, charger_actual_current,
            charger_phases, charger_pilot_current, charger_power, charger_voltage,
            fast_charger_present, conn_charge_cable, fast_charger_brand,
            fast_charger_type, ideal_battery_range_km, rated_battery_range_km,
            not_enough_power_to_heat, outside_temp, battery_heater, battery_heater_no_power
         )
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21)
         RETURNING id",
    )
    .bind(charging_process_id)
    .bind(c.date)
    .bind(c.battery_heater_on)
    .bind(c.battery_level)
    .bind(c.usable_battery_level)
    .bind(c.charge_energy_added)
    .bind(c.charger_actual_current)
    .bind(phases)
    .bind(c.charger_pilot_current)
    .bind(c.charger_power)
    .bind(c.charger_voltage)
    .bind(c.fast_charger_present)
    .bind(&c.conn_charge_cable)
    .bind(&c.fast_charger_brand)
    .bind(&c.fast_charger_type)
    .bind(c.ideal_battery_range_km)
    .bind(c.rated_battery_range_km)
    .bind(c.not_enough_power_to_heat)
    .bind(c.outside_temp)
    .bind(c.battery_heater)
    .bind(c.battery_heater_no_power)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

#[derive(sqlx::FromRow)]
struct ChargeAgg {
    start_date: Option<NaiveDateTime>,
    end_date: Option<NaiveDateTime>,
    start_ideal_range_km: Option<Decimal>,
    end_ideal_range_km: Option<Decimal>,
    start_rated_range_km: Option<Decimal>,
    end_rated_range_km: Option<Decimal>,
    start_battery_level: Option<i16>,
    end_battery_level: Option<i16>,
    outside_temp_avg: Option<Decimal>,
    charge_energy_added: Option<Decimal>,
    duration_min: Option<i32>,
    is_supercharger: Option<bool>,
}

/// Closes a charging process atomically, computing energy added, phase-corrected
/// energy used (matching migration `20260808090000`), duration, and geofence cost
/// unless the vehicle has `free_supercharging` at a Supercharger.
pub async fn complete_charging_process<'c>(
    conn: impl sqlx::Acquire<'c, Database = sqlx::Postgres>,
    charging_process_id: i32,
) -> Result<ChargingProcessRow> {
    complete_charging_process_with_energy_used(conn, charging_process_id, None).await
}

pub(crate) async fn complete_charging_process_with_energy_used<'c>(
    conn: impl sqlx::Acquire<'c, Database = sqlx::Postgres>,
    charging_process_id: i32,
    energy_used_override: Option<Decimal>,
) -> Result<ChargingProcessRow> {
    let mut tx = conn.begin().await?;

    let cproc: ChargingProcessRow = sqlx::query_as(
        "SELECT id, start_date, end_date, charge_energy_added, charge_energy_used,
                start_ideal_range_km, end_ideal_range_km, start_rated_range_km,
                end_rated_range_km, start_battery_level, end_battery_level,
                duration_min, outside_temp_avg, car_id, position_id,
                address_id, geofence_id, cost
         FROM public.charging_processes
         WHERE id = $1
         FOR UPDATE",
    )
    .bind(charging_process_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(DbError::ChargingProcessNotFound(charging_process_id))?;

    let agg: Option<ChargeAgg> = sqlx::query_as(
        "WITH fc AS (
            SELECT bool_or(fast_charger_brand = 'Tesla' OR fast_charger_type LIKE 'Tesla%') AS is_supercharger
            FROM public.charges
            WHERE charging_process_id = $1 AND charger_power > 0
         )
         SELECT
            first_value(c.date) OVER w AS start_date,
            last_value(c.date) OVER w AS end_date,
            first_value(c.ideal_battery_range_km) OVER w AS start_ideal_range_km,
            last_value(c.ideal_battery_range_km) OVER w AS end_ideal_range_km,
            first_value(c.rated_battery_range_km) OVER w AS start_rated_range_km,
            last_value(c.rated_battery_range_km) OVER w AS end_rated_range_km,
            first_value(c.battery_level) OVER w AS start_battery_level,
            last_value(c.battery_level) OVER w AS end_battery_level,
            avg(c.outside_temp) OVER w AS outside_temp_avg,
            (COALESCE(NULLIF(last_value(c.charge_energy_added) OVER w, 0), max(c.charge_energy_added) OVER w)
             - first_value(c.charge_energy_added) OVER w) AS charge_energy_added,
            LEAST(GREATEST(round(extract(epoch FROM (last_value(c.date) OVER w - first_value(c.date) OVER w)) / 60), 0), 32767)::integer AS duration_min,
            fc.is_supercharger
         FROM public.charges c
         CROSS JOIN fc
         WHERE c.charging_process_id = $1
         WINDOW w AS (ORDER BY c.date ASC, c.id ASC ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING)
         LIMIT 1",
    )
    .bind(charging_process_id)
    .fetch_optional(&mut *tx)
    .await?;

    let energy_used = if energy_used_override.is_some() {
        energy_used_override
    } else {
        let (eu,): (Option<Decimal>,) = sqlx::query_as(
            "WITH detection AS (
               SELECT avg(c.charger_power * 1000.0 / nullif(c.charger_actual_current::int * c.charger_voltage, 0)) AS p,
                      avg(c.charger_phases)::int AS r,
                      count(*) AS n
               FROM public.charges c
               WHERE c.charging_process_id = $1
             ), phases AS (
               SELECT CASE WHEN p IS NOT NULL AND p > 0 AND n > 15 THEN
                        CASE WHEN r = round(p) THEN r::float
                             WHEN r = 3 AND abs(p / sqrt(3.0) - 1) <= 0.1 THEN sqrt(3.0)
                             WHEN round(p) > 0 AND abs(round(p) - p) <= 0.3 THEN round(p)::float
                        END
                      END AS ph
               FROM detection
             ), integrated AS (
               SELECT CASE WHEN c.charger_phases IS NULL THEN c.charger_power::float
                           ELSE coalesce(c.charger_actual_current::int * c.charger_voltage * ph.ph / 1000.0, c.charger_power)
                      END *
                      EXTRACT(epoch FROM (c.date - lag(c.date) OVER (ORDER BY c.date ASC, c.id ASC))) / 3600.0 AS energy
               FROM public.charges c
               CROSS JOIN phases ph
               WHERE c.charging_process_id = $1
             )
             SELECT round(sum(energy) FILTER (WHERE energy >= 0)::numeric, 2)
             FROM integrated",
        )
        .bind(charging_process_id)
        .fetch_one(&mut *tx)
        .await?;
        eu
    };

    let (free_sc,): (bool,) = sqlx::query_as(
        "SELECT cs.free_supercharging
         FROM public.cars c
         JOIN public.car_settings cs ON cs.id = c.settings_id
         WHERE c.id = $1",
    )
    .bind(cproc.car_id)
    .fetch_one(&mut *tx)
    .await?;

    let added_clean = agg
        .as_ref()
        .and_then(|a| a.charge_energy_added)
        .filter(|v| !v.is_sign_negative());
    let dur_min = agg.as_ref().and_then(|a| a.duration_min);
    let is_supercharger = agg
        .as_ref()
        .and_then(|a| a.is_supercharger)
        .unwrap_or(false);

    let effective_kwh = energy_used
        .filter(|v| *v > Decimal::ZERO)
        .or(added_clean);
    let has_activity = effective_kwh.is_some_and(|v| v > Decimal::ZERO)
        || dur_min.is_some_and(|m| m > 0);

    let mut cost: Option<Decimal> = cproc.cost;
    if cost.is_none()
        && let Some(gid) = cproc.geofence_id
        && !(free_sc && is_supercharger)
    {
        let gf: Option<(Option<Decimal>, Option<Decimal>, BillingType)> = sqlx::query_as(
            "SELECT cost_per_unit, session_fee, billing_type FROM public.geofences WHERE id = $1",
        )
        .bind(gid)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((cpu, fee, billing)) = gf
            && (cpu.is_some() || fee.is_some())
        {
            let unit_cost = match (billing, cpu) {
                (BillingType::PerKwh, Some(rate)) => match effective_kwh {
                    Some(e) => match e.checked_mul(rate) {
                        Some(v) => Some(v),
                        None => {
                            tracing::warn!(geofence_id = gid, "geofence PerKwh cost overflow; leaving cost unset");
                            None
                        }
                    },
                    None => Some(Decimal::ZERO),
                },
                (BillingType::PerMinute, Some(rate)) => match dur_min {
                    Some(m) => match Decimal::from(m).checked_mul(rate) {
                        Some(v) => Some(v),
                        None => {
                            tracing::warn!(geofence_id = gid, "geofence PerMinute cost overflow; leaving cost unset");
                            None
                        }
                    },
                    None => Some(Decimal::ZERO),
                },
                _ => Some(Decimal::ZERO),
            };
            let eff_fee = if has_activity {
                fee.unwrap_or(Decimal::ZERO)
            } else {
                Decimal::ZERO
            };
            if let Some(uc) = unit_cost {
                let total = uc.checked_add(eff_fee).unwrap_or(Decimal::MAX);
                cost = Some(total.round_dp(2));
            }
        }
    } else if cost.is_none() && free_sc && is_supercharger {
        cost = Some(Decimal::ZERO);
    }

    let start_date = agg.as_ref().and_then(|a| a.start_date).unwrap_or(cproc.start_date);
    let end_date = agg.as_ref().and_then(|a| a.end_date);

    let updated: ChargingProcessRow = sqlx::query_as(
        "UPDATE public.charging_processes
         SET start_date = $2,
             end_date = COALESCE($3, NOW() AT TIME ZONE 'UTC'),
             charge_energy_added = $4,
             charge_energy_used = COALESCE($5, charge_energy_used),
             start_ideal_range_km = $6,
             end_ideal_range_km = $7,
             start_rated_range_km = $8,
             end_rated_range_km = $9,
             start_battery_level = $10,
             end_battery_level = $11,
             duration_min = $12::integer,
             outside_temp_avg = $13,
             cost = $14
         WHERE id = $1
         RETURNING id, start_date, end_date, charge_energy_added, charge_energy_used,
                   start_ideal_range_km, end_ideal_range_km, start_rated_range_km,
                   end_rated_range_km, start_battery_level, end_battery_level,
                   duration_min, outside_temp_avg, car_id, position_id,
                   address_id, geofence_id, cost",
    )
    .bind(charging_process_id)
    .bind(start_date)
    .bind(end_date)
    .bind(added_clean)
    .bind(energy_used)
    .bind(agg.as_ref().and_then(|a| a.start_ideal_range_km))
    .bind(agg.as_ref().and_then(|a| a.end_ideal_range_km))
    .bind(agg.as_ref().and_then(|a| a.start_rated_range_km))
    .bind(agg.as_ref().and_then(|a| a.end_rated_range_km))
    .bind(agg.as_ref().and_then(|a| a.start_battery_level))
    .bind(agg.as_ref().and_then(|a| a.end_battery_level))
    .bind(dur_min)
    .bind(agg.as_ref().and_then(|a| a.outside_temp_avg))
    .bind(cost)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(updated)
}

pub async fn get_latest_update(pool: &PgPool, car_id: i16) -> Result<Option<UpdateRow>> {
    let row: Option<UpdateRow> = sqlx::query_as(
        "SELECT id, start_date, end_date, version, car_id
         FROM public.updates
         WHERE car_id = $1
         ORDER BY start_date DESC
         LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn start_update(pool: &PgPool, car_id: i16, date: NaiveDateTime) -> Result<UpdateRow> {
    let row: UpdateRow = sqlx::query_as(
        "INSERT INTO public.updates (car_id, start_date)
         VALUES ($1, $2)
         RETURNING id, start_date, end_date, version, car_id",
    )
    .bind(car_id)
    .bind(date)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn finish_update(
    pool: &PgPool,
    update_id: i32,
    version: &str,
    date: NaiveDateTime,
) -> Result<UpdateRow> {
    let row: UpdateRow = sqlx::query_as(
        "UPDATE public.updates
         SET version = $2,
             end_date = GREATEST($3, start_date)
         WHERE id = $1
         RETURNING id, start_date, end_date, version, car_id",
    )
    .bind(update_id)
    .bind(version)
    .bind(date)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn cancel_update(pool: &PgPool, update_id: i32) -> Result<()> {
    sqlx::query("DELETE FROM public.updates WHERE id = $1")
        .bind(update_id)
        .execute(pool)
        .await?;
    Ok(())
}

const GET_TOKENS_SQL: &str =
    "SELECT id, refresh, access, inserted_at, updated_at
     FROM private.tokens
     ORDER BY id ASC
     LIMIT 1";

pub async fn get_tokens_conn(conn: &mut sqlx::PgConnection) -> Result<Option<TokenRow>> {
    Ok(sqlx::query_as(GET_TOKENS_SQL).fetch_optional(conn).await?)
}

pub async fn get_tokens(pool: &PgPool) -> Result<Option<TokenRow>> {
    Ok(sqlx::query_as(GET_TOKENS_SQL).fetch_optional(pool).await?)
}

pub async fn upsert_tokens(
    pool: &PgPool,
    access_encrypted: &[u8],
    refresh_encrypted: &[u8],
) -> Result<TokenRow> {
    let existing = get_tokens(pool).await?;
    let row: TokenRow = if let Some(tok) = existing {
        sqlx::query_as(
            "UPDATE private.tokens
             SET access = $2, refresh = $3, updated_at = NOW() AT TIME ZONE 'UTC'
             WHERE id = $1
             RETURNING id, refresh, access, inserted_at, updated_at",
        )
        .bind(tok.id)
        .bind(access_encrypted)
        .bind(refresh_encrypted)
        .fetch_one(pool)
        .await?
    } else {
        sqlx::query_as(
            "INSERT INTO private.tokens (access, refresh, inserted_at, updated_at)
             VALUES ($1, $2, NOW() AT TIME ZONE 'UTC', NOW() AT TIME ZONE 'UTC')
             RETURNING id, refresh, access, inserted_at, updated_at",
        )
        .bind(access_encrypted)
        .bind(refresh_encrypted)
        .fetch_one(pool)
        .await?
    };
    Ok(row)
}

pub async fn delete_tokens(pool: &PgPool) -> Result<()> {
    sqlx::query("DELETE FROM private.tokens")
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct LatestPosition {
    pub latitude: Decimal,
    pub longitude: Decimal,
    pub odometer: Option<f64>,
    pub battery_level: Option<i16>,
    pub ideal_battery_range_km: Option<Decimal>,
    pub rated_battery_range_km: Option<Decimal>,
    pub date: NaiveDateTime,
}

pub async fn get_latest_position(pool: &PgPool, car_id: i16) -> Result<Option<LatestPosition>> {
    let row: Option<LatestPosition> = sqlx::query_as(
        "SELECT latitude, longitude, odometer, battery_level,
                ideal_battery_range_km, rated_battery_range_km, date
         FROM public.positions
         WHERE car_id = $1
           AND ideal_battery_range_km IS NOT NULL
         ORDER BY date DESC
         LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LatestVehicleSnapshot {
    pub date: NaiveDateTime,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub battery_level: Option<i16>,
    pub usable_battery_level: Option<i16>,
    pub ideal_battery_range_km: Option<f64>,
    pub rated_battery_range_km: Option<f64>,
    pub est_battery_range_km: Option<f64>,
    pub odometer: Option<f64>,
    pub outside_temp: Option<f64>,
    pub inside_temp: Option<f64>,
    pub speed: Option<i16>,
    pub power: Option<i16>,
    pub elevation: Option<i16>,
    pub tpms_pressure_fl: Option<f64>,
    pub tpms_pressure_fr: Option<f64>,
    pub tpms_pressure_rl: Option<f64>,
    pub tpms_pressure_rr: Option<f64>,
    pub state: Option<String>,
    pub state_since: Option<NaiveDateTime>,
    pub sw_version: Option<String>,
}

#[derive(sqlx::FromRow)]
struct LatestPositionSnapshotRow {
    date: NaiveDateTime,
    latitude: Option<f64>,
    longitude: Option<f64>,
    battery_level: Option<i16>,
    usable_battery_level: Option<i16>,
    ideal_battery_range_km: Option<f64>,
    rated_battery_range_km: Option<f64>,
    est_battery_range_km: Option<f64>,
    odometer: Option<f64>,
    outside_temp: Option<f64>,
    inside_temp: Option<f64>,
    speed: Option<i16>,
    power: Option<i16>,
    elevation: Option<i16>,
}

#[derive(sqlx::FromRow)]
struct LatestTpmsRow {
    tpms_pressure_fl: Option<f64>,
    tpms_pressure_fr: Option<f64>,
    tpms_pressure_rl: Option<f64>,
    tpms_pressure_rr: Option<f64>,
}

/// Hydrates the latest vehicle snapshot using the partial index on
/// `(car_id, date, (ideal_battery_range_km IS NOT NULL))` plus targeted TPMS,
/// state, and software version lookups.
pub async fn get_latest_vehicle_snapshot(
    pool: &PgPool,
    car_id: i16,
) -> Result<Option<LatestVehicleSnapshot>> {
    // Reuse a single pooled connection across all sub- millisecond index probes so
    // multi-car startup never fans out 3*N connections on low-RAM DATABASE_POOL_SIZE=3 setups.
    let mut conn = pool.acquire().await?;
    let pos: Option<LatestPositionSnapshotRow> = sqlx::query_as(
        "SELECT
            date,
            latitude::float8 AS latitude,
            longitude::float8 AS longitude,
            battery_level,
            usable_battery_level,
            ideal_battery_range_km::float8 AS ideal_battery_range_km,
            rated_battery_range_km::float8 AS rated_battery_range_km,
            est_battery_range_km::float8 AS est_battery_range_km,
            odometer,
            outside_temp::float8 AS outside_temp,
            inside_temp::float8 AS inside_temp,
            speed,
            power,
            elevation
         FROM public.positions
         WHERE car_id = $1 AND ideal_battery_range_km IS NOT NULL
         ORDER BY date DESC
         LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(&mut *conn)
    .await?;

    let Some(pos) = pos else {
        return Ok(None);
    };

    // 1. Check narrow 1-hour tail window `[pos.date, pos.date + 1h]` (at most 1 BRIN range even on
    // multi-car tables where another car kept logging for months) so newer streaming TPMS frames win.
    let tpms_tail_end = pos.date + chrono::Duration::hours(1);
    let mut tpms: Option<LatestTpmsRow> = sqlx::query_as(
        "SELECT
            tpms_pressure_fl::float8 AS tpms_pressure_fl,
            tpms_pressure_fr::float8 AS tpms_pressure_fr,
            tpms_pressure_rl::float8 AS tpms_pressure_rl,
            tpms_pressure_rr::float8 AS tpms_pressure_rr
         FROM public.positions
         WHERE car_id = $1
           AND date >= $2
           AND date <= $3
           AND (tpms_pressure_fl IS NOT NULL
                OR tpms_pressure_fr IS NOT NULL
                OR tpms_pressure_rl IS NOT NULL
                OR tpms_pressure_rr IS NOT NULL)
         ORDER BY date DESC, id DESC
         LIMIT 1",
    )
    .bind(car_id)
    .bind(pos.date)
    .bind(tpms_tail_end)
    .fetch_optional(&mut *conn)
    .await?;

    // 2. Fast Index-Only Backward Scan via `positions_car_date_tpms_idx` (`Heap Fetches: 0`) over 30d,
    // with partial B-Tree fallback if `tpms_pressure_fl` alone happened to be NULL.
    if tpms.is_none() {
        let tpms_since = pos.date - chrono::Duration::days(30);
        tpms = sqlx::query_as(
            "SELECT
                tpms_pressure_fl::float8 AS tpms_pressure_fl,
                tpms_pressure_fr::float8 AS tpms_pressure_fr,
                tpms_pressure_rl::float8 AS tpms_pressure_rl,
                tpms_pressure_rr::float8 AS tpms_pressure_rr
             FROM public.positions
             WHERE car_id = $1
               AND date >= $2
               AND ideal_battery_range_km IS NOT NULL
               AND tpms_pressure_fl IS NOT NULL
             ORDER BY date DESC
             LIMIT 1",
        )
        .bind(car_id)
        .bind(tpms_since)
        .fetch_optional(&mut *conn)
        .await?;

        if tpms.is_none() {
            tpms = sqlx::query_as(
                "SELECT
                    tpms_pressure_fl::float8 AS tpms_pressure_fl,
                    tpms_pressure_fr::float8 AS tpms_pressure_fr,
                    tpms_pressure_rl::float8 AS tpms_pressure_rl,
                    tpms_pressure_rr::float8 AS tpms_pressure_rr
                 FROM public.positions
                 WHERE car_id = $1
                   AND date >= $2
                   AND ideal_battery_range_km IS NOT NULL
                   AND (tpms_pressure_fr IS NOT NULL
                        OR tpms_pressure_rl IS NOT NULL
                        OR tpms_pressure_rr IS NOT NULL)
                 ORDER BY date DESC
                 LIMIT 1",
            )
            .bind(car_id)
            .bind(tpms_since)
            .fetch_optional(&mut *conn)
            .await?;
        }
    }

    let state_row: Option<(String, NaiveDateTime)> = sqlx::query_as(
        "(SELECT state::text, start_date
          FROM public.states
          WHERE car_id = $1 AND end_date IS NULL
          ORDER BY start_date DESC
          LIMIT 1)
         UNION ALL
         (SELECT state::text, start_date
          FROM public.states
          WHERE car_id = $1
          ORDER BY start_date DESC
          LIMIT 1)
         LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(&mut *conn)
    .await?;

    let sw_row: Option<(String,)> = sqlx::query_as(
        "SELECT version
         FROM public.updates
         WHERE car_id = $1 AND version IS NOT NULL
         ORDER BY start_date DESC
         LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(&mut *conn)
    .await?;
    drop(conn);

    let (tpms_fl, tpms_fr, tpms_rl, tpms_rr) = match tpms {
        Some(t) => (
            t.tpms_pressure_fl,
            t.tpms_pressure_fr,
            t.tpms_pressure_rl,
            t.tpms_pressure_rr,
        ),
        None => (None, None, None, None),
    };
    let (state, state_since) = match state_row {
        Some((s, since)) => (Some(s), Some(since)),
        None => (None, None),
    };

    Ok(Some(LatestVehicleSnapshot {
        date: pos.date,
        latitude: pos.latitude,
        longitude: pos.longitude,
        battery_level: pos.battery_level,
        usable_battery_level: pos.usable_battery_level,
        ideal_battery_range_km: pos.ideal_battery_range_km,
        rated_battery_range_km: pos.rated_battery_range_km,
        est_battery_range_km: pos.est_battery_range_km,
        odometer: pos.odometer,
        outside_temp: pos.outside_temp,
        inside_temp: pos.inside_temp,
        speed: pos.speed,
        power: pos.power,
        elevation: pos.elevation,
        tpms_pressure_fl: tpms_fl,
        tpms_pressure_fr: tpms_fr,
        tpms_pressure_rl: tpms_rl,
        tpms_pressure_rr: tpms_rr,
        state,
        state_since,
        sw_version: sw_row.map(|(v,)| v),
    }))
}

/// Derives and persists `cars.efficiency` (kWh/km) from historical charging
/// processes matching upstream `TeslaMate.Log.recalculate_efficiency/3`.
pub async fn recalculate_efficiency(pool: &PgPool, car_id: i16) -> Result<Option<f64>> {
    let settings = get_global_settings(pool).await?;
    let (start_col, end_col) = match settings.preferred_range {
        PreferredRange::Ideal => ("start_ideal_range_km", "end_ideal_range_km"),
        PreferredRange::Rated => ("start_rated_range_km", "end_rated_range_km"),
    };

    let tiers = [(5i32, 8i64), (4, 5), (3, 3), (2, 2)];
    for (precision, threshold) in tiers {
        let sql = format!(
            "SELECT
                round(
                    c.charge_energy_added / NULLIF(c.{end_col} - c.{start_col}, 0),
                    $2
                )::float8 AS factor,
                count(*)::bigint AS n
             FROM public.charging_processes c
             WHERE c.car_id = $1
               AND c.duration_min > 10
               AND c.end_battery_level <= 95
               AND c.{end_col} IS NOT NULL
               AND c.{start_col} IS NOT NULL
               AND c.{end_col} > c.{start_col}
               AND c.charge_energy_added > 0.0
             GROUP BY 1
             ORDER BY 2 DESC
             LIMIT 1"
        );

        let row: Option<(Option<f64>, i64)> = sqlx::query_as(&sql)
            .bind(car_id)
            .bind(precision)
            .fetch_optional(pool)
            .await?;

        if let Some((Some(factor), n)) = row
            && n >= threshold
            && factor > 0.0
        {
            sqlx::query(
                "UPDATE public.cars
                 SET efficiency = $2,
                     updated_at = NOW() AT TIME ZONE 'UTC'
                 WHERE id = $1",
            )
            .bind(car_id)
            .bind(factor)
            .execute(pool)
            .await?;
            return Ok(Some(factor));
        }
    }

    Ok(None)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
pub struct TerrainDrive {
    pub id: i32,
    pub end_date: Option<NaiveDateTime>,
    pub queued: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct MissingElevPos {
    pub id: i64,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerrainStatus {
    Complete,
    Incomplete,
    Failed,
}

const STREAM_GAP_RULES_CTE: &str = "
    WITH base_positions AS MATERIALIZED (
        SELECT
            p.id,
            p.date,
            p.latitude,
            p.longitude,
            p.elevation,
            (p.odometer IS NOT NULL AND p.ideal_battery_range_km IS NULL) AS stream_position
        FROM public.positions p
        WHERE p.drive_id = $1
    ),
    segments_by_date AS (
        SELECT
            b.id,
            b.stream_position,
            count(*) FILTER (WHERE b.stream_position) OVER () AS stream_positions,
            count(*) FILTER (WHERE b.stream_position) OVER (ORDER BY b.date ASC, b.id ASC) AS segment,
            b.date
        FROM base_positions b
    ),
    by_date AS (
        SELECT
            s.id,
            s.stream_position,
            (
                s.stream_positions = 0
                OR (
                    NOT s.stream_position
                    AND count(*) FILTER (WHERE NOT s.stream_position) OVER (
                        PARTITION BY s.segment
                        ORDER BY s.date ASC, s.id ASC
                        ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING
                    ) >= 2
                )
            ) AS in_stream_gap
        FROM segments_by_date s
    ),
    segments_by_arrival AS (
        SELECT
            b.id,
            b.stream_position,
            count(*) FILTER (WHERE b.stream_position) OVER () AS stream_positions,
            count(*) FILTER (WHERE b.stream_position) OVER (ORDER BY b.id ASC) AS segment
        FROM base_positions b
    ),
    by_arrival AS (
        SELECT
            s.id,
            (
                s.stream_positions = 0
                OR (
                    NOT s.stream_position
                    AND count(*) FILTER (WHERE NOT s.stream_position) OVER (
                        PARTITION BY s.segment
                        ORDER BY s.id ASC
                        ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING
                    ) >= 2
                )
            ) AS in_stream_gap
        FROM segments_by_arrival s
    ),
    terrain_elevation_positions AS (
        SELECT
            d.id,
            d.stream_position,
            d.in_stream_gap AS in_stream_gap_by_date,
            a.in_stream_gap AS in_stream_gap_by_arrival
        FROM by_date d
        JOIN by_arrival a ON a.id = d.id
    )
";

pub async fn get_terrain_elevation_drives(
    pool: &PgPool,
    now: Option<NaiveDateTime>,
) -> Result<Vec<TerrainDrive>> {
    let window_start = now.unwrap_or_else(|| Utc::now().naive_utc()) - chrono::Duration::days(10);
    // Filter out completed drives that have 0 NULL-elevation non-stream positions via partial index,
    // preventing hourly 15s re-scans of already-backfilled drives over the 10-day window.
    let rows: Vec<TerrainDrive> = sqlx::query_as(
        "SELECT
            d.id,
            d.end_date,
            (q.drive_id IS NOT NULL) AS queued
         FROM public.drives d
         LEFT JOIN public.terrain_elevation_queue q ON q.drive_id = d.id
         WHERE q.drive_id IS NOT NULL
            OR (
                d.start_date > $1
                AND EXISTS (
                    SELECT 1
                    FROM public.positions p
                    WHERE p.drive_id = d.id
                      AND p.elevation IS NULL
                      AND NOT (p.odometer IS NOT NULL AND p.ideal_battery_range_km IS NULL)
                )
            )
         ORDER BY
            (d.end_date IS NULL) ASC,
            q.attempted_at ASC NULLS FIRST,
            d.id ASC",
    )
    .bind(window_start)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn get_positions_without_elevation(
    pool: &PgPool,
    drive_id: i32,
) -> Result<Vec<MissingElevPos>> {
    // Microsecond short-circuit via `positions_missing_elev_drive_idx` before materializing window CTEs
    let has_missing: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1
            FROM public.positions p
            WHERE p.drive_id = $1
              AND p.elevation IS NULL
              AND NOT (p.odometer IS NOT NULL AND p.ideal_battery_range_km IS NULL)
        )",
    )
    .bind(drive_id)
    .fetch_one(pool)
    .await?;
    if !has_missing {
        return Ok(Vec::new());
    }

    let sql = format!(
        "{STREAM_GAP_RULES_CTE}
         SELECT
            b.id::bigint AS id,
            b.latitude::float8 AS latitude,
            b.longitude::float8 AS longitude
         FROM base_positions b
         JOIN public.drives d ON d.id = $1
         JOIN terrain_elevation_positions rule ON rule.id = b.id
         WHERE b.elevation IS NULL
           AND rule.in_stream_gap_by_date
           AND (rule.in_stream_gap_by_arrival OR d.end_date IS NOT NULL)
         ORDER BY b.id ASC"
    );
    let rows: Vec<MissingElevPos> = sqlx::query_as(&sql).bind(drive_id).fetch_all(pool).await?;
    Ok(rows)
}

pub async fn add_terrain_elevation(
    pool: &PgPool,
    drive_id: i32,
    elevations: &[(i64, i16)],
    status: TerrainStatus,
    now: Option<NaiveDateTime>,
) -> Result<()> {
    const ELEVATIONS_PER_UPDATE: usize = 1000;
    let now_dt = now.unwrap_or_else(|| Utc::now().naive_utc());

    let mut tx = pool.begin().await?;

    let locked: Option<(i32, Option<NaiveDateTime>)> = sqlx::query_as(
        "SELECT id, end_date FROM public.drives WHERE id = $1 FOR NO KEY UPDATE",
    )
    .bind(drive_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((_, end_date)) = locked else {
        tx.commit().await?;
        return Ok(());
    };

    if end_date.is_none() {
        put_elevations(&mut tx, drive_id, elevations, ELEVATIONS_PER_UPDATE).await?;
        tx.commit().await?;
        return Ok(());
    }

    if !elevations.is_empty() {
        put_elevations(&mut tx, drive_id, elevations, ELEVATIONS_PER_UPDATE).await?;

        let remove_sql = format!(
            "{STREAM_GAP_RULES_CTE}
             UPDATE public.positions p
             SET elevation = NULL
             FROM terrain_elevation_positions rule
             WHERE p.id = rule.id
               AND p.drive_id = $1
               AND NOT rule.stream_position
               AND rule.in_stream_gap_by_arrival
               AND NOT rule.in_stream_gap_by_date
               AND p.elevation IS NOT NULL"
        );
        sqlx::query(&remove_sql)
            .bind(drive_id)
            .execute(&mut *tx)
            .await?;

        sqlx::query(
            "UPDATE public.drives d
             SET ascent = e.elevation_gains,
                 descent = e.elevation_losses
             FROM (
                SELECT
                    COALESCE(NULLIF(LEAST(SUM(CASE WHEN c.elevation_diff > 0 THEN c.elevation_diff ELSE 0 END), 32768), 32768), 0)::smallint AS elevation_gains,
                    COALESCE(NULLIF(LEAST(SUM(CASE WHEN c.elevation_diff < 0 THEN ABS(c.elevation_diff) ELSE 0 END), 32768), 32768), 0)::smallint AS elevation_losses
                FROM (
                    SELECT p.elevation::integer - lag(p.elevation::integer) OVER (ORDER BY p.date ASC, p.id ASC) AS elevation_diff
                    FROM public.positions p
                    WHERE p.drive_id = $1 AND p.elevation IS NOT NULL
                ) c
             ) e
             WHERE d.id = $1",
        )
        .bind(drive_id)
        .execute(&mut *tx)
        .await?;
    }

    match status {
        TerrainStatus::Incomplete => {}
        TerrainStatus::Failed => {
            sqlx::query(
                "INSERT INTO public.terrain_elevation_queue (drive_id, attempted_at)
                 VALUES ($1, $2)
                 ON CONFLICT (drive_id) DO UPDATE SET attempted_at = EXCLUDED.attempted_at",
            )
            .bind(drive_id)
            .bind(now_dt)
            .execute(&mut *tx)
            .await?;
        }
        TerrainStatus::Complete => {
            sqlx::query("DELETE FROM public.terrain_elevation_queue WHERE drive_id = $1")
                .bind(drive_id)
                .execute(&mut *tx)
                .await?;
        }
    }

    tx.commit().await?;
    Ok(())
}

async fn put_elevations(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    drive_id: i32,
    elevations: &[(i64, i16)],
    chunk_size: usize,
) -> Result<()> {
    for chunk in elevations.chunks(chunk_size) {
        let mut ids = Vec::with_capacity(chunk.len());
        let mut elevs = Vec::with_capacity(chunk.len());
        for &(id, elev) in chunk {
            ids.push(id);
            elevs.push(elev);
        }
        sqlx::query(
            "UPDATE public.positions p
             SET elevation = u.elevation
             FROM UNNEST($2::bigint[], $3::smallint[]) AS u(id, elevation)
             WHERE p.drive_id = $1 AND p.id = u.id",
        )
        .bind(drive_id)
        .bind(&ids)
        .bind(&elevs)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
pub struct ImportRunRow {
    pub id: i64,
    pub source_key: String,
    pub status: String,
    pub timezone: String,
    pub date_limit: Option<NaiveDateTime>,
    pub date_limit_captured: bool,
    pub car_id: Option<i16>,
    pub inserted_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub async fn get_latest_import_run(pool: &PgPool) -> Result<Option<ImportRunRow>> {
    let row: Option<ImportRunRow> = sqlx::query_as(
        "SELECT id, source_key, status, timezone, date_limit, date_limit_captured,
                car_id, inserted_at, updated_at
         FROM public.import_runs
         ORDER BY id DESC
         LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn create_or_resume_import_run(
    pool: &PgPool,
    source_key: &str,
    timezone: &str,
    car_id: Option<i16>,
) -> Result<ImportRunRow> {
    let row: ImportRunRow = sqlx::query_as(
        "INSERT INTO public.import_runs (
            source_key, status, timezone, car_id, inserted_at, updated_at
         )
         VALUES (
            $1, 'running', $2, $3, NOW() AT TIME ZONE 'UTC', NOW() AT TIME ZONE 'UTC'
         )
         ON CONFLICT (source_key) WHERE status = 'running' DO UPDATE
         SET car_id = COALESCE(public.import_runs.car_id, EXCLUDED.car_id),
             updated_at = NOW() AT TIME ZONE 'UTC'
         RETURNING id, source_key, status, timezone, date_limit, date_limit_captured,
                   car_id, inserted_at, updated_at",
    )
    .bind(source_key)
    .bind(timezone)
    .bind(car_id)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn mark_import_file_checkpoint(
    pool: &PgPool,
    run_id: i64,
    file_name: &str,
    file_fingerprint: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO public.import_file_checkpoints (
            run_id, file_name, file_fingerprint, completed_at, inserted_at, updated_at
         )
         VALUES (
            $1, $2, $3,
            NOW() AT TIME ZONE 'UTC',
            NOW() AT TIME ZONE 'UTC',
            NOW() AT TIME ZONE 'UTC'
         )
         ON CONFLICT (run_id, file_name, file_fingerprint) DO UPDATE
         SET completed_at = EXCLUDED.completed_at,
             updated_at = EXCLUDED.updated_at",
    )
    .bind(run_id)
    .bind(file_name)
    .bind(file_fingerprint)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_completed_import_files(
    pool: &PgPool,
    run_id: i64,
) -> Result<Vec<(String, String)>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT file_name, file_fingerprint
         FROM public.import_file_checkpoints
         WHERE run_id = $1
         ORDER BY id ASC",
    )
    .bind(run_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn record_import_rejection(
    pool: &PgPool,
    run_id: i64,
    file_name: &str,
    file_fingerprint: &str,
    row: i32,
    reason: &str,
    fields: &[String],
) -> Result<bool> {
    let res = sqlx::query(
        "INSERT INTO public.import_rejections (
            run_id, file_name, file_fingerprint, \"row\", reason, fields, inserted_at, updated_at
         )
         VALUES (
            $1, $2, $3, $4, $5, $6,
            NOW() AT TIME ZONE 'UTC',
            NOW() AT TIME ZONE 'UTC'
         )
         ON CONFLICT (run_id, file_name, file_fingerprint, \"row\") DO NOTHING",
    )
    .bind(run_id)
    .bind(file_name)
    .bind(file_fingerprint)
    .bind(row)
    .bind(reason)
    .bind(fields)
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn finish_import_run(
    pool: &PgPool,
    run_id: i64,
    status: &str,
) -> Result<ImportRunRow> {
    let row: ImportRunRow = sqlx::query_as(
        "UPDATE public.import_runs
         SET status = $2,
             updated_at = NOW() AT TIME ZONE 'UTC'
         WHERE id = $1
         RETURNING id, source_key, status, timezone, date_limit, date_limit_captured,
                   car_id, inserted_at, updated_at",
    )
    .bind(run_id)
    .bind(status)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

/// Returns open (`end_date IS NULL`) drives for `car_id` with position count and latest position time.
pub async fn list_open_drives(
    pool: &PgPool,
    car_id: i16,
) -> Result<Vec<(i32, NaiveDateTime, i64, Option<NaiveDateTime>)>> {
    let rows: Vec<(i32, NaiveDateTime, i64, Option<NaiveDateTime>)> = sqlx::query_as(
        "SELECT d.id,
                d.start_date,
                COALESCE(pos.cnt, 0) AS pos_count,
                pos.last_date
         FROM public.drives d
         LEFT JOIN LATERAL (
             SELECT count(*)::bigint AS cnt, max(p.date) AS last_date
             FROM public.positions p
             WHERE p.car_id = d.car_id
               AND p.date >= d.start_date - INTERVAL '1 day'
               AND p.drive_id = d.id
         ) pos ON true
         WHERE d.car_id = $1
           AND d.end_date IS NULL
         ORDER BY d.id ASC",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Returns open (`end_date IS NULL`) charging processes for `car_id` with sample count and latest sample time.
pub async fn list_open_charging_processes(
    pool: &PgPool,
    car_id: i16,
) -> Result<Vec<(i32, NaiveDateTime, i64, Option<NaiveDateTime>)>> {
    let rows: Vec<(i32, NaiveDateTime, i64, Option<NaiveDateTime>)> = sqlx::query_as(
        "SELECT cp.id,
                cp.start_date,
                count(c.id)::bigint AS sample_count,
                max(c.date) AS last_date
         FROM public.charging_processes cp
         LEFT JOIN public.charges c ON c.charging_process_id = cp.id
         WHERE cp.car_id = $1
           AND cp.end_date IS NULL
         GROUP BY cp.id, cp.start_date
         ORDER BY cp.id ASC",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Returns open drives (`end_date IS NULL`) for `car_id` that have either 0 positions
/// or whose newest position is older than 15 minutes (orphaned across restarts).
pub async fn list_stale_open_drive_ids(pool: &PgPool, car_id: i16) -> Result<Vec<i32>> {
    let rows: Vec<(i32,)> = sqlx::query_as(
        "SELECT d.id
         FROM public.drives d
         LEFT JOIN LATERAL (
             SELECT MAX(p.date) AS last_date
             FROM public.positions p
             WHERE p.car_id = d.car_id
               AND p.date >= d.start_date - INTERVAL '1 day'
               AND p.drive_id = d.id
         ) pos ON true
         WHERE d.car_id = $1
           AND d.end_date IS NULL
           AND (
             pos.last_date IS NULL
             OR pos.last_date < (NOW() AT TIME ZONE 'UTC') - INTERVAL '15 minutes'
           )
         ORDER BY d.id ASC",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(id,)| id).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn car_settings_patch_double_option_serde() {
        let omitted: CarSettingsPatch = serde_json::from_str(r#"{"enabled": true}"#).unwrap();
        assert_eq!(omitted.enabled, Some(true));
        assert_eq!(omitted.usable_kwh_new, None);

        let cleared: CarSettingsPatch =
            serde_json::from_str(r#"{"usable_kwh_new": null}"#).unwrap();
        assert_eq!(cleared.usable_kwh_new, Some(None));

        let set_val: CarSettingsPatch =
            serde_json::from_str(r#"{"usable_kwh_new": 78.50}"#).unwrap();
        assert_eq!(
            set_val.usable_kwh_new,
            Some(Some(Decimal::new(7850, 2)))
        );
    }
}
