use chrono::NaiveDateTime;
use rust_decimal::Decimal;
use sqlx::{Acquire, Postgres};

use crate::error::{DbError, Result};
use crate::types::DriveRow;

const AGGREGATE_SQL: &str = include_str!("sql/close_drive_aggregate.sql");
const FIND_GEOFENCE_SQL: &str = include_str!("sql/close_drive_find_geofence.sql");
const UPDATE_SQL: &str = include_str!("sql/close_drive_update.sql");

#[derive(Clone, Debug, PartialEq)]
pub enum CloseDriveOutcome {
    Closed(Box<DriveRow>),
    Deleted,
}

#[derive(sqlx::FromRow)]
struct AggregateRow {
    count: Option<i64>,
    start_position_id: Option<i32>,
    end_position_id: Option<i32>,
    outside_temp_avg: Option<Decimal>,
    inside_temp_avg: Option<Decimal>,
    speed_max: Option<i16>,
    power_max: Option<i16>,
    power_min: Option<i16>,
    start_date: Option<NaiveDateTime>,
    end_date: Option<NaiveDateTime>,
    start_km: Option<f64>,
    end_km: Option<f64>,
    distance: Option<f64>,
    duration_min: Option<i32>,
    start_ideal_range_km: Option<Decimal>,
    end_ideal_range_km: Option<Decimal>,
    start_rated_range_km: Option<Decimal>,
    end_rated_range_km: Option<Decimal>,
    ascent: Option<i64>,
    descent: Option<i64>,
}

/// Closes a drive atomically, aggregating positions into drive summary columns,
/// or deletes the drive when fewer than 2 positions or distance < 0.01 km.
pub async fn close_drive<'c>(
    connection: impl Acquire<'c, Database = Postgres>,
    drive_id: i32,
) -> Result<CloseDriveOutcome> {
    let mut tx = connection.begin().await?;

    let locked: Option<(i32,)> =
        sqlx::query_as("SELECT id FROM public.drives WHERE id = $1 FOR UPDATE")
            .bind(drive_id)
            .fetch_optional(&mut *tx)
            .await?;
    if locked.is_none() {
        return Err(DbError::DriveNotFound(drive_id));
    }

    let aggregate: Option<AggregateRow> = sqlx::query_as(AGGREGATE_SQL)
        .bind(drive_id)
        .fetch_optional(&mut *tx)
        .await?;

    let Some(agg) = aggregate.filter(|a| {
        a.count.is_some_and(|c| c >= 2) && a.distance.is_none_or(|d| d >= 0.01)
    }) else {
        let res = sqlx::query("DELETE FROM public.drives WHERE id = $1")
            .bind(drive_id)
            .execute(&mut *tx)
            .await?;
        if res.rows_affected() == 0 {
            return Err(DbError::DriveNotFound(drive_id));
        }
        tx.commit().await?;
        return Ok(CloseDriveOutcome::Deleted);
    };

    let start_geofence_id = find_geofence(&mut tx, agg.start_position_id).await?;
    let end_geofence_id = find_geofence(&mut tx, agg.end_position_id).await?;

    let drive: DriveRow = sqlx::query_as(UPDATE_SQL)
        .bind(drive_id)
        .bind(agg.start_date)
        .bind(agg.end_date)
        .bind(agg.start_position_id)
        .bind(agg.end_position_id)
        .bind(agg.outside_temp_avg)
        .bind(agg.inside_temp_avg)
        .bind(agg.speed_max)
        .bind(agg.power_max)
        .bind(agg.power_min)
        .bind(agg.start_ideal_range_km)
        .bind(agg.end_ideal_range_km)
        .bind(agg.start_rated_range_km)
        .bind(agg.end_rated_range_km)
        .bind(agg.start_km)
        .bind(agg.end_km)
        .bind(agg.distance)
        .bind(agg.duration_min)
        .bind(agg.ascent)
        .bind(agg.descent)
        .bind(start_geofence_id)
        .bind(end_geofence_id)
        .fetch_one(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(CloseDriveOutcome::Closed(Box::new(drive)))
}

async fn find_geofence(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    position_id: Option<i32>,
) -> Result<Option<i32>> {
    let Some(pid) = position_id else {
        return Ok(None);
    };
    let row: Option<(i32,)> = sqlx::query_as(FIND_GEOFENCE_SQL)
        .bind(pid)
        .fetch_optional(&mut **tx)
        .await?;
    Ok(row.map(|(id,)| id))
}
