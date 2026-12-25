use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use chrono::NaiveDateTime;
use rust_decimal::Decimal;
use rustc_hash::FxHashMap;
use sqlx::{PgPool, Row};
use tracing::{debug, warn};

use crate::error::Result;
use crate::telemetry_gate::{PARKED_HEARTBEAT_SECS, ParkedPositionGate};

pub const MAX_QUEUE_CAPACITY: usize = 2048;
pub const MAX_EMERGENCY_QUEUE_CAPACITY: usize = 8192;
pub const FLUSH_THRESHOLD_ROWS: usize = 15;
pub const FLUSH_MAX_AGE: Duration = Duration::from_secs(5);

/// Live streaming coalescing defaults (fewer WAL fsync commits per drive while preserving 10s max age).
pub const STREAMING_FLUSH_THRESHOLD_ROWS: usize = 32;
pub const STREAMING_FLUSH_MAX_AGE: Duration = Duration::from_secs(10);

/// High-throughput CSV import coalescing defaults (cuts WAL fsync transactions by >30x).
pub const BULK_IMPORT_FLUSH_THRESHOLD_ROWS: usize = 512;
pub const BULK_IMPORT_FLUSH_MAX_AGE: Duration = Duration::from_secs(30);

/// Minimum interval between intermediate `UPDATE public.drives SET end_position_id = ...`
/// touches while a drive is still open (`close_drive` sets exact bounds upon completion).
const DRIVE_BOUND_TOUCH_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
pub struct NewPosition {
    pub date: NaiveDateTime,
    pub latitude: Decimal,
    pub longitude: Decimal,
    pub speed: Option<i16>,
    pub power: Option<i16>,
    pub odometer: Option<f64>,
    pub ideal_battery_range_km: Option<Decimal>,
    pub battery_level: Option<i16>,
    pub outside_temp: Option<Decimal>,
    pub elevation: Option<i16>,
    pub fan_status: Option<i32>,
    pub driver_temp_setting: Option<Decimal>,
    pub passenger_temp_setting: Option<Decimal>,
    pub is_climate_on: Option<bool>,
    pub is_rear_defroster_on: Option<bool>,
    pub is_front_defroster_on: Option<bool>,
    pub car_id: i16,
    pub drive_id: Option<i32>,
    pub inside_temp: Option<Decimal>,
    pub battery_heater: Option<bool>,
    pub battery_heater_on: Option<bool>,
    pub battery_heater_no_power: Option<bool>,
    pub est_battery_range_km: Option<Decimal>,
    pub rated_battery_range_km: Option<Decimal>,
    pub usable_battery_level: Option<i16>,
    pub tpms_pressure_fl: Option<Decimal>,
    pub tpms_pressure_fr: Option<Decimal>,
    pub tpms_pressure_rl: Option<Decimal>,
    pub tpms_pressure_rr: Option<Decimal>,
}

/// Micro-batch write coalescer for `public.positions` with optional stationary
/// deadband filtering and open-drive MVCC dead-tuple throttling.
pub struct PositionBatcher {
    pool: PgPool,
    queue: VecDeque<NewPosition>,
    first_enqueued_at: Option<Instant>,
    flush_threshold_rows: usize,
    flush_max_age: Duration,
    parked_gate: Option<ParkedPositionGate>,
    drive_last_touched: FxHashMap<i32, Instant>,
    tx_count: AtomicU64,
    flushed_rows: AtomicU64,
    fk_downgraded_rows: AtomicU64,
}

fn is_poison_db_error(err: &crate::error::DbError) -> bool {
    let crate::error::DbError::Sqlx(sqlx::Error::Database(db_err)) = err else {
        return false;
    };
    matches!(
        db_err.code().as_deref(),
        Some("23503" | "23514" | "22001" | "22003" | "22007" | "23502" | "23505" | "22P02")
    )
}

fn is_fk_violation(err: &crate::error::DbError) -> bool {
    let crate::error::DbError::Sqlx(sqlx::Error::Database(db_err)) = err else {
        return false;
    };
    db_err.code().as_deref() == Some("23503")
}

impl PositionBatcher {
    pub fn new(pool: PgPool) -> Self {
        Self::with_thresholds(pool, FLUSH_THRESHOLD_ROWS, FLUSH_MAX_AGE, None)
    }

    /// Creates a live-vehicle batcher tuned for minimal SSD/WAL wear:
    /// - 32-row / 10-second `UNNEST` coalescing
    /// - 300-second stationary parked telemetry deadband (`ParkedPositionGate`)
    pub fn new_live_vehicle(pool: PgPool) -> Self {
        Self::with_thresholds(
            pool,
            STREAMING_FLUSH_THRESHOLD_ROWS,
            STREAMING_FLUSH_MAX_AGE,
            Some(PARKED_HEARTBEAT_SECS),
        )
    }

    /// Creates a high-throughput bulk-import batcher (`512` rows / `30s`) to minimize
    /// PostgreSQL WAL `fsync` commits during large CSV imports.
    pub fn new_bulk_import(pool: PgPool) -> Self {
        Self::with_thresholds(
            pool,
            BULK_IMPORT_FLUSH_THRESHOLD_ROWS,
            BULK_IMPORT_FLUSH_MAX_AGE,
            None,
        )
    }

    pub fn with_thresholds(
        pool: PgPool,
        flush_threshold_rows: usize,
        flush_max_age: Duration,
        parked_heartbeat_secs: Option<i64>,
    ) -> Self {
        let cap = flush_threshold_rows.clamp(16, MAX_QUEUE_CAPACITY);
        Self {
            pool,
            queue: VecDeque::with_capacity(cap),
            first_enqueued_at: None,
            flush_threshold_rows: flush_threshold_rows.clamp(1, MAX_QUEUE_CAPACITY),
            flush_max_age,
            parked_gate: parked_heartbeat_secs.map(ParkedPositionGate::new),
            drive_last_touched: FxHashMap::default(),
            tx_count: AtomicU64::new(0),
            flushed_rows: AtomicU64::new(0),
            fk_downgraded_rows: AtomicU64::new(0),
        }
    }

    pub fn pending_len(&self) -> usize {
        self.queue.len()
    }

    pub fn tx_count(&self) -> u64 {
        self.tx_count.load(Ordering::Relaxed)
    }

    pub fn flushed_rows(&self) -> u64 {
        self.flushed_rows.load(Ordering::Relaxed)
    }

    pub fn fk_downgraded_rows(&self) -> u64 {
        self.fk_downgraded_rows.load(Ordering::Relaxed)
    }

    pub fn suppressed_parked_rows(&self) -> u64 {
        self.parked_gate
            .as_ref()
            .map_or(0, ParkedPositionGate::suppressed_count)
    }

    pub fn reset_parked_gate(&mut self, car_id: i16) {
        if let Some(ref mut gate) = self.parked_gate {
            gate.reset_car(car_id);
        }
    }

    pub fn next_flush_deadline(&self) -> Option<Instant> {
        if self.queue.is_empty() {
            return None;
        }
        if self.queue.len() >= self.flush_threshold_rows {
            return Some(Instant::now());
        }
        self.first_enqueued_at.map(|t| t + self.flush_max_age)
    }

    pub fn should_flush(&self, now: Instant) -> bool {
        if self.queue.is_empty() {
            return false;
        }
        if self.queue.len() >= self.flush_threshold_rows {
            return true;
        }
        self.first_enqueued_at
            .is_some_and(|t| now.saturating_duration_since(t) >= self.flush_max_age)
    }

    /// Enqueue a position and flush immediately if threshold or age condition is met.
    /// If stationary deadband filtering is enabled, redundant unchanged parked samples
    /// are suppressed before hitting memory or disk.
    pub async fn enqueue(&mut self, pos: NewPosition) -> Result<usize> {
        if let Some(ref mut gate) = self.parked_gate
            && !gate.should_record(&pos)
        {
            return Ok(0);
        }

        let now = Instant::now();
        let mut cap_flush_err = None;
        if self.queue.len() >= MAX_QUEUE_CAPACITY
            && let Err(e) = self.flush().await
        {
            cap_flush_err = Some(e);
            if self.queue.len() >= MAX_EMERGENCY_QUEUE_CAPACITY {
                self.queue.pop_front();
                warn!(
                    emergency_cap = MAX_EMERGENCY_QUEUE_CAPACITY,
                    "PositionBatcher emergency cap reached during extended DB outage; evicted oldest point"
                );
            }
        }
        if self.queue.is_empty() {
            self.first_enqueued_at = Some(now);
        }
        self.queue.push_back(pos);

        if let Some(e) = cap_flush_err {
            return Err(e);
        }
        if self.should_flush(now) {
            self.flush().await
        } else {
            Ok(0)
        }
    }

    /// Insert a single position immediately and return its generated `id`
    /// (used when a position id is immediately needed as a FK, e.g. `charging_processes.position_id`).
    pub async fn insert_immediate(&mut self, pos: NewPosition) -> Result<i32> {
        if let Some(ref mut gate) = self.parked_gate {
            // Update baseline without ever suppressing an explicit FK-anchored immediate insert
            let _ = gate.should_record(&pos);
        }
        if !self.queue.is_empty() {
            self.flush().await?;
        }
        let ids = self.flush_slice(&[pos]).await?;
        Ok(ids[0])
    }

    /// Flushes all buffered positions in one atomic PostgreSQL `UNNEST` transaction,
    /// isolating poison constraint rows individually so valid GPS points are never lost.
    pub async fn flush(&mut self) -> Result<usize> {
        if self.queue.is_empty() {
            return Ok(0);
        }
        let slice = self.queue.make_contiguous();
        let count = slice.len();
        let flush_res = Self::flush_slice_inner(
            &self.pool,
            &mut self.drive_last_touched,
            &self.tx_count,
            &self.flushed_rows,
            slice,
        )
        .await;
        match flush_res {
            Ok(_) => {
                self.queue.drain(..count);
                if self.queue.is_empty() {
                    self.first_enqueued_at = None;
                }
                Ok(count)
            }
            Err(err) if is_poison_db_error(&err) => {
                warn!(error = %err, rows = count, "position batch hit constraint error; falling back to per-row insert");
                let mut inserted = 0usize;
                for _ in 0..count {
                    let Some(mut item) = self.queue.front().cloned() else {
                        break;
                    };
                    match self.flush_slice(std::slice::from_ref(&item)).await {
                        Ok(ids) => {
                            self.queue.pop_front();
                            inserted += ids.len();
                        }
                        Err(row_err) if is_fk_violation(&row_err) && item.drive_id.is_some() => {
                            self.fk_downgraded_rows.fetch_add(1, Ordering::Relaxed);
                            warn!(
                                error = %row_err,
                                car_id = item.car_id,
                                drive_id = ?item.drive_id,
                                "position hit foreign-key error; retrying once with drive_id=None"
                            );
                            item.drive_id = None;
                            match self.flush_slice(std::slice::from_ref(&item)).await {
                                Ok(ids) => {
                                    self.queue.pop_front();
                                    inserted += ids.len();
                                }
                                Err(retry_err) if is_poison_db_error(&retry_err) => {
                                    warn!(
                                        error = %retry_err,
                                        car_id = item.car_id,
                                        "skipping invalid position row"
                                    );
                                    self.queue.pop_front();
                                }
                                Err(retry_err) => return Err(retry_err),
                            }
                        }
                        Err(row_err) if is_poison_db_error(&row_err) => {
                            warn!(
                                error = %row_err,
                                car_id = item.car_id,
                                drive_id = ?item.drive_id,
                                "skipping invalid position row"
                            );
                            self.queue.pop_front();
                        }
                        Err(row_err) => return Err(row_err),
                    }
                }
                if self.queue.is_empty() {
                    self.first_enqueued_at = None;
                }
                Ok(inserted)
            }
            Err(err) => Err(err),
        }
    }

    async fn flush_slice(&mut self, batch: &[NewPosition]) -> Result<Vec<i32>> {
        Self::flush_slice_inner(
            &self.pool,
            &mut self.drive_last_touched,
            &self.tx_count,
            &self.flushed_rows,
            batch,
        )
        .await
    }

    async fn flush_slice_inner(
        pool: &PgPool,
        drive_last_touched: &mut FxHashMap<i32, Instant>,
        tx_count: &AtomicU64,
        flushed_rows: &AtomicU64,
        batch: &[NewPosition],
    ) -> Result<Vec<i32>> {
        let n = batch.len();
        let mut dates = Vec::with_capacity(n);
        let mut latitudes = Vec::with_capacity(n);
        let mut longitudes = Vec::with_capacity(n);
        let mut speeds = Vec::with_capacity(n);
        let mut powers = Vec::with_capacity(n);
        let mut odometers = Vec::with_capacity(n);
        let mut ideal_ranges = Vec::with_capacity(n);
        let mut battery_levels = Vec::with_capacity(n);
        let mut outside_temps = Vec::with_capacity(n);
        let mut elevations = Vec::with_capacity(n);
        let mut fan_statuses = Vec::with_capacity(n);
        let mut driver_temps = Vec::with_capacity(n);
        let mut passenger_temps = Vec::with_capacity(n);
        let mut climate_ons = Vec::with_capacity(n);
        let mut rear_defrosters = Vec::with_capacity(n);
        let mut front_defrosters = Vec::with_capacity(n);
        let mut car_ids = Vec::with_capacity(n);
        let mut drive_ids = Vec::with_capacity(n);
        let mut inside_temps = Vec::with_capacity(n);
        let mut battery_heaters = Vec::with_capacity(n);
        let mut battery_heater_ons = Vec::with_capacity(n);
        let mut battery_heater_no_powers = Vec::with_capacity(n);
        let mut est_ranges = Vec::with_capacity(n);
        let mut rated_ranges = Vec::with_capacity(n);
        let mut usable_levels = Vec::with_capacity(n);
        let mut tpms_fls = Vec::with_capacity(n);
        let mut tpms_frs = Vec::with_capacity(n);
        let mut tpms_rls = Vec::with_capacity(n);
        let mut tpms_rrs = Vec::with_capacity(n);

        for p in batch {
            dates.push(p.date);
            latitudes.push(p.latitude);
            longitudes.push(p.longitude);
            speeds.push(p.speed);
            powers.push(p.power);
            odometers.push(p.odometer);
            ideal_ranges.push(p.ideal_battery_range_km);
            battery_levels.push(p.battery_level);
            outside_temps.push(p.outside_temp);
            elevations.push(p.elevation);
            fan_statuses.push(p.fan_status);
            driver_temps.push(p.driver_temp_setting);
            passenger_temps.push(p.passenger_temp_setting);
            climate_ons.push(p.is_climate_on);
            rear_defrosters.push(p.is_rear_defroster_on);
            front_defrosters.push(p.is_front_defroster_on);
            car_ids.push(p.car_id);
            drive_ids.push(p.drive_id);
            inside_temps.push(p.inside_temp);
            battery_heaters.push(p.battery_heater);
            battery_heater_ons.push(p.battery_heater_on);
            battery_heater_no_powers.push(p.battery_heater_no_power);
            est_ranges.push(p.est_battery_range_km);
            rated_ranges.push(p.rated_battery_range_km);
            usable_levels.push(p.usable_battery_level);
            tpms_fls.push(p.tpms_pressure_fl);
            tpms_frs.push(p.tpms_pressure_fr);
            tpms_rls.push(p.tpms_pressure_rl);
            tpms_rrs.push(p.tpms_pressure_rr);
        }

        let mut tx = pool.begin().await?;
        let rows = sqlx::query(
            "INSERT INTO public.positions (
                date, latitude, longitude, speed, power, odometer,
                ideal_battery_range_km, battery_level, outside_temp, elevation,
                fan_status, driver_temp_setting, passenger_temp_setting,
                is_climate_on, is_rear_defroster_on, is_front_defroster_on,
                car_id, drive_id, inside_temp,
                battery_heater, battery_heater_on, battery_heater_no_power,
                est_battery_range_km, rated_battery_range_km, usable_battery_level,
                tpms_pressure_fl, tpms_pressure_fr, tpms_pressure_rl, tpms_pressure_rr
            )
            SELECT * FROM UNNEST(
                $1::timestamp[], $2::numeric[], $3::numeric[], $4::int2[], $5::int2[], $6::float8[],
                $7::numeric[], $8::int2[], $9::numeric[], $10::int2[],
                $11::int4[], $12::numeric[], $13::numeric[],
                $14::bool[], $15::bool[], $16::bool[],
                $17::int2[], $18::int4[], $19::numeric[],
                $20::bool[], $21::bool[], $22::bool[],
                $23::numeric[], $24::numeric[], $25::int2[],
                $26::numeric[], $27::numeric[], $28::numeric[], $29::numeric[]
            )
            RETURNING id, drive_id",
        )
        .bind(&dates)
        .bind(&latitudes)
        .bind(&longitudes)
        .bind(&speeds)
        .bind(&powers)
        .bind(&odometers)
        .bind(&ideal_ranges)
        .bind(&battery_levels)
        .bind(&outside_temps)
        .bind(&elevations)
        .bind(&fan_statuses)
        .bind(&driver_temps)
        .bind(&passenger_temps)
        .bind(&climate_ons)
        .bind(&rear_defrosters)
        .bind(&front_defrosters)
        .bind(&car_ids)
        .bind(&drive_ids)
        .bind(&inside_temps)
        .bind(&battery_heaters)
        .bind(&battery_heater_ons)
        .bind(&battery_heater_no_powers)
        .bind(&est_ranges)
        .bind(&rated_ranges)
        .bind(&usable_levels)
        .bind(&tpms_fls)
        .bind(&tpms_frs)
        .bind(&tpms_rls)
        .bind(&tpms_rrs)
        .fetch_all(&mut *tx)
        .await?;

        let mut inserted_ids = Vec::with_capacity(rows.len());
        let mut drive_bounds: HashMap<i32, (i32, i32)> = HashMap::new();

        for row in rows {
            let id: i32 = row.try_get(0)?;
            let d_id: Option<i32> = row.try_get(1)?;
            inserted_ids.push(id);
            if let Some(did) = d_id {
                drive_bounds
                    .entry(did)
                    .and_modify(|(first, last)| {
                        *first = (*first).min(id);
                        *last = (*last).max(id);
                    })
                    .or_insert((id, id));
            }
        }

        // Throttle intermediate `UPDATE public.drives` touches to once per 60s per active drive
        // (`close_drive` writes exact start_position_id & end_position_id atomically on completion).
        // This cuts `public.drives` MVCC dead-tuple + index-rewrite SSD wear by >90%.
        let now = Instant::now();
        if drive_last_touched.len() > 64 {
            drive_last_touched
                .retain(|_, ts| now.saturating_duration_since(*ts) < Duration::from_secs(3600));
        }

        let mut ordered_bounds: Vec<(i32, (i32, i32))> = drive_bounds.into_iter().collect();
        ordered_bounds.sort_unstable_by_key(|(did, _)| *did);
        let mut touched_drives = Vec::new();
        for (did, (first_id, last_id)) in ordered_bounds {
            let should_update = drive_last_touched
                .get(&did)
                .is_none_or(|ts| now.saturating_duration_since(*ts) >= DRIVE_BOUND_TOUCH_INTERVAL);
            if should_update {
                sqlx::query(
                    "UPDATE public.drives
                     SET start_position_id = COALESCE(start_position_id, $2),
                         end_position_id = GREATEST(COALESCE(end_position_id, $3), $3)
                     WHERE id = $1
                       AND end_date IS NULL
                       AND (start_position_id IS NULL OR end_position_id IS DISTINCT FROM GREATEST(COALESCE(end_position_id, $3), $3))",
                )
                .bind(did)
                .bind(first_id)
                .bind(last_id)
                .execute(&mut *tx)
                .await?;
                touched_drives.push(did);
            }
        }

        tx.commit().await?;
        for did in touched_drives {
            drive_last_touched.insert(did, now);
        }
        tx_count.fetch_add(1, Ordering::Relaxed);
        flushed_rows.fetch_add(n as u64, Ordering::Relaxed);
        debug!(rows = n, "flushed positions micro-batch via UNNEST");
        Ok(inserted_ids)
    }
}

impl Drop for PositionBatcher {
    fn drop(&mut self) {
        if !self.queue.is_empty() {
            warn!(
                unflushed = self.queue.len(),
                "PositionBatcher dropped with unflushed positions; call flush() before shutdown"
            );
        }
    }
}
