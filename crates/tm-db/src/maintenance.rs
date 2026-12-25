use std::collections::{HashMap, HashSet};

use chrono::NaiveDateTime;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tm_core::units::haversine_meters;

use crate::close_drive::{CloseDriveOutcome, close_drive};
use crate::error::{DbError, Result};
use crate::queries::{
    complete_charging_process_with_energy_used, recalculate_efficiency,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct DbTableStats {
    pub table_name: String,
    pub row_estimate: i64,
    pub total_bytes: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DatabaseHealthSummary {
    pub database_bytes: i64,
    pub tables: Vec<DbTableStats>,
    pub orphan_drives_count: i64,
    pub orphan_charges_count: i64,
    pub short_drives_count: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct OrphanDriveRow {
    pub id: i32,
    pub car_id: i16,
    pub start_date: String,
    pub positions_count: i64,
    pub distance_km: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct OrphanChargeRow {
    pub id: i32,
    pub car_id: i16,
    pub start_date: String,
    pub charges_count: i64,
    pub energy_added_kwh: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct ShortDriveRow {
    pub id: i32,
    pub start_date: String,
    pub end_date: Option<String>,
    pub duration_min: Option<i16>,
    pub distance_km: Option<f64>,
    pub start_address: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MergeDriveCandidate {
    pub first_id: i32,
    pub second_id: i32,
    pub first_start: String,
    pub second_end: String,
    pub gap_min: f64,
    pub gap_meters: Option<f64>,
    pub combined_distance_km: f64,
    pub start_address: Option<String>,
    pub end_address: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MergeChargeCandidate {
    pub first_id: i32,
    pub second_id: i32,
    pub first_start: String,
    pub second_end: String,
    pub gap_min: f64,
    pub location: Option<String>,
    pub combined_energy_kwh: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaintenanceReport {
    pub health: DatabaseHealthSummary,
    pub orphan_drives: Vec<OrphanDriveRow>,
    pub orphan_charges: Vec<OrphanChargeRow>,
    pub short_drives: Vec<ShortDriveRow>,
    pub merge_drive_candidates: Vec<MergeDriveCandidate>,
    pub merge_charge_candidates: Vec<MergeChargeCandidate>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MergeDrivesResult {
    pub kept_drive_id: i32,
    pub merged_count: usize,
    pub reassigned_positions: i64,
    pub distance_km: Option<f64>,
    pub duration_min: Option<i16>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MergeChargesResult {
    pub kept_charge_id: i32,
    pub merged_count: usize,
    pub reassigned_samples: i64,
    pub energy_added_kwh: Option<f64>,
    pub total_cost: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MergeCarsResult {
    pub source_car_id: i16,
    pub target_car_id: i16,
    pub moved_drives: u64,
    pub moved_charges: u64,
    pub moved_positions: u64,
    pub moved_states: u64,
    pub moved_updates: u64,
    pub deleted_source: bool,
}

/// Returns fast catalog-level size/row metrics plus open-orphan and short-drive counts.
pub async fn get_database_health(pool: &PgPool, car_id: Option<i16>) -> Result<DatabaseHealthSummary> {
    get_database_health_excluding(pool, car_id, &[], &[]).await
}

/// Like [`get_database_health`], excluding active vehicle actor sessions and records with samples in the last 30 min.
pub async fn get_database_health_excluding(
    pool: &PgPool,
    car_id: Option<i16>,
    active_drive_ids: &[i32],
    active_charge_ids: &[i32],
) -> Result<DatabaseHealthSummary> {
    let (database_bytes,): (i64,) =
        sqlx::query_as("SELECT pg_database_size(current_database())::bigint")
            .fetch_one(pool)
            .await?;

    let tables: Vec<DbTableStats> = sqlx::query_as(
        "SELECT
            c.relname AS table_name,
            GREATEST(c.reltuples, 0)::bigint AS row_estimate,
            pg_total_relation_size(c.oid)::bigint AS total_bytes
         FROM pg_class c
         JOIN pg_namespace n ON n.oid = c.relnamespace
         WHERE n.nspname = 'public'
           AND c.relname = ANY($1)
         ORDER BY pg_total_relation_size(c.oid) DESC, c.relname ASC",
    )
    .bind(vec![
        "positions".to_owned(),
        "drives".to_owned(),
        "charging_processes".to_owned(),
        "charges".to_owned(),
        "states".to_owned(),
        "updates".to_owned(),
        "addresses".to_owned(),
        "geofences".to_owned(),
    ])
    .fetch_all(pool)
    .await?;

    let (orphan_drives_count, short_drives_count): (i64, i64) = sqlx::query_as(
        "SELECT
            count(*) FILTER (
                WHERE d.end_date IS NULL
                  AND d.start_date < (NOW() AT TIME ZONE 'UTC' - INTERVAL '6 hours')
                  AND NOT (d.id = ANY($2::int4[]))
                  AND COALESCE(
                        (SELECT max(p.date) FROM public.positions p
                         WHERE p.car_id = d.car_id
                           AND p.date >= d.start_date - INTERVAL '1 day'
                           AND p.drive_id = d.id),
                        d.start_date
                      ) < (NOW() AT TIME ZONE 'UTC' - INTERVAL '30 minutes')
            ),
            count(*) FILTER (
                WHERE d.end_date IS NOT NULL
                  AND (COALESCE(d.distance, 0) < 0.25 OR COALESCE(d.duration_min, 0) = 0)
            )
         FROM public.drives d
         WHERE ($1::smallint IS NULL OR d.car_id = $1)",
    )
    .bind(car_id)
    .bind(active_drive_ids)
    .fetch_one(pool)
    .await?;

    let (orphan_charges_count,): (i64,) = sqlx::query_as(
        "SELECT count(*)
         FROM public.charging_processes cp
         WHERE ($1::smallint IS NULL OR cp.car_id = $1)
           AND cp.end_date IS NULL
           AND cp.start_date < (NOW() AT TIME ZONE 'UTC' - INTERVAL '24 hours')
           AND NOT (cp.id = ANY($2::int4[]))
           AND COALESCE(
                 (SELECT max(c.date) FROM public.charges c WHERE c.charging_process_id = cp.id),
                 cp.start_date
               ) < (NOW() AT TIME ZONE 'UTC' - INTERVAL '30 minutes')",
    )
    .bind(car_id)
    .bind(active_charge_ids)
    .fetch_one(pool)
    .await?;

    Ok(DatabaseHealthSummary {
        database_bytes,
        tables,
        orphan_drives_count,
        orphan_charges_count,
        short_drives_count,
    })
}

#[derive(sqlx::FromRow)]
struct ClosedDrivePairProbe {
    id: i32,
    start_date: NaiveDateTime,
    end_date: NaiveDateTime,
    distance: Option<f64>,
    start_loc: Option<String>,
    end_loc: Option<String>,
    slat: Option<f64>,
    slon: Option<f64>,
    elat: Option<f64>,
    elon: Option<f64>,
}

#[derive(sqlx::FromRow)]
struct ClosedChargePairProbe {
    id: i32,
    start_date: NaiveDateTime,
    end_date: NaiveDateTime,
    charge_energy_added: Option<f64>,
    location: Option<String>,
    lat: Option<f64>,
    lon: Option<f64>,
}

/// Inspects database health, stale unclosed records, short ghost drives, and nearby merge candidates.
pub async fn get_maintenance_report(pool: &PgPool, car_id: i16) -> Result<MaintenanceReport> {
    get_maintenance_report_excluding(pool, car_id, &[], &[]).await
}

/// Like [`get_maintenance_report`], excluding active vehicle actor sessions and records with samples in the last 30 min.
pub async fn get_maintenance_report_excluding(
    pool: &PgPool,
    car_id: i16,
    active_drive_ids: &[i32],
    active_charge_ids: &[i32],
) -> Result<MaintenanceReport> {
    let health =
        get_database_health_excluding(pool, Some(car_id), active_drive_ids, active_charge_ids)
            .await?;

    let orphan_drives: Vec<OrphanDriveRow> = sqlx::query_as(
        "SELECT
            d.id,
            d.car_id,
            to_char(d.start_date, 'YYYY-MM-DD HH24:MI:SS') AS start_date,
            (SELECT count(*) FROM public.positions p
             WHERE p.car_id = d.car_id
               AND p.date >= d.start_date - INTERVAL '1 day'
               AND p.drive_id = d.id) AS positions_count,
            d.distance::float8 AS distance_km
         FROM public.drives d
         WHERE d.car_id = $1
           AND d.end_date IS NULL
           AND d.start_date < (NOW() AT TIME ZONE 'UTC' - INTERVAL '6 hours')
           AND NOT (d.id = ANY($2::int4[]))
           AND COALESCE(
                 (SELECT max(p.date) FROM public.positions p
                  WHERE p.car_id = d.car_id
                    AND p.date >= d.start_date - INTERVAL '1 day'
                    AND p.drive_id = d.id),
                 d.start_date
               ) < (NOW() AT TIME ZONE 'UTC' - INTERVAL '30 minutes')
         ORDER BY d.start_date DESC, d.id DESC
         LIMIT 100",
    )
    .bind(car_id)
    .bind(active_drive_ids)
    .fetch_all(pool)
    .await?;

    let orphan_charges: Vec<OrphanChargeRow> = sqlx::query_as(
        "SELECT
            cp.id,
            cp.car_id,
            to_char(cp.start_date, 'YYYY-MM-DD HH24:MI:SS') AS start_date,
            (SELECT count(*) FROM public.charges c WHERE c.charging_process_id = cp.id) AS charges_count,
            cp.charge_energy_added::float8 AS energy_added_kwh
         FROM public.charging_processes cp
         WHERE cp.car_id = $1
           AND cp.end_date IS NULL
           AND cp.start_date < (NOW() AT TIME ZONE 'UTC' - INTERVAL '24 hours')
           AND NOT (cp.id = ANY($2::int4[]))
           AND COALESCE(
                 (SELECT max(c.date) FROM public.charges c WHERE c.charging_process_id = cp.id),
                 cp.start_date
               ) < (NOW() AT TIME ZONE 'UTC' - INTERVAL '30 minutes')
         ORDER BY cp.start_date DESC, cp.id DESC
         LIMIT 100",
    )
    .bind(car_id)
    .bind(active_charge_ids)
    .fetch_all(pool)
    .await?;

    let short_drives: Vec<ShortDriveRow> = sqlx::query_as(
        "SELECT
            d.id,
            to_char(d.start_date, 'YYYY-MM-DD HH24:MI:SS') AS start_date,
            to_char(d.end_date, 'YYYY-MM-DD HH24:MI:SS') AS end_date,
            d.duration_min,
            d.distance::float8 AS distance_km,
            COALESCE(sg.name, sa.name, sa.road, sa.city) AS start_address
         FROM public.drives d
         LEFT JOIN public.geofences sg ON sg.id = d.start_geofence_id
         LEFT JOIN public.addresses sa ON sa.id = d.start_address_id
         WHERE d.car_id = $1
           AND d.end_date IS NOT NULL
           AND (COALESCE(d.distance, 0) < 0.25 OR COALESCE(d.duration_min, 0) = 0)
         ORDER BY d.start_date DESC, d.id DESC
         LIMIT 100",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;

    let recent_drives: Vec<ClosedDrivePairProbe> = sqlx::query_as(
        "SELECT
            d.id,
            d.start_date,
            d.end_date,
            d.distance::float8 AS distance,
            COALESCE(sg.name, sa.name, sa.road, sa.city) AS start_loc,
            COALESCE(eg.name, ea.name, ea.road, ea.city) AS end_loc,
            sp.latitude::float8 AS slat,
            sp.longitude::float8 AS slon,
            ep.latitude::float8 AS elat,
            ep.longitude::float8 AS elon
         FROM public.drives d
         LEFT JOIN public.geofences sg ON sg.id = d.start_geofence_id
         LEFT JOIN public.geofences eg ON eg.id = d.end_geofence_id
         LEFT JOIN public.addresses sa ON sa.id = d.start_address_id
         LEFT JOIN public.addresses ea ON ea.id = d.end_address_id
         LEFT JOIN public.positions sp ON sp.id = d.start_position_id
         LEFT JOIN public.positions ep ON ep.id = d.end_position_id
         WHERE d.car_id = $1 AND d.end_date IS NOT NULL
         ORDER BY d.start_date DESC, d.id DESC
         LIMIT 5000",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;

    let mut merge_drive_candidates = Vec::new();
    for pair in recent_drives.windows(2) {
        let later = &pair[0];
        let earlier = &pair[1];
        let gap_sec = (later.start_date - earlier.end_date).num_seconds() as f64;
        if !(0.0..=900.0).contains(&gap_sec) {
            continue;
        }
        let gap_meters = match (earlier.elat, earlier.elon, later.slat, later.slon) {
            (Some(la1), Some(lo1), Some(la2), Some(lo2)) => Some(haversine_meters(la1, lo1, la2, lo2)),
            _ => None,
        };
        if gap_meters.is_some_and(|m| m > 500.0) {
            continue;
        }
        merge_drive_candidates.push(MergeDriveCandidate {
            first_id: earlier.id,
            second_id: later.id,
            first_start: earlier.start_date.format("%Y-%m-%d %H:%M:%S").to_string(),
            second_end: later.end_date.format("%Y-%m-%d %H:%M:%S").to_string(),
            gap_min: (gap_sec / 60.0 * 10.0).round() / 10.0,
            gap_meters: gap_meters.map(|m| m.round()),
            combined_distance_km: ((earlier.distance.unwrap_or(0.0) + later.distance.unwrap_or(0.0))
                * 100.0)
                .round()
                / 100.0,
            start_address: earlier.start_loc.clone(),
            end_address: later.end_loc.clone(),
        });
        if merge_drive_candidates.len() >= 50 {
            break;
        }
    }

    let recent_charges: Vec<ClosedChargePairProbe> = sqlx::query_as(
        "SELECT
            cp.id,
            cp.start_date,
            cp.end_date,
            cp.charge_energy_added::float8 AS charge_energy_added,
            COALESCE(g.name, a.name, a.road, a.city) AS location,
            p.latitude::float8 AS lat,
            p.longitude::float8 AS lon
         FROM public.charging_processes cp
         LEFT JOIN public.geofences g ON g.id = cp.geofence_id
         LEFT JOIN public.addresses a ON a.id = cp.address_id
         LEFT JOIN public.positions p ON p.id = cp.position_id
         WHERE cp.car_id = $1 AND cp.end_date IS NOT NULL
         ORDER BY cp.start_date DESC, cp.id DESC
         LIMIT 5000",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;

    let mut merge_charge_candidates = Vec::new();
    for pair in recent_charges.windows(2) {
        let later = &pair[0];
        let earlier = &pair[1];
        let gap_sec = (later.start_date - earlier.end_date).num_seconds() as f64;
        if !(0.0..=1800.0).contains(&gap_sec) {
            continue;
        }
        let dist_ok = match (earlier.lat, earlier.lon, later.lat, later.lon) {
            (Some(la1), Some(lo1), Some(la2), Some(lo2)) => haversine_meters(la1, lo1, la2, lo2) <= 150.0,
            _ => earlier.location.is_some() && earlier.location == later.location,
        };
        if !dist_ok {
            continue;
        }
        merge_charge_candidates.push(MergeChargeCandidate {
            first_id: earlier.id,
            second_id: later.id,
            first_start: earlier.start_date.format("%Y-%m-%d %H:%M:%S").to_string(),
            second_end: later.end_date.format("%Y-%m-%d %H:%M:%S").to_string(),
            gap_min: (gap_sec / 60.0 * 10.0).round() / 10.0,
            location: earlier.location.clone().or_else(|| later.location.clone()),
            combined_energy_kwh: ((earlier.charge_energy_added.unwrap_or(0.0)
                + later.charge_energy_added.unwrap_or(0.0))
                * 100.0)
                .round()
                / 100.0,
        });
        if merge_charge_candidates.len() >= 50 {
            break;
        }
    }

    Ok(MaintenanceReport {
        health,
        orphan_drives,
        orphan_charges,
        short_drives,
        merge_drive_candidates,
        merge_charge_candidates,
    })
}

fn dedup_ids<T: Eq + std::hash::Hash + Copy>(ids: &[T]) -> Vec<T> {
    let mut seen = HashSet::with_capacity(ids.len());
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        if seen.insert(id) {
            out.push(id);
        }
    }
    out
}

/// Merges two or more split drives belonging to the same car into the earliest drive
/// and recomputes official aggregates via `close_drive`.
pub async fn merge_drives(pool: &PgPool, drive_ids: &[i32]) -> Result<MergeDrivesResult> {
    let ids = dedup_ids(drive_ids);
    if ids.len() < 2 {
        return Err(DbError::Config("at least 2 distinct drive IDs required".to_owned()));
    }

    type DriveMergeRow = (
        i32,
        i16,
        Option<i32>,
        Option<i32>,
        NaiveDateTime,
        Option<NaiveDateTime>,
    );
    let mut tx = pool.begin().await?;
    let mut rows: Vec<DriveMergeRow> = sqlx::query_as(
        "SELECT id, car_id, start_address_id, end_address_id, start_date, end_date
         FROM public.drives
         WHERE id = ANY($1)
         ORDER BY id ASC
         FOR UPDATE",
    )
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;

    if rows.len() != ids.len() {
        return Err(DbError::Config("one or more drives not found".to_owned()));
    }
    if rows.iter().any(|r| r.5.is_none()) {
        return Err(DbError::Config("cannot merge open drive(s)".to_owned()));
    }
    let car_id = rows[0].1;
    if rows.iter().any(|r| r.1 != car_id) {
        return Err(DbError::Config("drives belong to different cars".to_owned()));
    }
    rows.sort_by_key(|r| (r.4, r.0));

    let primary_id = rows[0].0;
    let first_start_addr = rows.iter().find_map(|r| r.2);
    let last_end_addr = rows.iter().rev().find_map(|r| r.3);
    let merged_start_date = rows.iter().map(|r| r.4).min().unwrap_or(rows[0].4);
    let merged_end_date = rows.iter().filter_map(|r| r.5).max();
    let secondary_ids: Vec<i32> = rows[1..].iter().map(|r| r.0).collect();

    let moved = sqlx::query("UPDATE public.positions SET drive_id = $1 WHERE drive_id = ANY($2)")
        .bind(primary_id)
        .bind(&secondary_ids)
        .execute(&mut *tx)
        .await?
        .rows_affected() as i64;

    let removed_queue =
        sqlx::query("DELETE FROM public.terrain_elevation_queue WHERE drive_id = ANY($1)")
            .bind(&secondary_ids)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    if removed_queue > 0 {
        sqlx::query(
            "INSERT INTO public.terrain_elevation_queue (drive_id)
             VALUES ($1)
             ON CONFLICT DO NOTHING",
        )
        .bind(primary_id)
        .execute(&mut *tx)
        .await?;
    }

    // Preserve Journey associations (`tm_journey_drives` has ON DELETE CASCADE on drive_id)
    let has_journey_drives: bool =
        sqlx::query_scalar("SELECT to_regclass('public.tm_journey_drives') IS NOT NULL")
            .fetch_one(&mut *tx)
            .await?;
    if has_journey_drives {
        sqlx::query(
            "INSERT INTO public.tm_journey_drives (journey_id, drive_id)
             SELECT DISTINCT journey_id, $1
             FROM public.tm_journey_drives
             WHERE drive_id = ANY($2)
             ON CONFLICT DO NOTHING",
        )
        .bind(primary_id)
        .bind(&secondary_ids)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query("DELETE FROM public.drives WHERE id = ANY($1)")
        .bind(&secondary_ids)
        .execute(&mut *tx)
        .await?;

    // Expand primary drive window to cover all merged drives before close_drive
    // recomputes bounds (otherwise close_drive may truncate positions >1h past
    // the primary drive's old end_date).
    sqlx::query(
        "UPDATE public.drives
         SET start_date = $2,
             end_date = $3
         WHERE id = $1",
    )
    .bind(primary_id)
    .bind(merged_start_date)
    .bind(merged_end_date)
    .execute(&mut *tx)
    .await?;

    let outcome = close_drive(&mut *tx, primary_id).await?;
    let (distance_km, duration_min) = match outcome {
        CloseDriveOutcome::Closed(d) => {
            if first_start_addr.is_some() || last_end_addr.is_some() {
                sqlx::query(
                    "UPDATE public.drives
                     SET start_address_id = COALESCE($2, start_address_id),
                         end_address_id = COALESCE($3, end_address_id)
                     WHERE id = $1",
                )
                .bind(primary_id)
                .bind(first_start_addr)
                .bind(last_end_addr)
                .execute(&mut *tx)
                .await?;
            }
            (d.distance, d.duration_min)
        }
        CloseDriveOutcome::Deleted => {
            return Err(DbError::DriveNotFound(primary_id));
        }
    };

    tx.commit().await?;

    Ok(MergeDrivesResult {
        kept_drive_id: primary_id,
        merged_count: rows.len(),
        reassigned_positions: moved,
        distance_km,
        duration_min,
    })
}

fn normalize_segment_energy(
    samples: &[(i32, Option<Decimal>)],
    base: Decimal,
) -> (Vec<(i32, Decimal)>, Decimal) {
    let mut cum = base.max(Decimal::ZERO);
    let mut hwm: Option<Decimal> = None;
    let mut out = Vec::with_capacity(samples.len());
    let reset_threshold = Decimal::new(5, 1); // 0.50 kWh

    for &(id, val) in samples {
        if let Some(v) = val {
            if v < Decimal::ZERO {
                out.push((id, cum.round_dp(2)));
                continue;
            }
            match hwm {
                None => {
                    // First valid reading establishes this segment's starting point (zero-based delta).
                    hwm = Some(v);
                }
                Some(h) if v > h => {
                    cum += v - h;
                    hwm = Some(v);
                }
                Some(_) if v == Decimal::ZERO => {
                    // Counter reset to 0 (mid-session reset or trailing 0 sample): preserve `cum`.
                    hwm = Some(Decimal::ZERO);
                }
                Some(h) if v <= reset_threshold && h >= Decimal::ONE => {
                    // Mid-session reset without a literal 0 sample.
                    cum += v;
                    hwm = Some(v);
                }
                Some(_) => {}
            }
        }
        out.push((id, cum.max(Decimal::ZERO).round_dp(2)));
    }

    (out, cum.max(Decimal::ZERO).round_dp(2))
}

/// Merges two or more charging sessions for the same car without inflating energy added across
/// counter resets or integrating power over inter-session idle gaps.
pub async fn merge_charges(pool: &PgPool, charge_ids: &[i32]) -> Result<MergeChargesResult> {
    let ids = dedup_ids(charge_ids);
    if ids.len() < 2 {
        return Err(DbError::Config("at least 2 distinct charging process IDs required".to_owned()));
    }

    let mut tx = pool.begin().await?;
    let rows: Vec<(i32, i16, Option<Decimal>, Option<NaiveDateTime>)> = sqlx::query_as(
        "SELECT id, car_id, cost, end_date
         FROM public.charging_processes
         WHERE id = ANY($1)
         ORDER BY start_date ASC, id ASC
         FOR UPDATE",
    )
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;

    if rows.len() != ids.len() {
        return Err(DbError::Config("one or more charging processes not found".to_owned()));
    }
    if rows.iter().any(|r| r.3.is_none()) {
        return Err(DbError::Config("cannot merge open charging process(es)".to_owned()));
    }
    let car_id = rows[0].1;
    if rows.iter().any(|r| r.1 != car_id) {
        return Err(DbError::Config("charging processes belong to different cars".to_owned()));
    }

    let primary_id = rows[0].0;
    let ordered_ids: Vec<i32> = rows.iter().map(|r| r.0).collect();
    let secondary_ids: Vec<i32> = rows[1..].iter().map(|r| r.0).collect();

    // Compute per-segment phase-corrected energy used BEFORE combining rows so idle gaps
    // between original sessions are never integrated.
    let (expected_used,): (Option<Decimal>,) = sqlx::query_as(
        "WITH detection AS (
           SELECT c.charging_process_id,
                  avg(c.charger_power * 1000.0 / nullif(c.charger_actual_current::int * c.charger_voltage, 0)) AS p,
                  avg(c.charger_phases)::int AS r,
                  count(*) AS n
           FROM public.charges c
           WHERE c.charging_process_id = ANY($1)
           GROUP BY c.charging_process_id
         ), phases AS (
           SELECT charging_process_id,
                  CASE WHEN p IS NOT NULL AND p > 0 AND n > 15 THEN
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
                  EXTRACT(epoch FROM (c.date - lag(c.date) OVER (PARTITION BY c.charging_process_id ORDER BY c.date, c.id))) / 3600.0 AS energy
           FROM public.charges c
           JOIN phases ph ON ph.charging_process_id = c.charging_process_id
           WHERE c.charging_process_id = ANY($1)
         )
         SELECT round(sum(energy) FILTER (WHERE energy >= 0)::numeric, 2)
         FROM integrated",
    )
    .bind(&ordered_ids)
    .fetch_one(&mut *tx)
    .await?;

    let all_samples: Vec<(i32, i32, Option<Decimal>)> = sqlx::query_as(
        "SELECT id, charging_process_id, charge_energy_added
         FROM public.charges
         WHERE charging_process_id = ANY($1)
         ORDER BY date ASC, id ASC",
    )
    .bind(&ordered_ids)
    .fetch_all(&mut *tx)
    .await?;

    let moved_samples = all_samples
        .iter()
        .filter(|(_, cpid, _)| *cpid != primary_id)
        .count() as i64;

    let mut by_seg: HashMap<i32, Vec<(i32, Option<Decimal>)>> = HashMap::new();
    for (id, cpid, ea) in &all_samples {
        by_seg.entry(*cpid).or_default().push((*id, *ea));
    }

    let mut update_ids = Vec::with_capacity(all_samples.len());
    let mut update_eas = Vec::with_capacity(all_samples.len());
    let mut cursor = Decimal::ZERO;
    for &seg_id in &ordered_ids {
        if let Some(seg_samples) = by_seg.get(&seg_id) {
            let (norm, next_cursor) = normalize_segment_energy(seg_samples, cursor);
            cursor = next_cursor;
            for (cid, cea) in norm {
                update_ids.push(cid);
                update_eas.push(cea);
            }
        }
    }
    let expected_added = cursor;

    if !update_ids.is_empty() {
        sqlx::query(
            "UPDATE public.charges AS c
             SET charging_process_id = $1,
                 charge_energy_added = v.ea
             FROM unnest($2::int4[], $3::numeric[]) AS v(id, ea)
             WHERE c.id = v.id",
        )
        .bind(primary_id)
        .bind(&update_ids)
        .bind(&update_eas)
        .execute(&mut *tx)
        .await?;
    }

    let has_any_cost = rows.iter().any(|r| r.2.is_some());
    let sum_cost: Decimal = rows
        .iter()
        .filter_map(|r| r.2)
        .fold(Decimal::ZERO, |acc, v| acc + v)
        .round_dp(2);
    if has_any_cost {
        sqlx::query("UPDATE public.charging_processes SET cost = $2 WHERE id = $1")
            .bind(primary_id)
            .bind(sum_cost)
            .execute(&mut *tx)
            .await?;
    }

    // Preserve manual charge cost lock if any merged session had a manually edited cost
    let has_manual_costs: bool =
        sqlx::query_scalar("SELECT to_regclass('public.tm_manual_charge_costs') IS NOT NULL")
            .fetch_one(&mut *tx)
            .await?;
    if has_manual_costs {
        sqlx::query(
            "INSERT INTO public.tm_manual_charge_costs (charging_process_id, updated_at)
             SELECT $1, NOW() AT TIME ZONE 'UTC'
             WHERE EXISTS (
                 SELECT 1 FROM public.tm_manual_charge_costs WHERE charging_process_id = ANY($2)
             )
             ON CONFLICT (charging_process_id) DO NOTHING",
        )
        .bind(primary_id)
        .bind(&secondary_ids)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query("DELETE FROM public.charging_processes WHERE id = ANY($1)")
        .bind(&secondary_ids)
        .execute(&mut *tx)
        .await?;

    let updated =
        complete_charging_process_with_energy_used(&mut *tx, primary_id, expected_used).await?;

    let tol = Decimal::new(5, 2); // 0.05 kWh
    if !all_samples.is_empty() {
        let actual_added = updated.charge_energy_added.unwrap_or(Decimal::ZERO);
        if (actual_added - expected_added).abs() > tol {
            return Err(DbError::Config(format!(
                "merged charge energy invariant failed: expected {expected_added}, got {actual_added}"
            )));
        }
    }
    if let Some(eu) = expected_used {
        let actual_used = updated.charge_energy_used.unwrap_or(Decimal::ZERO);
        if (actual_used - eu).abs() > tol {
            return Err(DbError::Config(format!(
                "merged charge energy used invariant failed: expected {eu}, got {actual_used}"
            )));
        }
    }
    if has_any_cost {
        let (free_sc,): (bool,) = sqlx::query_as(
            "SELECT cs.free_supercharging
             FROM public.cars c
             JOIN public.car_settings cs ON cs.id = c.settings_id
             WHERE c.id = $1",
        )
        .bind(car_id)
        .fetch_one(&mut *tx)
        .await?;
        if !free_sc {
            let actual_cost = updated.cost.unwrap_or(Decimal::ZERO);
            if (actual_cost - sum_cost).abs() > Decimal::new(2, 2) {
                return Err(DbError::Config(format!(
                    "merged charge cost invariant failed: expected {sum_cost}, got {actual_cost}"
                )));
            }
        }
    }

    tx.commit().await?;

    let _ = recalculate_efficiency(pool, car_id).await;

    Ok(MergeChargesResult {
        kept_charge_id: primary_id,
        merged_count: rows.len(),
        reassigned_samples: moved_samples,
        energy_added_kwh: updated.charge_energy_added.and_then(|d| d.to_f64()),
        total_cost: updated.cost.and_then(|d| d.to_f64()),
    })
}

/// Deletes the given drives after unlinking their `positions.drive_id` to `NULL` (preserving telemetry positions).
pub async fn delete_drives(pool: &PgPool, drive_ids: &[i32]) -> Result<u64> {
    let ids = dedup_ids(drive_ids);
    if ids.is_empty() {
        return Ok(0);
    }
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE public.positions SET drive_id = NULL WHERE drive_id = ANY($1)")
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM public.terrain_elevation_queue WHERE drive_id = ANY($1)")
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
    let deleted = sqlx::query("DELETE FROM public.drives WHERE id = ANY($1)")
        .bind(&ids)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    tx.commit().await?;
    Ok(deleted)
}

/// Deletes the given charging processes and their samples, then recalculates car efficiency.
pub async fn delete_charges(pool: &PgPool, charge_ids: &[i32]) -> Result<u64> {
    let ids = dedup_ids(charge_ids);
    if ids.is_empty() {
        return Ok(0);
    }
    let mut tx = pool.begin().await?;
    let car_ids: Vec<(i16,)> =
        sqlx::query_as("SELECT DISTINCT car_id FROM public.charging_processes WHERE id = ANY($1)")
            .bind(&ids)
            .fetch_all(&mut *tx)
            .await?;
    sqlx::query("DELETE FROM public.charges WHERE charging_process_id = ANY($1)")
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
    let deleted = sqlx::query("DELETE FROM public.charging_processes WHERE id = ANY($1)")
        .bind(&ids)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    tx.commit().await?;
    for (cid,) in car_ids {
        let _ = recalculate_efficiency(pool, cid).await;
    }
    Ok(deleted)
}

/// Closes valid unclosed drives via `close_drive` and drops empty/<10m shells; returns `(closed, deleted)`.
pub async fn repair_orphan_drives(pool: &PgPool, drive_ids: &[i32]) -> Result<(usize, usize)> {
    let (closed, deleted, _) = repair_orphan_drives_excluding(pool, drive_ids, &[]).await?;
    Ok((closed, deleted))
}

/// Like [`repair_orphan_drives`], skipping drives held by active actors or updated within 30 minutes;
/// returns `(closed, deleted, skipped)`.
pub async fn repair_orphan_drives_excluding(
    pool: &PgPool,
    drive_ids: &[i32],
    active_drive_ids: &[i32],
) -> Result<(usize, usize, usize)> {
    let ids = dedup_ids(drive_ids);
    if ids.is_empty() {
        return Ok((0, 0, 0));
    }
    let mut closed = 0usize;
    let mut deleted = 0usize;
    let mut skipped = 0usize;
    let mut candidate_ids = Vec::with_capacity(ids.len());
    for id in ids {
        if active_drive_ids.contains(&id) {
            skipped += 1;
        } else {
            candidate_ids.push(id);
        }
    }
    if candidate_ids.is_empty() {
        return Ok((0, 0, skipped));
    }

    // Batch pre-filter in a single read query so already-closed or fresh (<30m) rows
    // never open unnecessary `FOR UPDATE` write transactions.
    let precheck: Vec<(i32, bool)> = sqlx::query_as(
        "SELECT
            d.id,
            COALESCE(
                (SELECT max(p.date) FROM public.positions p
                 WHERE p.car_id = d.car_id
                   AND p.date >= d.start_date - INTERVAL '1 day'
                   AND p.drive_id = d.id),
                d.start_date
            ) < (NOW() AT TIME ZONE 'UTC' - INTERVAL '30 minutes') AS is_stale
         FROM public.drives d
         WHERE d.id = ANY($1) AND d.end_date IS NULL
         ORDER BY d.id ASC",
    )
    .bind(&candidate_ids)
    .fetch_all(pool)
    .await?;

    let mut stale_ids = Vec::with_capacity(precheck.len());
    for (id, is_stale) in precheck {
        if is_stale {
            stale_ids.push(id);
        } else {
            skipped += 1;
        }
    }

    for id in stale_ids {
        let mut tx = pool.begin().await?;
        let row: Option<(Option<NaiveDateTime>, bool)> = sqlx::query_as(
            "SELECT
                d.end_date,
                COALESCE(
                    (SELECT max(p.date) FROM public.positions p
                     WHERE p.car_id = d.car_id
                       AND p.date >= d.start_date - INTERVAL '1 day'
                       AND p.drive_id = d.id),
                    d.start_date
                ) < (NOW() AT TIME ZONE 'UTC' - INTERVAL '30 minutes') AS is_stale
             FROM public.drives d
             WHERE d.id = $1
             FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((None, is_stale)) = row else {
            continue;
        };
        if !is_stale {
            skipped += 1;
            continue;
        }
        match close_drive(&mut *tx, id).await {
            Ok(CloseDriveOutcome::Closed(_)) => {
                tx.commit().await?;
                closed += 1;
            }
            Ok(CloseDriveOutcome::Deleted) => {
                tx.commit().await?;
                deleted += 1;
            }
            Err(DbError::DriveNotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok((closed, deleted, skipped))
}

/// Completes unclosed charging processes that have samples, or removes empty 0-sample shells;
/// returns `(completed, deleted)`.
pub async fn repair_orphan_charges(pool: &PgPool, charge_ids: &[i32]) -> Result<(usize, usize)> {
    let (completed, deleted, _) = repair_orphan_charges_excluding(pool, charge_ids, &[]).await?;
    Ok((completed, deleted))
}

/// Like [`repair_orphan_charges`], skipping processes held by active actors or updated within 30 minutes;
/// returns `(completed, deleted, skipped)`.
pub async fn repair_orphan_charges_excluding(
    pool: &PgPool,
    charge_ids: &[i32],
    active_charge_ids: &[i32],
) -> Result<(usize, usize, usize)> {
    let ids = dedup_ids(charge_ids);
    if ids.is_empty() {
        return Ok((0, 0, 0));
    }
    let mut completed = 0usize;
    let mut deleted = 0usize;
    let mut skipped = 0usize;
    let mut candidate_ids = Vec::with_capacity(ids.len());
    for id in ids {
        if active_charge_ids.contains(&id) {
            skipped += 1;
        } else {
            candidate_ids.push(id);
        }
    }
    if candidate_ids.is_empty() {
        return Ok((0, 0, skipped));
    }

    let precheck: Vec<(i32, bool)> = sqlx::query_as(
        "SELECT
            cp.id,
            COALESCE(
                (SELECT max(c.date) FROM public.charges c WHERE c.charging_process_id = cp.id),
                cp.start_date
            ) < (NOW() AT TIME ZONE 'UTC' - INTERVAL '30 minutes') AS is_stale
         FROM public.charging_processes cp
         WHERE cp.id = ANY($1) AND cp.end_date IS NULL
         ORDER BY cp.id ASC",
    )
    .bind(&candidate_ids)
    .fetch_all(pool)
    .await?;

    let mut stale_ids = Vec::with_capacity(precheck.len());
    for (id, is_stale) in precheck {
        if is_stale {
            stale_ids.push(id);
        } else {
            skipped += 1;
        }
    }

    let mut touched_cars = HashSet::new();
    for id in stale_ids {
        let mut tx = pool.begin().await?;
        let info: Option<(i16, Option<NaiveDateTime>, i64, bool)> = sqlx::query_as(
            "SELECT cp.car_id,
                    cp.end_date,
                    (SELECT count(*) FROM public.charges c WHERE c.charging_process_id = cp.id),
                    COALESCE(
                        (SELECT max(c.date) FROM public.charges c WHERE c.charging_process_id = cp.id),
                        cp.start_date
                    ) < (NOW() AT TIME ZONE 'UTC' - INTERVAL '30 minutes') AS is_stale
             FROM public.charging_processes cp
             WHERE cp.id = $1
             FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((car_id, end_date, sample_count, is_stale)) = info else {
            continue;
        };
        if end_date.is_some() {
            continue;
        }
        if !is_stale {
            skipped += 1;
            continue;
        }
        if sample_count > 0 {
            complete_charging_process_with_energy_used(&mut *tx, id, None).await?;
            touched_cars.insert(car_id);
            completed += 1;
        } else {
            let aff = sqlx::query("DELETE FROM public.charging_processes WHERE id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?
                .rows_affected();
            if aff > 0 {
                deleted += 1;
            }
        }
        tx.commit().await?;
    }
    for cid in touched_cars {
        let _ = recalculate_efficiency(pool, cid).await;
    }
    Ok((completed, deleted, skipped))
}

/// Reassigns all historical drives, charging processes, positions, states, updates, journeys,
/// web push subscriptions, and account bindings from `source_car_id` to `target_car_id`.
pub async fn merge_cars(
    pool: &PgPool,
    source_car_id: i16,
    target_car_id: i16,
    delete_source: bool,
) -> Result<MergeCarsResult> {
    if source_car_id == target_car_id {
        return Err(DbError::Config("source and target car IDs must differ".to_owned()));
    }

    let mut tx = pool.begin().await?;
    let cars: Vec<(i16, i64)> = sqlx::query_as(
        "SELECT id, settings_id FROM public.cars WHERE id = $1 OR id = $2 ORDER BY id ASC FOR UPDATE",
    )
    .bind(source_car_id)
    .bind(target_car_id)
    .fetch_all(&mut *tx)
    .await?;

    let src_settings_id = cars
        .iter()
        .find(|(id, _)| *id == source_car_id)
        .map(|(_, s)| *s)
        .ok_or_else(|| DbError::Config(format!("source car {source_car_id} not found")))?;
    if !cars.iter().any(|(id, _)| *id == target_car_id) {
        return Err(DbError::Config(format!("target car {target_car_id} not found")));
    }

    let moved_drives = sqlx::query("UPDATE public.drives SET car_id = $2 WHERE car_id = $1")
        .bind(source_car_id)
        .bind(target_car_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();

    let moved_charges =
        sqlx::query("UPDATE public.charging_processes SET car_id = $2 WHERE car_id = $1")
            .bind(source_car_id)
            .bind(target_car_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();

    let moved_positions = sqlx::query("UPDATE public.positions SET car_id = $2 WHERE car_id = $1")
        .bind(source_car_id)
        .bind(target_car_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();

    sqlx::query(
        "UPDATE public.states
         SET end_date = COALESCE(end_date, NOW() AT TIME ZONE 'UTC')
         WHERE car_id = $1 AND end_date IS NULL",
    )
    .bind(source_car_id)
    .execute(&mut *tx)
    .await?;

    let moved_states = sqlx::query("UPDATE public.states SET car_id = $2 WHERE car_id = $1")
        .bind(source_car_id)
        .bind(target_car_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();

    let moved_updates = sqlx::query("UPDATE public.updates SET car_id = $2 WHERE car_id = $1")
        .bind(source_car_id)
        .bind(target_car_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();

    // Migrate additive extension & multi-account tables referencing `public.cars(id)`
    // before deleting `source_car_id` (`tm_journeys` and `tm_car_accounts` have ON DELETE CASCADE).
    let has_journeys: bool =
        sqlx::query_scalar("SELECT to_regclass('public.tm_journeys') IS NOT NULL")
            .fetch_one(&mut *tx)
            .await?;
    if has_journeys {
        sqlx::query("UPDATE public.tm_journeys SET car_id = $2 WHERE car_id = $1")
            .bind(source_car_id)
            .bind(target_car_id)
            .execute(&mut *tx)
            .await?;
    }

    let has_push_subs: bool =
        sqlx::query_scalar("SELECT to_regclass('private.tm_web_push_subs') IS NOT NULL")
            .fetch_one(&mut *tx)
            .await?;
    if has_push_subs {
        sqlx::query("UPDATE private.tm_web_push_subs SET car_id = $2 WHERE car_id = $1")
            .bind(source_car_id)
            .bind(target_car_id)
            .execute(&mut *tx)
            .await?;
    }

    let has_car_accounts: bool =
        sqlx::query_scalar("SELECT to_regclass('private.tm_car_accounts') IS NOT NULL")
            .fetch_one(&mut *tx)
            .await?;
    if has_car_accounts {
        sqlx::query(
            "INSERT INTO private.tm_car_accounts (car_id, account_id, remote_eid, manual_override, last_seen_at)
             SELECT $2, account_id, remote_eid, manual_override, last_seen_at
             FROM private.tm_car_accounts
             WHERE car_id = $1
             ON CONFLICT (car_id, account_id) DO NOTHING",
        )
        .bind(source_car_id)
        .bind(target_car_id)
        .execute(&mut *tx)
        .await?;
        if !delete_source {
            sqlx::query("DELETE FROM private.tm_car_accounts WHERE car_id = $1")
                .bind(source_car_id)
                .execute(&mut *tx)
                .await?;
        }
    }

    let deleted_source = if delete_source {
        sqlx::query("DELETE FROM public.cars WHERE id = $1")
            .bind(source_car_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM public.car_settings cs
             WHERE cs.id = $1
               AND NOT EXISTS (SELECT 1 FROM public.cars c WHERE c.settings_id = cs.id)",
        )
        .bind(src_settings_id)
        .execute(&mut *tx)
        .await?;
        true
    } else {
        false
    };

    tx.commit().await?;
    let _ = recalculate_efficiency(pool, target_car_id).await;

    Ok(MergeCarsResult {
        source_car_id,
        target_car_id,
        moved_drives,
        moved_charges,
        moved_positions,
        moved_states,
        moved_updates,
        deleted_source,
    })
}

#[cfg(test)]
mod tests {
    use super::normalize_segment_energy;
    use rust_decimal::Decimal;

    #[test]
    fn normalize_segment_energy_handles_offsets_resets_and_dips() {
        // Segment 1: 0 -> 3.00, Segment 2: 10.00 -> 13.00 (delta = 3 + 3 = 6.00)
        let s1 = vec![(1, Some(Decimal::new(0, 2))), (2, Some(Decimal::new(300, 2)))];
        let s2 = vec![(3, Some(Decimal::new(1000, 2))), (4, Some(Decimal::new(1300, 2)))];
        let (n1, c1) = normalize_segment_energy(&s1, Decimal::ZERO);
        let (n2, c2) = normalize_segment_energy(&s2, c1);
        assert_eq!(c1, Decimal::new(300, 2));
        assert_eq!(c2, Decimal::new(600, 2));
        assert_eq!(n1[0].1, Decimal::new(0, 2));
        assert_eq!(n2[0].1, Decimal::new(300, 2));
        assert_eq!(n2[1].1, Decimal::new(600, 2));

        // Mid-segment reset 0 -> 3 -> 0 -> 2 -> 0 trailing zero (gain = 5.00)
        let s3 = vec![
            (5, Some(Decimal::ZERO)),
            (6, Some(Decimal::new(300, 2))),
            (7, Some(Decimal::ZERO)),
            (8, Some(Decimal::new(200, 2))),
            (9, Some(Decimal::ZERO)),
        ];
        let (n3, c3) = normalize_segment_energy(&s3, c2);
        assert_eq!(c3, Decimal::new(1100, 2));
        assert_eq!(n3[4].1, Decimal::new(1100, 2));

        // Tiny dip 3.00 -> 2.99 -> 3.05
        let s4 = vec![
            (10, Some(Decimal::new(0, 2))),
            (11, Some(Decimal::new(300, 2))),
            (12, Some(Decimal::new(299, 2))),
            (13, Some(Decimal::new(305, 2))),
        ];
        let (_n4, c4) = normalize_segment_energy(&s4, Decimal::ZERO);
        assert_eq!(c4, Decimal::new(305, 2));
    }
}
