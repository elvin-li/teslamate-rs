use std::collections::HashSet;

use chrono::NaiveDateTime;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tm_core::units::haversine_meters;

use crate::close_drive::{CloseDriveOutcome, close_drive};
use crate::error::{DbError, Result};
use crate::queries::{complete_charging_process, recalculate_efficiency};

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
                WHERE end_date IS NULL
                  AND start_date < (NOW() AT TIME ZONE 'UTC' - INTERVAL '6 hours')
            ),
            count(*) FILTER (
                WHERE end_date IS NOT NULL
                  AND (COALESCE(distance, 0) < 0.25 OR COALESCE(duration_min, 0) = 0)
            )
         FROM public.drives
         WHERE ($1::smallint IS NULL OR car_id = $1)",
    )
    .bind(car_id)
    .fetch_one(pool)
    .await?;

    let (orphan_charges_count,): (i64,) = sqlx::query_as(
        "SELECT count(*)
         FROM public.charging_processes
         WHERE ($1::smallint IS NULL OR car_id = $1)
           AND end_date IS NULL
           AND start_date < (NOW() AT TIME ZONE 'UTC' - INTERVAL '24 hours')",
    )
    .bind(car_id)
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
    let health = get_database_health(pool, Some(car_id)).await?;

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
         ORDER BY d.start_date DESC, d.id DESC
         LIMIT 100",
    )
    .bind(car_id)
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
         ORDER BY cp.start_date DESC, cp.id DESC
         LIMIT 100",
    )
    .bind(car_id)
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

    type DriveMergeRow = (i32, i16, Option<i32>, Option<i32>, Option<NaiveDateTime>);
    let mut tx = pool.begin().await?;
    let rows: Vec<DriveMergeRow> = sqlx::query_as(
        "SELECT id, car_id, start_address_id, end_address_id, end_date
         FROM public.drives
         WHERE id = ANY($1)
         ORDER BY start_date ASC, id ASC
         FOR UPDATE",
    )
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;

    if rows.len() != ids.len() {
        return Err(DbError::Config("one or more drives not found".to_owned()));
    }
    if rows.iter().any(|r| r.4.is_none()) {
        return Err(DbError::Config("cannot merge open drive(s)".to_owned()));
    }
    let car_id = rows[0].1;
    if rows.iter().any(|r| r.1 != car_id) {
        return Err(DbError::Config("drives belong to different cars".to_owned()));
    }

    let primary_id = rows[0].0;
    let first_start_addr = rows.iter().find_map(|r| r.2);
    let last_end_addr = rows.iter().rev().find_map(|r| r.3);
    let secondary_ids: Vec<i32> = rows[1..].iter().map(|r| r.0).collect();

    let moved = sqlx::query("UPDATE public.positions SET drive_id = $1 WHERE drive_id = ANY($2)")
        .bind(primary_id)
        .bind(&secondary_ids)
        .execute(&mut *tx)
        .await?
        .rows_affected() as i64;

    sqlx::query("DELETE FROM public.terrain_elevation_queue WHERE drive_id = ANY($1)")
        .bind(&secondary_ids)
        .execute(&mut *tx)
        .await?;

    sqlx::query("DELETE FROM public.drives WHERE id = ANY($1)")
        .bind(&secondary_ids)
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

/// Merges two or more charging sessions for the same car, offsetting subsequent segment
/// `charge_energy_added` curves so total cumulative energy added stays continuous,
/// then recomputing official aggregates via `complete_charging_process` and `recalculate_efficiency`.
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
    let secondary_ids: Vec<i32> = rows[1..].iter().map(|r| r.0).collect();

    let (first_min, first_max): (Option<Decimal>, Option<Decimal>) = sqlx::query_as(
        "SELECT min(charge_energy_added), max(charge_energy_added)
         FROM public.charges
         WHERE charging_process_id = $1",
    )
    .bind(primary_id)
    .fetch_one(&mut *tx)
    .await?;

    let mut cumulative_top = first_max.unwrap_or(Decimal::ZERO);
    let _ = first_min;
    let mut moved_samples = 0i64;

    for &seg_id in &secondary_ids {
        let (seg_min, seg_max): (Option<Decimal>, Option<Decimal>) = sqlx::query_as(
            "SELECT min(charge_energy_added), max(charge_energy_added)
             FROM public.charges
             WHERE charging_process_id = $1",
        )
        .bind(seg_id)
        .fetch_one(&mut *tx)
        .await?;

        let smin = seg_min.unwrap_or(Decimal::ZERO);
        let smax = seg_max.unwrap_or(smin);
        let offset = (cumulative_top - smin).max(Decimal::ZERO);
        let seg_gain = (smax - smin).max(Decimal::ZERO);
        cumulative_top += seg_gain;

        let aff = sqlx::query(
            "UPDATE public.charges
             SET charging_process_id = $1,
                 charge_energy_added = GREATEST(charge_energy_added + $2, 0)
             WHERE charging_process_id = $3",
        )
        .bind(primary_id)
        .bind(offset)
        .bind(seg_id)
        .execute(&mut *tx)
        .await?
        .rows_affected() as i64;
        moved_samples += aff;
    }

    let has_any_cost = rows.iter().any(|r| r.2.is_some());
    if has_any_cost {
        let sum_cost: Decimal = rows
            .iter()
            .filter_map(|r| r.2)
            .fold(Decimal::ZERO, |acc, v| acc + v);
        sqlx::query("UPDATE public.charging_processes SET cost = $2 WHERE id = $1")
            .bind(primary_id)
            .bind(sum_cost)
            .execute(&mut *tx)
            .await?;
    }

    sqlx::query("DELETE FROM public.charging_processes WHERE id = ANY($1)")
        .bind(&secondary_ids)
        .execute(&mut *tx)
        .await?;

    let updated = complete_charging_process(&mut *tx, primary_id).await?;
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
    let ids = dedup_ids(drive_ids);
    let mut closed = 0usize;
    let mut deleted = 0usize;
    for id in ids {
        let mut tx = pool.begin().await?;
        let end_date: Option<Option<NaiveDateTime>> = sqlx::query_scalar(
            "SELECT end_date FROM public.drives WHERE id = $1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(None) = end_date else {
            continue;
        };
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
    Ok((closed, deleted))
}

/// Completes unclosed charging processes that have samples, or removes empty 0-sample shells;
/// returns `(completed, deleted)`.
pub async fn repair_orphan_charges(pool: &PgPool, charge_ids: &[i32]) -> Result<(usize, usize)> {
    let ids = dedup_ids(charge_ids);
    let mut completed = 0usize;
    let mut deleted = 0usize;
    let mut touched_cars = HashSet::new();
    for id in ids {
        let mut tx = pool.begin().await?;
        let info: Option<(i16, Option<NaiveDateTime>, i64)> = sqlx::query_as(
            "SELECT cp.car_id,
                    cp.end_date,
                    (SELECT count(*) FROM public.charges c WHERE c.charging_process_id = cp.id)
             FROM public.charging_processes cp
             WHERE cp.id = $1
             FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((car_id, end_date, sample_count)) = info else {
            continue;
        };
        if end_date.is_some() {
            continue;
        }
        if sample_count > 0 {
            complete_charging_process(&mut *tx, id).await?;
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
    Ok((completed, deleted))
}

/// Reassigns all historical drives, charging processes, positions, states, and updates
/// from `source_car_id` to `target_car_id` (e.g., consolidating duplicate VIN/re-created car rows).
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
