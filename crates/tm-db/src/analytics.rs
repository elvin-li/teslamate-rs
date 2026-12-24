use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Utc};
use futures_util::TryStreamExt;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use tm_core::units::{haversine_meters, round_1 as round1, round_2 as round2};

use crate::error::{DbError, Result};
use crate::types::{LengthUnit, PreferredRange, TemperatureUnit};

const DRIVES_SQL: &str = include_str!("sql/drives.sql");

/// Compact Struct-of-Arrays columnar JSON payload for a drive's telemetry points.
/// Bound directly by `uPlot` and Canvas map track layers with zero row-to-column reshaping.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ColumnarDriveTelemetry {
    pub drive_id: i32,
    pub ts: Vec<i64>,
    pub speed: Vec<Option<i16>>,
    pub power: Vec<Option<i16>>,
    pub soc: Vec<Option<i16>>,
    pub elev: Vec<Option<i16>>,
    pub lat: Vec<f64>,
    pub lon: Vec<f64>,
    pub outside_temp: Vec<Option<f64>>,
    pub inside_temp: Vec<Option<f64>>,
    pub tpms_fl: Vec<Option<f64>>,
    pub tpms_fr: Vec<Option<f64>>,
    pub tpms_rl: Vec<Option<f64>>,
    pub tpms_rr: Vec<Option<f64>>,
    pub start_km: Option<f64>,
    pub end_km: Option<f64>,
    pub distance_km: Option<f64>,
    pub duration_min: Option<i16>,
    pub ascent: Option<i16>,
    pub descent: Option<i16>,
    pub speed_max: Option<i16>,
    pub power_max: Option<i16>,
    pub power_min: Option<i16>,
    pub energy_consumed_kwh: Option<f64>,
    pub energy_recovered_kwh: Option<f64>,
    pub avg_speed_kmh: Option<f64>,
    #[serde(default)]
    pub total_points: usize,
    #[serde(default)]
    pub sampled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ColumnarChargeTelemetry {
    pub charge_id: i32,
    pub ts: Vec<i64>,
    pub power: Vec<Option<i16>>,
    pub voltage: Vec<Option<i16>>,
    pub current: Vec<Option<i16>>,
    pub soc: Vec<Option<i16>>,
    pub energy_added: Vec<Option<f64>>,
    pub outside_temp: Vec<Option<f64>>,
    pub battery_heater: Vec<Option<bool>>,
    pub ideal_range_km: Vec<Option<f64>>,
    pub rated_range_km: Vec<Option<f64>>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub location: Option<String>,
    pub cost: Option<f64>,
    pub duration_min: Option<i16>,
    pub charge_energy_added: Option<f64>,
    pub charge_energy_used: Option<f64>,
    pub start_battery_level: Option<i16>,
    pub end_battery_level: Option<i16>,
    pub start_ideal_range_km: Option<f64>,
    pub end_ideal_range_km: Option<f64>,
    pub start_rated_range_km: Option<f64>,
    pub end_rated_range_km: Option<f64>,
    pub outside_temp_avg: Option<f64>,
    pub avg_power_kw: Option<f64>,
    #[serde(default)]
    pub total_points: usize,
    #[serde(default)]
    pub sampled: bool,
}

const MAX_TELEMETRY_POINTS: usize = 20_000;

fn compact_vec<T>(v: &mut Vec<T>, chosen: &[usize]) {
    let new_len = chosen.len();
    for (write, &read) in chosen.iter().enumerate() {
        if write != read {
            v.swap(write, read);
        }
    }
    v.truncate(new_len);
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct DriveGpxPoint {
    pub id: i32,
    pub date: NaiveDateTime,
    pub ts_ms: i64,
    pub lat: f64,
    pub lon: f64,
    pub elev: Option<i16>,
    pub speed: Option<i16>,
    pub power: Option<i16>,
    pub soc: Option<i16>,
}

pub async fn get_drive_gpx_meta(
    pool: &PgPool,
    drive_id: i32,
) -> Result<Option<(i16, NaiveDateTime, Option<NaiveDateTime>)>> {
    let row: Option<(i16, NaiveDateTime, Option<NaiveDateTime>)> =
        sqlx::query_as("SELECT car_id, start_date, end_date FROM public.drives WHERE id = $1")
            .bind(drive_id)
            .fetch_optional(pool)
            .await?;
    Ok(row)
}

pub async fn fetch_drive_gpx_page(
    pool: &PgPool,
    drive_id: i32,
    car_id: i16,
    start_date: NaiveDateTime,
    end_date: Option<NaiveDateTime>,
    after: Option<(NaiveDateTime, i32)>,
    limit: i64,
) -> Result<Vec<DriveGpxPoint>> {
    let (after_date, after_id) = match after {
        Some((d, id)) => (Some(d), Some(id)),
        None => (None, None),
    };
    let rows: Vec<DriveGpxPoint> = sqlx::query_as(
        "SELECT
            p.id,
            p.date,
            (extract(epoch FROM p.date) * 1000)::bigint AS ts_ms,
            p.latitude::float8 AS lat,
            p.longitude::float8 AS lon,
            p.elevation AS elev,
            p.speed,
            p.power,
            p.battery_level AS soc
         FROM public.positions p
         WHERE p.car_id = $1
           AND p.date >= $2 - INTERVAL '1 day'
           AND ($7::timestamp IS NULL OR p.date <= $7 + INTERVAL '1 hour')
           AND p.drive_id = $3
           AND ($4::timestamp IS NULL OR (p.date, p.id) > ($4, $5))
         ORDER BY p.date ASC, p.id ASC
         LIMIT $6",
    )
    .bind(car_id)
    .bind(start_date)
    .bind(drive_id)
    .bind(after_date)
    .bind(after_id)
    .bind(limit)
    .bind(end_date)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn get_drive_telemetry(pool: &PgPool, drive_id: i32) -> Result<ColumnarDriveTelemetry> {
    let meta = sqlx::query(
        "SELECT
            car_id, start_date, end_date, start_km, end_km, distance, duration_min, ascent, descent,
            speed_max, power_max, power_min
         FROM public.drives
         WHERE id = $1",
    )
    .bind(drive_id)
    .fetch_optional(pool)
    .await?;

    let rows = sqlx::query(
        "SELECT
            (extract(epoch FROM p.date) * 1000)::bigint AS ts_ms,
            p.speed,
            p.power,
            p.battery_level,
            p.elevation,
            p.latitude::float8 AS lat,
            p.longitude::float8 AS lon,
            p.outside_temp::float8 AS outside_temp,
            p.inside_temp::float8 AS inside_temp,
            p.tpms_pressure_fl::float8 AS tpms_fl,
            p.tpms_pressure_fr::float8 AS tpms_fr,
            p.tpms_pressure_rl::float8 AS tpms_rl,
            p.tpms_pressure_rr::float8 AS tpms_rr
         FROM public.positions p
         JOIN public.drives d ON d.id = p.drive_id
         WHERE d.id = $1
           AND p.car_id = d.car_id
           AND p.date >= d.start_date - INTERVAL '1 day'
           AND (d.end_date IS NULL OR p.date <= d.end_date + INTERVAL '1 hour')
           AND p.drive_id = $1
         ORDER BY p.date ASC, p.id ASC",
    )
    .bind(drive_id)
    .fetch_all(pool)
    .await?;

    let mut out = ColumnarDriveTelemetry {
        drive_id,
        ts: Vec::with_capacity(rows.len()),
        speed: Vec::with_capacity(rows.len()),
        power: Vec::with_capacity(rows.len()),
        soc: Vec::with_capacity(rows.len()),
        elev: Vec::with_capacity(rows.len()),
        lat: Vec::with_capacity(rows.len()),
        lon: Vec::with_capacity(rows.len()),
        outside_temp: Vec::with_capacity(rows.len()),
        inside_temp: Vec::with_capacity(rows.len()),
        tpms_fl: Vec::with_capacity(rows.len()),
        tpms_fr: Vec::with_capacity(rows.len()),
        tpms_rl: Vec::with_capacity(rows.len()),
        tpms_rr: Vec::with_capacity(rows.len()),
        ..Default::default()
    };

    let mut meta_dur_h: Option<f64> = None;
    if let Some(m) = meta {
        out.start_km = m.try_get("start_km")?;
        out.end_km = m.try_get("end_km")?;
        out.distance_km = m.try_get("distance")?;
        out.duration_min = m.try_get("duration_min")?;
        out.ascent = m.try_get("ascent")?;
        out.descent = m.try_get("descent")?;
        out.speed_max = m.try_get("speed_max")?;
        out.power_max = m.try_get("power_max")?;
        out.power_min = m.try_get("power_min")?;
        let start_dt: NaiveDateTime = m.try_get("start_date")?;
        let end_dt: Option<NaiveDateTime> = m.try_get("end_date")?;
        if let Some(end) = end_dt {
            let ms = (end - start_dt).num_milliseconds();
            if ms > 0 {
                meta_dur_h = Some(ms as f64 / 3_600_000.0);
            }
        } else if let Some(d_min) = out.duration_min
            && d_min > 0
        {
            meta_dur_h = Some(f64::from(d_min) / 60.0);
        }
    }

    let mut consumed = 0.0f64;
    let mut recovered = 0.0f64;
    let mut prev_ts: Option<i64> = None;
    let mut prev_pwr: Option<i16> = None;

    for r in rows {
        let ts_ms: i64 = r.try_get("ts_ms")?;
        let pwr: Option<i16> = r.try_get("power")?;
        if let (Some(t0), Some(p0), Some(p1)) = (prev_ts, prev_pwr, pwr) {
            let dt_h = (ts_ms - t0) as f64 / 3_600_000.0;
            if dt_h > 0.0 && dt_h < 0.1 {
                let p_avg = (f64::from(p0) + f64::from(p1)) * 0.5;
                if p_avg >= 0.0 {
                    consumed += p_avg * dt_h;
                } else {
                    recovered += (-p_avg) * dt_h;
                }
            }
        }
        prev_ts = Some(ts_ms);
        prev_pwr = pwr;

        out.ts.push(ts_ms);
        out.speed.push(r.try_get("speed")?);
        out.power.push(pwr);
        out.soc.push(r.try_get("battery_level")?);
        out.elev.push(r.try_get("elevation")?);
        out.lat.push(r.try_get("lat")?);
        out.lon.push(r.try_get("lon")?);
        out.outside_temp.push(r.try_get("outside_temp")?);
        out.inside_temp.push(r.try_get("inside_temp")?);
        out.tpms_fl.push(r.try_get("tpms_fl")?);
        out.tpms_fr.push(r.try_get("tpms_fr")?);
        out.tpms_rl.push(r.try_get("tpms_rl")?);
        out.tpms_rr.push(r.try_get("tpms_rr")?);
    }

    out.total_points = out.ts.len();
    if out.ts.len() >= 2 {
        out.energy_consumed_kwh = Some(round2(consumed));
        out.energy_recovered_kwh = Some(round2(recovered));
        let sample_dur_h = (out.ts[out.ts.len() - 1] - out.ts[0]) as f64 / 3_600_000.0;
        let dur_h = meta_dur_h.unwrap_or(sample_dur_h);
        if let Some(dist) = out.distance_km
            && dur_h > 0.0
        {
            out.avg_speed_kmh = Some(round1(dist / dur_h));
        }
    }
    if out.ts.len() > MAX_TELEMETRY_POINTS {
        let n = out.ts.len();
        let mut extra_pinned = Vec::new();
        for i in 1..n {
            if out.ts[i] - out.ts[i - 1] > 60_000 {
                extra_pinned.push(i - 1);
                extra_pinned.push(i);
            }
        }
        let chosen = crate::grafana_engine::select_extrema_indices(
            n,
            12,
            MAX_TELEMETRY_POINTS,
            &extra_pinned,
            |ci, r| match ci {
                0 => out.speed[r].map(f64::from),
                1 => out.power[r].map(f64::from),
                2 => out.soc[r].map(f64::from),
                3 => out.elev[r].map(f64::from),
                4 => Some(out.lat[r]).filter(|v| v.is_finite()),
                5 => Some(out.lon[r]).filter(|v| v.is_finite()),
                6 => out.outside_temp[r].filter(|v| v.is_finite()),
                7 => out.inside_temp[r].filter(|v| v.is_finite()),
                8 => out.tpms_fl[r].filter(|v| v.is_finite()),
                9 => out.tpms_fr[r].filter(|v| v.is_finite()),
                10 => out.tpms_rl[r].filter(|v| v.is_finite()),
                11 => out.tpms_rr[r].filter(|v| v.is_finite()),
                _ => None,
            },
        );
        compact_vec(&mut out.ts, &chosen);
        compact_vec(&mut out.speed, &chosen);
        compact_vec(&mut out.power, &chosen);
        compact_vec(&mut out.soc, &chosen);
        compact_vec(&mut out.elev, &chosen);
        compact_vec(&mut out.lat, &chosen);
        compact_vec(&mut out.lon, &chosen);
        compact_vec(&mut out.outside_temp, &chosen);
        compact_vec(&mut out.inside_temp, &chosen);
        compact_vec(&mut out.tpms_fl, &chosen);
        compact_vec(&mut out.tpms_fr, &chosen);
        compact_vec(&mut out.tpms_rl, &chosen);
        compact_vec(&mut out.tpms_rr, &chosen);
        out.sampled = true;
    }
    Ok(out)
}

pub async fn get_charge_telemetry(
    pool: &PgPool,
    charging_process_id: i32,
) -> Result<ColumnarChargeTelemetry> {
    let meta = sqlx::query(
        "SELECT
            cp.cost::float8 AS cost,
            cp.duration_min,
            cp.charge_energy_added::float8 AS charge_energy_added,
            cp.charge_energy_used::float8 AS charge_energy_used,
            cp.start_battery_level,
            cp.end_battery_level,
            cp.start_ideal_range_km::float8 AS start_ideal_range_km,
            cp.end_ideal_range_km::float8 AS end_ideal_range_km,
            cp.start_rated_range_km::float8 AS start_rated_range_km,
            cp.end_rated_range_km::float8 AS end_rated_range_km,
            cp.outside_temp_avg::float8 AS outside_temp_avg,
            p.latitude::float8 AS latitude,
            p.longitude::float8 AS longitude,
            COALESCE(g.name, NULLIF(CONCAT_WS(', ', COALESCE(a.name, NULLIF(CONCAT_WS(' ', a.road, a.house_number), '')), a.city), '')) AS location
         FROM public.charging_processes cp
         LEFT JOIN public.positions p ON p.id = cp.position_id
         LEFT JOIN public.geofences g ON g.id = cp.geofence_id
         LEFT JOIN public.addresses a ON a.id = cp.address_id
         WHERE cp.id = $1",
    )
    .bind(charging_process_id)
    .fetch_optional(pool)
    .await?;

    let rows = sqlx::query(
        "SELECT
            (extract(epoch FROM date) * 1000)::bigint AS ts_ms,
            charger_power,
            charger_voltage,
            charger_actual_current,
            battery_level,
            charge_energy_added::float8 AS energy_added,
            outside_temp::float8 AS outside_temp,
            battery_heater_on,
            ideal_battery_range_km::float8 AS ideal_range_km,
            rated_battery_range_km::float8 AS rated_range_km
         FROM public.charges
         WHERE charging_process_id = $1
         ORDER BY date ASC, id ASC",
    )
    .bind(charging_process_id)
    .fetch_all(pool)
    .await?;

    let mut out = ColumnarChargeTelemetry {
        charge_id: charging_process_id,
        ts: Vec::with_capacity(rows.len()),
        power: Vec::with_capacity(rows.len()),
        voltage: Vec::with_capacity(rows.len()),
        current: Vec::with_capacity(rows.len()),
        soc: Vec::with_capacity(rows.len()),
        energy_added: Vec::with_capacity(rows.len()),
        outside_temp: Vec::with_capacity(rows.len()),
        battery_heater: Vec::with_capacity(rows.len()),
        ideal_range_km: Vec::with_capacity(rows.len()),
        rated_range_km: Vec::with_capacity(rows.len()),
        ..Default::default()
    };

    if let Some(m) = meta {
        out.cost = m.try_get("cost")?;
        out.duration_min = m.try_get("duration_min")?;
        out.charge_energy_added = m.try_get("charge_energy_added")?;
        out.charge_energy_used = m.try_get("charge_energy_used")?;
        out.start_battery_level = m.try_get("start_battery_level")?;
        out.end_battery_level = m.try_get("end_battery_level")?;
        out.start_ideal_range_km = m.try_get("start_ideal_range_km")?;
        out.end_ideal_range_km = m.try_get("end_ideal_range_km")?;
        out.start_rated_range_km = m.try_get("start_rated_range_km")?;
        out.end_rated_range_km = m.try_get("end_rated_range_km")?;
        out.outside_temp_avg = m.try_get("outside_temp_avg")?;
        out.latitude = m.try_get("latitude")?;
        out.longitude = m.try_get("longitude")?;
        out.location = m.try_get("location")?;
    }

    let mut pwr_sum = 0.0f64;
    let mut pwr_cnt = 0usize;
    for r in rows {
        let p: Option<i16> = r.try_get("charger_power")?;
        if let Some(pv) = p {
            pwr_sum += f64::from(pv);
            pwr_cnt += 1;
        }
        out.ts.push(r.try_get("ts_ms")?);
        out.power.push(p);
        out.voltage.push(r.try_get("charger_voltage")?);
        out.current.push(r.try_get("charger_actual_current")?);
        out.soc.push(r.try_get("battery_level")?);
        out.energy_added.push(r.try_get("energy_added")?);
        out.outside_temp.push(r.try_get("outside_temp")?);
        out.battery_heater.push(r.try_get("battery_heater_on")?);
        out.ideal_range_km.push(r.try_get("ideal_range_km")?);
        out.rated_range_km.push(r.try_get("rated_range_km")?);
    }
    out.total_points = out.ts.len();
    if pwr_cnt > 0 {
        out.avg_power_kw = Some(round1(pwr_sum / pwr_cnt as f64));
    }
    if out.ts.len() > MAX_TELEMETRY_POINTS {
        let n = out.ts.len();
        let mut extra_pinned = Vec::new();
        for i in 1..n {
            if out.ts[i] - out.ts[i - 1] > 300_000 {
                extra_pinned.push(i - 1);
                extra_pinned.push(i);
            }
        }
        let chosen = crate::grafana_engine::select_extrema_indices(
            n,
            8,
            MAX_TELEMETRY_POINTS,
            &extra_pinned,
            |ci, r| match ci {
                0 => out.power[r].map(f64::from),
                1 => out.voltage[r].map(f64::from),
                2 => out.current[r].map(f64::from),
                3 => out.soc[r].map(f64::from),
                4 => out.energy_added[r].filter(|v| v.is_finite()),
                5 => out.outside_temp[r].filter(|v| v.is_finite()),
                6 => out.ideal_range_km[r].filter(|v| v.is_finite()),
                7 => out.rated_range_km[r].filter(|v| v.is_finite()),
                _ => None,
            },
        );
        compact_vec(&mut out.ts, &chosen);
        compact_vec(&mut out.power, &chosen);
        compact_vec(&mut out.voltage, &chosen);
        compact_vec(&mut out.current, &chosen);
        compact_vec(&mut out.soc, &chosen);
        compact_vec(&mut out.energy_added, &chosen);
        compact_vec(&mut out.outside_temp, &chosen);
        compact_vec(&mut out.battery_heater, &chosen);
        compact_vec(&mut out.ideal_range_km, &chosen);
        compact_vec(&mut out.rated_range_km, &chosen);
        out.sampled = true;
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct DrivesFilter {
    pub car_id: i16,
    pub from: NaiveDateTime,
    pub to: NaiveDateTime,
    pub length_unit: LengthUnit,
    pub temperature_unit: TemperatureUnit,
    pub preferred_range: PreferredRange,
    pub min_distance: Decimal,
    pub min_speed: Decimal,
    pub geofence_ids: Option<Vec<i32>>,
    pub location: Option<String>,
    pub efficiency_mode: String,
    pub sort_by: Option<String>,
    pub sort_dir: Option<String>,
    pub include_reduced_range: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct DriveListRow {
    pub start_date_ts: Option<Decimal>,
    pub end_date_ts: Option<Decimal>,
    pub car_id: Option<i16>,
    pub start_path: Option<String>,
    pub end_path: Option<String>,
    pub duration_str: Option<String>,
    pub drive_id: Option<i32>,
    pub start_date: Option<NaiveDateTime>,
    pub start_address: Option<String>,
    pub end_address: Option<String>,
    pub duration_min: Option<i16>,
    pub distance: Option<Decimal>,
    pub start_battery_level: Option<i16>,
    pub end_battery_level: Option<i16>,
    pub outside_temp: Option<Decimal>,
    pub speed_avg: Option<Decimal>,
    pub speed_max: Option<Decimal>,
    pub power_max: Option<i16>,
    pub has_reduced_range: Option<bool>,
    pub efficiency: Option<f64>,
    pub consumption_kwh: Option<f64>,
    pub consumption_wh_per_distance: Option<f64>,
    #[sqlx(default)]
    #[serde(default)]
    pub collapsed_count: i32,
    #[sqlx(skip)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collapsed_drive_ids: Vec<i32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct DrivePickerRow {
    pub drive_id: i32,
    pub start_date: NaiveDateTime,
    pub distance: Option<Decimal>,
    pub start_address: Option<String>,
    pub end_address: Option<String>,
}

const DRIVE_PICKER_SQL: &str = r#"
SELECT
  d.id AS drive_id,
  d.start_date,
  public.convert_km(d.distance::numeric, $4::unit_of_length::text) AS distance,
  COALESCE(sg.name, CONCAT_WS(', ', COALESCE(sa.name, nullif(CONCAT_WS(' ', sa.road, sa.house_number), '')), COALESCE(sa.city, sa.neighbourhood))) AS start_address,
  COALESCE(eg.name, CONCAT_WS(', ', COALESCE(ea.name, nullif(CONCAT_WS(' ', ea.road, ea.house_number), '')), COALESCE(ea.city, ea.neighbourhood))) AS end_address
FROM public.drives d
LEFT JOIN public.addresses sa ON d.start_address_id = sa.id
LEFT JOIN public.addresses ea ON d.end_address_id = ea.id
LEFT JOIN public.geofences sg ON d.start_geofence_id = sg.id
LEFT JOIN public.geofences eg ON d.end_geofence_id = eg.id
WHERE d.car_id = $1
  AND d.start_date BETWEEN $2 AND $3
  AND (
    d.end_date IS NOT NULL
    OR EXISTS (
      SELECT 1 FROM public.positions p
      WHERE p.car_id = d.car_id
        AND p.date >= d.start_date - INTERVAL '1 day'
        AND p.drive_id = d.id
    )
  )
ORDER BY d.id DESC
"#;

pub async fn list_drives_picker(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    length_unit: LengthUnit,
) -> Result<Vec<DrivePickerRow>> {
    let rows: Vec<DrivePickerRow> = sqlx::query_as(DRIVE_PICKER_SQL)
        .bind(car_id)
        .bind(from)
        .bind(to)
        .bind(length_unit)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

pub async fn list_drives(pool: &PgPool, params: &DrivesFilter) -> Result<Vec<DriveListRow>> {
    let rows: Vec<DriveListRow> = sqlx::query_as(DRIVES_SQL)
        .bind(params.car_id)
        .bind(params.from)
        .bind(params.to)
        .bind(params.length_unit)
        .bind(params.temperature_unit)
        .bind(params.preferred_range)
        .bind(params.min_distance)
        .bind(params.min_speed)
        .bind(params.geofence_ids.as_deref())
        .bind(params.location.as_deref())
        .bind(&params.efficiency_mode)
        .bind(params.sort_by.as_deref())
        .bind(params.sort_dir.as_deref())
        .bind(params.include_reduced_range)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct ChargeListRow {
    pub id: i32,
    pub car_id: i16,
    pub start_date: NaiveDateTime,
    pub end_date: Option<NaiveDateTime>,
    pub duration_min: Option<i16>,
    pub charge_energy_added: Option<Decimal>,
    pub charge_energy_used: Option<Decimal>,
    pub start_battery_level: Option<i16>,
    pub end_battery_level: Option<i16>,
    pub outside_temp_avg: Option<Decimal>,
    pub cost: Option<Decimal>,
    pub geofence_id: Option<i32>,
    pub location: Option<String>,
    pub charger_type: String,
}

pub async fn list_charges(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> Result<Vec<ChargeListRow>> {
    let rows: Vec<ChargeListRow> = sqlx::query_as(
        "SELECT
            cp.id,
            cp.car_id,
            cp.start_date,
            cp.end_date,
            cp.duration_min,
            cp.charge_energy_added,
            cp.charge_energy_used,
            cp.start_battery_level,
            cp.end_battery_level,
            cp.outside_temp_avg,
            cp.cost,
            cp.geofence_id,
            COALESCE(g.name, CONCAT_WS(', ', COALESCE(a.name, nullif(CONCAT_WS(' ', a.road, a.house_number), '')), COALESCE(a.city, a.neighbourhood))) AS location,
            COALESCE((
                SELECT CASE WHEN bool_or(c.fast_charger_present) THEN
                    CASE WHEN mode() WITHIN GROUP (ORDER BY c.fast_charger_brand) = 'Tesla'
                         THEN 'Supercharger' ELSE 'DC' END
                    ELSE 'AC' END
                FROM public.charges c WHERE c.charging_process_id = cp.id
            ), 'AC') AS charger_type
         FROM public.charging_processes cp
         LEFT JOIN public.geofences g ON g.id = cp.geofence_id
         LEFT JOIN public.addresses a ON a.id = cp.address_id
         WHERE cp.car_id = $1 AND cp.start_date BETWEEN $2 AND $3
         ORDER BY cp.start_date DESC",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChargesSummary {
    pub total_added_kwh: f64,
    pub total_used_kwh: f64,
    pub total_cost: f64,
    pub home_kwh: f64,
    pub supercharger_kwh: f64,
    pub dc_other_kwh: f64,
    pub ac_other_kwh: f64,
    pub monthly: Vec<MonthlyChargePoint>,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct MonthlyChargePoint {
    pub month: String,
    pub energy_kwh: f64,
    pub cost: f64,
}

pub async fn get_charges_summary(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> Result<ChargesSummary> {
    let rows = list_charges(pool, car_id, from, to).await?;
    Ok(summarize_charge_rows(&rows))
}

pub fn summarize_charge_rows(rows: &[ChargeListRow]) -> ChargesSummary {
    let mut summary = ChargesSummary {
        total_added_kwh: 0.0,
        total_used_kwh: 0.0,
        total_cost: 0.0,
        home_kwh: 0.0,
        supercharger_kwh: 0.0,
        dc_other_kwh: 0.0,
        ac_other_kwh: 0.0,
        monthly: Vec::new(),
    };
    let mut monthly_map: BTreeMap<String, (f64, f64)> = BTreeMap::new();

    for r in rows {
        let added = r.charge_energy_added.and_then(|d| d.to_f64()).unwrap_or(0.0);
        let used = r
            .charge_energy_used
            .and_then(|d| d.to_f64())
            .unwrap_or(added);
        let cost = r.cost.and_then(|d| d.to_f64()).unwrap_or(0.0);
        summary.total_added_kwh += added;
        summary.total_used_kwh += used;
        summary.total_cost += cost;

        match r.charger_type.as_str() {
            "Supercharger" => summary.supercharger_kwh += added,
            "DC" => summary.dc_other_kwh += added,
            _ if r.geofence_id.is_some() => summary.home_kwh += added,
            _ => summary.ac_other_kwh += added,
        }

        let month_key = r.start_date.format("%Y-%m").to_string();
        let entry = monthly_map.entry(month_key).or_insert((0.0, 0.0));
        entry.0 += added;
        entry.1 += cost;
    }

    summary.monthly = monthly_map
        .into_iter()
        .map(|(month, (energy_kwh, cost))| MonthlyChargePoint {
            month,
            energy_kwh,
            cost,
        })
        .collect();
    summary
}

pub async fn update_charge_cost(
    pool: &PgPool,
    charge_id: i32,
    cost: Option<Decimal>,
    cost_per_kwh: Option<Decimal>,
) -> Result<Decimal> {
    update_charge_cost_opt(pool, charge_id, cost, cost_per_kwh, false)
        .await?
        .ok_or_else(|| DbError::Config("cost was cleared".to_owned()))
}

pub async fn update_charge_cost_opt(
    pool: &PgPool,
    charge_id: i32,
    cost: Option<Decimal>,
    cost_per_kwh: Option<Decimal>,
    clear: bool,
) -> Result<Option<Decimal>> {
    crate::tariffs::ensure_manual_charge_costs_table(pool).await?;
    let existing: Option<(Option<Decimal>, Option<Decimal>)> = sqlx::query_as(
        "SELECT charge_energy_used, charge_energy_added FROM public.charging_processes WHERE id = $1",
    )
    .bind(charge_id)
    .fetch_optional(pool)
    .await?;

    let Some((used, added)) = existing else {
        return Err(DbError::ChargingProcessNotFound(charge_id));
    };

    if clear {
        let mut tx = pool.begin().await?;
        sqlx::query("UPDATE public.charging_processes SET cost = NULL WHERE id = $1")
            .bind(charge_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM public.tm_manual_charge_costs WHERE charging_process_id = $1")
            .bind(charge_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        return Ok(None);
    }

    let new_cost = match (cost, cost_per_kwh) {
        (Some(c), _) => {
            if c.is_sign_negative() {
                return Err(DbError::Config("cost must be >= 0".to_owned()));
            }
            c.round_dp(2)
        }
        (None, Some(rate)) => {
            if rate.is_sign_negative() {
                return Err(DbError::Config("cost_per_kwh must be >= 0".to_owned()));
            }
            let energy = used
                .filter(|v| *v > Decimal::ZERO)
                .or_else(|| added.filter(|v| *v > Decimal::ZERO))
                .ok_or_else(|| {
                    DbError::Config(
                        "cannot compute cost_per_kwh without positive charge energy".to_owned(),
                    )
                })?;
            let raw_total = energy
                .checked_mul(rate)
                .ok_or_else(|| DbError::Config("cost_per_kwh * energy overflows numeric range".to_owned()))?;
            raw_total.round_dp(2)
        }
        (None, None) => {
            return Err(DbError::Config(
                "either cost or cost_per_kwh is required".to_owned(),
            ));
        }
    };

    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE public.charging_processes SET cost = $2 WHERE id = $1")
        .bind(charge_id)
        .bind(new_cost)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO public.tm_manual_charge_costs (charging_process_id, updated_at)
         VALUES ($1, NOW() AT TIME ZONE 'UTC')
         ON CONFLICT (charging_process_id) DO UPDATE SET updated_at = EXCLUDED.updated_at",
    )
    .bind(charge_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Some(new_cost))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatteryHealthPoint {
    pub ts_ms: i64,
    pub usable_kwh: f64,
    pub max_range_km: f64,
    pub odometer_km: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatteryHealthBin {
    pub period: String,
    pub median_kwh: f64,
    pub health_pct: Option<f64>,
    pub odometer_km: Option<f64>,
    pub sample_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatteryHealthReport {
    pub points: Vec<BatteryHealthPoint>,
    pub regression_slope_kwh_per_day: Option<f64>,
    pub regression_intercept_kwh: Option<f64>,
    pub slope_per_year: Option<f64>,
    pub intercept: Option<f64>,
    pub latest_usable_kwh: Option<f64>,
    pub original_usable_kwh: Option<f64>,
    pub current_capacity_kwh: Option<f64>,
    pub usable_capacity_new_kwh: Option<f64>,
    pub usable_kwh_new_custom: Option<f64>,
    pub health_pct: Option<f64>,
    pub degradation_pct: Option<f64>,
    pub charge_cycles: Option<f64>,
    pub total_energy_added_kwh: f64,
    pub half_month_series: Vec<BatteryHealthBin>,
    pub loss_pct_per_year: Option<f64>,
    pub loss_pct_per_10k_km: Option<f64>,
    pub projected_80pct_km: Option<f64>,
    pub projected_100k_km_kwh: Option<f64>,
    pub projected_100k_km_pct: Option<f64>,
    pub projected_200k_km_kwh: Option<f64>,
    pub projected_200k_km_pct: Option<f64>,
}

pub async fn get_battery_health(
    pool: &PgPool,
    car_id: i16,
    preferred_range: PreferredRange,
) -> Result<BatteryHealthReport> {
    get_battery_health_with_range(pool, car_id, preferred_range).await
}

pub async fn get_battery_health_v2(
    pool: &PgPool,
    car_id: i16,
) -> Result<BatteryHealthReport> {
    let pref: Option<(PreferredRange,)> =
        sqlx::query_as("SELECT preferred_range FROM public.settings ORDER BY id ASC LIMIT 1")
            .fetch_optional(pool)
            .await?;
    let preferred_range = pref.map(|(p,)| p).unwrap_or(PreferredRange::Ideal);
    get_battery_health_with_range(pool, car_id, preferred_range).await
}

async fn get_battery_health_with_range(
    pool: &PgPool,
    car_id: i16,
    preferred_range: PreferredRange,
) -> Result<BatteryHealthReport> {
    let range_col = match preferred_range {
        PreferredRange::Ideal => "end_ideal_range_km",
        PreferredRange::Rated => "end_rated_range_km",
    };

    let sql = format!(
        "SELECT
            (extract(epoch FROM cp.end_date) * 1000)::bigint AS ts_ms,
            ((COALESCE(cp.end_rated_range_km, cp.{range_col})::float8 / NULLIF(cp.end_battery_level, 0)) * 100.0 * COALESCE(c.efficiency, 0.15)) AS usable_kwh,
            ((COALESCE(cp.{range_col}, cp.end_rated_range_km)::float8 / NULLIF(cp.end_battery_level, 0)) * 100.0) AS max_range_km,
            COALESCE(p.odometer, 0.0) AS odometer_km
         FROM public.charging_processes cp
         JOIN public.cars c ON c.id = cp.car_id
         LEFT JOIN public.positions p ON p.id = cp.position_id
         WHERE cp.car_id = $1
           AND cp.end_date IS NOT NULL
           AND cp.end_battery_level >= 50
           AND (cp.end_battery_level - COALESCE(cp.start_battery_level, 0)) >= 15
           AND COALESCE(cp.end_rated_range_km, cp.{range_col}) IS NOT NULL
         ORDER BY cp.end_date ASC"
    );

    let rows = sqlx::query(&sql).bind(car_id).fetch_all(pool).await?;
    let mut points = Vec::with_capacity(rows.len());
    for r in rows {
        let usable_kwh: Option<f64> = r.try_get("usable_kwh")?;
        let max_range_km: Option<f64> = r.try_get("max_range_km")?;
        if let (Some(u), Some(mr)) = (usable_kwh, max_range_km)
            && u.is_finite()
            && u > 10.0
            && u < 200.0
        {
            points.push(BatteryHealthPoint {
                ts_ms: r.try_get("ts_ms")?,
                usable_kwh: round2(u),
                max_range_km: round1(mr),
                odometer_km: r.try_get("odometer_km")?,
            });
        }
    }

    let custom_new: Option<(Option<f64>,)> = sqlx::query_as(
        "SELECT cs.usable_kwh_new::float8
         FROM public.cars c
         JOIN public.car_settings cs ON cs.id = c.settings_id
         WHERE c.id = $1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?;
    let usable_kwh_new_custom = custom_new
        .and_then(|(v,)| v)
        .filter(|&v| v.is_finite() && v > 0.0)
        .map(round2);

    let (total_energy_added_raw,): (f64,) = sqlx::query_as(
        "SELECT COALESCE(SUM(charge_energy_added), 0.0)::float8
         FROM public.charging_processes
         WHERE car_id = $1 AND charge_energy_added IS NOT NULL AND charge_energy_added > 0",
    )
    .bind(car_id)
    .fetch_one(pool)
    .await?;
    let total_energy_added_kwh = round2(total_energy_added_raw);

    let max_observed = points
        .iter()
        .map(|p| p.usable_kwh)
        .reduce(f64::max);
    let usable_capacity_new_kwh = usable_kwh_new_custom.or(max_observed);

    // Group into half-month bins chronologically.
    let mut bins: BTreeMap<String, Vec<&BatteryHealthPoint>> = BTreeMap::new();
    for p in &points {
        if let Some(dt) = DateTime::from_timestamp_millis(p.ts_ms) {
            let nd = dt.naive_utc().date();
            let half = if nd.day() <= 15 { "H1" } else { "H2" };
            let key = format!("{:04}-{:02} {}", nd.year(), nd.month(), half);
            bins.entry(key).or_default().push(p);
        }
    }

    let mut half_month_series = Vec::with_capacity(bins.len());
    for (period, pts) in bins {
        let mut kwhs: Vec<f64> = pts.iter().map(|p| p.usable_kwh).collect();
        let median_kwh = round2(median_sorted(&mut kwhs));
        let mut odos: Vec<f64> = pts
            .iter()
            .map(|p| p.odometer_km)
            .filter(|&o| o > 0.0 && o.is_finite())
            .collect();
        let odometer_km = if odos.is_empty() {
            None
        } else {
            Some(round1(median_sorted(&mut odos)))
        };
        let health_pct = usable_capacity_new_kwh
            .filter(|&cap| cap > 0.0)
            .map(|cap| round2((median_kwh / cap) * 100.0));
        half_month_series.push(BatteryHealthBin {
            period,
            median_kwh,
            health_pct,
            odometer_km,
            sample_count: pts.len() as i64,
        });
    }

    let (slope, intercept) = linear_regression(&points);
    let slope_per_year = slope.map(|s| round2(s * 365.25));
    let original = points.first().map(|p| p.usable_kwh);
    let latest = points.last().map(|p| p.usable_kwh);
    let current_capacity_kwh = half_month_series
        .last()
        .map(|b| b.median_kwh)
        .or(latest);

    let health_pct = match (current_capacity_kwh, usable_capacity_new_kwh) {
        (Some(cur), Some(cap)) if cap > 0.0 => Some(round2((cur / cap) * 100.0)),
        _ => None,
    };
    let degradation_pct = health_pct
        .map(|h| round2((100.0 - h).max(0.0)))
        .or_else(|| match (original, latest) {
            (Some(o), Some(l)) if o > 0.0 => Some(round2(((o - l) / o) * 100.0)),
            _ => None,
        });

    let charge_cycles = usable_capacity_new_kwh
        .filter(|&cap| cap > 0.0)
        .map(|cap| round1(total_energy_added_kwh / cap));

    let loss_pct_per_year = match (slope, usable_capacity_new_kwh) {
        (Some(s), Some(cap)) if cap > 0.0 => Some(round2(((-s * 365.25) / cap) * 100.0)),
        _ => None,
    };

    let (odo_slope, odo_intercept) = linear_regression_odometer(&points);
    let loss_pct_per_10k_km = match (odo_slope, usable_capacity_new_kwh) {
        (Some(s), Some(cap)) if cap > 0.0 => Some(round2(((-s * 10_000.0) / cap) * 100.0)),
        _ => None,
    };
    let projected_80pct_km = match (odo_slope, odo_intercept, usable_capacity_new_kwh) {
        (Some(s), Some(b), Some(cap)) if s < -1e-7 && cap > 0.0 => {
            let target_kwh = 0.80 * cap;
            let x = (target_kwh - b) / s;
            if x.is_finite() && x > 0.0 {
                Some(x.round())
            } else {
                None
            }
        }
        _ => None,
    };

    let valid_odo: Vec<f64> = points
        .iter()
        .map(|p| p.odometer_km)
        .filter(|&o| o > 0.0 && o.is_finite())
        .collect();
    let odo_span = if valid_odo.len() >= 3 {
        let min_o = valid_odo.iter().copied().reduce(f64::min).unwrap_or(0.0);
        let max_o = valid_odo.iter().copied().reduce(f64::max).unwrap_or(0.0);
        max_o - min_o
    } else {
        0.0
    };
    let project_at = |km: f64| -> (Option<f64>, Option<f64>) {
        if odo_span < 1000.0 {
            return (None, None);
        }
        match (odo_slope, odo_intercept, usable_capacity_new_kwh) {
            (Some(s), Some(b), Some(cap)) if cap > 0.0 && s.is_finite() && b.is_finite() => {
                let raw_kwh = (s * km + b).max(0.0);
                let pct = ((raw_kwh / cap) * 100.0).clamp(0.0, 100.0);
                (Some(round2(raw_kwh)), Some(round1(pct)))
            }
            _ => (None, None),
        }
    };
    let (projected_100k_km_kwh, projected_100k_km_pct) = project_at(100_000.0);
    let (projected_200k_km_kwh, projected_200k_km_pct) = project_at(200_000.0);

    Ok(BatteryHealthReport {
        points,
        regression_slope_kwh_per_day: slope,
        regression_intercept_kwh: intercept,
        slope_per_year,
        intercept,
        latest_usable_kwh: latest,
        original_usable_kwh: original,
        current_capacity_kwh,
        usable_capacity_new_kwh,
        usable_kwh_new_custom,
        health_pct,
        degradation_pct,
        charge_cycles,
        total_energy_added_kwh,
        half_month_series,
        loss_pct_per_year,
        loss_pct_per_10k_km,
        projected_80pct_km,
        projected_100k_km_kwh,
        projected_100k_km_pct,
        projected_200k_km_kwh,
        projected_200k_km_pct,
    })
}

fn median_sorted(vals: &mut [f64]) -> f64 {
    vals.sort_by(|a, b| a.total_cmp(b));
    let n = vals.len();
    if n % 2 == 1 {
        vals[n / 2]
    } else {
        (vals[n / 2 - 1] + vals[n / 2]) / 2.0
    }
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn linear_regression_odometer(points: &[BatteryHealthPoint]) -> (Option<f64>, Option<f64>) {
    let valid: Vec<(f64, f64)> = points
        .iter()
        .filter(|p| p.odometer_km > 0.0 && p.odometer_km.is_finite())
        .map(|p| (p.odometer_km, p.usable_kwh))
        .collect();
    if valid.len() < 2 {
        return (None, None);
    }
    let n = valid.len() as f64;
    let mut sum_x = 0.0;
    let mut sum_y = 0.0;
    let mut sum_xx = 0.0;
    let mut sum_xy = 0.0;
    for &(x, y) in &valid {
        sum_x += x;
        sum_y += y;
        sum_xx += x * x;
        sum_xy += x * y;
    }
    let denom = n * sum_xx - sum_x * sum_x;
    if denom.abs() < 1e-6 {
        return (None, None);
    }
    let slope = (n * sum_xy - sum_x * sum_y) / denom;
    let intercept = (sum_y - slope * sum_x) / n;
    (Some(slope), Some(intercept))
}

fn linear_regression(points: &[BatteryHealthPoint]) -> (Option<f64>, Option<f64>) {
    if points.len() < 2 {
        return (None, None);
    }
    let t0 = points[0].ts_ms as f64;
    let n = points.len() as f64;
    let mut sum_x = 0.0;
    let mut sum_y = 0.0;
    let mut sum_xx = 0.0;
    let mut sum_xy = 0.0;
    for p in points {
        let x = (p.ts_ms as f64 - t0) / 86_400_000.0; // days since first sample
        let y = p.usable_kwh;
        sum_x += x;
        sum_y += y;
        sum_xx += x * x;
        sum_xy += x * y;
    }
    let denom = n * sum_xx - sum_x * sum_x;
    if denom.abs() < 1e-12 {
        return (None, None);
    }
    let slope = (n * sum_xy - sum_x * sum_y) / denom;
    let intercept = (sum_y - slope * sum_x) / n;
    (Some(slope), Some(intercept))
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct EfficiencyTempBin {
    pub temp_c: f64,
    pub wh_per_km: f64,
    pub drive_count: i64,
    pub distance_km: f64,
}

pub async fn get_efficiency_by_temp(
    pool: &PgPool,
    car_id: i16,
    preferred_range: PreferredRange,
) -> Result<Vec<EfficiencyTempBin>> {
    get_efficiency_by_temp_range(pool, car_id, preferred_range, None).await
}

pub async fn get_efficiency_by_temp_range(
    pool: &PgPool,
    car_id: i16,
    preferred_range: PreferredRange,
    range: Option<(NaiveDateTime, NaiveDateTime)>,
) -> Result<Vec<EfficiencyTempBin>> {
    let range_diff_expr = match preferred_range {
        PreferredRange::Ideal => "d.start_ideal_range_km - d.end_ideal_range_km",
        PreferredRange::Rated => "d.start_rated_range_km - d.end_rated_range_km",
    };
    let time_clause = if range.is_some() {
        " AND d.start_date BETWEEN $2 AND $3"
    } else {
        ""
    };

    let sql = format!(
        "SELECT
            (round(d.outside_temp_avg::numeric / 2.0) * 2)::float8 AS temp_c,
            (sum(({range_diff_expr}) * COALESCE(c.efficiency, 0.15)) / NULLIF(sum(d.distance), 0) * 1000.0)::float8 AS wh_per_km,
            count(*) AS drive_count,
            COALESCE(sum(d.distance), 0.0)::float8 AS distance_km
         FROM public.drives d
         JOIN public.cars c ON c.id = d.car_id
         WHERE d.car_id = $1
           AND d.outside_temp_avg IS NOT NULL
           AND d.distance >= 5.0
           AND ({range_diff_expr}) > 0{time_clause}
         GROUP BY 1
         HAVING sum(d.distance) >= 5.0
         ORDER BY 1 ASC"
    );

    let mut q = sqlx::query_as::<_, EfficiencyTempBin>(&sql).bind(car_id);
    if let Some((from, to)) = range {
        q = q.bind(from).bind(to);
    }
    let rows = q.fetch_all(pool).await?;
    Ok(rows)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OverviewStats {
    pub total_drives: i64,
    pub total_distance_km: f64,
    pub total_charges: i64,
    pub total_energy_added_kwh: f64,
    pub total_charge_cost: f64,
    pub odometer_km: Option<f64>,
}

pub async fn get_overview_stats(pool: &PgPool, car_id: i16) -> Result<OverviewStats> {
    let (total_drives, total_distance_km): (i64, f64) = sqlx::query_as(
        "SELECT count(*), COALESCE(sum(distance), 0.0)::float8 FROM public.drives WHERE car_id = $1",
    )
    .bind(car_id)
    .fetch_one(pool)
    .await?;

    let (total_charges, total_energy_added_kwh, total_charge_cost): (i64, f64, f64) = sqlx::query_as(
        "SELECT count(*),
                COALESCE(sum(charge_energy_added)::float8, 0.0),
                COALESCE(sum(cost)::float8, 0.0)
         FROM public.charging_processes
         WHERE car_id = $1",
    )
    .bind(car_id)
    .fetch_one(pool)
    .await?;

    let odo: Option<(Option<f64>,)> = sqlx::query_as(
        "SELECT odometer
         FROM public.positions
         WHERE car_id = $1
           AND ideal_battery_range_km IS NOT NULL
           AND odometer IS NOT NULL
         ORDER BY date DESC
         LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?;

    Ok(OverviewStats {
        total_drives,
        total_distance_km,
        total_charges,
        total_energy_added_kwh,
        total_charge_cost,
        odometer_km: odo.and_then(|(o,)| o),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimelineSegment {
    pub kind: String,
    pub start_min: f64,
    pub end_min: f64,
    pub duration_min: f64,
    pub detail: Option<String>,
    pub ref_id: Option<i32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TimelineTotals {
    pub driving: f64,
    pub charging: f64,
    pub online: f64,
    pub asleep: f64,
    pub offline: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DayTimeline {
    pub date: String,
    pub wakeup_count: i64,
    pub totals_min: TimelineTotals,
    pub segments: Vec<TimelineSegment>,
}

#[derive(sqlx::FromRow)]
struct TimelineDriveRow {
    id: i32,
    start_date: NaiveDateTime,
    end_date: Option<NaiveDateTime>,
    distance: Option<f64>,
    start_loc: Option<String>,
    end_loc: Option<String>,
}

#[derive(sqlx::FromRow)]
struct TimelineChargeRow {
    id: i32,
    start_date: NaiveDateTime,
    end_date: Option<NaiveDateTime>,
    charge_energy_added: Option<f64>,
    location: Option<String>,
}

#[derive(sqlx::FromRow)]
struct TimelineStateRow {
    id: i32,
    state: String,
    start_date: NaiveDateTime,
    end_date: Option<NaiveDateTime>,
}

pub async fn get_day_timeline(
    pool: &PgPool,
    car_id: i16,
    date: NaiveDate,
    tz_offset_mins: i32,
) -> Result<DayTimeline> {
    let local_start = date
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| DbError::Config(format!("invalid date {date}")))?;
    let utc_start = local_start - Duration::minutes(tz_offset_mins as i64);
    let utc_end = utc_start + Duration::days(1);
    let now_utc = Utc::now().naive_utc();
    if now_utc <= utc_start {
        return Ok(DayTimeline {
            date: date.format("%Y-%m-%d").to_string(),
            wakeup_count: 0,
            totals_min: TimelineTotals::default(),
            segments: Vec::new(),
        });
    }
    let open_cap = if now_utc < utc_end {
        now_utc
    } else {
        utc_end
    };

    let drives: Vec<TimelineDriveRow> = sqlx::query_as(
        "SELECT
            d.id,
            d.start_date,
            d.end_date,
            d.distance,
            COALESCE(sg.name, sa.name, sa.road, sa.city) AS start_loc,
            COALESCE(eg.name, ea.name, ea.road, ea.city) AS end_loc
         FROM public.drives d
         LEFT JOIN public.geofences sg ON sg.id = d.start_geofence_id
         LEFT JOIN public.geofences eg ON eg.id = d.end_geofence_id
         LEFT JOIN public.addresses sa ON sa.id = d.start_address_id
         LEFT JOIN public.addresses ea ON ea.id = d.end_address_id
         WHERE d.car_id = $1
           AND d.start_date < $3
           AND (d.end_date > $2 OR (d.end_date IS NULL AND d.start_date >= ($4::timestamp - INTERVAL '24 hours')))
         ORDER BY d.start_date ASC, d.id ASC",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .bind(open_cap)
    .fetch_all(pool)
    .await?;

    let charges: Vec<TimelineChargeRow> = sqlx::query_as(
        "SELECT
            cp.id,
            cp.start_date,
            cp.end_date,
            cp.charge_energy_added::float8 AS charge_energy_added,
            COALESCE(g.name, a.name, a.road, a.city) AS location
         FROM public.charging_processes cp
         LEFT JOIN public.geofences g ON g.id = cp.geofence_id
         LEFT JOIN public.addresses a ON a.id = cp.address_id
         WHERE cp.car_id = $1
           AND cp.start_date < $3
           AND (cp.end_date > $2 OR (cp.end_date IS NULL AND cp.start_date >= ($4::timestamp - INTERVAL '24 hours')))
         ORDER BY cp.start_date ASC, cp.id ASC",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .bind(open_cap)
    .fetch_all(pool)
    .await?;

    let states: Vec<TimelineStateRow> = sqlx::query_as(
        "SELECT id, state::text AS state, start_date, end_date
         FROM public.states
         WHERE car_id = $1
           AND start_date < $3
           AND COALESCE(end_date, $4) > $2
         ORDER BY start_date ASC, id ASC",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .bind(open_cap)
    .fetch_all(pool)
    .await?;

    let prev_state_row: Option<(String,)> = sqlx::query_as(
        "SELECT state::text
         FROM public.states
         WHERE car_id = $1 AND start_date < $2
         ORDER BY start_date DESC, id DESC
         LIMIT 1",
    )
    .bind(car_id)
    .bind(utc_start)
    .fetch_optional(pool)
    .await?;

    let mut wakeup_count = 0i64;
    let mut prev_state = prev_state_row.map(|(s,)| s);
    for s in &states {
        if s.start_date >= utc_start
            && s.start_date < utc_end
            && s.state == "online"
            && matches!(prev_state.as_deref(), Some("asleep" | "offline"))
        {
            wakeup_count += 1;
        }
        prev_state = Some(s.state.clone());
    }

    let clamp_secs = |start: NaiveDateTime, end: Option<NaiveDateTime>| -> Option<(i64, i64)> {
        let e = end.unwrap_or(open_cap).min(open_cap);
        let s = start.max(utc_start);
        let e = e.min(utc_end);
        let s_sec = (s - utc_start).num_seconds().clamp(0, 86_400);
        let e_sec = (e - utc_start).num_seconds().clamp(0, 86_400);
        (e_sec > s_sec).then_some((s_sec, e_sec))
    };

    struct RawTimelineSeg {
        s_sec: i64,
        e_sec: i64,
        kind: String,
        detail: Option<String>,
        ref_id: Option<i32>,
    }

    let mut occupied: Vec<(i64, i64)> = Vec::new();
    let mut raw_segments: Vec<RawTimelineSeg> = Vec::new();

    for d in drives {
        let Some((s, e)) = clamp_secs(d.start_date, d.end_date) else {
            continue;
        };
        let detail = match (d.start_loc, d.end_loc, d.distance) {
            (Some(a), Some(b), Some(dist)) => Some(format!("{a} → {b} ({dist:.1} km)")),
            (_, Some(b), Some(dist)) => Some(format!("{b} ({dist:.1} km)")),
            (_, _, Some(dist)) => Some(format!("{dist:.1} km")),
            _ => None,
        };
        for (a, b) in subtract_occupied(s, e, &occupied) {
            raw_segments.push(RawTimelineSeg {
                s_sec: a,
                e_sec: b,
                kind: "driving".to_owned(),
                detail: detail.clone(),
                ref_id: Some(d.id),
            });
            insert_occupied(&mut occupied, a, b);
        }
    }

    for c in charges {
        let Some((s, e)) = clamp_secs(c.start_date, c.end_date) else {
            continue;
        };
        let detail = match (c.charge_energy_added, c.location) {
            (Some(kwh), Some(loc)) => Some(format!("+{kwh:.1} kWh · {loc}")),
            (Some(kwh), None) => Some(format!("+{kwh:.1} kWh")),
            (None, Some(loc)) => Some(loc),
            (None, None) => None,
        };
        for (a, b) in subtract_occupied(s, e, &occupied) {
            raw_segments.push(RawTimelineSeg {
                s_sec: a,
                e_sec: b,
                kind: "charging".to_owned(),
                detail: detail.clone(),
                ref_id: Some(c.id),
            });
            insert_occupied(&mut occupied, a, b);
        }
    }

    for st in states {
        let Some((s, e)) = clamp_secs(st.start_date, st.end_date) else {
            continue;
        };
        for (a, b) in subtract_occupied(s, e, &occupied) {
            raw_segments.push(RawTimelineSeg {
                s_sec: a,
                e_sec: b,
                kind: st.state.clone(),
                detail: None,
                ref_id: Some(st.id),
            });
            insert_occupied(&mut occupied, a, b);
        }
    }

    raw_segments.sort_by_key(|seg| (seg.s_sec, seg.e_sec));

    let mut totals = TimelineTotals::default();
    let mut segments = Vec::with_capacity(raw_segments.len());
    for RawTimelineSeg {
        s_sec,
        e_sec,
        kind,
        detail,
        ref_id,
    } in raw_segments
    {
        let start_min = round2(s_sec as f64 / 60.0);
        let end_min = round2(e_sec as f64 / 60.0);
        let duration_min = round2((e_sec - s_sec) as f64 / 60.0);
        if duration_min <= 0.0 {
            continue;
        }
        match kind.as_str() {
            "driving" => totals.driving += duration_min,
            "charging" => totals.charging += duration_min,
            "online" => totals.online += duration_min,
            "asleep" => totals.asleep += duration_min,
            "offline" => totals.offline += duration_min,
            _ => {}
        }
        segments.push(TimelineSegment {
            kind,
            start_min,
            end_min,
            duration_min,
            detail,
            ref_id,
        });
    }

    totals.driving = round2(totals.driving);
    totals.charging = round2(totals.charging);
    totals.online = round2(totals.online);
    totals.asleep = round2(totals.asleep);
    totals.offline = round2(totals.offline);

    Ok(DayTimeline {
        date: date.format("%Y-%m-%d").to_string(),
        wakeup_count,
        totals_min: totals,
        segments,
    })
}

fn subtract_occupied(start: i64, end: i64, occupied: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let mut cur = start;
    for &(occ_s, occ_e) in occupied {
        if occ_e <= cur {
            continue;
        }
        if occ_s >= end {
            break;
        }
        if occ_s > cur {
            out.push((cur, occ_s.min(end)));
        }
        cur = cur.max(occ_e);
        if cur >= end {
            break;
        }
    }
    if cur < end {
        out.push((cur, end));
    }
    out
}

fn insert_occupied(occupied: &mut Vec<(i64, i64)>, start: i64, end: i64) {
    if start >= end {
        return;
    }
    occupied.push((start, end));
    occupied.sort_by_key(|&(s, e)| (s, e));
    let mut merged: Vec<(i64, i64)> = Vec::with_capacity(occupied.len());
    for (s, e) in occupied.drain(..) {
        if let Some(last) = merged.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }
    *occupied = merged;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MonthlyOverview {
    pub distance_km: f64,
    pub drive_duration_min: i64,
    pub drive_count: i64,
    pub energy_used_kwh: f64,
    pub energy_added_kwh: f64,
    pub charge_count: i64,
    pub total_cost: f64,
    pub cost_per_kwh: f64,
    pub cost_per_100km: f64,
    pub efficiency_wh_km: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct MonthlySplitBucket {
    pub kind: String,
    pub count: i64,
    pub energy_kwh: f64,
    pub cost: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MonthlyDailyItem {
    pub date: String,
    pub distance_km: f64,
    pub energy_added_kwh: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MonthlyTrend12mItem {
    pub month: String,
    pub distance_km: f64,
    pub energy_used_kwh: f64,
    pub energy_added_kwh: f64,
    pub total_cost: f64,
    pub efficiency_wh_km: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MonthlyRecords {
    pub longest_drive_id: Option<i32>,
    pub longest_drive_km: Option<f64>,
    pub top_speed_kmh: Option<i16>,
    pub most_expensive_charge_cost: Option<f64>,
    pub fastest_charge_kw: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MonthlyReport {
    pub month: String,
    pub overview: MonthlyOverview,
    pub previous: Option<MonthlyOverview>,
    pub split: Vec<MonthlySplitBucket>,
    pub daily: Vec<MonthlyDailyItem>,
    pub trends_12m: Vec<MonthlyTrend12mItem>,
    pub records: MonthlyRecords,
}

fn parse_year_month(month: &str) -> Result<NaiveDate> {
    let parts: Vec<&str> = month.split('-').collect();
    if parts.len() != 2 {
        return Err(DbError::Config(format!(
            "invalid month '{month}', expected YYYY-MM"
        )));
    }
    let year: i32 = parts[0]
        .parse()
        .map_err(|_| DbError::Config(format!("invalid month year in '{month}'")))?;
    if !(2000..=2100).contains(&year) {
        return Err(DbError::Config(format!(
            "month year {year} out of supported range (2000..=2100)"
        )));
    }
    let m: u32 = parts[1]
        .parse()
        .map_err(|_| DbError::Config(format!("invalid month number in '{month}'")))?;
    NaiveDate::from_ymd_opt(year, m, 1)
        .ok_or_else(|| DbError::Config(format!("invalid month '{month}'")))
}

fn shift_months(date: NaiveDate, delta_months: i32) -> Result<NaiveDate> {
    let total_months = date
        .year()
        .checked_mul(12)
        .and_then(|y| y.checked_add(date.month() as i32 - 1))
        .and_then(|t| t.checked_add(delta_months))
        .ok_or_else(|| DbError::Config("month shift overflow".to_owned()))?;
    let year = total_months.div_euclid(12);
    let month = (total_months.rem_euclid(12) + 1) as u32;
    NaiveDate::from_ymd_opt(year, month, 1)
        .ok_or_else(|| DbError::Config(format!("shifted year-month out of range: {year}-{month:02}")))
}

async fn fetch_month_overview(
    pool: &PgPool,
    car_id: i16,
    utc_from: NaiveDateTime,
    utc_to: NaiveDateTime,
    range_diff_sql: &str,
) -> Result<MonthlyOverview> {
    let drive_sql = format!(
        "SELECT
            count(*)::bigint AS drive_count,
            COALESCE(sum(d.distance), 0.0)::float8 AS distance_km,
            COALESCE(sum(d.duration_min), 0)::bigint AS drive_duration_min,
            COALESCE(sum(
                CASE
                    WHEN ({range_diff_sql}) > 0 THEN ({range_diff_sql})::float8 * COALESCE(c.efficiency, 0.15)
                    ELSE 0.0
                END
            ), 0.0)::float8 AS energy_used_kwh
         FROM public.drives d
         JOIN public.cars c ON c.id = d.car_id
         WHERE d.car_id = $1
           AND d.start_date >= $2
           AND d.start_date < $3"
    );

    let (drive_count, distance_km, drive_duration_min, energy_used_kwh): (i64, f64, i64, f64) =
        sqlx::query_as(&drive_sql)
            .bind(car_id)
            .bind(utc_from)
            .bind(utc_to)
            .fetch_one(pool)
            .await?;

    let (charge_count, energy_added_kwh, total_cost): (i64, f64, f64) = sqlx::query_as(
        "SELECT
            count(*)::bigint,
            COALESCE(sum(charge_energy_added), 0.0)::float8,
            COALESCE(sum(cost), 0.0)::float8
         FROM public.charging_processes
         WHERE car_id = $1
           AND start_date >= $2
           AND start_date < $3",
    )
    .bind(car_id)
    .bind(utc_from)
    .bind(utc_to)
    .fetch_one(pool)
    .await?;

    let cost_per_kwh = if energy_added_kwh > 0.0 {
        round2(total_cost / energy_added_kwh)
    } else {
        0.0
    };
    let cost_per_100km = if distance_km > 0.0 {
        round2((total_cost / distance_km) * 100.0)
    } else {
        0.0
    };
    let efficiency_wh_km = if distance_km > 0.0 {
        round1((energy_used_kwh / distance_km) * 1000.0)
    } else {
        0.0
    };

    Ok(MonthlyOverview {
        distance_km: round2(distance_km),
        drive_duration_min,
        drive_count,
        energy_used_kwh: round2(energy_used_kwh),
        energy_added_kwh: round2(energy_added_kwh),
        charge_count,
        total_cost: round2(total_cost),
        cost_per_kwh,
        cost_per_100km,
        efficiency_wh_km,
    })
}

pub async fn get_monthly_report(
    pool: &PgPool,
    car_id: i16,
    month: &str,
    tz_offset_mins: i32,
) -> Result<MonthlyReport> {
    get_monthly_report_ext(pool, car_id, month, tz_offset_mins, None, false).await
}

pub async fn get_monthly_report_ext(
    pool: &PgPool,
    car_id: i16,
    month: &str,
    tz_offset_mins: i32,
    repark: Option<(u32, f64)>,
    apply_place_overrides: bool,
) -> Result<MonthlyReport> {
    let local_start_date = parse_year_month(month)?;
    let next_month_date = shift_months(local_start_date, 1)?;
    let prev_month_date = shift_months(local_start_date, -1)?;
    let trend_start_date = shift_months(local_start_date, -11)?;

    let has_place_overrides = if apply_place_overrides {
        sqlx::query_scalar::<_, bool>("SELECT to_regclass('public.tm_place_overrides') IS NOT NULL")
            .fetch_one(pool)
            .await
            .unwrap_or(false)
    } else {
        false
    };

    let offset = Duration::minutes(tz_offset_mins as i64);
    let utc_start = local_start_date.and_hms_opt(0, 0, 0).unwrap() - offset;
    let utc_end = next_month_date.and_hms_opt(0, 0, 0).unwrap() - offset;
    let prev_utc_start = prev_month_date.and_hms_opt(0, 0, 0).unwrap() - offset;
    let trend_utc_start = trend_start_date.and_hms_opt(0, 0, 0).unwrap() - offset;

    let pref: Option<(PreferredRange,)> =
        sqlx::query_as("SELECT preferred_range FROM public.settings ORDER BY id ASC LIMIT 1")
            .fetch_optional(pool)
            .await?;
    let range_diff_sql = match pref.map(|(p,)| p).unwrap_or(PreferredRange::Ideal) {
        PreferredRange::Ideal => "d.start_ideal_range_km - d.end_ideal_range_km",
        PreferredRange::Rated => "d.start_rated_range_km - d.end_rated_range_km",
    };

    let trend_drives_sql = format!(
        "SELECT
            to_char(d.start_date + make_interval(mins => $4), 'YYYY-MM') AS ym,
            COALESCE(sum(d.distance), 0.0)::float8 AS distance_km,
            COALESCE(sum(
                CASE
                    WHEN ({range_diff_sql}) > 0 THEN ({range_diff_sql})::float8 * COALESCE(c.efficiency, 0.15)
                    ELSE 0.0
                END
            ), 0.0)::float8 AS energy_used_kwh
         FROM public.drives d
         JOIN public.cars c ON c.id = d.car_id
         WHERE d.car_id = $1 AND d.start_date >= $2 AND d.start_date < $3
         GROUP BY 1"
    );

    let (
        mut overview,
        mut prev_overview,
        split_rows,
        daily_drives,
        daily_charges,
        trend_drives,
        trend_charges,
    ) = tokio::try_join!(
        fetch_month_overview(pool, car_id, utc_start, utc_end, range_diff_sql),
        fetch_month_overview(pool, car_id, prev_utc_start, utc_start, range_diff_sql),
        async {
            let split_sql = if has_place_overrides {
                "SELECT
                    CASE
                        WHEN ov.charge_category IS NOT NULL AND ov.charge_category <> 'auto' THEN ov.charge_category
                        WHEN EXISTS (
                            SELECT 1 FROM public.charges ch
                            WHERE ch.charging_process_id = cp.id
                              AND (ch.fast_charger_brand = 'Tesla' OR ch.fast_charger_type LIKE 'Tesla%')
                        ) THEN 'supercharger'
                        WHEN cp.geofence_id IS NOT NULL THEN 'home'
                        ELSE 'other'
                    END AS kind,
                    count(*)::bigint AS count,
                    COALESCE(sum(cp.charge_energy_added), 0.0)::float8 AS energy_kwh,
                    COALESCE(sum(cp.cost), 0.0)::float8 AS cost
                 FROM public.charging_processes cp
                 LEFT JOIN public.tm_place_overrides ov
                   ON ov.loc_key = CASE WHEN cp.geofence_id IS NOT NULL THEN 'gf:' || cp.geofence_id::text ELSE 'addr:' || cp.address_id::text END
                 WHERE cp.car_id = $1
                   AND cp.start_date >= $2
                   AND cp.start_date < $3
                 GROUP BY 1"
            } else {
                "SELECT
                    CASE
                        WHEN EXISTS (
                            SELECT 1 FROM public.charges ch
                            WHERE ch.charging_process_id = cp.id
                              AND (ch.fast_charger_brand = 'Tesla' OR ch.fast_charger_type LIKE 'Tesla%')
                        ) THEN 'supercharger'
                        WHEN cp.geofence_id IS NOT NULL THEN 'home'
                        ELSE 'other'
                    END AS kind,
                    count(*)::bigint AS count,
                    COALESCE(sum(cp.charge_energy_added), 0.0)::float8 AS energy_kwh,
                    COALESCE(sum(cp.cost), 0.0)::float8 AS cost
                 FROM public.charging_processes cp
                 WHERE cp.car_id = $1
                   AND cp.start_date >= $2
                   AND cp.start_date < $3
                 GROUP BY 1"
            };
            sqlx::query_as::<_, MonthlySplitBucket>(split_sql)
            .bind(car_id)
            .bind(utc_start)
            .bind(utc_end)
            .fetch_all(pool)
            .await
            .map_err(DbError::from)
        },
        async {
            sqlx::query_as::<_, (String, f64)>(
                "SELECT
                    to_char(d.start_date + make_interval(mins => $4), 'YYYY-MM-DD') AS day,
                    COALESCE(sum(d.distance), 0.0)::float8 AS distance_km
                 FROM public.drives d
                 WHERE d.car_id = $1 AND d.start_date >= $2 AND d.start_date < $3
                 GROUP BY 1",
            )
            .bind(car_id)
            .bind(utc_start)
            .bind(utc_end)
            .bind(tz_offset_mins)
            .fetch_all(pool)
            .await
            .map_err(DbError::from)
        },
        async {
            sqlx::query_as::<_, (String, f64)>(
                "SELECT
                    to_char(cp.start_date + make_interval(mins => $4), 'YYYY-MM-DD') AS day,
                    COALESCE(sum(cp.charge_energy_added), 0.0)::float8 AS energy_added_kwh
                 FROM public.charging_processes cp
                 WHERE cp.car_id = $1 AND cp.start_date >= $2 AND cp.start_date < $3
                 GROUP BY 1",
            )
            .bind(car_id)
            .bind(utc_start)
            .bind(utc_end)
            .bind(tz_offset_mins)
            .fetch_all(pool)
            .await
            .map_err(DbError::from)
        },
        async {
            sqlx::query_as::<_, (String, f64, f64)>(&trend_drives_sql)
                .bind(car_id)
                .bind(trend_utc_start)
                .bind(utc_end)
                .bind(tz_offset_mins)
                .fetch_all(pool)
                .await
                .map_err(DbError::from)
        },
        async {
            sqlx::query_as::<_, (String, f64, f64)>(
                "SELECT
                    to_char(cp.start_date + make_interval(mins => $4), 'YYYY-MM') AS ym,
                    COALESCE(sum(cp.charge_energy_added), 0.0)::float8 AS energy_added_kwh,
                    COALESCE(sum(cp.cost), 0.0)::float8 AS total_cost
                 FROM public.charging_processes cp
                 WHERE cp.car_id = $1 AND cp.start_date >= $2 AND cp.start_date < $3
                 GROUP BY 1",
            )
            .bind(car_id)
            .bind(trend_utc_start)
            .bind(utc_end)
            .bind(tz_offset_mins)
            .fetch_all(pool)
            .await
            .map_err(DbError::from)
        }
    )?;

    if let Some((gap_min, max_km)) = repark {
        if let Ok(folded_cur) = crate::extensions::fetch_repark_drive_ids_in_range(
            pool,
            car_id,
            Some(utc_start),
            Some(utc_end),
            gap_min,
            max_km,
        )
        .await
        {
            overview.drive_count = (overview.drive_count - folded_cur.len() as i64).max(0);
        }
        if let Ok(folded_prev) = crate::extensions::fetch_repark_drive_ids_in_range(
            pool,
            car_id,
            Some(prev_utc_start),
            Some(utc_start),
            gap_min,
            max_km,
        )
        .await
        {
            prev_overview.drive_count = (prev_overview.drive_count - folded_prev.len() as i64).max(0);
        }
    }

    let previous = if prev_overview.drive_count == 0 && prev_overview.charge_count == 0 {
        None
    } else {
        Some(prev_overview)
    };

    let mut split_map: HashMap<String, MonthlySplitBucket> = split_rows
        .into_iter()
        .map(|b| {
            (
                b.kind.clone(),
                MonthlySplitBucket {
                    kind: b.kind,
                    count: b.count,
                    energy_kwh: round2(b.energy_kwh),
                    cost: round2(b.cost),
                },
            )
        })
        .collect();
    let mut split = Vec::with_capacity(3);
    for kind in ["home", "supercharger", "other"] {
        split.push(split_map.remove(kind).unwrap_or(MonthlySplitBucket {
            kind: kind.to_owned(),
            count: 0,
            energy_kwh: 0.0,
            cost: 0.0,
        }));
    }

    let daily_dist_map: HashMap<String, f64> = daily_drives.into_iter().collect();
    let daily_chg_map: HashMap<String, f64> = daily_charges.into_iter().collect();
    let mut daily = Vec::new();
    let mut cur_day = local_start_date;
    while cur_day < next_month_date {
        let key = cur_day.format("%Y-%m-%d").to_string();
        daily.push(MonthlyDailyItem {
            distance_km: round2(daily_dist_map.get(&key).copied().unwrap_or(0.0)),
            energy_added_kwh: round2(daily_chg_map.get(&key).copied().unwrap_or(0.0)),
            date: key,
        });
        cur_day = cur_day.succ_opt().expect("valid next day");
    }

    let td_map: HashMap<String, (f64, f64)> = trend_drives
        .into_iter()
        .map(|(m, d, e)| (m, (d, e)))
        .collect();
    let tc_map: HashMap<String, (f64, f64)> = trend_charges
        .into_iter()
        .map(|(m, e, c)| (m, (e, c)))
        .collect();

    let mut trends_12m = Vec::with_capacity(12);
    for i in 0..12 {
        let md = shift_months(trend_start_date, i);
        let key = md?.format("%Y-%m").to_string();
        let (dist, used) = td_map.get(&key).copied().unwrap_or((0.0, 0.0));
        let (added, cost) = tc_map.get(&key).copied().unwrap_or((0.0, 0.0));
        let eff = if dist > 0.0 {
            round1((used / dist) * 1000.0)
        } else {
            0.0
        };
        trends_12m.push(MonthlyTrend12mItem {
            month: key,
            distance_km: round2(dist),
            energy_used_kwh: round2(used),
            energy_added_kwh: round2(added),
            total_cost: round2(cost),
            efficiency_wh_km: eff,
        });
    }

    let longest_drive: Option<(i32, Option<f64>)> = sqlx::query_as(
        "SELECT id, distance
         FROM public.drives
         WHERE car_id = $1 AND start_date >= $2 AND start_date < $3 AND distance IS NOT NULL
         ORDER BY distance DESC, id ASC
         LIMIT 1",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .fetch_optional(pool)
    .await?;

    let (top_speed_kmh,): (Option<i16>,) = sqlx::query_as(
        "SELECT MAX(speed_max)
         FROM public.drives
         WHERE car_id = $1 AND start_date >= $2 AND start_date < $3",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .fetch_one(pool)
    .await?;

    let (most_expensive_charge_cost,): (Option<f64>,) = sqlx::query_as(
        "SELECT MAX(cost)::float8
         FROM public.charging_processes
         WHERE car_id = $1 AND start_date >= $2 AND start_date < $3",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .fetch_one(pool)
    .await?;

    let (fastest_charge_kw,): (Option<f64>,) = sqlx::query_as(
        "SELECT MAX(ch.charger_power)::float8
         FROM public.charges ch
         JOIN public.charging_processes cp ON cp.id = ch.charging_process_id
         WHERE cp.car_id = $1 AND cp.start_date >= $2 AND cp.start_date < $3",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .fetch_one(pool)
    .await?;

    let (longest_drive_id, longest_drive_km) = match longest_drive {
        Some((id, dist)) => (Some(id), dist.map(round2)),
        None => (None, None),
    };

    Ok(MonthlyReport {
        month: local_start_date.format("%Y-%m").to_string(),
        overview,
        previous,
        split,
        daily,
        trends_12m,
        records: MonthlyRecords {
            longest_drive_id,
            longest_drive_km,
            top_speed_kmh,
            most_expensive_charge_cost: most_expensive_charge_cost.map(round2),
            fastest_charge_kw,
        },
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FootprintResponse {
    pub drives_count: i64,
    pub total_points: usize,
    pub segments: Vec<Vec<[f64; 2]>>,
}

pub async fn get_footprint(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> Result<FootprintResponse> {
    const MAX_TOTAL_POINTS: usize = 8000;

    let mut raw_segments: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut current_drive: Option<i32> = None;
    let mut pending_last: Option<[f64; 2]> = None;

    {
        // Estimate candidate points via drives position-id spans (index-only on drives)
        // so multi-month/year footprints pre-decimate in SQL before sorting/streaming 280k+ rows.
        let est_points: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(GREATEST(COALESCE(d.end_position_id, 0)::bigint - COALESCE(d.start_position_id, 0)::bigint + 1, 1)), 0)::bigint
             FROM public.drives d
             WHERE d.car_id = $1
               AND d.start_date >= $2
               AND d.start_date < $3
               AND d.end_date IS NOT NULL",
        )
        .bind(car_id)
        .bind(from)
        .bind(to)
        .fetch_one(pool)
        .await
        .unwrap_or(0);

        let stride: i64 = if est_points > 24_000 {
            (est_points / 18_000).clamp(2, 64)
        } else {
            1
        };

        let sql = if stride <= 1 {
            "SELECT
                p.drive_id,
                p.latitude::float8 AS lat,
                p.longitude::float8 AS lon
             FROM public.positions p
             JOIN public.drives d ON d.id = p.drive_id
             WHERE d.car_id = $1
               AND d.start_date >= $2
               AND d.start_date < $3
               AND d.end_date IS NOT NULL
               AND p.car_id = $1
               AND p.date >= $2 - INTERVAL '1 day'
               AND p.date <= $3 + INTERVAL '1 day'
               AND p.date <= d.end_date + INTERVAL '1 hour'
             ORDER BY d.start_date ASC, d.id ASC, p.date ASC, p.id ASC"
        } else {
            "WITH numbered AS (
                SELECT
                    p.drive_id,
                    d.start_date,
                    p.date,
                    p.id,
                    p.latitude::float8 AS lat,
                    p.longitude::float8 AS lon,
                    row_number() OVER (PARTITION BY p.drive_id ORDER BY p.date ASC, p.id ASC) AS rn,
                    count(*) OVER (PARTITION BY p.drive_id) AS cnt
                FROM public.positions p
                JOIN public.drives d ON d.id = p.drive_id
                WHERE d.car_id = $1
                  AND d.start_date >= $2
                  AND d.start_date < $3
                  AND d.end_date IS NOT NULL
                  AND p.car_id = $1
                  AND p.date >= $2 - INTERVAL '1 day'
                  AND p.date <= $3 + INTERVAL '1 day'
                  AND p.date <= d.end_date + INTERVAL '1 hour'
            )
            SELECT drive_id, lat, lon
            FROM numbered
            WHERE rn = 1 OR rn = cnt OR (rn % $4) = 0
            ORDER BY start_date ASC, drive_id ASC, date ASC, id ASC"
        };

        let mut q = sqlx::query_as::<_, (i32, f64, f64)>(sql)
            .bind(car_id)
            .bind(from)
            .bind(to);
        if stride > 1 {
            q = q.bind(stride);
        }
        let mut stream = q.fetch(pool);

        while let Some((drive_id, lat, lon)) = stream.try_next().await? {
            if current_drive != Some(drive_id) {
                if let (Some(seg), Some(last_pt)) = (raw_segments.last_mut(), pending_last.take())
                    && seg.last().copied() != Some(last_pt)
                {
                    seg.push(last_pt);
                }
                current_drive = Some(drive_id);
                raw_segments.push(Vec::new());
            }
            if let Some(seg) = raw_segments.last_mut() {
                let pt = [lat, lon];
                if let Some(&prev) = seg.last() {
                    if haversine_meters(prev[0], prev[1], pt[0], pt[1]) >= 50.0 {
                        seg.push(pt);
                        pending_last = None;
                    } else {
                        pending_last = Some(pt);
                    }
                } else {
                    seg.push(pt);
                }
            }
        }
    }
    if let (Some(seg), Some(last_pt)) = (raw_segments.last_mut(), pending_last.take())
        && seg.last().copied() != Some(last_pt)
    {
        seg.push(last_pt);
    }

    let drives_count = raw_segments.len() as i64;
    let mut min_dist_m = 50.0;
    let mut segments = raw_segments;
    let mut total_points: usize = segments.iter().map(Vec::len).sum();

    while total_points > MAX_TOTAL_POINTS && min_dist_m < 50_000.0 {
        min_dist_m *= 2.0;
        segments = thin_segments(&segments, min_dist_m);
        total_points = segments.iter().map(Vec::len).sum();
    }

    if total_points > MAX_TOTAL_POINTS {
        segments = stride_cap_segments(segments, MAX_TOTAL_POINTS);
        total_points = segments.iter().map(Vec::len).sum();
    }

    Ok(FootprintResponse {
        drives_count,
        total_points,
        segments,
    })
}

fn thin_segments(raw_segments: &[Vec<[f64; 2]>], min_dist_m: f64) -> Vec<Vec<[f64; 2]>> {
    raw_segments
        .iter()
        .filter(|seg| !seg.is_empty())
        .map(|seg| {
            if seg.len() <= 2 {
                return seg.clone();
            }
            let mut out = Vec::with_capacity(seg.len().min(64));
            let mut last_kept = seg[0];
            out.push(last_kept);
            for &pt in &seg[1..seg.len() - 1] {
                if haversine_meters(last_kept[0], last_kept[1], pt[0], pt[1]) >= min_dist_m {
                    out.push(pt);
                    last_kept = pt;
                }
            }
            let last = seg[seg.len() - 1];
            if last != last_kept {
                out.push(last);
            }
            out
        })
        .collect()
}

fn stride_cap_segments(mut segments: Vec<Vec<[f64; 2]>>, max_points: usize) -> Vec<Vec<[f64; 2]>> {
    let total: usize = segments.iter().map(Vec::len).sum();
    if total <= max_points {
        return segments;
    }
    let step = total.div_ceil(max_points).max(2);
    for seg in &mut segments {
        if seg.len() <= 2 {
            continue;
        }
        let last = *seg.last().unwrap();
        let mut reduced = Vec::with_capacity(seg.len() / step + 2);
        for (idx, &pt) in seg.iter().enumerate() {
            if idx == 0 || idx % step == 0 {
                reduced.push(pt);
            }
        }
        if reduced.last().copied() != Some(last) {
            reduced.push(last);
        }
        *seg = reduced;
    }

    let cur_total: usize = segments.iter().map(Vec::len).sum();
    if cur_total > max_points {
        // Uniformly downsample segments across the span while always preserving the latest segment
        let target_segs = (max_points / 2).max(1);
        let seg_step = segments.len().div_ceil(target_segs).max(2);
        let last_idx = segments.len() - 1;
        let mut kept = Vec::with_capacity(target_segs + 1);
        for (idx, seg) in segments.into_iter().enumerate() {
            if idx == last_idx || idx % seg_step == 0 {
                kept.push(seg);
            }
        }
        segments = kept;
    }
    segments
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct IncompleteItem {
    pub id: i32,
    pub start_date: String,
    pub count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HomeIncomplete {
    pub drives: Vec<IncompleteItem>,
    pub charges: Vec<IncompleteItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HomeRecentDrive {
    pub drive_id: i32,
    pub start_date: NaiveDateTime,
    pub start_date_ts: i64,
    pub duration_min: Option<i16>,
    pub distance: f64,
    pub consumption_kwh: Option<f64>,
    pub start_address: Option<String>,
    pub end_address: Option<String>,
    #[serde(default)]
    pub collapsed_count: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collapsed_drive_ids: Vec<i32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct HomeRecentCharge {
    pub id: i32,
    pub start_date: NaiveDateTime,
    pub duration_min: Option<i16>,
    pub charge_energy_added: Option<f64>,
    pub cost: Option<f64>,
    pub start_battery_level: Option<i16>,
    pub end_battery_level: Option<i16>,
    pub location: Option<String>,
    pub charger_type: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HomeKpi30d {
    pub drive_count: i64,
    pub total_distance: f64,
    pub total_duration_min: i64,
    pub total_consumption_kwh: f64,
    pub total_added_kwh: f64,
    pub total_cost: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HomeSummaryResponse {
    pub incomplete: HomeIncomplete,
    pub kpi_30d: HomeKpi30d,
    pub recent_drives: Vec<HomeRecentDrive>,
    pub recent_charges: Vec<HomeRecentCharge>,
    pub battery: BatteryHealthReport,
}

pub async fn get_home_summary(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    length_unit: LengthUnit,
    preferred_range: PreferredRange,
) -> Result<HomeSummaryResponse> {
    get_home_summary_ext(pool, car_id, from, to, length_unit, preferred_range, None).await
}

pub async fn get_home_summary_ext(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    length_unit: LengthUnit,
    preferred_range: PreferredRange,
    repark: Option<(u32, f64)>,
) -> Result<HomeSummaryResponse> {
    #[derive(sqlx::FromRow)]
    struct DriveAgg {
        drive_count: i64,
        total_distance: f64,
        total_duration_min: i64,
        total_consumption_kwh: f64,
    }
    #[derive(sqlx::FromRow)]
    struct ChargeAgg {
        total_added_kwh: f64,
        total_cost: f64,
    }
    #[derive(sqlx::FromRow)]
    struct RecentDriveRow {
        drive_id: i32,
        start_date: NaiveDateTime,
        end_date: Option<NaiveDateTime>,
        duration_min: Option<i16>,
        distance: f64,
        distance_km: f64,
        consumption_kwh: Option<f64>,
        start_address: Option<String>,
        end_address: Option<String>,
    }

    let drive_agg_fut = async {
        sqlx::query_as::<_, DriveAgg>(
            "SELECT
                count(*)::bigint AS drive_count,
                COALESCE(sum(public.convert_km(d.distance::numeric, $4::unit_of_length::text))::float8, 0.0) AS total_distance,
                COALESCE(sum(d.duration_min)::bigint, 0) AS total_duration_min,
                COALESCE(sum(
                    (CASE $5::preferred_range
                        WHEN 'ideal' THEN d.start_ideal_range_km - d.end_ideal_range_km
                        WHEN 'rated' THEN d.start_rated_range_km - d.end_rated_range_km
                     END) * COALESCE(c.efficiency, 0.15)
                )::float8, 0.0) AS total_consumption_kwh
             FROM public.drives d
             JOIN public.cars c ON c.id = d.car_id
             WHERE d.car_id = $1 AND d.start_date BETWEEN $2 AND $3 AND d.end_date IS NOT NULL AND d.distance IS NOT NULL",
        )
        .bind(car_id)
        .bind(from)
        .bind(to)
        .bind(length_unit)
        .bind(preferred_range)
        .fetch_one(pool)
        .await
        .map_err(DbError::from)
    };

    let charge_agg_fut = async {
        sqlx::query_as::<_, ChargeAgg>(
            "SELECT
                COALESCE(sum(cp.charge_energy_added)::float8, 0.0) AS total_added_kwh,
                COALESCE(sum(cp.cost)::float8, 0.0) AS total_cost
             FROM public.charging_processes cp
             WHERE cp.car_id = $1 AND cp.start_date BETWEEN $2 AND $3",
        )
        .bind(car_id)
        .bind(from)
        .bind(to)
        .fetch_one(pool)
        .await
        .map_err(DbError::from)
    };

    let recent_drives_fut = async {
        sqlx::query_as::<_, RecentDriveRow>(
            "SELECT
                d.id AS drive_id,
                d.start_date,
                d.end_date,
                d.duration_min,
                COALESCE(public.convert_km(d.distance::numeric, $4::unit_of_length::text)::float8, 0.0) AS distance,
                COALESCE(d.distance::float8, 0.0) AS distance_km,
                ((CASE $5::preferred_range
                    WHEN 'ideal' THEN d.start_ideal_range_km - d.end_ideal_range_km
                    WHEN 'rated' THEN d.start_rated_range_km - d.end_rated_range_km
                  END) * COALESCE(c.efficiency, 0.15))::float8 AS consumption_kwh,
                COALESCE(sg.name, CONCAT_WS(', ', COALESCE(sa.name, nullif(CONCAT_WS(' ', sa.road, sa.house_number), '')), COALESCE(sa.city, sa.neighbourhood))) AS start_address,
                COALESCE(eg.name, CONCAT_WS(', ', COALESCE(ea.name, nullif(CONCAT_WS(' ', ea.road, ea.house_number), '')), COALESCE(ea.city, ea.neighbourhood))) AS end_address
             FROM public.drives d
             JOIN public.cars c ON c.id = d.car_id
             LEFT JOIN public.addresses sa ON d.start_address_id = sa.id
             LEFT JOIN public.addresses ea ON d.end_address_id = ea.id
             LEFT JOIN public.geofences sg ON d.start_geofence_id = sg.id
             LEFT JOIN public.geofences eg ON d.end_geofence_id = eg.id
             WHERE d.car_id = $1 AND d.start_date BETWEEN $2 AND $3 AND d.end_date IS NOT NULL AND d.distance IS NOT NULL
             ORDER BY d.start_date DESC
             LIMIT 25",
        )
        .bind(car_id)
        .bind(from)
        .bind(to)
        .bind(length_unit)
        .bind(preferred_range)
        .fetch_all(pool)
        .await
        .map_err(DbError::from)
    };

    let recent_charges_fut = async {
        sqlx::query_as::<_, HomeRecentCharge>(
            "SELECT
                cp.id,
                cp.start_date,
                cp.duration_min,
                cp.charge_energy_added::float8 AS charge_energy_added,
                cp.cost::float8 AS cost,
                cp.start_battery_level,
                cp.end_battery_level,
                COALESCE(g.name, CONCAT_WS(', ', COALESCE(a.name, nullif(CONCAT_WS(' ', a.road, a.house_number), '')), COALESCE(a.city, a.neighbourhood))) AS location,
                COALESCE((
                    SELECT CASE WHEN bool_or(c.fast_charger_present) THEN
                        CASE WHEN mode() WITHIN GROUP (ORDER BY c.fast_charger_brand) = 'Tesla'
                             THEN 'Supercharger' ELSE 'DC' END
                        ELSE 'AC' END
                    FROM public.charges c WHERE c.charging_process_id = cp.id
                ), 'AC') AS charger_type
             FROM public.charging_processes cp
             LEFT JOIN public.geofences g ON g.id = cp.geofence_id
             LEFT JOIN public.addresses a ON a.id = cp.address_id
             WHERE cp.car_id = $1 AND cp.start_date BETWEEN $2 AND $3
             ORDER BY cp.start_date DESC
             LIMIT 5",
        )
        .bind(car_id)
        .bind(from)
        .bind(to)
        .fetch_all(pool)
        .await
        .map_err(DbError::from)
    };

    let inc_fut = list_incomplete_records(pool, car_id);
    let bat_fut = get_battery_health_with_range(pool, car_id, preferred_range);

    let (d_agg, c_agg, mut r_drives, r_charges, (inc_drives, inc_charges), battery) = tokio::try_join!(
        drive_agg_fut,
        charge_agg_fut,
        recent_drives_fut,
        recent_charges_fut,
        inc_fut,
        bat_fut,
    )?;

    let mut collapsed_kpi_count = d_agg.drive_count;
    let recent_drives = if let Some((gap_min, max_km)) = repark {
        if let Ok(folded) = crate::extensions::fetch_repark_drive_ids_in_range(
            pool,
            car_id,
            Some(from),
            Some(to),
            gap_min,
            max_km,
        )
        .await
        {
            collapsed_kpi_count = (d_agg.drive_count - folded.len() as i64).max(0);
        }
        r_drives.sort_by_key(|r| (r.start_date, r.drive_id));
        let max_gap_ms = i64::from(gap_min) * 60_000;
        let mut merged: Vec<(HomeRecentDrive, i64)> = Vec::with_capacity(r_drives.len());
        for r in r_drives {
            let start_ms = r.start_date.and_utc().timestamp_millis();
            let end_ms = r.end_date.unwrap_or(r.start_date).and_utc().timestamp_millis();
            let should_fold = merged.last().is_some_and(|(_, prev_end_ms)| {
                let gap = start_ms - *prev_end_ms;
                (0..=max_gap_ms).contains(&gap) && r.distance_km <= max_km
            });
            if should_fold {
                if let Some((prev, prev_end_ms)) = merged.last_mut() {
                    prev.distance += r.distance;
                    prev.duration_min = Some(prev.duration_min.unwrap_or(0).saturating_add(r.duration_min.unwrap_or(0)));
                    prev.consumption_kwh = match (prev.consumption_kwh, r.consumption_kwh) {
                        (Some(a), Some(b)) => Some(a + b),
                        (Some(a), None) => Some(a),
                        (None, Some(b)) => Some(b),
                        (None, None) => None,
                    };
                    if r.end_address.is_some() {
                        prev.end_address = r.end_address;
                    }
                    prev.collapsed_count = prev.collapsed_count.saturating_add(1);
                    prev.collapsed_drive_ids.push(r.drive_id);
                    if end_ms > *prev_end_ms {
                        *prev_end_ms = end_ms;
                    }
                }
            } else {
                merged.push((
                    HomeRecentDrive {
                        drive_id: r.drive_id,
                        start_date_ts: start_ms,
                        start_date: r.start_date,
                        duration_min: r.duration_min,
                        distance: r.distance,
                        consumption_kwh: r.consumption_kwh,
                        start_address: r.start_address,
                        end_address: r.end_address,
                        collapsed_count: 0,
                        collapsed_drive_ids: Vec::new(),
                    },
                    end_ms,
                ));
            }
        }
        merged.into_iter().rev().take(5).map(|(d, _)| d).collect()
    } else {
        r_drives
            .into_iter()
            .take(5)
            .map(|r| HomeRecentDrive {
                drive_id: r.drive_id,
                start_date_ts: r.start_date.and_utc().timestamp_millis(),
                start_date: r.start_date,
                duration_min: r.duration_min,
                distance: r.distance,
                consumption_kwh: r.consumption_kwh,
                start_address: r.start_address,
                end_address: r.end_address,
                collapsed_count: 0,
                collapsed_drive_ids: Vec::new(),
            })
            .collect()
    };

    Ok(HomeSummaryResponse {
        incomplete: HomeIncomplete {
            drives: inc_drives,
            charges: inc_charges,
        },
        kpi_30d: HomeKpi30d {
            drive_count: collapsed_kpi_count,
            total_distance: d_agg.total_distance,
            total_duration_min: d_agg.total_duration_min,
            total_consumption_kwh: d_agg.total_consumption_kwh,
            total_added_kwh: c_agg.total_added_kwh,
            total_cost: c_agg.total_cost,
        },
        recent_drives,
        recent_charges: r_charges,
        battery,
    })
}

pub async fn list_incomplete_records(
    pool: &PgPool,
    car_id: i16,
) -> Result<(Vec<IncompleteItem>, Vec<IncompleteItem>)> {
    let drives: Vec<IncompleteItem> = sqlx::query_as(
        "SELECT d.id, to_char(d.start_date, 'YYYY-MM-DD HH24:MI:SS') AS start_date,
                (SELECT count(*) FROM public.positions p
                 WHERE p.car_id = d.car_id
                   AND p.date >= d.start_date - INTERVAL '1 day'
                   AND p.drive_id = d.id) AS count
         FROM public.drives d
         WHERE d.car_id = $1 AND d.end_date IS NULL
           AND d.start_date < (NOW() AT TIME ZONE 'UTC' - INTERVAL '6 hours')
         ORDER BY d.start_date DESC LIMIT 50",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;

    let charges: Vec<IncompleteItem> = sqlx::query_as(
        "SELECT cp.id, to_char(cp.start_date, 'YYYY-MM-DD HH24:MI:SS') AS start_date,
                (SELECT count(*) FROM public.charges c WHERE c.charging_process_id = cp.id) AS count
         FROM public.charging_processes cp
         WHERE cp.car_id = $1 AND cp.end_date IS NULL
           AND cp.start_date < (NOW() AT TIME ZONE 'UTC' - INTERVAL '24 hours')
         ORDER BY cp.start_date DESC LIMIT 50",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;

    Ok((drives, charges))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpeedBand {
    pub band: String,
    pub duration_sec: f64,
    pub distance_km: f64,
    pub energy_kwh: f64,
    pub wh_per_km: Option<f64>,
    pub distance_pct: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpeedBandsReport {
    pub drive_id: i32,
    pub bands: Vec<SpeedBand>,
}

#[derive(sqlx::FromRow)]
struct SpeedBandPosRow {
    date: NaiveDateTime,
    speed: Option<i16>,
    power: Option<i16>,
    odometer: Option<f64>,
    ideal_battery_range_km: Option<f64>,
    rated_battery_range_km: Option<f64>,
}

pub async fn get_drive_speed_bands(pool: &PgPool, drive_id: i32) -> Result<SpeedBandsReport> {
    let eff_row: Option<(Option<f64>,)> = sqlx::query_as(
        "SELECT c.efficiency
         FROM public.drives d
         JOIN public.cars c ON c.id = d.car_id
         WHERE d.id = $1",
    )
    .bind(drive_id)
    .fetch_optional(pool)
    .await?;
    let car_eff = eff_row.and_then(|(e,)| e).unwrap_or(0.15);

    let pref: Option<(PreferredRange,)> =
        sqlx::query_as("SELECT preferred_range FROM public.settings ORDER BY id ASC LIMIT 1")
            .fetch_optional(pool)
            .await?;
    let preferred_range = pref.map(|(p,)| p).unwrap_or(PreferredRange::Ideal);

    let rows: Vec<SpeedBandPosRow> = sqlx::query_as(
        "SELECT
            p.date,
            p.speed,
            p.power,
            p.odometer,
            p.ideal_battery_range_km::float8 AS ideal_battery_range_km,
            p.rated_battery_range_km::float8 AS rated_battery_range_km
         FROM public.positions p
         JOIN public.drives d ON d.id = p.drive_id
         WHERE d.id = $1
           AND p.car_id = d.car_id
           AND p.date >= d.start_date - INTERVAL '1 day'
           AND (d.end_date IS NULL OR p.date <= d.end_date + INTERVAL '1 hour')
           AND p.drive_id = $1
         ORDER BY p.date ASC, p.id ASC",
    )
    .bind(drive_id)
    .fetch_all(pool)
    .await?;

    const LABELS: [&str; 5] = ["0-40", "40-80", "80-100", "100-120", "120+"];
    let mut dur_sec = [0.0f64; 5];
    let mut dist_km = [0.0f64; 5];
    let mut energy_kwh = [0.0f64; 5];

    for win in rows.windows(2) {
        let prev = &win[0];
        let curr = &win[1];
        let dt_sec = (curr.date - prev.date).num_milliseconds() as f64 / 1000.0;
        if dt_sec <= 0.0 || dt_sec >= 360.0 {
            continue;
        }
        let speed = curr.speed.or(prev.speed).unwrap_or(0).max(0);
        let idx = match speed {
            0..=39 => 0,
            40..=79 => 1,
            80..=99 => 2,
            100..=119 => 3,
            _ => 4,
        };
        let d_km = match (prev.odometer, curr.odometer) {
            (Some(p_o), Some(c_o)) if c_o >= p_o => c_o - p_o,
            _ => (speed as f64) * (dt_sec / 3600.0),
        };
        let e_kwh = if let Some(p_kw) = curr.power.or(prev.power) {
            (p_kw as f64) * (dt_sec / 3600.0)
        } else {
            let (p_r, c_r) = match preferred_range {
                PreferredRange::Ideal => (prev.ideal_battery_range_km, curr.ideal_battery_range_km),
                PreferredRange::Rated => (prev.rated_battery_range_km, curr.rated_battery_range_km),
            };
            match (p_r, c_r) {
                (Some(a), Some(b)) => (a - b) * car_eff,
                _ => 0.0,
            }
        };

        dur_sec[idx] += dt_sec;
        dist_km[idx] += d_km;
        energy_kwh[idx] += e_kwh;
    }

    let total_dist: f64 = dist_km.iter().sum();
    let bands = (0..5)
        .map(|i| {
            let d = dist_km[i];
            let e = energy_kwh[i];
            let wh_per_km = if d > 0.05 {
                Some(round1((e / d) * 1000.0))
            } else {
                None
            };
            let distance_pct = if total_dist > 0.0 {
                round1((d / total_dist) * 100.0)
            } else {
                0.0
            };
            SpeedBand {
                band: LABELS[i].to_owned(),
                duration_sec: round1(dur_sec[i]),
                distance_km: round2(d),
                energy_kwh: round3(e),
                wh_per_km,
                distance_pct,
            }
        })
        .collect();

    Ok(SpeedBandsReport { drive_id, bands })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FrequentPlace {
    #[serde(default)]
    pub loc_key: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_keys: Vec<String>,
    pub name: String,
    #[serde(default)]
    pub custom_name: Option<String>,
    #[serde(default)]
    pub pinned_home: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default = "default_place_charge_cat")]
    pub charge_category: String,
    pub arrivals: i64,
    pub total_stay_hours: f64,
    pub charge_count: i64,
    pub charge_energy_kwh: f64,
    pub charge_cost: f64,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

fn default_place_charge_cat() -> String {
    "auto".to_owned()
}

#[derive(sqlx::FromRow)]
struct PlaceArrivalAggRow {
    loc_key: String,
    name: String,
    arrivals: i64,
    total_stay_hours: f64,
    latitude: Option<f64>,
    longitude: Option<f64>,
}

#[derive(sqlx::FromRow)]
struct PlaceChargeAggRow {
    loc_key: String,
    name: String,
    charge_count: i64,
    charge_energy_kwh: f64,
    charge_cost: f64,
    latitude: Option<f64>,
    longitude: Option<f64>,
}

pub async fn get_frequent_places(
    pool: &PgPool,
    car_id: i16,
    since: Option<NaiveDateTime>,
    limit: i64,
) -> Result<Vec<FrequentPlace>> {
    get_frequent_places_ext(pool, car_id, since, None, limit, None, false, false).await
}

#[allow(clippy::too_many_arguments)]
pub async fn get_frequent_places_ext(
    pool: &PgPool,
    car_id: i16,
    since: Option<NaiveDateTime>,
    until: Option<NaiveDateTime>,
    limit: i64,
    repark: Option<(u32, f64)>,
    apply_overrides: bool,
    include_hidden: bool,
) -> Result<Vec<FrequentPlace>> {
    if limit <= 0 {
        return Ok(Vec::new());
    }

    let repark_ids: Vec<i32> = if let Some((gap_min, max_km)) = repark {
        crate::extensions::fetch_repark_drive_ids_in_range(
            pool, car_id, since, until, gap_min, max_km,
        )
        .await
        .map(|s| s.into_iter().collect())
        .unwrap_or_default()
    } else {
        Vec::new()
    };

    let arrivals_rows: Vec<PlaceArrivalAggRow> = sqlx::query_as(
        "WITH ordered_drives AS (
            SELECT
                d.id,
                d.end_date,
                d.end_geofence_id,
                d.end_address_id,
                LEAD(d.start_date) OVER (ORDER BY d.start_date ASC, d.id ASC) AS next_start
            FROM public.drives d
            WHERE d.car_id = $1
              AND d.end_date IS NOT NULL
              AND NOT (d.id = ANY($4))
         )
         SELECT
            CASE
                WHEN od.end_geofence_id IS NOT NULL THEN 'gf:' || od.end_geofence_id::text
                ELSE 'addr:' || od.end_address_id::text
            END AS loc_key,
            COALESCE(
                g.name,
                NULLIF(a.name, ''),
                NULLIF(CONCAT_WS(' ', a.road, a.house_number), ''),
                a.city,
                a.display_name,
                'Unknown'
            ) AS name,
            count(*)::bigint AS arrivals,
            COALESCE(sum(
                CASE
                    WHEN od.next_start IS NOT NULL AND od.next_start > od.end_date
                    THEN EXTRACT(epoch FROM (od.next_start - od.end_date)) / 3600.0
                    ELSE 0.0
                END
            ), 0.0)::float8 AS total_stay_hours,
            COALESCE(g.latitude, a.latitude)::float8 AS latitude,
            COALESCE(g.longitude, a.longitude)::float8 AS longitude
         FROM ordered_drives od
         LEFT JOIN public.geofences g ON g.id = od.end_geofence_id
         LEFT JOIN public.addresses a ON a.id = od.end_address_id
         WHERE ($2::timestamp IS NULL OR od.end_date >= $2)
           AND ($3::timestamp IS NULL OR od.end_date < $3)
           AND (od.end_geofence_id IS NOT NULL OR od.end_address_id IS NOT NULL)
         GROUP BY 1, 2, 5, 6",
    )
    .bind(car_id)
    .bind(since)
    .bind(until)
    .bind(&repark_ids)
    .fetch_all(pool)
    .await?;

    let charge_rows: Vec<PlaceChargeAggRow> = sqlx::query_as(
        "SELECT
            CASE
                WHEN cp.geofence_id IS NOT NULL THEN 'gf:' || cp.geofence_id::text
                ELSE 'addr:' || cp.address_id::text
            END AS loc_key,
            COALESCE(
                g.name,
                NULLIF(a.name, ''),
                NULLIF(CONCAT_WS(' ', a.road, a.house_number), ''),
                a.city,
                a.display_name,
                'Unknown'
            ) AS name,
            count(*)::bigint AS charge_count,
            COALESCE(sum(cp.charge_energy_added), 0.0)::float8 AS charge_energy_kwh,
            COALESCE(sum(cp.cost), 0.0)::float8 AS charge_cost,
            COALESCE(g.latitude, a.latitude)::float8 AS latitude,
            COALESCE(g.longitude, a.longitude)::float8 AS longitude
         FROM public.charging_processes cp
         LEFT JOIN public.geofences g ON g.id = cp.geofence_id
         LEFT JOIN public.addresses a ON a.id = cp.address_id
         WHERE cp.car_id = $1
           AND ($2::timestamp IS NULL OR cp.start_date >= $2)
           AND ($3::timestamp IS NULL OR cp.start_date < $3)
           AND (cp.geofence_id IS NOT NULL OR cp.address_id IS NOT NULL)
         GROUP BY 1, 2, 6, 7",
    )
    .bind(car_id)
    .bind(since)
    .bind(until)
    .fetch_all(pool)
    .await?;

    let mut places: HashMap<String, FrequentPlace> = HashMap::new();
    for r in arrivals_rows {
        let k = r.loc_key.clone();
        places.insert(
            r.loc_key,
            FrequentPlace {
                loc_key: k.clone(),
                source_keys: vec![k],
                name: r.name,
                custom_name: None,
                pinned_home: false,
                hidden: false,
                charge_category: "auto".to_owned(),
                arrivals: r.arrivals,
                total_stay_hours: round1(r.total_stay_hours),
                charge_count: 0,
                charge_energy_kwh: 0.0,
                charge_cost: 0.0,
                latitude: r.latitude,
                longitude: r.longitude,
            },
        );
    }

    for c in charge_rows {
        let k = c.loc_key.clone();
        places
            .entry(c.loc_key)
            .and_modify(|p| {
                p.charge_count += c.charge_count;
                p.charge_energy_kwh = round2(p.charge_energy_kwh + c.charge_energy_kwh);
                p.charge_cost = round2(p.charge_cost + c.charge_cost);
                if p.latitude.is_none() {
                    p.latitude = c.latitude;
                }
                if p.longitude.is_none() {
                    p.longitude = c.longitude;
                }
            })
            .or_insert(FrequentPlace {
                loc_key: k.clone(),
                source_keys: vec![k],
                name: c.name,
                custom_name: None,
                pinned_home: false,
                hidden: false,
                charge_category: "auto".to_owned(),
                arrivals: 0,
                total_stay_hours: 0.0,
                charge_count: c.charge_count,
                charge_energy_kwh: round2(c.charge_energy_kwh),
                charge_cost: round2(c.charge_cost),
                latitude: c.latitude,
                longitude: c.longitude,
            });
    }

    let mut out: Vec<FrequentPlace> = if apply_overrides {
        let overrides = crate::extensions::list_place_overrides(pool)
            .await
            .unwrap_or_default();
        let ov_map: HashMap<String, crate::extensions::PlaceOverride> = overrides
            .into_iter()
            .map(|o| (o.loc_key.clone(), o))
            .collect();

        let mut merged: HashMap<String, FrequentPlace> = HashMap::new();
        for mut p in places.into_values() {
            if let Some(ov) = ov_map.get(&p.loc_key) {
                p.custom_name = ov.custom_name.clone();
                if let Some(ref cn) = ov.custom_name
                    && !cn.trim().is_empty()
                {
                    p.name = cn.trim().to_owned();
                }
                p.pinned_home = ov.pinned_home;
                p.hidden = ov.hidden;
                p.charge_category = ov.charge_category.clone();
            }
            if p.hidden && !include_hidden {
                continue;
            }
            let merge_key = if let Some(ref cn) = p.custom_name
                && !cn.trim().is_empty()
            {
                format!("alias:{}", cn.trim().to_lowercase())
            } else {
                p.loc_key.clone()
            };
            merged
                .entry(merge_key)
                .and_modify(|existing| {
                    existing.arrivals += p.arrivals;
                    existing.total_stay_hours = round1(existing.total_stay_hours + p.total_stay_hours);
                    existing.charge_count += p.charge_count;
                    existing.charge_energy_kwh = round2(existing.charge_energy_kwh + p.charge_energy_kwh);
                    existing.charge_cost = round2(existing.charge_cost + p.charge_cost);
                    existing.pinned_home |= p.pinned_home;
                    existing.hidden &= p.hidden;
                    if existing.charge_category == "auto" && p.charge_category != "auto" {
                        existing.charge_category = p.charge_category.clone();
                    }
                    for sk in &p.source_keys {
                        if !existing.source_keys.contains(sk) {
                            existing.source_keys.push(sk.clone());
                        }
                    }
                    if existing.latitude.is_none() {
                        existing.latitude = p.latitude;
                    }
                    if existing.longitude.is_none() {
                        existing.longitude = p.longitude;
                    }
                })
                .or_insert(p);
        }
        merged.into_values().collect()
    } else {
        places.into_values().collect()
    };

    out.sort_by(|a, b| {
        b.pinned_home
            .cmp(&a.pinned_home)
            .then_with(|| b.arrivals.cmp(&a.arrivals))
            .then_with(|| b.charge_count.cmp(&a.charge_count))
            .then_with(|| b.total_stay_hours.total_cmp(&a.total_stay_hours))
            .then_with(|| a.name.cmp(&b.name))
    });
    let cap = usize::try_from(limit.max(0)).unwrap_or(usize::MAX);
    out.truncate(cap);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occupied_subtraction_is_disjoint() {
        let mut occ = Vec::new();
        insert_occupied(&mut occ, 100, 200);
        insert_occupied(&mut occ, 300, 400);
        insert_occupied(&mut occ, 180, 320);
        assert_eq!(occ, vec![(100, 400)]);

        let rem = subtract_occupied(0, 500, &occ);
        assert_eq!(rem, vec![(0, 100), (400, 500)]);
    }

    #[test]
    fn footprint_stride_caps_under_8000() {
        let seg: Vec<[f64; 2]> = (0..12_000)
            .map(|i| [31.0 + (i as f64) * 0.001, 121.0 + (i as f64) * 0.001])
            .collect();
        let capped = stride_cap_segments(vec![seg], 8000);
        let total: usize = capped.iter().map(Vec::len).sum();
        assert!(total <= 8000);
        assert_eq!(capped[0].first().copied(), Some([31.0, 121.0]));
    }

    #[test]
    fn month_parsing_and_shifting() {
        let d = parse_year_month("2026-01").unwrap();
        assert_eq!(shift_months(d, -1).unwrap().format("%Y-%m").to_string(), "2025-12");
        assert_eq!(shift_months(d, 1).unwrap().format("%Y-%m").to_string(), "2026-02");
        assert!(parse_year_month("2026-13").is_err());
        assert!(parse_year_month("9999999-01").is_err());
        assert!(parse_year_month("1999-12").is_err());
        assert!(parse_year_month("2101-01").is_err());
        assert!(shift_months(d, i32::MAX).is_err());
    }
}
