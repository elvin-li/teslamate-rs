use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};

use crate::analytics::{
    BatteryHealthReport, EfficiencyTempBin, get_battery_health_v2, get_efficiency_by_temp,
};
use crate::error::Result;
use crate::types::PreferredRange;

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn bucket_seconds_for_span(from: NaiveDateTime, to: NaiveDateTime, target_points: i64) -> i64 {
    let secs = (to - from).num_seconds().max(60);
    (secs / target_points.max(50)).max(60)
}

// ============================================================================
// 1. Overview (overview.json - 15 panels)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OverviewPoint {
    pub ts_ms: i64,
    pub battery_level: Option<i16>,
    pub usable_battery_level: Option<i16>,
    pub range_km: Option<f64>,
    pub outside_temp: Option<f64>,
    pub inside_temp: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OverviewChargePoint {
    pub ts_ms: i64,
    pub charger_power: Option<f64>,
    pub charger_voltage: Option<f64>,
    pub charger_actual_current: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OverviewStateSpan {
    pub state: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OverviewDashboard {
    pub battery_level: Option<i16>,
    pub usable_battery_level: Option<i16>,
    pub ac_voltage: Option<i16>,
    pub charger_power: Option<i16>,
    pub driver_temp_setting: Option<f64>,
    pub outside_temp: Option<f64>,
    pub inside_temp: Option<f64>,
    pub consumption_net_wh_km: Option<f64>,
    pub consumption_gross_wh_km: Option<f64>,
    pub total_distance_km: f64,
    pub range_km: Option<f64>,
    pub est_range_km: Option<f64>,
    pub firmware: Option<String>,
    pub odometer_km: Option<f64>,
    pub charge_level_series: Vec<OverviewPoint>,
    pub charging_details_series: Vec<OverviewChargePoint>,
    pub state_spans: Vec<OverviewStateSpan>,
}

pub async fn get_overview_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    preferred_range: PreferredRange,
) -> Result<OverviewDashboard> {
    let range_col = match preferred_range {
        PreferredRange::Ideal => "ideal_battery_range_km",
        PreferredRange::Rated => "rated_battery_range_km",
    };

    let latest_sql = format!(
        "SELECT
            battery_level,
            usable_battery_level,
            driver_temp_setting::float8 AS driver_temp_setting,
            outside_temp::float8 AS outside_temp,
            inside_temp::float8 AS inside_temp,
            {range_col}::float8 AS range_km,
            est_battery_range_km::float8 AS est_range_km,
            odometer
         FROM public.positions
         WHERE car_id = $1 AND ideal_battery_range_km IS NOT NULL
         ORDER BY date DESC
         LIMIT 1"
    );
    let latest = sqlx::query(&latest_sql)
        .bind(car_id)
        .fetch_optional(pool)
        .await?;

    let latest_charge = sqlx::query(
        "SELECT c.charger_voltage, c.charger_power
         FROM public.charges c
         JOIN public.charging_processes cp ON cp.id = c.charging_process_id
         WHERE cp.car_id = $1
         ORDER BY c.date DESC
         LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?;

    let firmware: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT version FROM public.updates WHERE car_id = $1 AND version IS NOT NULL ORDER BY start_date DESC LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?;

    let (drive_dist_km, used_range_km, efficiency): (Option<f64>, Option<f64>, Option<f64>) =
        sqlx::query_as(&format!(
            "SELECT
                SUM(d.distance)::float8,
                SUM(d.start_{col} - d.end_{col})::float8,
                MAX(c.efficiency)
             FROM public.drives d
             JOIN public.cars c ON c.id = d.car_id
             WHERE d.car_id = $1 AND d.end_date IS NOT NULL
               AND d.start_date BETWEEN $2 AND $3 AND d.distance > 0",
            col = match preferred_range {
                PreferredRange::Ideal => "ideal_range_km",
                PreferredRange::Rated => "rated_range_km",
            }
        ))
        .bind(car_id)
        .bind(from)
        .bind(to)
        .fetch_one(pool)
        .await?;

    let (energy_added_period, energy_used_period): (Option<f64>, Option<f64>) = sqlx::query_as(
        "SELECT SUM(charge_energy_added)::float8, SUM(COALESCE(charge_energy_used, charge_energy_added))::float8
         FROM public.charging_processes
         WHERE car_id = $1 AND start_date BETWEEN $2 AND $3",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_one(pool)
    .await?;

    let total_distance_km = drive_dist_km.unwrap_or(0.0);
    let consumption_net_wh_km = match (used_range_km, efficiency) {
        (Some(rk), Some(eff)) if total_distance_km > 1.0 && rk > 0.0 => {
            Some(round1(rk * eff / total_distance_km * 1000.0))
        }
        _ => None,
    };
    let consumption_gross_wh_km = match (consumption_net_wh_km, energy_added_period, energy_used_period) {
        (Some(net), Some(added), Some(used)) if added > 0.0 && used > 0.0 => {
            Some(round1(net * (used / added)))
        }
        _ => None,
    };

    let bucket = bucket_seconds_for_span(from, to, 600);
    let series_sql = format!(
        "SELECT
            (floor(extract(epoch FROM date) / $4)::bigint * $4 * 1000) AS ts_ms,
            round(avg(battery_level))::smallint AS battery_level,
            round(avg(usable_battery_level))::smallint AS usable_battery_level,
            avg({range_col})::float8 AS range_km,
            avg(outside_temp)::float8 AS outside_temp,
            avg(inside_temp)::float8 AS inside_temp
         FROM public.positions
         WHERE car_id = $1 AND date BETWEEN $2 AND $3 AND ideal_battery_range_km IS NOT NULL
         GROUP BY 1
         ORDER BY 1 ASC"
    );
    let series_rows = sqlx::query(&series_sql)
        .bind(car_id)
        .bind(from)
        .bind(to)
        .bind(bucket)
        .fetch_all(pool)
        .await?;

    let mut charge_level_series = Vec::with_capacity(series_rows.len());
    for r in series_rows {
        charge_level_series.push(OverviewPoint {
            ts_ms: r.try_get("ts_ms")?,
            battery_level: r.try_get("battery_level")?,
            usable_battery_level: r.try_get("usable_battery_level")?,
            range_km: r.try_get("range_km")?,
            outside_temp: r.try_get("outside_temp")?,
            inside_temp: r.try_get("inside_temp")?,
        });
    }

    let charge_rows = sqlx::query(
        "SELECT
            (floor(extract(epoch FROM c.date) / $4)::bigint * $4 * 1000) AS ts_ms,
            avg(c.charger_power)::float8 AS charger_power,
            avg(c.charger_voltage)::float8 AS charger_voltage,
            avg(c.charger_actual_current)::float8 AS charger_actual_current
         FROM public.charges c
         JOIN public.charging_processes cp ON cp.id = c.charging_process_id
         WHERE cp.car_id = $1 AND c.date BETWEEN $2 AND $3
         GROUP BY 1
         ORDER BY 1 ASC
         LIMIT 800",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .bind(bucket.max(60))
    .fetch_all(pool)
    .await?;

    let mut charging_details_series = Vec::with_capacity(charge_rows.len());
    for r in charge_rows {
        charging_details_series.push(OverviewChargePoint {
            ts_ms: r.try_get("ts_ms")?,
            charger_power: r.try_get("charger_power")?,
            charger_voltage: r.try_get("charger_voltage")?,
            charger_actual_current: r.try_get("charger_actual_current")?,
        });
    }

    let state_rows = sqlx::query(
        "SELECT
            state::text AS state,
            (extract(epoch FROM GREATEST(start_date, $2)) * 1000)::bigint AS start_ms,
            (extract(epoch FROM LEAST(COALESCE(end_date, $3), $3)) * 1000)::bigint AS end_ms
         FROM public.states
         WHERE car_id = $1 AND start_date < $3 AND COALESCE(end_date, $3) > $2
         ORDER BY start_date ASC
         LIMIT 500",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;
    let mut state_spans = Vec::with_capacity(state_rows.len());
    for r in state_rows {
        state_spans.push(OverviewStateSpan {
            state: r.try_get("state")?,
            start_ms: r.try_get("start_ms")?,
            end_ms: r.try_get("end_ms")?,
        });
    }

    Ok(OverviewDashboard {
        battery_level: latest.as_ref().and_then(|r| r.try_get("battery_level").ok().flatten()),
        usable_battery_level: latest.as_ref().and_then(|r| r.try_get("usable_battery_level").ok().flatten()),
        ac_voltage: latest_charge.as_ref().and_then(|r| r.try_get("charger_voltage").ok().flatten()),
        charger_power: latest_charge.as_ref().and_then(|r| r.try_get("charger_power").ok().flatten()),
        driver_temp_setting: latest.as_ref().and_then(|r| r.try_get("driver_temp_setting").ok().flatten()),
        outside_temp: latest.as_ref().and_then(|r| r.try_get("outside_temp").ok().flatten()),
        inside_temp: latest.as_ref().and_then(|r| r.try_get("inside_temp").ok().flatten()),
        consumption_net_wh_km,
        consumption_gross_wh_km,
        total_distance_km: round2(total_distance_km),
        range_km: latest.as_ref().and_then(|r| r.try_get("range_km").ok().flatten()),
        est_range_km: latest.as_ref().and_then(|r| r.try_get("est_range_km").ok().flatten()),
        firmware: firmware.and_then(|(v,)| v),
        odometer_km: latest.as_ref().and_then(|r| r.try_get("odometer").ok().flatten()),
        charge_level_series,
        charging_details_series,
        state_spans,
    })
}

// ============================================================================
// 2. Drive Stats (drive-stats.json - 13 panels)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct SpeedHistogramBucket {
    pub speed_bucket_kmh: i32,
    pub sample_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct TopDestinationRow {
    pub destination: String,
    pub visit_count: i64,
    pub total_distance_km: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DriveStatsDashboard {
    pub drive_count: i64,
    pub total_distance_km: f64,
    pub total_energy_kwh: f64,
    pub median_distance_km: f64,
    pub avg_distance_per_day_km: f64,
    pub avg_energy_per_day_kwh: f64,
    pub max_speed_kmh: Option<i16>,
    pub longest_drive_km: Option<f64>,
    pub longest_drive_duration_min: Option<i16>,
    pub extrapolated_monthly_km: f64,
    pub extrapolated_annual_km: f64,
    pub speed_histogram: Vec<SpeedHistogramBucket>,
    pub top_destinations: Vec<TopDestinationRow>,
}

pub async fn get_drive_stats_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    preferred_range: PreferredRange,
) -> Result<DriveStatsDashboard> {
    let col = match preferred_range {
        PreferredRange::Ideal => "ideal_range_km",
        PreferredRange::Rated => "rated_range_km",
    };

    let sql = format!(
        "SELECT
            count(*)::bigint AS drive_count,
            COALESCE(SUM(d.distance), 0.0)::float8 AS total_distance_km,
            COALESCE(SUM(GREATEST(d.start_{col} - d.end_{col}, 0) * c.efficiency), 0.0)::float8 AS total_energy_kwh,
            COALESCE(PERCENTILE_CONT(0.5) WITHIN GROUP (ORDER BY d.distance), 0.0)::float8 AS median_distance_km,
            MAX(d.speed_max) AS max_speed_kmh,
            MAX(d.distance)::float8 AS longest_drive_km,
            MAX(d.duration_min) AS longest_drive_duration_min,
            GREATEST(EXTRACT(epoch FROM (MAX(d.end_date) - MIN(d.start_date))) / 86400.0, 1.0)::float8 AS span_days
         FROM public.drives d
         JOIN public.cars c ON c.id = d.car_id
         WHERE d.car_id = $1 AND d.end_date IS NOT NULL
           AND d.start_date BETWEEN $2 AND $3 AND d.distance > 0"
    );
    let r = sqlx::query(&sql)
        .bind(car_id)
        .bind(from)
        .bind(to)
        .fetch_one(pool)
        .await?;

    let drive_count: i64 = r.try_get("drive_count")?;
    let total_distance_km: f64 = r.try_get("total_distance_km")?;
    let total_energy_kwh: f64 = r.try_get("total_energy_kwh")?;
    let median_distance_km: f64 = r.try_get("median_distance_km")?;
    let max_speed_kmh: Option<i16> = r.try_get("max_speed_kmh")?;
    let longest_drive_km: Option<f64> = r.try_get("longest_drive_km")?;
    let longest_drive_duration_min: Option<i16> = r.try_get("longest_drive_duration_min")?;
    let span_days: f64 = r.try_get("span_days")?;

    let avg_distance_per_day_km = round1(total_distance_km / span_days);
    let avg_energy_per_day_kwh = round2(total_energy_kwh / span_days);
    let extrapolated_monthly_km = (avg_distance_per_day_km * 30.4375).round();
    let extrapolated_annual_km = (avg_distance_per_day_km * 365.25).round();

    let speed_histogram: Vec<SpeedHistogramBucket> = sqlx::query_as(
        "SELECT
            (floor(speed / 10.0) * 10)::integer AS speed_bucket_kmh,
            count(*)::bigint AS sample_count
         FROM public.positions
         WHERE car_id = $1 AND date BETWEEN $2 AND $3 AND speed IS NOT NULL AND speed > 0 AND speed <= 260
         GROUP BY 1
         ORDER BY 1 ASC",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let top_destinations: Vec<TopDestinationRow> = sqlx::query_as(
        "SELECT
            COALESCE(eg.name, NULLIF(CONCAT_WS(', ', COALESCE(ea.name, NULLIF(CONCAT_WS(' ', ea.road, ea.house_number), '')), ea.city), ''), 'Unknown') AS destination,
            count(*)::bigint AS visit_count,
            COALESCE(SUM(d.distance), 0.0)::float8 AS total_distance_km
         FROM public.drives d
         LEFT JOIN public.geofences eg ON eg.id = d.end_geofence_id
         LEFT JOIN public.addresses ea ON ea.id = d.end_address_id
         WHERE d.car_id = $1 AND d.end_date IS NOT NULL AND d.start_date BETWEEN $2 AND $3
         GROUP BY 1
         ORDER BY 2 DESC, 3 DESC
         LIMIT 10",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    Ok(DriveStatsDashboard {
        drive_count,
        total_distance_km: round1(total_distance_km),
        total_energy_kwh: round2(total_energy_kwh),
        median_distance_km: round1(median_distance_km),
        avg_distance_per_day_km,
        avg_energy_per_day_kwh,
        max_speed_kmh,
        longest_drive_km: longest_drive_km.map(round1),
        longest_drive_duration_min,
        extrapolated_monthly_km,
        extrapolated_annual_km,
        speed_histogram,
        top_destinations,
    })
}

// ============================================================================
// 3. Charging Stats (charging-stats.json - 18 panels)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct ChargeHeatmapCell {
    pub weekday: i32,
    pub hour: i32,
    pub charge_count: i64,
    pub energy_added_kwh: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct ChargeDeltaPoint {
    pub ts_ms: i64,
    pub soc_delta: i16,
    pub energy_added_kwh: f64,
    pub charge_type: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct ChargingStationMapPoint {
    pub location: String,
    pub latitude: f64,
    pub longitude: f64,
    pub energy_added_kwh: f64,
    pub charge_count: i64,
    pub total_cost: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct DcCurveBin {
    pub soc: i16,
    pub avg_power_kw: f64,
    pub max_power_kw: i16,
    pub sample_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct ChargeTypeSummaryRow {
    pub charge_type: String,
    pub count: i64,
    pub energy_added_kwh: f64,
    pub energy_used_kwh: f64,
    pub duration_min: i64,
    pub total_cost: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChargingStatsDashboard {
    pub total_charges: i64,
    pub total_energy_added_kwh: f64,
    pub total_energy_used_kwh: f64,
    pub suc_cost: f64,
    pub total_cost: f64,
    pub cost_per_100km: Option<f64>,
    pub cost_per_kwh: Option<f64>,
    pub cost_per_kwh_dc: Option<f64>,
    pub cost_per_kwh_ac: Option<f64>,
    pub heatmap: Vec<ChargeHeatmapCell>,
    pub deltas: Vec<ChargeDeltaPoint>,
    pub ac_dc_breakdown: Vec<ChargeTypeSummaryRow>,
    pub stations_map: Vec<ChargingStationMapPoint>,
    pub dc_curve: Vec<DcCurveBin>,
    pub top_stations_energy: Vec<ChargingStationMapPoint>,
    pub top_stations_cost: Vec<ChargingStationMapPoint>,
}

pub async fn get_charging_stats_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    tz_offset_mins: i32,
) -> Result<ChargingStatsDashboard> {
    let type_rows: Vec<ChargeTypeSummaryRow> = sqlx::query_as(
        "WITH kinds AS (
            SELECT
                cp.id,
                cp.charge_energy_added::float8 AS added,
                COALESCE(cp.charge_energy_used, cp.charge_energy_added)::float8 AS used,
                COALESCE(cp.duration_min, 0)::bigint AS dur,
                COALESCE(cp.cost, 0.0)::float8 AS cost,
                CASE WHEN EXISTS (
                    SELECT 1 FROM public.charges c
                    WHERE c.charging_process_id = cp.id AND c.fast_charger_present IS TRUE
                ) THEN 'DC' ELSE 'AC' END AS kind,
                CASE WHEN EXISTS (
                    SELECT 1 FROM public.charges c
                    WHERE c.charging_process_id = cp.id
                      AND (c.fast_charger_brand = 'Tesla' OR c.fast_charger_type = 'Tesla')
                ) THEN true ELSE false END AS is_suc
            FROM public.charging_processes cp
            WHERE cp.car_id = $1 AND cp.end_date IS NOT NULL AND cp.start_date BETWEEN $2 AND $3
         )
         SELECT
            kind AS charge_type,
            count(*)::bigint AS count,
            COALESCE(SUM(added), 0.0)::float8 AS energy_added_kwh,
            COALESCE(SUM(used), 0.0)::float8 AS energy_used_kwh,
            COALESCE(SUM(dur), 0)::bigint AS duration_min,
            COALESCE(SUM(cost), 0.0)::float8 AS total_cost
         FROM kinds
         GROUP BY kind
         ORDER BY kind ASC",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let (suc_cost, total_dist): (Option<f64>, Option<f64>) = sqlx::query_as(
        "SELECT
            (SELECT SUM(cp.cost)::float8
             FROM public.charging_processes cp
             WHERE cp.car_id = $1 AND cp.start_date BETWEEN $2 AND $3
               AND EXISTS (
                   SELECT 1 FROM public.charges c
                   WHERE c.charging_process_id = cp.id
                     AND (c.fast_charger_brand = 'Tesla' OR c.fast_charger_type = 'Tesla')
               )),
            (SELECT SUM(d.distance)::float8
             FROM public.drives d
             WHERE d.car_id = $1 AND d.end_date IS NOT NULL AND d.start_date BETWEEN $2 AND $3)",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_one(pool)
    .await?;

    let total_charges: i64 = type_rows.iter().map(|r| r.count).sum();
    let total_energy_added_kwh: f64 = round2(type_rows.iter().map(|r| r.energy_added_kwh).sum());
    let total_energy_used_kwh: f64 = round2(type_rows.iter().map(|r| r.energy_used_kwh).sum());
    let total_cost: f64 = round2(type_rows.iter().map(|r| r.total_cost).sum());

    let dc_row = type_rows.iter().find(|r| r.charge_type == "DC");
    let ac_row = type_rows.iter().find(|r| r.charge_type == "AC");

    let cost_per_kwh = if total_energy_added_kwh > 0.0 {
        Some(round3(total_cost / total_energy_added_kwh))
    } else {
        None
    };
    let cost_per_kwh_dc = dc_row.and_then(|r| {
        if r.energy_added_kwh > 0.0 { Some(round3(r.total_cost / r.energy_added_kwh)) } else { None }
    });
    let cost_per_kwh_ac = ac_row.and_then(|r| {
        if r.energy_added_kwh > 0.0 { Some(round3(r.total_cost / r.energy_added_kwh)) } else { None }
    });
    let cost_per_100km = total_dist.filter(|&d| d > 1.0).map(|d| round2(total_cost / d * 100.0));

    let heatmap: Vec<ChargeHeatmapCell> = sqlx::query_as(
        "SELECT
            (EXTRACT(ISODOW FROM start_date + make_interval(mins => $4))::int - 1) AS weekday,
            EXTRACT(HOUR FROM start_date + make_interval(mins => $4))::int AS hour,
            count(*)::bigint AS charge_count,
            COALESCE(SUM(charge_energy_added), 0.0)::float8 AS energy_added_kwh
         FROM public.charging_processes
         WHERE car_id = $1 AND end_date IS NOT NULL AND start_date BETWEEN $2 AND $3
         GROUP BY 1, 2
         ORDER BY 1, 2",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .bind(tz_offset_mins)
    .fetch_all(pool)
    .await?;

    let deltas: Vec<ChargeDeltaPoint> = sqlx::query_as(
        "SELECT
            (extract(epoch FROM cp.start_date) * 1000)::bigint AS ts_ms,
            COALESCE(cp.end_battery_level - cp.start_battery_level, 0)::smallint AS soc_delta,
            COALESCE(cp.charge_energy_added, 0.0)::float8 AS energy_added_kwh,
            CASE WHEN EXISTS (
                SELECT 1 FROM public.charges c
                WHERE c.charging_process_id = cp.id AND c.fast_charger_present IS TRUE
            ) THEN 'DC' ELSE 'AC' END AS charge_type
         FROM public.charging_processes cp
         WHERE cp.car_id = $1 AND cp.end_date IS NOT NULL AND cp.start_date BETWEEN $2 AND $3
         ORDER BY cp.start_date ASC
         LIMIT 500",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let stations_map: Vec<ChargingStationMapPoint> = sqlx::query_as(
        "SELECT
            COALESCE(g.name, NULLIF(CONCAT_WS(', ', COALESCE(a.name, NULLIF(CONCAT_WS(' ', a.road, a.house_number), '')), a.city), ''), 'Unknown') AS location,
            avg(p.latitude)::float8 AS latitude,
            avg(p.longitude)::float8 AS longitude,
            COALESCE(SUM(cp.charge_energy_added), 0.0)::float8 AS energy_added_kwh,
            count(*)::bigint AS charge_count,
            COALESCE(SUM(cp.cost), 0.0)::float8 AS total_cost
         FROM public.charging_processes cp
         JOIN public.positions p ON p.id = cp.position_id
         LEFT JOIN public.geofences g ON g.id = cp.geofence_id
         LEFT JOIN public.addresses a ON a.id = cp.address_id
         WHERE cp.car_id = $1 AND cp.end_date IS NOT NULL AND cp.start_date BETWEEN $2 AND $3
         GROUP BY 1
         ORDER BY 4 DESC
         LIMIT 100",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let dc_curve: Vec<DcCurveBin> = sqlx::query_as(
        "SELECT
            c.battery_level AS soc,
            avg(c.charger_power)::float8 AS avg_power_kw,
            MAX(c.charger_power) AS max_power_kw,
            count(*)::bigint AS sample_count
         FROM public.charges c
         JOIN public.charging_processes cp ON cp.id = c.charging_process_id
         WHERE cp.car_id = $1 AND c.date BETWEEN $2 AND $3
           AND c.fast_charger_present IS TRUE
           AND c.battery_level IS NOT NULL
           AND c.charger_power > 0
         GROUP BY c.battery_level
         ORDER BY c.battery_level ASC",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let mut top_stations_energy = stations_map.clone();
    top_stations_energy.truncate(15);

    let mut top_stations_cost = stations_map.clone();
    top_stations_cost.sort_by(|a, b| b.total_cost.total_cmp(&a.total_cost));
    top_stations_cost.truncate(15);

    Ok(ChargingStatsDashboard {
        total_charges,
        total_energy_added_kwh,
        total_energy_used_kwh,
        suc_cost: round2(suc_cost.unwrap_or(0.0)),
        total_cost,
        cost_per_100km,
        cost_per_kwh,
        cost_per_kwh_dc,
        cost_per_kwh_ac,
        heatmap,
        deltas,
        ac_dc_breakdown: type_rows,
        stations_map,
        dc_curve,
        top_stations_energy,
        top_stations_cost,
    })
}

// ============================================================================
// 4. Efficiency (efficiency.json - 11 panels)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct EfficiencyTrendPoint {
    pub month: String,
    pub wh_per_km: f64,
    pub distance_km: f64,
    pub drive_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct SpeedEfficiencyBucket {
    pub speed_bucket_kmh: i32,
    pub distance_km: f64,
    pub wh_per_km: f64,
    pub drive_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct DerivedEfficiencyRow {
    pub factor: f64,
    pub charge_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EfficiencyDashboard {
    pub car_efficiency: Option<f64>,
    pub charges_count: i64,
    pub energy_added_kwh: f64,
    pub energy_used_kwh: f64,
    pub net_consumption_wh_km: Option<f64>,
    pub gross_consumption_wh_km: Option<f64>,
    pub logged_distance_km: f64,
    pub by_temperature: Vec<EfficiencyTempBin>,
    pub monthly_trend: Vec<EfficiencyTrendPoint>,
    pub by_speed: Vec<SpeedEfficiencyBucket>,
    pub derived_ideal: Vec<DerivedEfficiencyRow>,
    pub derived_rated: Vec<DerivedEfficiencyRow>,
}

pub async fn get_efficiency_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    preferred_range: PreferredRange,
) -> Result<EfficiencyDashboard> {
    let col = match preferred_range {
        PreferredRange::Ideal => "ideal_range_km",
        PreferredRange::Rated => "rated_range_km",
    };
    let (car_efficiency,): (Option<f64>,) =
        sqlx::query_as("SELECT efficiency FROM public.cars WHERE id = $1")
            .bind(car_id)
            .fetch_one(pool)
            .await?;

    let (charges_count, energy_added_kwh, energy_used_kwh): (i64, f64, f64) = sqlx::query_as(
        "SELECT count(*)::bigint,
                COALESCE(SUM(charge_energy_added), 0.0)::float8,
                COALESCE(SUM(COALESCE(charge_energy_used, charge_energy_added)), 0.0)::float8
         FROM public.charging_processes
         WHERE car_id = $1 AND end_date IS NOT NULL AND start_date BETWEEN $2 AND $3",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_one(pool)
    .await?;

    let (logged_distance_km, range_diff_km): (f64, f64) = sqlx::query_as(&format!(
        "SELECT
            COALESCE(SUM(distance), 0.0)::float8,
            COALESCE(SUM(GREATEST(start_{col} - end_{col}, 0)), 0.0)::float8
         FROM public.drives
         WHERE car_id = $1 AND end_date IS NOT NULL AND start_date BETWEEN $2 AND $3"
    ))
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_one(pool)
    .await?;

    let net_consumption_wh_km = car_efficiency
        .filter(|_| logged_distance_km > 1.0 && range_diff_km > 0.0)
        .map(|eff| round1(range_diff_km * eff / logged_distance_km * 1000.0));
    let gross_consumption_wh_km = match net_consumption_wh_km {
        Some(net) if energy_added_kwh > 0.0 => Some(round1(net * (energy_used_kwh / energy_added_kwh))),
        _ => None,
    };

    let by_temperature = get_efficiency_by_temp(pool, car_id, preferred_range).await?;

    let monthly_trend: Vec<EfficiencyTrendPoint> = sqlx::query_as(&format!(
        "SELECT
            to_char(d.start_date, 'YYYY-MM') AS month,
            (SUM((d.start_{col} - d.end_{col}) * COALESCE(c.efficiency, 0.15)) / NULLIF(SUM(d.distance), 0) * 1000.0)::float8 AS wh_per_km,
            COALESCE(SUM(d.distance), 0.0)::float8 AS distance_km,
            count(*)::bigint AS drive_count
         FROM public.drives d
         JOIN public.cars c ON c.id = d.car_id
         WHERE d.car_id = $1 AND d.end_date IS NOT NULL
           AND d.start_date BETWEEN $2 AND $3
           AND d.distance >= 5.0 AND (d.start_{col} - d.end_{col}) > 0
         GROUP BY 1
         ORDER BY 1 ASC"
    ))
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let by_speed: Vec<SpeedEfficiencyBucket> = sqlx::query_as(&format!(
        "SELECT
            (floor((d.distance / NULLIF(COALESCE(NULLIF(d.duration_min, 0), 1), 0) * 60.0) / 20.0) * 20)::integer AS speed_bucket_kmh,
            COALESCE(SUM(d.distance), 0.0)::float8 AS distance_km,
            (SUM((d.start_{col} - d.end_{col}) * COALESCE(c.efficiency, 0.15)) / NULLIF(SUM(d.distance), 0) * 1000.0)::float8 AS wh_per_km,
            count(*)::bigint AS drive_count
         FROM public.drives d
         JOIN public.cars c ON c.id = d.car_id
         WHERE d.car_id = $1 AND d.end_date IS NOT NULL
           AND d.start_date BETWEEN $2 AND $3
           AND d.distance >= 3.0 AND (d.start_{col} - d.end_{col}) > 0
         GROUP BY 1
         HAVING SUM(d.distance) >= 3.0
         ORDER BY 1 ASC"
    ))
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let derived_ideal: Vec<DerivedEfficiencyRow> = sqlx::query_as(
        "SELECT
            round(charge_energy_added / NULLIF(end_ideal_range_km - start_ideal_range_km, 0), 3)::float8 AS factor,
            count(*)::bigint AS charge_count
         FROM public.charging_processes
         WHERE car_id = $1 AND duration_min > 10 AND end_battery_level <= 95
           AND end_ideal_range_km > start_ideal_range_km AND charge_energy_added > 0
         GROUP BY 1
         ORDER BY 2 DESC
         LIMIT 10",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;

    let derived_rated: Vec<DerivedEfficiencyRow> = sqlx::query_as(
        "SELECT
            round(charge_energy_added / NULLIF(end_rated_range_km - start_rated_range_km, 0), 3)::float8 AS factor,
            count(*)::bigint AS charge_count
         FROM public.charging_processes
         WHERE car_id = $1 AND duration_min > 10 AND end_battery_level <= 95
           AND end_rated_range_km > start_rated_range_km AND charge_energy_added > 0
         GROUP BY 1
         ORDER BY 2 DESC
         LIMIT 10",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;

    Ok(EfficiencyDashboard {
        car_efficiency,
        charges_count,
        energy_added_kwh: round1(energy_added_kwh),
        energy_used_kwh: round1(energy_used_kwh),
        net_consumption_wh_km,
        gross_consumption_wh_km,
        logged_distance_km: round1(logged_distance_km),
        by_temperature,
        monthly_trend,
        by_speed,
        derived_ideal,
        derived_rated,
    })
}

// ============================================================================
// 5. Battery Health Dashboard (battery-health.json - 11 panels + DriveLens v2)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatteryHealthDashboard {
    pub report: BatteryHealthReport,
    pub total_drives: i64,
    pub logged_distance_km: f64,
    pub total_charges: i64,
    pub ac_energy_kwh: f64,
    pub dc_energy_kwh: f64,
    pub current_soc: Option<i16>,
    pub usable_soc: Option<i16>,
    pub current_range_km: Option<f64>,
    pub max_range_new_km: Option<f64>,
    pub efficiency: Option<f64>,
    pub current_stored_kwh: Option<f64>,
}

pub async fn get_battery_health_dashboard(
    pool: &PgPool,
    car_id: i16,
    preferred_range: PreferredRange,
) -> Result<BatteryHealthDashboard> {
    let report = get_battery_health_v2(pool, car_id).await?;
    let (total_drives, logged_distance_km): (i64, f64) = sqlx::query_as(
        "SELECT count(*)::bigint, COALESCE(SUM(distance), 0.0)::float8 FROM public.drives WHERE car_id = $1",
    )
    .bind(car_id)
    .fetch_one(pool)
    .await?;

    let (total_charges, ac_energy_kwh, dc_energy_kwh): (i64, f64, f64) = sqlx::query_as(
        "WITH kinds AS (
            SELECT
                COALESCE(cp.charge_energy_added, 0.0)::float8 AS added,
                EXISTS (
                    SELECT 1 FROM public.charges c
                    WHERE c.charging_process_id = cp.id AND c.fast_charger_present IS TRUE
                ) AS is_dc
            FROM public.charging_processes cp
            WHERE cp.car_id = $1 AND cp.end_date IS NOT NULL
         )
         SELECT
            count(*)::bigint,
            COALESCE(SUM(added) FILTER (WHERE NOT is_dc), 0.0)::float8,
            COALESCE(SUM(added) FILTER (WHERE is_dc), 0.0)::float8
         FROM kinds",
    )
    .bind(car_id)
    .fetch_one(pool)
    .await?;

    let (efficiency,): (Option<f64>,) =
        sqlx::query_as("SELECT efficiency FROM public.cars WHERE id = $1")
            .bind(car_id)
            .fetch_one(pool)
            .await?;

    let range_col = match preferred_range {
        PreferredRange::Ideal => "ideal_battery_range_km",
        PreferredRange::Rated => "rated_battery_range_km",
    };
    let pos = sqlx::query(&format!(
        "SELECT battery_level, usable_battery_level, {range_col}::float8 AS rkm
         FROM public.positions
         WHERE car_id = $1 AND ideal_battery_range_km IS NOT NULL
         ORDER BY date DESC LIMIT 1"
    ))
    .bind(car_id)
    .fetch_optional(pool)
    .await?;

    let current_soc = pos.as_ref().and_then(|r| r.try_get("battery_level").ok().flatten());
    let usable_soc = pos.as_ref().and_then(|r| r.try_get("usable_battery_level").ok().flatten());
    let current_range_km: Option<f64> = pos.as_ref().and_then(|r| r.try_get("rkm").ok().flatten());
    let current_stored_kwh = match (current_range_km, efficiency) {
        (Some(r), Some(e)) => Some(round2(r * e)),
        _ => None,
    };
    let max_range_new_km = match (report.usable_capacity_new_kwh, efficiency) {
        (Some(cap), Some(e)) if e > 0.0 => Some(round1(cap / e)),
        _ => report.points.iter().map(|p| p.max_range_km).reduce(f64::max),
    };

    Ok(BatteryHealthDashboard {
        report,
        total_drives,
        logged_distance_km: round1(logged_distance_km),
        total_charges,
        ac_energy_kwh: round1(ac_energy_kwh),
        dc_energy_kwh: round1(dc_energy_kwh),
        current_soc,
        usable_soc,
        current_range_km,
        max_range_new_km,
        efficiency,
        current_stored_kwh,
    })
}

// ============================================================================
// 6. Trip Dashboard (trip.json - 15 panels)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct TripDriveItem {
    pub id: i32,
    pub start_date: String,
    pub end_date: Option<String>,
    pub start_address: Option<String>,
    pub end_address: Option<String>,
    pub distance_km: Option<f64>,
    pub duration_min: Option<i16>,
    pub speed_max: Option<i16>,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct TripChargeItem {
    pub id: i32,
    pub start_date: String,
    pub location: Option<String>,
    pub charge_energy_added: Option<f64>,
    pub cost: Option<f64>,
    pub duration_min: Option<i16>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TripPoint {
    pub ts_ms: i64,
    pub battery_level: Option<i16>,
    pub range_km: Option<f64>,
    pub elevation: Option<i16>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TripDashboard {
    pub distance_km: f64,
    pub drive_count: i64,
    pub charge_count: i64,
    pub energy_used_kwh: f64,
    pub energy_added_kwh: f64,
    pub total_cost: f64,
    pub driving_min: i64,
    pub charging_min: i64,
    pub parked_min: i64,
    pub max_speed_kmh: Option<i16>,
    pub ascent_m: i64,
    pub descent_m: i64,
    pub route_segments: Vec<Vec<[f64; 2]>>,
    pub state_spans: Vec<OverviewStateSpan>,
    pub drives: Vec<TripDriveItem>,
    pub charges: Vec<TripChargeItem>,
    pub series: Vec<TripPoint>,
}

pub async fn get_trip_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    preferred_range: PreferredRange,
) -> Result<TripDashboard> {
    let fp = crate::analytics::get_footprint(pool, car_id, from, to).await?;
    let col = match preferred_range {
        PreferredRange::Ideal => "ideal_range_km",
        PreferredRange::Rated => "rated_range_km",
    };

    let drives: Vec<TripDriveItem> = sqlx::query_as(
        "SELECT
            d.id,
            to_char(d.start_date, 'YYYY-MM-DD HH24:MI') AS start_date,
            to_char(d.end_date, 'YYYY-MM-DD HH24:MI') AS end_date,
            COALESCE(sg.name, CONCAT_WS(', ', sa.name, sa.city)) AS start_address,
            COALESCE(eg.name, CONCAT_WS(', ', ea.name, ea.city)) AS end_address,
            d.distance::float8 AS distance_km,
            d.duration_min,
            d.speed_max
         FROM public.drives d
         LEFT JOIN public.geofences sg ON sg.id = d.start_geofence_id
         LEFT JOIN public.geofences eg ON eg.id = d.end_geofence_id
         LEFT JOIN public.addresses sa ON sa.id = d.start_address_id
         LEFT JOIN public.addresses ea ON ea.id = d.end_address_id
         WHERE d.car_id = $1 AND d.end_date IS NOT NULL AND d.start_date BETWEEN $2 AND $3
         ORDER BY d.start_date DESC
         LIMIT 250",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let charges: Vec<TripChargeItem> = sqlx::query_as(
        "SELECT
            cp.id,
            to_char(cp.start_date, 'YYYY-MM-DD HH24:MI') AS start_date,
            COALESCE(g.name, CONCAT_WS(', ', a.name, a.city)) AS location,
            cp.charge_energy_added::float8 AS charge_energy_added,
            cp.cost::float8 AS cost,
            cp.duration_min,
            p.latitude::float8 AS latitude,
            p.longitude::float8 AS longitude
         FROM public.charging_processes cp
         LEFT JOIN public.geofences g ON g.id = cp.geofence_id
         LEFT JOIN public.addresses a ON a.id = cp.address_id
         LEFT JOIN public.positions p ON p.id = cp.position_id
         WHERE cp.car_id = $1 AND cp.end_date IS NOT NULL AND cp.start_date BETWEEN $2 AND $3
         ORDER BY cp.start_date DESC
         LIMIT 250",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let agg = sqlx::query(&format!(
        "SELECT
            count(*)::bigint AS drive_count,
            COALESCE(SUM(d.distance), 0.0)::float8 AS dist,
            COALESCE(SUM(GREATEST(d.start_{col} - d.end_{col}, 0) * c.efficiency), 0.0)::float8 AS energy,
            COALESCE(SUM(d.duration_min), 0)::bigint AS dmin,
            MAX(d.speed_max) AS smax,
            COALESCE(SUM(d.ascent), 0)::bigint AS asc_m,
            COALESCE(SUM(d.descent), 0)::bigint AS desc_m
         FROM public.drives d
         JOIN public.cars c ON c.id = d.car_id
         WHERE d.car_id = $1 AND d.end_date IS NOT NULL AND d.start_date BETWEEN $2 AND $3"
    ))
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_one(pool)
    .await?;

    let distance_km: f64 = agg.try_get("dist")?;
    let drive_count: i64 = agg.try_get("drive_count")?;
    let energy_used_kwh: f64 = agg.try_get("energy")?;
    let driving_min: i64 = agg.try_get("dmin")?;
    let max_speed_kmh: Option<i16> = agg.try_get("smax")?;
    let ascent_m: i64 = agg.try_get("asc_m")?;
    let descent_m: i64 = agg.try_get("desc_m")?;

    let energy_added_kwh: f64 = charges.iter().filter_map(|c| c.charge_energy_added).sum();
    let total_cost: f64 = charges.iter().filter_map(|c| c.cost).sum();
    let charging_min: i64 = charges.iter().filter_map(|c| c.duration_min.map(i64::from)).sum();
    let total_span_min = ((to - from).num_minutes()).max(driving_min + charging_min);
    let parked_min = (total_span_min - driving_min - charging_min).max(0);

    let bucket = bucket_seconds_for_span(from, to, 500);
    let rcol = match preferred_range {
        PreferredRange::Ideal => "ideal_battery_range_km",
        PreferredRange::Rated => "rated_battery_range_km",
    };
    let srows = sqlx::query(&format!(
        "SELECT
            (floor(extract(epoch FROM date) / $4)::bigint * $4 * 1000) AS ts_ms,
            round(avg(battery_level))::smallint AS bl,
            avg({rcol})::float8 AS rkm,
            round(avg(elevation))::smallint AS elev
         FROM public.positions
         WHERE car_id = $1 AND date BETWEEN $2 AND $3 AND ideal_battery_range_km IS NOT NULL
         GROUP BY 1 ORDER BY 1 ASC"
    ))
    .bind(car_id)
    .bind(from)
    .bind(to)
    .bind(bucket)
    .fetch_all(pool)
    .await?;
    let mut series = Vec::with_capacity(srows.len());
    for r in srows {
        series.push(TripPoint {
            ts_ms: r.try_get("ts_ms")?,
            battery_level: r.try_get("bl")?,
            range_km: r.try_get("rkm")?,
            elevation: r.try_get("elev")?,
        });
    }

    let state_rows = sqlx::query(
        "SELECT state::text AS state,
                (extract(epoch FROM GREATEST(start_date, $2)) * 1000)::bigint AS start_ms,
                (extract(epoch FROM LEAST(COALESCE(end_date, $3), $3)) * 1000)::bigint AS end_ms
         FROM public.states
         WHERE car_id = $1 AND start_date < $3 AND COALESCE(end_date, $3) > $2
         ORDER BY start_date ASC LIMIT 500",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;
    let mut state_spans = Vec::with_capacity(state_rows.len());
    for r in state_rows {
        state_spans.push(OverviewStateSpan {
            state: r.try_get("state")?,
            start_ms: r.try_get("start_ms")?,
            end_ms: r.try_get("end_ms")?,
        });
    }

    Ok(TripDashboard {
        distance_km: round1(distance_km),
        drive_count,
        charge_count: charges.len() as i64,
        energy_used_kwh: round2(energy_used_kwh),
        energy_added_kwh: round2(energy_added_kwh),
        total_cost: round2(total_cost),
        driving_min,
        charging_min,
        parked_min,
        max_speed_kmh,
        ascent_m,
        descent_m,
        route_segments: fp.segments,
        state_spans,
        drives,
        charges,
        series,
    })
}

// ============================================================================
// 7-10. Charge Level, Mileage, Projected Range, States
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct MileagePoint {
    pub ts_ms: i64,
    pub odometer_km: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct ProjectedRangePoint {
    pub ts_ms: i64,
    pub odometer_km: Option<f64>,
    pub battery_level: Option<i16>,
    pub outside_temp: Option<f64>,
    pub projected_100_km: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct StateBreakdown {
    pub state: String,
    pub duration_min: f64,
    pub pct: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StatesDashboard {
    pub current_state: Option<String>,
    pub last_change: Option<String>,
    pub parked_pct: f64,
    pub breakdown: Vec<StateBreakdown>,
    pub spans: Vec<OverviewStateSpan>,
}

pub async fn get_charge_level_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    preferred_range: PreferredRange,
) -> Result<Vec<OverviewPoint>> {
    let range_col = match preferred_range {
        PreferredRange::Ideal => "ideal_battery_range_km",
        PreferredRange::Rated => "rated_battery_range_km",
    };
    let bucket = bucket_seconds_for_span(from, to, 800);
    let rows = sqlx::query(&format!(
        "SELECT
            (floor(extract(epoch FROM date) / $4)::bigint * $4 * 1000) AS ts_ms,
            round(avg(battery_level))::smallint AS battery_level,
            round(avg(usable_battery_level))::smallint AS usable_battery_level,
            avg({range_col})::float8 AS range_km,
            avg(outside_temp)::float8 AS outside_temp,
            avg(inside_temp)::float8 AS inside_temp
         FROM public.positions
         WHERE car_id = $1 AND date BETWEEN $2 AND $3 AND ideal_battery_range_km IS NOT NULL
         GROUP BY 1 ORDER BY 1 ASC"
    ))
    .bind(car_id)
    .bind(from)
    .bind(to)
    .bind(bucket)
    .fetch_all(pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push(OverviewPoint {
            ts_ms: r.try_get("ts_ms")?,
            battery_level: r.try_get("battery_level")?,
            usable_battery_level: r.try_get("usable_battery_level")?,
            range_km: r.try_get("range_km")?,
            outside_temp: r.try_get("outside_temp")?,
            inside_temp: r.try_get("inside_temp")?,
        });
    }
    Ok(out)
}

pub async fn get_mileage_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> Result<Vec<MileagePoint>> {
    let bucket = bucket_seconds_for_span(from, to, 600);
    let rows: Vec<MileagePoint> = sqlx::query_as(
        "SELECT
            (floor(extract(epoch FROM date) / $4)::bigint * $4 * 1000) AS ts_ms,
            MAX(odometer)::float8 AS odometer_km
         FROM public.positions
         WHERE car_id = $1 AND date BETWEEN $2 AND $3 AND odometer IS NOT NULL AND ideal_battery_range_km IS NOT NULL
         GROUP BY 1 ORDER BY 1 ASC",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .bind(bucket)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn get_projected_range_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    preferred_range: PreferredRange,
) -> Result<Vec<ProjectedRangePoint>> {
    let rcol = match preferred_range {
        PreferredRange::Ideal => "ideal_battery_range_km",
        PreferredRange::Rated => "rated_battery_range_km",
    };
    let bucket = bucket_seconds_for_span(from, to, 500);
    let rows: Vec<ProjectedRangePoint> = sqlx::query_as(&format!(
        "SELECT
            (floor(extract(epoch FROM date) / $4)::bigint * $4 * 1000) AS ts_ms,
            avg(odometer)::float8 AS odometer_km,
            round(avg(battery_level))::smallint AS battery_level,
            avg(outside_temp)::float8 AS outside_temp,
            avg({rcol} / NULLIF(COALESCE(usable_battery_level, battery_level), 0) * 100.0)::float8 AS projected_100_km
         FROM public.positions
         WHERE car_id = $1 AND date BETWEEN $2 AND $3
           AND ideal_battery_range_km IS NOT NULL AND battery_level >= 15
         GROUP BY 1 ORDER BY 1 ASC"
    ))
    .bind(car_id)
    .bind(from)
    .bind(to)
    .bind(bucket)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn get_states_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> Result<StatesDashboard> {
    let cur: Option<(String, String)> = sqlx::query_as(
        "SELECT state::text, to_char(start_date, 'YYYY-MM-DD HH24:MI:SS')
         FROM public.states WHERE car_id = $1 ORDER BY start_date DESC LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?;

    let bd_rows: Vec<(String, f64)> = sqlx::query_as(
        "SELECT
            state::text AS state,
            COALESCE(SUM(EXTRACT(epoch FROM (LEAST(COALESCE(end_date, $3), $3) - GREATEST(start_date, $2))) / 60.0), 0.0)::float8 AS mins
         FROM public.states
         WHERE car_id = $1 AND start_date < $3 AND COALESCE(end_date, $3) > $2
         GROUP BY 1
         ORDER BY 2 DESC",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let total: f64 = bd_rows.iter().map(|(_, m)| *m).sum();
    let parked: f64 = bd_rows
        .iter()
        .filter(|(s, _)| s == "asleep" || s == "offline")
        .map(|(_, m)| *m)
        .sum();
    let breakdown = bd_rows
        .into_iter()
        .map(|(state, m)| StateBreakdown {
            state,
            duration_min: round1(m),
            pct: if total > 0.0 { round1(m / total * 100.0) } else { 0.0 },
        })
        .collect();

    let span_rows = sqlx::query(
        "SELECT state::text AS state,
                (extract(epoch FROM GREATEST(start_date, $2)) * 1000)::bigint AS start_ms,
                (extract(epoch FROM LEAST(COALESCE(end_date, $3), $3)) * 1000)::bigint AS end_ms
         FROM public.states
         WHERE car_id = $1 AND start_date < $3 AND COALESCE(end_date, $3) > $2
         ORDER BY start_date DESC LIMIT 600",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;
    let mut spans = Vec::with_capacity(span_rows.len());
    for r in span_rows {
        spans.push(OverviewStateSpan {
            state: r.try_get("state")?,
            start_ms: r.try_get("start_ms")?,
            end_ms: r.try_get("end_ms")?,
        });
    }
    spans.reverse();

    Ok(StatesDashboard {
        current_state: cur.as_ref().map(|(s, _)| s.clone()),
        last_change: cur.map(|(_, d)| d),
        parked_pct: if total > 0.0 { round1(parked / total * 100.0) } else { 0.0 },
        breakdown,
        spans,
    })
}

// ============================================================================
// 11-17. Statistics, Temperatures, Timeline Table, Locations, Visited, Updates, DB Info
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct StatisticsRow {
    pub period: String,
    pub drives_count: i64,
    pub distance_km: f64,
    pub drive_energy_kwh: f64,
    pub efficiency_wh_km: Option<f64>,
    pub charges_count: i64,
    pub energy_added_kwh: f64,
    pub charge_cost: f64,
}

pub async fn get_statistics_dashboard(
    pool: &PgPool,
    car_id: i16,
    period: &str,
    preferred_range: PreferredRange,
) -> Result<Vec<StatisticsRow>> {
    let trunc = match period {
        "day" => "day",
        "week" => "week",
        "year" => "year",
        _ => "month",
    };
    let col = match preferred_range {
        PreferredRange::Ideal => "ideal_range_km",
        PreferredRange::Rated => "rated_range_km",
    };

    let sql = format!(
        "WITH d AS (
            SELECT
                date_trunc('{trunc}', dr.start_date) AS bucket,
                count(*)::bigint AS drives_count,
                COALESCE(SUM(dr.distance), 0.0)::float8 AS distance_km,
                COALESCE(SUM(GREATEST(dr.start_{col} - dr.end_{col}, 0) * c.efficiency), 0.0)::float8 AS drive_energy_kwh
            FROM public.drives dr
            JOIN public.cars c ON c.id = dr.car_id
            WHERE dr.car_id = $1 AND dr.end_date IS NOT NULL
            GROUP BY 1
         ),
         ch AS (
            SELECT
                date_trunc('{trunc}', start_date) AS bucket,
                count(*)::bigint AS charges_count,
                COALESCE(SUM(charge_energy_added), 0.0)::float8 AS energy_added_kwh,
                COALESCE(SUM(cost), 0.0)::float8 AS charge_cost
            FROM public.charging_processes
            WHERE car_id = $1 AND end_date IS NOT NULL
            GROUP BY 1
         )
         SELECT
            to_char(COALESCE(d.bucket, ch.bucket), 'YYYY-MM-DD') AS period,
            COALESCE(d.drives_count, 0)::bigint AS drives_count,
            round(COALESCE(d.distance_km, 0.0)::numeric, 1)::float8 AS distance_km,
            round(COALESCE(d.drive_energy_kwh, 0.0)::numeric, 2)::float8 AS drive_energy_kwh,
            CASE WHEN COALESCE(d.distance_km, 0) > 1.0 AND COALESCE(d.drive_energy_kwh, 0) > 0
                 THEN round((d.drive_energy_kwh / d.distance_km * 1000.0)::numeric, 1)::float8
                 ELSE NULL END AS efficiency_wh_km,
            COALESCE(ch.charges_count, 0)::bigint AS charges_count,
            round(COALESCE(ch.energy_added_kwh, 0.0)::numeric, 2)::float8 AS energy_added_kwh,
            round(COALESCE(ch.charge_cost, 0.0)::numeric, 2)::float8 AS charge_cost
         FROM d
         FULL OUTER JOIN ch ON ch.bucket = d.bucket
         ORDER BY COALESCE(d.bucket, ch.bucket) DESC
         LIMIT 120"
    );

    let rows: Vec<StatisticsRow> = sqlx::query_as(&sql).bind(car_id).fetch_all(pool).await?;
    Ok(rows)
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct TempSeriesPoint {
    pub ts_ms: i64,
    pub outside_temp: Option<f64>,
    pub inside_temp: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct TempCandlestickDay {
    pub day: String,
    pub min_c: f64,
    pub p15_c: f64,
    pub median_c: f64,
    pub p85_c: f64,
    pub max_c: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TemperaturesDashboard {
    pub outside_min: Option<f64>,
    pub outside_max: Option<f64>,
    pub inside_min: Option<f64>,
    pub inside_max: Option<f64>,
    pub series: Vec<TempSeriesPoint>,
    pub charging_outside: Vec<TempSeriesPoint>,
    pub daily_candlestick: Vec<TempCandlestickDay>,
}

pub async fn get_temperatures_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> Result<TemperaturesDashboard> {
    let bucket = bucket_seconds_for_span(from, to, 600);
    let series: Vec<TempSeriesPoint> = sqlx::query_as(
        "SELECT
            (floor(extract(epoch FROM date) / $4)::bigint * $4 * 1000) AS ts_ms,
            avg(outside_temp)::float8 AS outside_temp,
            avg(inside_temp)::float8 AS inside_temp
         FROM public.positions
         WHERE car_id = $1 AND date BETWEEN $2 AND $3
           AND ideal_battery_range_km IS NOT NULL
           AND (outside_temp IS NOT NULL OR inside_temp IS NOT NULL)
         GROUP BY 1 ORDER BY 1 ASC",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .bind(bucket)
    .fetch_all(pool)
    .await?;

    let (outside_min, outside_max, inside_min, inside_max): (Option<f64>, Option<f64>, Option<f64>, Option<f64>) =
        sqlx::query_as(
            "SELECT
                MIN(outside_temp)::float8, MAX(outside_temp)::float8,
                MIN(inside_temp)::float8, MAX(inside_temp)::float8
             FROM public.positions
             WHERE car_id = $1 AND date BETWEEN $2 AND $3 AND ideal_battery_range_km IS NOT NULL",
        )
        .bind(car_id)
        .bind(from)
        .bind(to)
        .fetch_one(pool)
        .await?;

    let charging_outside: Vec<TempSeriesPoint> = sqlx::query_as(
        "SELECT
            (extract(epoch FROM c.date) * 1000)::bigint AS ts_ms,
            c.outside_temp::float8 AS outside_temp,
            NULL::float8 AS inside_temp
         FROM public.charges c
         JOIN public.charging_processes cp ON cp.id = c.charging_process_id
         WHERE cp.car_id = $1 AND c.date BETWEEN $2 AND $3 AND c.outside_temp IS NOT NULL
         ORDER BY c.date ASC
         LIMIT 800",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let daily_candlestick: Vec<TempCandlestickDay> = sqlx::query_as(
        "SELECT
            to_char(date_trunc('day', date), 'YYYY-MM-DD') AS day,
            MIN(outside_temp)::float8 AS min_c,
            PERCENTILE_CONT(0.15) WITHIN GROUP (ORDER BY outside_temp)::float8 AS p15_c,
            PERCENTILE_CONT(0.50) WITHIN GROUP (ORDER BY outside_temp)::float8 AS median_c,
            PERCENTILE_CONT(0.85) WITHIN GROUP (ORDER BY outside_temp)::float8 AS p85_c,
            MAX(outside_temp)::float8 AS max_c
         FROM public.positions
         WHERE car_id = $1 AND date BETWEEN $2 AND $3
           AND ideal_battery_range_km IS NOT NULL AND outside_temp IS NOT NULL
         GROUP BY 1
         ORDER BY 1 ASC
         LIMIT 180",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    Ok(TemperaturesDashboard {
        outside_min,
        outside_max,
        inside_min,
        inside_max,
        series,
        charging_outside,
        daily_candlestick,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct TimelineEventRow {
    pub kind: String,
    pub ref_id: i32,
    pub start_date: String,
    pub end_date: Option<String>,
    pub duration_min: Option<i16>,
    pub origin: Option<String>,
    pub destination: Option<String>,
    pub start_soc: Option<i16>,
    pub end_soc: Option<i16>,
    pub distance_km: Option<f64>,
    pub energy_kwh: Option<f64>,
}

pub async fn get_timeline_table_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> Result<Vec<TimelineEventRow>> {
    let rows: Vec<TimelineEventRow> = sqlx::query_as(
        "SELECT * FROM (
            SELECT
                'drive'::text AS kind,
                d.id AS ref_id,
                to_char(d.start_date, 'YYYY-MM-DD HH24:MI') AS start_date,
                to_char(d.end_date, 'YYYY-MM-DD HH24:MI') AS end_date,
                d.duration_min,
                COALESCE(sg.name, CONCAT_WS(', ', sa.name, sa.city)) AS origin,
                COALESCE(eg.name, CONCAT_WS(', ', ea.name, ea.city)) AS destination,
                sp.battery_level AS start_soc,
                ep.battery_level AS end_soc,
                d.distance::float8 AS distance_km,
                NULL::float8 AS energy_kwh
            FROM public.drives d
            LEFT JOIN public.geofences sg ON sg.id = d.start_geofence_id
            LEFT JOIN public.geofences eg ON eg.id = d.end_geofence_id
            LEFT JOIN public.addresses sa ON sa.id = d.start_address_id
            LEFT JOIN public.addresses ea ON ea.id = d.end_address_id
            LEFT JOIN public.positions sp ON sp.id = d.start_position_id
            LEFT JOIN public.positions ep ON ep.id = d.end_position_id
            WHERE d.car_id = $1 AND d.start_date BETWEEN $2 AND $3
            UNION ALL
            SELECT
                'charge'::text AS kind,
                cp.id AS ref_id,
                to_char(cp.start_date, 'YYYY-MM-DD HH24:MI') AS start_date,
                to_char(cp.end_date, 'YYYY-MM-DD HH24:MI') AS end_date,
                cp.duration_min,
                COALESCE(g.name, CONCAT_WS(', ', a.name, a.city)) AS origin,
                NULL::text AS destination,
                cp.start_battery_level AS start_soc,
                cp.end_battery_level AS end_soc,
                NULL::float8 AS distance_km,
                cp.charge_energy_added::float8 AS energy_kwh
            FROM public.charging_processes cp
            LEFT JOIN public.geofences g ON g.id = cp.geofence_id
            LEFT JOIN public.addresses a ON a.id = cp.address_id
            WHERE cp.car_id = $1 AND cp.start_date BETWEEN $2 AND $3
        ) t
        ORDER BY start_date DESC
        LIMIT 300",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct NameCountRow {
    pub name: String,
    pub count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct LocationAddressRow {
    pub id: i32,
    pub display_name: Option<String>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub country: Option<String>,
    pub visits: i64,
    pub last_visited: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocationsDashboard {
    pub addresses_count: i64,
    pub cities_count: i64,
    pub states_count: i64,
    pub countries_count: i64,
    pub top_cities: Vec<NameCountRow>,
    pub top_states: Vec<NameCountRow>,
    pub last_visited: Vec<LocationAddressRow>,
    pub top_addresses: Vec<LocationAddressRow>,
}

pub async fn get_locations_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> Result<LocationsDashboard> {
    let base_rows: Vec<LocationAddressRow> = sqlx::query_as(
        "WITH visits AS (
            SELECT end_address_id AS address_id, end_date AS dt
            FROM public.drives
            WHERE car_id = $1 AND end_address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
            UNION ALL
            SELECT address_id, end_date AS dt
            FROM public.charging_processes
            WHERE car_id = $1 AND address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
         )
         SELECT
            a.id,
            COALESCE(NULLIF(CONCAT_WS(', ', COALESCE(a.name, NULLIF(CONCAT_WS(' ', a.road, a.house_number), '')), a.city), ''), a.display_name) AS display_name,
            a.city,
            a.state,
            a.country,
            count(*)::bigint AS visits,
            to_char(MAX(v.dt), 'YYYY-MM-DD HH24:MI') AS last_visited
         FROM visits v
         JOIN public.addresses a ON a.id = v.address_id
         GROUP BY a.id
         ORDER BY MAX(v.dt) DESC
         LIMIT 200",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let (addresses_count, cities_count, states_count, countries_count): (i64, i64, i64, i64) =
        sqlx::query_as(
            "WITH visits AS (
                SELECT end_address_id AS address_id FROM public.drives
                WHERE car_id = $1 AND end_address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
                UNION ALL
                SELECT address_id FROM public.charging_processes
                WHERE car_id = $1 AND address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
             )
             SELECT
                count(DISTINCT a.id)::bigint,
                count(DISTINCT NULLIF(a.city, ''))::bigint,
                count(DISTINCT NULLIF(a.state, ''))::bigint,
                count(DISTINCT NULLIF(a.country, ''))::bigint
             FROM visits v
             JOIN public.addresses a ON a.id = v.address_id",
        )
        .bind(car_id)
        .bind(from)
        .bind(to)
        .fetch_one(pool)
        .await?;

    let top_cities: Vec<NameCountRow> = sqlx::query_as(
        "WITH visits AS (
            SELECT end_address_id AS address_id FROM public.drives
            WHERE car_id = $1 AND end_address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
            UNION ALL
            SELECT address_id FROM public.charging_processes
            WHERE car_id = $1 AND address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
         )
         SELECT a.city AS name, count(*)::bigint AS count
         FROM visits v
         JOIN public.addresses a ON a.id = v.address_id
         WHERE a.city IS NOT NULL AND a.city <> ''
         GROUP BY 1 ORDER BY 2 DESC LIMIT 12",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let top_states: Vec<NameCountRow> = sqlx::query_as(
        "WITH visits AS (
            SELECT end_address_id AS address_id FROM public.drives
            WHERE car_id = $1 AND end_address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
            UNION ALL
            SELECT address_id FROM public.charging_processes
            WHERE car_id = $1 AND address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
         )
         SELECT COALESCE(a.state, a.country) AS name, count(*)::bigint AS count
         FROM visits v
         JOIN public.addresses a ON a.id = v.address_id
         WHERE COALESCE(a.state, a.country) IS NOT NULL
         GROUP BY 1 ORDER BY 2 DESC LIMIT 12",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let mut top_addresses = base_rows.clone();
    top_addresses.sort_by_key(|a| std::cmp::Reverse(a.visits));
    top_addresses.truncate(50);

    let mut last_visited = base_rows;
    last_visited.truncate(30);

    Ok(LocationsDashboard {
        addresses_count,
        cities_count,
        states_count,
        countries_count,
        top_cities,
        top_states,
        last_visited,
        top_addresses,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct VisitedGeoPin {
    pub city: Option<String>,
    pub country: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub visits: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VisitedDashboard {
    pub countries_count: i64,
    pub states_count: i64,
    pub cities_count: i64,
    pub pins: Vec<VisitedGeoPin>,
    pub countries: Vec<NameCountRow>,
    pub cities: Vec<NameCountRow>,
    pub city_days: Vec<NameCountRow>,
}

pub async fn get_visited_dashboard(
    pool: &PgPool,
    car_id: i16,
    from: NaiveDateTime,
    to: NaiveDateTime,
    city: Option<&str>,
) -> Result<VisitedDashboard> {
    let locs = get_locations_dashboard(pool, car_id, from, to).await?;
    let countries: Vec<NameCountRow> = sqlx::query_as(
        "WITH visits AS (
            SELECT end_address_id AS address_id FROM public.drives
            WHERE car_id = $1 AND end_address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
            UNION ALL
            SELECT address_id FROM public.charging_processes
            WHERE car_id = $1 AND address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
         )
         SELECT a.country AS name, count(*)::bigint AS count
         FROM visits v JOIN public.addresses a ON a.id = v.address_id
         WHERE a.country IS NOT NULL AND a.country <> ''
         GROUP BY 1 ORDER BY 2 DESC LIMIT 30",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let pins: Vec<VisitedGeoPin> = sqlx::query_as(
        "WITH visits AS (
            SELECT end_address_id AS address_id FROM public.drives
            WHERE car_id = $1 AND end_address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
            UNION ALL
            SELECT address_id FROM public.charging_processes
            WHERE car_id = $1 AND address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
         )
         SELECT
            a.city,
            a.country,
            avg(a.latitude)::float8 AS latitude,
            avg(a.longitude)::float8 AS longitude,
            count(*)::bigint AS visits
         FROM visits v JOIN public.addresses a ON a.id = v.address_id
         WHERE a.latitude IS NOT NULL AND a.longitude IS NOT NULL
         GROUP BY a.city, a.country
         ORDER BY 5 DESC LIMIT 150",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    let city_days: Vec<NameCountRow> = if let Some(c_name) = city.filter(|s| !s.trim().is_empty()) {
        sqlx::query_as(
            "WITH visits AS (
                SELECT end_address_id AS address_id, end_date AS dt FROM public.drives
                WHERE car_id = $1 AND end_address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
                UNION ALL
                SELECT address_id, end_date AS dt FROM public.charging_processes
                WHERE car_id = $1 AND address_id IS NOT NULL AND end_date BETWEEN $2 AND $3
             )
             SELECT to_char(date_trunc('day', v.dt), 'YYYY-MM-DD') AS name, count(*)::bigint AS count
             FROM visits v JOIN public.addresses a ON a.id = v.address_id
             WHERE a.city = $4
             GROUP BY 1 ORDER BY 1 DESC LIMIT 60",
        )
        .bind(car_id)
        .bind(from)
        .bind(to)
        .bind(c_name)
        .fetch_all(pool)
        .await?
    } else {
        Vec::new()
    };

    Ok(VisitedDashboard {
        countries_count: locs.countries_count,
        states_count: locs.states_count,
        cities_count: locs.cities_count,
        pins,
        countries,
        cities: locs.top_cities,
        city_days,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct UpdateHistoryItem {
    pub id: i32,
    pub version: Option<String>,
    pub start_date: String,
    pub end_date: Option<String>,
    pub duration_min: Option<i64>,
    pub since_prev_days: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdatesDashboard {
    pub total_updates: i64,
    pub median_interval_days: Option<f64>,
    pub updates: Vec<UpdateHistoryItem>,
}

pub async fn get_updates_dashboard(pool: &PgPool, car_id: i16) -> Result<UpdatesDashboard> {
    let updates: Vec<UpdateHistoryItem> = sqlx::query_as(
        "SELECT
            id,
            version,
            to_char(start_date, 'YYYY-MM-DD HH24:MI') AS start_date,
            to_char(end_date, 'YYYY-MM-DD HH24:MI') AS end_date,
            round(extract(epoch FROM (end_date - start_date)) / 60.0)::bigint AS duration_min,
            round((extract(epoch FROM (start_date - lag(start_date) OVER (ORDER BY start_date ASC))) / 86400.0)::numeric, 1)::float8 AS since_prev_days
         FROM public.updates
         WHERE car_id = $1 AND version IS NOT NULL
         ORDER BY start_date DESC
         LIMIT 200",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;

    let mut intervals: Vec<f64> = updates
        .iter()
        .filter_map(|u| u.since_prev_days.filter(|&d| d > 0.0))
        .collect();
    intervals.sort_by(|a, b| a.total_cmp(b));
    let median_interval_days = if intervals.is_empty() {
        None
    } else {
        Some(intervals[intervals.len() / 2])
    };

    Ok(UpdatesDashboard {
        total_updates: updates.len() as i64,
        median_interval_days,
        updates,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct IndexStatsRow {
    pub table_name: String,
    pub index_name: String,
    pub index_bytes: i64,
    pub idx_scan: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DatabaseInfoDashboard {
    pub pg_version: String,
    pub database_bytes: i64,
    pub shared_buffers: String,
    pub timezone: String,
    pub current_odometer_km: Option<f64>,
    pub total_drives: i64,
    pub total_charges: i64,
    pub total_updates: i64,
    pub incomplete_drives: i64,
    pub incomplete_charges: i64,
    pub tables: Vec<crate::maintenance::DbTableStats>,
    pub indexes: Vec<IndexStatsRow>,
}

pub async fn get_database_info_dashboard(pool: &PgPool, car_id: i16) -> Result<DatabaseInfoDashboard> {
    let health = crate::maintenance::get_database_health(pool, Some(car_id)).await?;
    let (pg_version, shared_buffers, timezone): (String, String, String) = sqlx::query_as(
        "SELECT version(), current_setting('shared_buffers'), current_setting('TimeZone')",
    )
    .fetch_one(pool)
    .await?;

    let (current_odometer_km,): (Option<f64>,) = sqlx::query_as(
        "SELECT odometer FROM public.positions WHERE car_id = $1 AND ideal_battery_range_km IS NOT NULL ORDER BY date DESC LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?
    .unwrap_or((None,));

    let (total_drives, total_charges, total_updates): (i64, i64, i64) = sqlx::query_as(
        "SELECT
            (SELECT count(*) FROM public.drives WHERE car_id = $1),
            (SELECT count(*) FROM public.charging_processes WHERE car_id = $1),
            (SELECT count(*) FROM public.updates WHERE car_id = $1 AND version IS NOT NULL)",
    )
    .bind(car_id)
    .fetch_one(pool)
    .await?;

    let indexes: Vec<IndexStatsRow> = sqlx::query_as(
        "SELECT
            relname AS table_name,
            indexrelname AS index_name,
            pg_relation_size(indexrelid)::bigint AS index_bytes,
            COALESCE(idx_scan, 0)::bigint AS idx_scan
         FROM pg_stat_user_indexes
         WHERE schemaname = 'public'
         ORDER BY pg_relation_size(indexrelid) DESC
         LIMIT 30",
    )
    .fetch_all(pool)
    .await?;

    Ok(DatabaseInfoDashboard {
        pg_version,
        database_bytes: health.database_bytes,
        shared_buffers,
        timezone,
        current_odometer_km: current_odometer_km.map(round1),
        total_drives,
        total_charges,
        total_updates,
        incomplete_drives: health.orphan_drives_count,
        incomplete_charges: health.orphan_charges_count,
        tables: health.tables,
        indexes,
    })
}

/// Helper for incomplete drives/charges lists shown in official `drives.json` & `charges.json`.
#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct IncompleteItem {
    pub id: i32,
    pub start_date: String,
    pub count: i64,
}

pub async fn list_incomplete_records(
    pool: &PgPool,
    car_id: i16,
) -> Result<(Vec<IncompleteItem>, Vec<IncompleteItem>)> {
    let drives: Vec<IncompleteItem> = sqlx::query_as(
        "SELECT d.id, to_char(d.start_date, 'YYYY-MM-DD HH24:MI:SS') AS start_date,
                (SELECT count(*) FROM public.positions p WHERE p.drive_id = d.id) AS count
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
