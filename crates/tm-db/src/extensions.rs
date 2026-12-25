use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};

use crate::analytics::{
    BatteryHealthReport, DriveListRow, FrequentPlace, MonthlySplitBucket, get_battery_health_v2,
};
use crate::error::{DbError, Result};
use crate::types::{LengthUnit, PreferredRange};

const VALID_HOME_CARDS: &[&str] = &["kpis", "temp_efficiency", "activity"];

fn default_true() -> bool {
    true
}
fn default_repark_gap_min() -> u32 {
    10
}
fn default_repark_dist_km() -> f64 {
    1.0
}
fn default_drain_pct() -> f64 {
    3.0
}
fn default_tpms_low_bar() -> f64 {
    2.6
}
fn default_home_card_order() -> Vec<String> {
    VALID_HOME_CARDS.iter().map(|s| (*s).to_owned()).collect()
}

/// Persisted feature flags and tuning knobs (`public.tm_feature_prefs`).
/// Every optional capability has an explicit ON/OFF switch; security-sensitive
/// features (`mcp_enabled`, `web_push_enabled`) default to `false`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeaturePrefs {
    #[serde(default = "default_true")]
    pub repark_collapse_enabled: bool,
    #[serde(default = "default_repark_gap_min")]
    pub repark_max_gap_min: u32,
    #[serde(default = "default_repark_dist_km")]
    pub repark_max_distance_km: f64,
    #[serde(default)]
    pub mcp_enabled: bool,
    #[serde(default = "default_true")]
    pub mcp_require_token: bool,
    #[serde(default)]
    pub web_push_enabled: bool,
    #[serde(default = "default_true")]
    pub push_on_drive_end: bool,
    #[serde(default = "default_true")]
    pub push_on_monthly_report: bool,
    #[serde(default)]
    pub push_on_parking_drain: bool,
    #[serde(default = "default_drain_pct")]
    pub push_parking_drain_pct: f64,
    #[serde(default = "default_true")]
    pub weather_enabled: bool,
    #[serde(default = "default_true")]
    pub journeys_enabled: bool,
    #[serde(default = "default_true")]
    pub year_review_enabled: bool,
    #[serde(default = "default_true")]
    pub places_custom_enabled: bool,
    #[serde(default = "default_true")]
    pub device_tokens_enabled: bool,
    #[serde(default = "default_true")]
    pub home_day_timeline_enabled: bool,
    #[serde(default = "default_true")]
    pub home_temp_card_enabled: bool,
    #[serde(default = "default_true")]
    pub home_tpms_alert_enabled: bool,
    #[serde(default = "default_tpms_low_bar")]
    pub home_tpms_low_bar: f64,
    #[serde(default = "default_home_card_order")]
    pub home_card_order: Vec<String>,
    #[serde(default = "default_true")]
    pub share_cards_enabled: bool,
}

impl Default for FeaturePrefs {
    fn default() -> Self {
        Self {
            repark_collapse_enabled: true,
            repark_max_gap_min: default_repark_gap_min(),
            repark_max_distance_km: default_repark_dist_km(),
            mcp_enabled: false,
            mcp_require_token: true,
            web_push_enabled: false,
            push_on_drive_end: true,
            push_on_monthly_report: true,
            push_on_parking_drain: false,
            push_parking_drain_pct: default_drain_pct(),
            weather_enabled: true,
            journeys_enabled: true,
            year_review_enabled: true,
            places_custom_enabled: true,
            device_tokens_enabled: true,
            home_day_timeline_enabled: true,
            home_temp_card_enabled: true,
            home_tpms_alert_enabled: true,
            home_tpms_low_bar: default_tpms_low_bar(),
            home_card_order: default_home_card_order(),
            share_cards_enabled: true,
        }
    }
}

impl FeaturePrefs {
    pub fn sanitize(&mut self) {
        self.repark_max_gap_min = self.repark_max_gap_min.clamp(1, 60);
        if !self.repark_max_distance_km.is_finite() {
            self.repark_max_distance_km = 1.0;
        } else {
            self.repark_max_distance_km =
                (self.repark_max_distance_km.clamp(0.05, 5.0) * 100.0).round() / 100.0;
        }
        if !self.push_parking_drain_pct.is_finite() {
            self.push_parking_drain_pct = 3.0;
        } else {
            self.push_parking_drain_pct =
                (self.push_parking_drain_pct.clamp(1.0, 20.0) * 10.0).round() / 10.0;
        }
        if !self.home_tpms_low_bar.is_finite() {
            self.home_tpms_low_bar = 2.6;
        } else {
            self.home_tpms_low_bar = (self.home_tpms_low_bar.clamp(1.5, 3.5) * 100.0).round() / 100.0;
        }

        let mut clean_order = Vec::with_capacity(VALID_HOME_CARDS.len());
        for id in &self.home_card_order {
            if VALID_HOME_CARDS.contains(&id.as_str()) && !clean_order.contains(id) {
                clean_order.push(id.clone());
            }
        }
        for &req in VALID_HOME_CARDS {
            if !clean_order.iter().any(|s| s == req) {
                clean_order.push(req.to_owned());
            }
        }
        self.home_card_order = clean_order;
    }

    pub fn repark_params(&self) -> Option<(u32, f64)> {
        if self.repark_collapse_enabled {
            Some((self.repark_max_gap_min, self.repark_max_distance_km))
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct FeaturePrefsPatch {
    pub repark_collapse_enabled: Option<bool>,
    pub repark_max_gap_min: Option<u32>,
    pub repark_max_distance_km: Option<f64>,
    pub mcp_enabled: Option<bool>,
    pub mcp_require_token: Option<bool>,
    pub web_push_enabled: Option<bool>,
    pub push_on_drive_end: Option<bool>,
    pub push_on_monthly_report: Option<bool>,
    pub push_on_parking_drain: Option<bool>,
    pub push_parking_drain_pct: Option<f64>,
    pub weather_enabled: Option<bool>,
    pub journeys_enabled: Option<bool>,
    pub year_review_enabled: Option<bool>,
    pub places_custom_enabled: Option<bool>,
    pub device_tokens_enabled: Option<bool>,
    pub home_day_timeline_enabled: Option<bool>,
    pub home_temp_card_enabled: Option<bool>,
    pub home_tpms_alert_enabled: Option<bool>,
    pub home_tpms_low_bar: Option<f64>,
    pub home_card_order: Option<Vec<String>>,
    pub share_cards_enabled: Option<bool>,
}

/// Ensures additive extension tables exist without touching `public.schema_migrations`
/// or altering any upstream TeslaMate table.
pub async fn ensure_extensions_schema(pool: &PgPool) -> Result<()> {
    let mut conn = pool.acquire().await?;
    let _ = sqlx::query("SET client_min_messages = WARNING")
        .execute(&mut *conn)
        .await;
    let pool_exec = &mut *conn;
    sqlx::query("CREATE SCHEMA IF NOT EXISTS private")
        .execute(&mut *pool_exec)
        .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS public.tm_feature_prefs (
            id SMALLINT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
            prefs JSONB NOT NULL DEFAULT '{}'::jsonb,
            updated_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC')
        )",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS public.tm_journeys (
            id SERIAL PRIMARY KEY,
            car_id SMALLINT NOT NULL REFERENCES public.cars(id) ON DELETE CASCADE,
            title TEXT NOT NULL,
            notes TEXT NOT NULL DEFAULT '',
            created_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC'),
            updated_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC')
        )",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS tm_journeys_car_id_idx
         ON public.tm_journeys (car_id)",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS public.tm_journey_drives (
            journey_id INTEGER NOT NULL REFERENCES public.tm_journeys(id) ON DELETE CASCADE,
            drive_id INTEGER NOT NULL REFERENCES public.drives(id) ON DELETE CASCADE,
            PRIMARY KEY (journey_id, drive_id)
        )",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS tm_journey_drives_drive_id_idx
         ON public.tm_journey_drives (drive_id)",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS public.tm_place_overrides (
            loc_key TEXT PRIMARY KEY,
            custom_name TEXT,
            pinned_home BOOLEAN NOT NULL DEFAULT FALSE,
            hidden BOOLEAN NOT NULL DEFAULT FALSE,
            charge_category TEXT NOT NULL DEFAULT 'auto'
                CHECK (charge_category IN ('auto', 'home', 'supercharger', 'other')),
            updated_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC')
        )",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS public.tm_weather_cache (
            grid_lat INTEGER NOT NULL,
            grid_lon INTEGER NOT NULL,
            hour_utc TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL,
            temp_c REAL,
            weather_code SMALLINT,
            precip_mm REAL,
            wind_kmh REAL,
            fetched_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC'),
            PRIMARY KEY (grid_lat, grid_lon, hour_utc)
        )",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS private.tm_device_tokens (
            id SERIAL PRIMARY KEY,
            label TEXT NOT NULL,
            token_prefix TEXT NOT NULL,
            token_hash TEXT NOT NULL UNIQUE,
            scope TEXT NOT NULL DEFAULT 'readonly' CHECK (scope IN ('readonly', 'mcp')),
            created_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC'),
            last_used_at TIMESTAMP(0) WITHOUT TIME ZONE,
            expires_at TIMESTAMP(0) WITHOUT TIME ZONE,
            revoked_at TIMESTAMP(0) WITHOUT TIME ZONE
        )",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS private.tm_pairing_codes (
            id SERIAL PRIMARY KEY,
            code_hash TEXT NOT NULL UNIQUE,
            label TEXT NOT NULL,
            scope TEXT NOT NULL DEFAULT 'readonly' CHECK (scope IN ('readonly', 'mcp')),
            expires_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL,
            redeemed_at TIMESTAMP(0) WITHOUT TIME ZONE,
            created_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC')
        )",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS private.tm_web_push_vapid (
            id SMALLINT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
            pkcs8_der BYTEA NOT NULL,
            public_key_b64 TEXT NOT NULL,
            subject TEXT NOT NULL DEFAULT 'mailto:admin@localhost',
            created_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC')
        )",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS private.tm_web_push_subs (
            id SERIAL PRIMARY KEY,
            endpoint TEXT NOT NULL UNIQUE,
            p256dh TEXT NOT NULL,
            auth TEXT NOT NULL,
            label TEXT NOT NULL DEFAULT '',
            car_id SMALLINT REFERENCES public.cars(id) ON DELETE SET NULL,
            enabled BOOLEAN NOT NULL DEFAULT TRUE,
            created_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC'),
            last_sent_at TIMESTAMP(0) WITHOUT TIME ZONE,
            last_error TEXT
        )",
    )
    .execute(&mut *pool_exec)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS private.tm_web_push_log (
            dedup_key TEXT PRIMARY KEY,
            sent_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC')
        )",
    )
    .execute(&mut *pool_exec)
    .await?;


    // Restore critical targeted B-Tree & covering partial indexes on `public.positions`
    // (upstream BRIN replacement degraded single-drive SRTM checks to 15.28s and parked/TPMS queries).
    // Guarded by `to_regclass(...) IS NULL` so normal restarts perform 0 DDL / WAL writes.
    for (idx_name, ddl) in [
        (
            "public.positions_drive_id_date_btree_idx",
            "CREATE INDEX CONCURRENTLY IF NOT EXISTS positions_drive_id_date_btree_idx ON public.positions (drive_id, date, id) WHERE drive_id IS NOT NULL",
        ),
        (
            "public.positions_missing_elev_drive_idx",
            "CREATE INDEX CONCURRENTLY IF NOT EXISTS positions_missing_elev_drive_idx ON public.positions (drive_id) WHERE drive_id IS NOT NULL AND elevation IS NULL",
        ),
        (
            "public.positions_parked_car_date_idx",
            "CREATE INDEX CONCURRENTLY IF NOT EXISTS positions_parked_car_date_idx ON public.positions (car_id, date) INCLUDE (odometer, ideal_battery_range_km, rated_battery_range_km) WHERE drive_id IS NULL AND ideal_battery_range_km IS NOT NULL",
        ),
        (
            "public.positions_car_date_tpms_idx",
            "CREATE INDEX CONCURRENTLY IF NOT EXISTS positions_car_date_tpms_idx ON public.positions (car_id, date) INCLUDE (tpms_pressure_fl, tpms_pressure_fr, tpms_pressure_rl, tpms_pressure_rr, outside_temp) WHERE ideal_battery_range_km IS NOT NULL AND tpms_pressure_fl IS NOT NULL",
        ),
    ] {
        let exists: Option<String> = sqlx::query_scalar("SELECT to_regclass($1)::text")
            .bind(idx_name)
            .fetch_one(&mut *pool_exec)
            .await
            .unwrap_or(None);
        if exists.is_none()
            && let Err(e) = sqlx::query(ddl).execute(&mut *pool_exec).await
        {
            tracing::warn!(index = idx_name, error = %e, "optional performance index creation failed");
        }
    }

    let _ = sqlx::query("SET client_min_messages = NOTICE")
        .execute(&mut *pool_exec)
        .await;
    Ok(())
}

pub async fn get_feature_prefs(pool: &PgPool) -> Result<FeaturePrefs> {
    let has_table: bool =
        sqlx::query_scalar("SELECT to_regclass('public.tm_feature_prefs') IS NOT NULL")
            .fetch_one(pool)
            .await?;
    if !has_table {
        return Ok(FeaturePrefs::default());
    }
    let row: Option<(serde_json::Value,)> =
        sqlx::query_as("SELECT prefs FROM public.tm_feature_prefs WHERE id = 1")
            .fetch_optional(pool)
            .await?;
    let mut prefs: FeaturePrefs = row
        .and_then(|(v,)| serde_json::from_value(v).ok())
        .unwrap_or_default();
    prefs.sanitize();
    Ok(prefs)
}

pub async fn patch_feature_prefs(
    pool: &PgPool,
    patch: &FeaturePrefsPatch,
) -> Result<FeaturePrefs> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS public.tm_feature_prefs (
            id SMALLINT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
            prefs JSONB NOT NULL DEFAULT '{}'::jsonb,
            updated_at TIMESTAMP(0) WITHOUT TIME ZONE NOT NULL DEFAULT (NOW() AT TIME ZONE 'UTC')
        )",
    )
    .execute(pool)
    .await?;
    let mut tx = pool.begin().await?;
    let existing: Option<serde_json::Value> = sqlx::query_scalar(
        "SELECT prefs FROM public.tm_feature_prefs WHERE id = 1 FOR UPDATE",
    )
    .fetch_optional(&mut *tx)
    .await?;
    let mut cur = match existing {
        Some(v) => {
            let mut p: FeaturePrefs = serde_json::from_value(v).unwrap_or_default();
            p.sanitize();
            p
        }
        None => FeaturePrefs::default(),
    };
    if let Some(v) = patch.repark_collapse_enabled {
        cur.repark_collapse_enabled = v;
    }
    if let Some(v) = patch.repark_max_gap_min {
        cur.repark_max_gap_min = v;
    }
    if let Some(v) = patch.repark_max_distance_km {
        cur.repark_max_distance_km = v;
    }
    if let Some(v) = patch.mcp_enabled {
        cur.mcp_enabled = v;
    }
    if let Some(v) = patch.mcp_require_token {
        cur.mcp_require_token = v;
    }
    if let Some(v) = patch.web_push_enabled {
        cur.web_push_enabled = v;
    }
    if let Some(v) = patch.push_on_drive_end {
        cur.push_on_drive_end = v;
    }
    if let Some(v) = patch.push_on_monthly_report {
        cur.push_on_monthly_report = v;
    }
    if let Some(v) = patch.push_on_parking_drain {
        cur.push_on_parking_drain = v;
    }
    if let Some(v) = patch.push_parking_drain_pct {
        cur.push_parking_drain_pct = v;
    }
    if let Some(v) = patch.weather_enabled {
        cur.weather_enabled = v;
    }
    if let Some(v) = patch.journeys_enabled {
        cur.journeys_enabled = v;
    }
    if let Some(v) = patch.year_review_enabled {
        cur.year_review_enabled = v;
    }
    if let Some(v) = patch.places_custom_enabled {
        cur.places_custom_enabled = v;
    }
    if let Some(v) = patch.device_tokens_enabled {
        cur.device_tokens_enabled = v;
    }
    if let Some(v) = patch.home_day_timeline_enabled {
        cur.home_day_timeline_enabled = v;
    }
    if let Some(v) = patch.home_temp_card_enabled {
        cur.home_temp_card_enabled = v;
    }
    if let Some(v) = patch.home_tpms_alert_enabled {
        cur.home_tpms_alert_enabled = v;
    }
    if let Some(v) = patch.home_tpms_low_bar {
        cur.home_tpms_low_bar = v;
    }
    if let Some(ref v) = patch.home_card_order {
        cur.home_card_order = v.clone();
    }
    if let Some(v) = patch.share_cards_enabled {
        cur.share_cards_enabled = v;
    }
    cur.sanitize();

    let json = serde_json::to_value(&cur).map_err(|e| DbError::Config(e.to_string()))?;
    sqlx::query(
        "INSERT INTO public.tm_feature_prefs (id, prefs, updated_at)
         VALUES (1, $1, NOW() AT TIME ZONE 'UTC')
         ON CONFLICT (id) DO UPDATE
         SET prefs = EXCLUDED.prefs, updated_at = NOW() AT TIME ZONE 'UTC'",
    )
    .bind(json)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(cur)
}

// ---------------------------------------------------------------------------
// Re-park / reposition drive collapsing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct DriveSpan {
    pub id: i32,
    pub start_ms: i64,
    pub end_ms: i64,
    pub distance_km: f64,
}

/// Returns the set of `drive_id`s that should be folded into the previous drive
/// because they started within `max_gap_min` after the previous drive ended and
/// travelled at most `max_distance_km`.
pub fn detect_repark_drive_ids(
    mut spans: Vec<DriveSpan>,
    max_gap_min: u32,
    max_distance_km: f64,
) -> HashSet<i32> {
    let mut folded = HashSet::new();
    if spans.len() < 2 {
        return folded;
    }
    spans.sort_by_key(|s| (s.start_ms, s.id));
    let max_gap_ms = i64::from(max_gap_min) * 60_000;
    let mut prev_end_ms = spans[0].end_ms;
    for s in spans.iter().skip(1) {
        let gap_ms = s.start_ms - prev_end_ms;
        if (0..=max_gap_ms).contains(&gap_ms) && s.distance_km <= max_distance_km {
            folded.insert(s.id);
            if s.end_ms > prev_end_ms {
                prev_end_ms = s.end_ms;
            }
        } else {
            prev_end_ms = s.end_ms;
        }
    }
    folded
}

fn dec_to_f64(d: Option<Decimal>) -> f64 {
    d.and_then(|v| v.to_f64()).unwrap_or(0.0)
}

fn f64_to_dec(v: f64, scale: u32) -> Option<Decimal> {
    if !v.is_finite() {
        return None;
    }
    let mult = 10_f64.powi(scale as i32);
    let rounded = (v * mult).round() / mult;
    Decimal::from_f64(rounded)
}

/// Folds short re-park / reposition drives into the preceding drive row while
/// preserving exact totals for distance, duration, and energy consumed.
pub fn collapse_repark_drive_rows(
    rows: Vec<DriveListRow>,
    max_gap_min: u32,
    max_distance_km: f64,
    length_unit: LengthUnit,
) -> Vec<DriveListRow> {
    if rows.len() < 2 {
        return rows;
    }
    let unit_to_km = match length_unit {
        LengthUnit::Km => 1.0,
        LengthUnit::Mi => 1.609_344,
    };
    let max_gap_ms = i64::from(max_gap_min) * 60_000;

    let mut chronological = rows;
    chronological.sort_by_key(|r| {
        (
            r.start_date_ts.and_then(|v| v.to_i64()).unwrap_or(0),
            r.drive_id.unwrap_or(0),
        )
    });

    let mut out: Vec<DriveListRow> = Vec::with_capacity(chronological.len());
    for row in chronological {
        let should_fold = if let Some(prev) = out.last() {
            let prev_end = prev.end_date_ts.and_then(|v| v.to_i64());
            let cur_start = row.start_date_ts.and_then(|v| v.to_i64());
            let dist_km = dec_to_f64(row.distance) * unit_to_km;
            matches!((prev_end, cur_start), (Some(pe), Some(cs)) if (0..=max_gap_ms).contains(&(cs - pe)) && dist_km <= max_distance_km)
        } else {
            false
        };

        if should_fold {
            if let Some(prev) = out.last_mut() {
                let d_sum = dec_to_f64(prev.distance) + dec_to_f64(row.distance);
                let dur_sum = prev.duration_min.unwrap_or(0).saturating_add(row.duration_min.unwrap_or(0));
                let kwh_sum = match (prev.consumption_kwh, row.consumption_kwh) {
                    (Some(a), Some(b)) => Some(a + b),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                prev.distance = f64_to_dec(d_sum, 2);
                prev.duration_min = Some(dur_sum);
                prev.duration_str = Some(format!(
                    "{:02}:{:02}",
                    dur_sum / 60,
                    dur_sum % 60
                ));
                if row.end_date_ts.is_some() {
                    prev.end_date_ts = row.end_date_ts;
                }
                if row.end_address.is_some() {
                    prev.end_address = row.end_address;
                }
                if row.end_path.is_some() {
                    prev.end_path = row.end_path;
                }
                if row.end_battery_level.is_some() {
                    prev.end_battery_level = row.end_battery_level;
                }
                prev.speed_max = match (prev.speed_max, row.speed_max) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                prev.power_max = match (prev.power_max, row.power_max) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                prev.consumption_kwh = kwh_sum;
                if d_sum > 0.05 {
                    if let Some(kwh) = kwh_sum {
                        prev.consumption_wh_per_distance = Some((kwh / d_sum) * 1000.0);
                    }
                    if dur_sum > 0 {
                        prev.speed_avg = f64_to_dec(d_sum / (dur_sum as f64 / 60.0), 1);
                    }
                }
                prev.collapsed_count = prev.collapsed_count.saturating_add(1);
                if let Some(id) = row.drive_id {
                    prev.collapsed_drive_ids.push(id);
                }
            }
        } else {
            out.push(row);
        }
    }

    out.reverse();
    out
}

pub async fn fetch_repark_drive_ids_in_range(
    pool: &PgPool,
    car_id: i16,
    from: Option<NaiveDateTime>,
    to: Option<NaiveDateTime>,
    max_gap_min: u32,
    max_distance_km: f64,
) -> Result<HashSet<i32>> {
    let rows: Vec<(i32, NaiveDateTime, NaiveDateTime, f64)> = sqlx::query_as(
        "SELECT id, start_date, end_date, COALESCE(distance, 0.0)::float8
         FROM public.drives
         WHERE car_id = $1
           AND end_date IS NOT NULL
           AND ($2::timestamp IS NULL OR start_date >= $2)
           AND ($3::timestamp IS NULL OR start_date < $3)
         ORDER BY start_date ASC, id ASC",
    )
    .bind(car_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;
    let spans = rows
        .into_iter()
        .map(|(id, sd, ed, distance_km)| DriveSpan {
            id,
            start_ms: sd.and_utc().timestamp_millis(),
            end_ms: ed.and_utc().timestamp_millis(),
            distance_km,
        })
        .collect();
    Ok(detect_repark_drive_ids(spans, max_gap_min, max_distance_km))
}

// ---------------------------------------------------------------------------
// Place overrides (pin Home, hide, rename/merge, charge category override)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct PlaceOverride {
    pub loc_key: String,
    pub custom_name: Option<String>,
    pub pinned_home: bool,
    pub hidden: bool,
    pub charge_category: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PlaceOverrideInput {
    pub loc_key: String,
    pub custom_name: Option<String>,
    #[serde(default)]
    pub pinned_home: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default = "default_charge_cat")]
    pub charge_category: String,
}

fn default_charge_cat() -> String {
    "auto".to_owned()
}

pub async fn list_place_overrides(pool: &PgPool) -> Result<Vec<PlaceOverride>> {
    let rows: Vec<PlaceOverride> = sqlx::query_as(
        "SELECT loc_key, custom_name, pinned_home, hidden, charge_category
         FROM public.tm_place_overrides
         ORDER BY loc_key ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn upsert_place_override(
    pool: &PgPool,
    input: &PlaceOverrideInput,
) -> Result<PlaceOverride> {
    let loc_key = input.loc_key.trim();
    if loc_key.is_empty() || loc_key.len() > 128 {
        return Err(DbError::Config("invalid loc_key".to_owned()));
    }
    let cat = match input.charge_category.trim() {
        "home" | "supercharger" | "other" | "auto" => input.charge_category.trim(),
        _ => return Err(DbError::Config("invalid charge_category".to_owned())),
    };
    let custom_name = input
        .custom_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(120).collect::<String>());

    let mut tx = pool.begin().await?;
    if input.pinned_home {
        sqlx::query("UPDATE public.tm_place_overrides SET pinned_home = FALSE WHERE loc_key <> $1")
            .bind(loc_key)
            .execute(&mut *tx)
            .await?;
    }
    let row: PlaceOverride = sqlx::query_as(
        "INSERT INTO public.tm_place_overrides (loc_key, custom_name, pinned_home, hidden, charge_category, updated_at)
         VALUES ($1, $2, $3, $4, $5, NOW() AT TIME ZONE 'UTC')
         ON CONFLICT (loc_key) DO UPDATE
         SET custom_name = EXCLUDED.custom_name,
             pinned_home = EXCLUDED.pinned_home,
             hidden = EXCLUDED.hidden,
             charge_category = EXCLUDED.charge_category,
             updated_at = NOW() AT TIME ZONE 'UTC'
         RETURNING loc_key, custom_name, pinned_home, hidden, charge_category",
    )
    .bind(loc_key)
    .bind(&custom_name)
    .bind(input.pinned_home)
    .bind(input.hidden)
    .bind(cat)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row)
}

pub async fn delete_place_override(pool: &PgPool, loc_key: &str) -> Result<bool> {
    let res = sqlx::query("DELETE FROM public.tm_place_overrides WHERE loc_key = $1")
        .bind(loc_key.trim())
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

// ---------------------------------------------------------------------------
// Journeys (multi-leg trip grouping + suggestions)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JourneyLeg {
    pub drive_id: i32,
    pub start_date: NaiveDateTime,
    pub end_date: Option<NaiveDateTime>,
    pub duration_min: i64,
    pub distance: f64,
    pub consumption_kwh: f64,
    pub start_address: Option<String>,
    pub end_address: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JourneySummary {
    pub id: i32,
    pub car_id: i16,
    pub title: String,
    pub notes: String,
    pub drive_count: usize,
    pub drive_ids: Vec<i32>,
    pub start_date: Option<NaiveDateTime>,
    pub end_date: Option<NaiveDateTime>,
    pub start_date_ts_ms: Option<i64>,
    pub start_address: Option<String>,
    pub end_address: Option<String>,
    pub start_lat: Option<f64>,
    pub start_lon: Option<f64>,
    pub distance: f64,
    pub duration_min: i64,
    pub consumption_kwh: f64,
    pub efficiency_wh_per_dist: f64,
    pub charge_count: i64,
    pub charge_energy_kwh: f64,
    pub legs: Vec<JourneyLeg>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JourneySuggestion {
    pub suggested_title: String,
    pub drive_ids: Vec<i32>,
    pub start_date: NaiveDateTime,
    pub end_date: NaiveDateTime,
    pub distance_km: f64,
    pub duration_min: i64,
    pub start_address: Option<String>,
    pub end_address: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JourneyRoute {
    pub journey_id: i32,
    pub segments: Vec<Vec<[f64; 2]>>,
    pub stops: Vec<[f64; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct JourneyPatch {
    pub title: Option<String>,
    pub notes: Option<String>,
    pub drive_ids: Option<Vec<i32>>,
}

pub async fn list_journeys(
    pool: &PgPool,
    car_id: i16,
    length_unit: LengthUnit,
    preferred_range: PreferredRange,
) -> Result<Vec<JourneySummary>> {
    let headers: Vec<(i32, i16, String, String)> = sqlx::query_as(
        "SELECT id, car_id, title, notes
         FROM public.tm_journeys
         WHERE car_id = $1
         ORDER BY created_at DESC, id DESC",
    )
    .bind(car_id)
    .fetch_all(pool)
    .await?;
    if headers.is_empty() {
        return Ok(Vec::new());
    }

    let range_expr = match preferred_range {
        PreferredRange::Ideal => "d.start_ideal_range_km - d.end_ideal_range_km",
        PreferredRange::Rated => "d.start_rated_range_km - d.end_rated_range_km",
    };
    let leg_sql = format!(
        "SELECT
            jd.journey_id,
            d.id AS drive_id,
            d.start_date,
            d.end_date,
            COALESCE(d.duration_min, 0)::bigint AS duration_min,
            COALESCE(public.convert_km(d.distance::numeric, $2::unit_of_length::text)::float8, 0.0) AS distance,
            COALESCE(GREATEST(({range_expr})::float8 * COALESCE(c.efficiency, 0.15), 0.0), 0.0) AS consumption_kwh,
            COALESCE(sg.name, NULLIF(CONCAT_WS(', ', COALESCE(NULLIF(sa.name, ''), NULLIF(CONCAT_WS(' ', sa.road, sa.house_number), '')), COALESCE(sa.city, sa.neighbourhood)), '')) AS start_address,
            COALESCE(eg.name, NULLIF(CONCAT_WS(', ', COALESCE(NULLIF(ea.name, ''), NULLIF(CONCAT_WS(' ', ea.road, ea.house_number), '')), COALESCE(ea.city, ea.neighbourhood)), '')) AS end_address,
            sp.latitude::float8 AS start_lat,
            sp.longitude::float8 AS start_lon
         FROM public.tm_journey_drives jd
         JOIN public.tm_journeys j ON j.id = jd.journey_id
         JOIN public.drives d ON d.id = jd.drive_id
         JOIN public.cars c ON c.id = d.car_id
         LEFT JOIN public.addresses sa ON sa.id = d.start_address_id
         LEFT JOIN public.addresses ea ON ea.id = d.end_address_id
         LEFT JOIN public.geofences sg ON sg.id = d.start_geofence_id
         LEFT JOIN public.geofences eg ON eg.id = d.end_geofence_id
         LEFT JOIN public.positions sp ON sp.id = d.start_position_id
         WHERE j.car_id = $1
         ORDER BY jd.journey_id ASC, d.start_date ASC, d.id ASC"
    );

    let leg_rows = sqlx::query(&leg_sql)
        .bind(car_id)
        .bind(length_unit)
        .fetch_all(pool)
        .await?;

    type JourneyLegWithCoords = (JourneyLeg, Option<f64>, Option<f64>);
    let mut legs_by_j: HashMap<i32, Vec<JourneyLegWithCoords>> = HashMap::new();
    for r in leg_rows {
        let jid: i32 = r.try_get("journey_id")?;
        let leg = JourneyLeg {
            drive_id: r.try_get("drive_id")?,
            start_date: r.try_get("start_date")?,
            end_date: r.try_get("end_date")?,
            duration_min: r.try_get("duration_min")?,
            distance: round2(r.try_get("distance")?),
            consumption_kwh: round2(r.try_get("consumption_kwh")?),
            start_address: r.try_get("start_address")?,
            end_address: r.try_get("end_address")?,
        };
        let lat: Option<f64> = r.try_get("start_lat")?;
        let lon: Option<f64> = r.try_get("start_lon")?;
        legs_by_j.entry(jid).or_default().push((leg, lat, lon));
    }

    let mut out = Vec::with_capacity(headers.len());
    for (jid, cid, title, notes) in headers {
        let entries = legs_by_j.remove(&jid).unwrap_or_default();
        let start_date = entries.first().map(|(l, _, _)| l.start_date);
        let end_date = entries
            .last()
            .and_then(|(l, _, _)| l.end_date.or(Some(l.start_date)));
        let start_lat = entries.first().and_then(|(_, lat, _)| *lat);
        let start_lon = entries.first().and_then(|(_, _, lon)| *lon);
        let start_address = entries.first().and_then(|(l, _, _)| l.start_address.clone());
        let end_address = entries.last().and_then(|(l, _, _)| l.end_address.clone());

        let mut distance = 0.0;
        let mut duration_min = 0i64;
        let mut consumption_kwh = 0.0;
        let mut drive_ids = Vec::with_capacity(entries.len());
        let mut legs = Vec::with_capacity(entries.len());
        for (l, _, _) in entries {
            distance += l.distance;
            duration_min += l.duration_min;
            consumption_kwh += l.consumption_kwh;
            drive_ids.push(l.drive_id);
            legs.push(l);
        }

        let (charge_count, charge_energy_kwh) = match (start_date, end_date) {
            (Some(s), Some(e)) => sqlx::query_as::<_, (i64, f64)>(
                "SELECT count(*)::bigint, COALESCE(sum(charge_energy_added), 0.0)::float8
                 FROM public.charging_processes
                 WHERE car_id = $1 AND start_date >= $2 AND start_date <= $3",
            )
            .bind(cid)
            .bind(s)
            .bind(e)
            .fetch_one(pool)
            .await
            .unwrap_or((0, 0.0)),
            _ => (0, 0.0),
        };

        let efficiency_wh_per_dist = if distance > 0.1 {
            round1((consumption_kwh / distance) * 1000.0)
        } else {
            0.0
        };

        out.push(JourneySummary {
            id: jid,
            car_id: cid,
            title,
            notes,
            drive_count: legs.len(),
            drive_ids,
            start_date,
            end_date,
            start_date_ts_ms: start_date.map(|d| d.and_utc().timestamp_millis()),
            start_address,
            end_address,
            start_lat,
            start_lon,
            distance: round2(distance),
            duration_min,
            consumption_kwh: round2(consumption_kwh),
            efficiency_wh_per_dist,
            charge_count,
            charge_energy_kwh: round2(charge_energy_kwh),
            legs,
        });
    }
    Ok(out)
}

pub async fn suggest_journeys(
    pool: &PgPool,
    car_id: i16,
    max_gap_hours: u32,
    min_total_km: f64,
) -> Result<Vec<JourneySuggestion>> {
    let gap_hrs = max_gap_hours.clamp(1, 48);
    let min_km = if min_total_km.is_finite() {
        min_total_km.clamp(1.0, 1000.0)
    } else {
        20.0
    };
    let since = Utc::now().naive_utc() - Duration::days(365);

    #[derive(sqlx::FromRow)]
    struct CandDrive {
        id: i32,
        start_date: NaiveDateTime,
        end_date: NaiveDateTime,
        duration_min: i64,
        distance_km: f64,
        start_addr: Option<String>,
        end_addr: Option<String>,
    }

    let rows: Vec<CandDrive> = sqlx::query_as(
        "SELECT
            d.id,
            d.start_date,
            d.end_date,
            COALESCE(d.duration_min, 0)::bigint AS duration_min,
            COALESCE(d.distance, 0.0)::float8 AS distance_km,
            COALESCE(sg.name, NULLIF(sa.city, ''), NULLIF(sa.road, '')) AS start_addr,
            COALESCE(eg.name, NULLIF(ea.city, ''), NULLIF(ea.road, '')) AS end_addr
         FROM public.drives d
         LEFT JOIN public.addresses sa ON sa.id = d.start_address_id
         LEFT JOIN public.addresses ea ON ea.id = d.end_address_id
         LEFT JOIN public.geofences sg ON sg.id = d.start_geofence_id
         LEFT JOIN public.geofences eg ON eg.id = d.end_geofence_id
         WHERE d.car_id = $1
           AND d.end_date IS NOT NULL
           AND d.start_date >= $2
           AND NOT EXISTS (
               SELECT 1 FROM public.tm_journey_drives jd WHERE jd.drive_id = d.id
           )
         ORDER BY d.start_date ASC, d.id ASC",
    )
    .bind(car_id)
    .bind(since)
    .fetch_all(pool)
    .await?;

    let max_gap_secs = i64::from(gap_hrs) * 3600;
    let mut groups: Vec<Vec<CandDrive>> = Vec::new();
    for d in rows {
        let attach = groups
            .last()
            .and_then(|g| g.last())
            .is_some_and(|prev| {
                let gap = (d.start_date - prev.end_date).num_seconds();
                (0..=max_gap_secs).contains(&gap)
            });
        if attach {
            if let Some(g) = groups.last_mut() {
                g.push(d);
            }
        } else {
            groups.push(vec![d]);
        }
    }

    let mut suggestions = Vec::new();
    for g in groups.into_iter().rev() {
        if g.len() < 2 {
            continue;
        }
        let dist: f64 = g.iter().map(|d| d.distance_km).sum();
        if dist < min_km {
            continue;
        }
        let dur: i64 = g.iter().map(|d| d.duration_min).sum();
        let first = g.first().unwrap();
        let last = g.last().unwrap();
        let date_label = first.start_date.format("%Y-%m-%d").to_string();
        let dest = last
            .end_addr
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("Trip");
        suggestions.push(JourneySuggestion {
            suggested_title: format!("{date_label} · {dest}"),
            drive_ids: g.iter().map(|d| d.id).collect(),
            start_date: first.start_date,
            end_date: last.end_date,
            distance_km: round2(dist),
            duration_min: dur,
            start_address: first.start_addr.clone(),
            end_address: last.end_addr.clone(),
        });
        if suggestions.len() >= 20 {
            break;
        }
    }

    Ok(suggestions)
}

pub async fn create_journey(
    pool: &PgPool,
    car_id: i16,
    title: &str,
    notes: &str,
    drive_ids: &[i32],
) -> Result<i32> {
    let clean_title = title.trim();
    if clean_title.is_empty() || clean_title.len() > 160 {
        return Err(DbError::Config("journey title must be 1..=160 chars".to_owned()));
    }
    let mut unique_ids: Vec<i32> = Vec::new();
    for &id in drive_ids {
        if id > 0 && !unique_ids.contains(&id) {
            unique_ids.push(id);
        }
    }
    if unique_ids.is_empty() || unique_ids.len() > 200 {
        return Err(DbError::Config("journey requires 1..=200 drives".to_owned()));
    }

    let (valid_count,): (i64,) = sqlx::query_as(
        "SELECT count(*)::bigint FROM public.drives WHERE car_id = $1 AND id = ANY($2)",
    )
    .bind(car_id)
    .bind(&unique_ids)
    .fetch_one(pool)
    .await?;
    if valid_count as usize != unique_ids.len() {
        return Err(DbError::Config("some drives do not belong to this car".to_owned()));
    }

    let mut tx = pool.begin().await?;
    let (jid,): (i32,) = sqlx::query_as(
        "INSERT INTO public.tm_journeys (car_id, title, notes, created_at, updated_at)
         VALUES ($1, $2, $3, NOW() AT TIME ZONE 'UTC', NOW() AT TIME ZONE 'UTC')
         RETURNING id",
    )
    .bind(car_id)
    .bind(clean_title)
    .bind(notes.trim().chars().take(1000).collect::<String>())
    .fetch_one(&mut *tx)
    .await?;

    for did in unique_ids {
        sqlx::query(
            "INSERT INTO public.tm_journey_drives (journey_id, drive_id)
             VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(jid)
        .bind(did)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(jid)
}

pub async fn update_journey(
    pool: &PgPool,
    journey_id: i32,
    patch: &JourneyPatch,
) -> Result<bool> {
    let existing: Option<(i16, String, String)> =
        sqlx::query_as("SELECT car_id, title, notes FROM public.tm_journeys WHERE id = $1")
            .bind(journey_id)
            .fetch_optional(pool)
            .await?;
    let Some((car_id, old_title, old_notes)) = existing else {
        return Ok(false);
    };
    let new_title = patch
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(160).collect::<String>())
        .unwrap_or(old_title);
    let new_notes = patch
        .notes
        .as_deref()
        .map(|s| s.trim().chars().take(1000).collect::<String>())
        .unwrap_or(old_notes);

    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE public.tm_journeys
         SET title = $2, notes = $3, updated_at = NOW() AT TIME ZONE 'UTC'
         WHERE id = $1",
    )
    .bind(journey_id)
    .bind(&new_title)
    .bind(&new_notes)
    .execute(&mut *tx)
    .await?;

    if let Some(ref dids) = patch.drive_ids {
        let mut unique_ids: Vec<i32> = Vec::new();
        for &id in dids {
            if id > 0 && !unique_ids.contains(&id) {
                unique_ids.push(id);
            }
        }
        if unique_ids.is_empty() || unique_ids.len() > 200 {
            return Err(DbError::Config("journey requires 1..=200 drives".to_owned()));
        }
        let (valid_count,): (i64,) = sqlx::query_as(
            "SELECT count(*)::bigint FROM public.drives WHERE car_id = $1 AND id = ANY($2)",
        )
        .bind(car_id)
        .bind(&unique_ids)
        .fetch_one(&mut *tx)
        .await?;
        if valid_count as usize != unique_ids.len() {
            return Err(DbError::Config("some drives do not belong to this car".to_owned()));
        }
        sqlx::query("DELETE FROM public.tm_journey_drives WHERE journey_id = $1")
            .bind(journey_id)
            .execute(&mut *tx)
            .await?;
        for did in unique_ids {
            sqlx::query(
                "INSERT INTO public.tm_journey_drives (journey_id, drive_id)
                 VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(journey_id)
            .bind(did)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(true)
}

pub async fn delete_journey(pool: &PgPool, journey_id: i32) -> Result<bool> {
    let res = sqlx::query("DELETE FROM public.tm_journeys WHERE id = $1")
        .bind(journey_id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn get_journey_route(pool: &PgPool, journey_id: i32) -> Result<JourneyRoute> {
    let rows: Vec<(i32, f64, f64)> = sqlx::query_as(
        "WITH raw_pts AS (
             SELECT
                 d.id AS drive_id,
                 d.start_date AS drive_start,
                 p.latitude::float8 AS lat,
                 p.longitude::float8 AS lon,
                 row_number() OVER (PARTITION BY d.id ORDER BY p.date ASC, p.id ASC) AS rn,
                 count(*) OVER (PARTITION BY d.id) AS total_pts
             FROM public.tm_journey_drives jd
             JOIN public.drives d ON d.id = jd.drive_id
             JOIN public.positions p
               ON p.drive_id = d.id
              AND p.car_id = d.car_id
              AND p.date >= d.start_date - INTERVAL '1 day'
              AND (d.end_date IS NULL OR p.date <= d.end_date + INTERVAL '1 hour')
             WHERE jd.journey_id = $1
               AND p.latitude IS NOT NULL
               AND p.longitude IS NOT NULL
         )
         SELECT drive_id, lat, lon
         FROM raw_pts
         WHERE rn = 1
            OR rn = total_pts
            OR ((rn - 1) % GREATEST(1, total_pts / 250)) = 0
         ORDER BY drive_start ASC, drive_id ASC, rn ASC",
    )
    .bind(journey_id)
    .fetch_all(pool)
    .await?;

    let mut segments: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut stops = Vec::new();
    let mut cur_did: Option<i32> = None;
    for (did, lat, lon) in rows {
        if cur_did != Some(did) {
            cur_did = Some(did);
            segments.push(Vec::new());
        }
        if let Some(seg) = segments.last_mut() {
            seg.push([lat, lon]);
        }
    }
    for seg in &segments {
        if let (Some(&first_pt), Some(&last_pt)) = (seg.first(), seg.last()) {
            if stops.is_empty() {
                stops.push(first_pt);
            }
            stops.push(last_pt);
        }
    }

    Ok(JourneyRoute {
        journey_id,
        segments,
        stops,
    })
}

// ---------------------------------------------------------------------------
// Year in Review
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct YearOverview {
    pub distance_km: f64,
    pub drive_count: i64,
    pub drive_duration_min: i64,
    pub energy_used_kwh: f64,
    pub efficiency_wh_km: f64,
    pub active_days: i64,
    pub longest_streak_days: i64,
    pub charge_count: i64,
    pub energy_added_kwh: f64,
    pub total_cost: f64,
    pub cost_per_kwh: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct YearMonthBucket {
    pub month: String,
    pub distance_km: f64,
    pub energy_used_kwh: f64,
    pub energy_added_kwh: f64,
    pub cost: f64,
    pub efficiency_wh_km: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct YearRecords {
    pub longest_drive_id: Option<i32>,
    pub longest_drive_km: Option<f64>,
    pub busiest_month: Option<String>,
    pub busiest_month_km: Option<f64>,
    pub busiest_day: Option<String>,
    pub busiest_day_km: Option<f64>,
    pub top_speed_kmh: Option<f64>,
    pub fastest_charge_kw: Option<i16>,
    pub coldest_temp_c: Option<f64>,
    pub hottest_temp_c: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct YearBatterySnapshot {
    pub start_kwh: Option<f64>,
    pub end_kwh: Option<f64>,
    pub health_pct: Option<f64>,
    pub loss_pct_per_year: Option<f64>,
    pub loss_pct_per_10k_km: Option<f64>,
    pub projected_100k_km_pct: Option<f64>,
    pub projected_200k_km_pct: Option<f64>,
    pub projected_80pct_km: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct YearReviewReport {
    pub year: i32,
    pub available_years: Vec<i32>,
    pub overview: YearOverview,
    pub charge_split: Vec<MonthlySplitBucket>,
    pub monthly: Vec<YearMonthBucket>,
    pub records: YearRecords,
    pub top_places: Vec<FrequentPlace>,
    pub battery_snapshot: YearBatterySnapshot,
}

pub async fn get_year_review(
    pool: &PgPool,
    car_id: i16,
    requested_year: Option<i32>,
    tz_offset_mins: i32,
    repark: Option<(u32, f64)>,
    apply_place_overrides: bool,
) -> Result<YearReviewReport> {
    let yr_rows: Vec<(Option<f64>,)> = sqlx::query_as(
        "SELECT DISTINCT EXTRACT(YEAR FROM start_date + make_interval(mins => $2))::float8 AS yr
         FROM public.drives
         WHERE car_id = $1
         UNION
         SELECT DISTINCT EXTRACT(YEAR FROM start_date + make_interval(mins => $2))::float8 AS yr
         FROM public.charging_processes
         WHERE car_id = $1
         ORDER BY yr DESC",
    )
    .bind(car_id)
    .bind(tz_offset_mins)
    .fetch_all(pool)
    .await?;

    let mut available_years: Vec<i32> = yr_rows
        .into_iter()
        .filter_map(|(y,)| y.map(|v| v as i32))
        .collect();
    available_years.sort_unstable_by(|a, b| b.cmp(a));
    available_years.dedup();
    let now_local = (Utc::now().naive_utc() + Duration::minutes(i64::from(tz_offset_mins)))
        .year()
        .clamp(2010, 2100);
    let year = requested_year
        .filter(|y| (2010..=2100).contains(y))
        .unwrap_or_else(|| {
            available_years
                .first()
                .copied()
                .filter(|y| (2010..=2100).contains(y))
                .unwrap_or(now_local)
        });
    if !available_years.contains(&year) {
        available_years.push(year);
        available_years.sort_unstable_by(|a, b| b.cmp(a));
    }

    let offset = Duration::minutes(i64::from(tz_offset_mins));
    let utc_start = NaiveDate::from_ymd_opt(year, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        - offset;
    let utc_end = NaiveDate::from_ymd_opt(year + 1, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        - offset;

    let pref: Option<(PreferredRange,)> =
        sqlx::query_as("SELECT preferred_range FROM public.settings ORDER BY id ASC LIMIT 1")
            .fetch_optional(pool)
            .await?;
    let range_diff_sql = match pref.map(|(p,)| p).unwrap_or(PreferredRange::Ideal) {
        PreferredRange::Ideal => "d.start_ideal_range_km - d.end_ideal_range_km",
        PreferredRange::Rated => "d.start_rated_range_km - d.end_rated_range_km",
    };

    let drive_agg_sql = format!(
        "SELECT
            count(*)::bigint,
            COALESCE(sum(d.distance), 0.0)::float8,
            COALESCE(sum(d.duration_min), 0)::bigint,
            COALESCE(sum(
                CASE WHEN ({range_diff_sql}) > 0
                     THEN ({range_diff_sql})::float8 * COALESCE(c.efficiency, 0.15)
                     ELSE 0.0 END
            ), 0.0)::float8,
            max(d.speed_max)::float8,
            min(d.outside_temp_avg)::float8,
            max(d.outside_temp_avg)::float8
         FROM public.drives d
         JOIN public.cars c ON c.id = d.car_id
         WHERE d.car_id = $1 AND d.start_date >= $2 AND d.start_date < $3"
    );
    let (
        raw_drive_count,
        distance_km,
        drive_duration_min,
        energy_used_kwh,
        top_speed_kmh,
        coldest_temp_c,
        hottest_temp_c,
    ): (
        i64,
        f64,
        i64,
        f64,
        Option<f64>,
        Option<f64>,
        Option<f64>,
    ) = sqlx::query_as(&drive_agg_sql)
        .bind(car_id)
        .bind(utc_start)
        .bind(utc_end)
        .fetch_one(pool)
        .await?;

    let drive_count = if let Some((gap_min, max_km)) = repark {
        let folded = fetch_repark_drive_ids_in_range(
            pool,
            car_id,
            Some(utc_start),
            Some(utc_end),
            gap_min,
            max_km,
        )
        .await?;
        (raw_drive_count - folded.len() as i64).max(0)
    } else {
        raw_drive_count
    };

    let (charge_count, energy_added_kwh, total_cost): (i64, f64, f64) = sqlx::query_as(
        "SELECT
            count(*)::bigint,
            COALESCE(sum(charge_energy_added), 0.0)::float8,
            COALESCE(sum(cost), 0.0)::float8
         FROM public.charging_processes
         WHERE car_id = $1 AND start_date >= $2 AND start_date < $3",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .fetch_one(pool)
    .await?;

    let day_rows: Vec<(String, f64)> = sqlx::query_as(
        "SELECT
            to_char(start_date + make_interval(mins => $4), 'YYYY-MM-DD') AS day,
            COALESCE(sum(distance), 0.0)::float8 AS dist
         FROM public.drives
         WHERE car_id = $1 AND start_date >= $2 AND start_date < $3
         GROUP BY 1
         ORDER BY 1 ASC",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .bind(tz_offset_mins)
    .fetch_all(pool)
    .await?;

    let active_days = day_rows.len() as i64;
    let mut longest_streak = 0i64;
    let mut cur_streak = 0i64;
    let mut prev_day: Option<NaiveDate> = None;
    let mut busiest_day: Option<String> = None;
    let mut busiest_day_km: Option<f64> = None;
    for (day_str, dist) in &day_rows {
        if let Ok(nd) = NaiveDate::parse_from_str(day_str, "%Y-%m-%d") {
            if prev_day.is_some_and(|p| (nd - p).num_days() == 1) {
                cur_streak += 1;
            } else {
                cur_streak = 1;
            }
            if cur_streak > longest_streak {
                longest_streak = cur_streak;
            }
            prev_day = Some(nd);
        }
        if busiest_day_km.is_none_or(|b| *dist > b) {
            busiest_day = Some(day_str.clone());
            busiest_day_km = Some(round1(*dist));
        }
    }

    let monthly_drives_sql = format!(
        "SELECT
            to_char(d.start_date + make_interval(mins => $4), 'YYYY-MM') AS ym,
            COALESCE(sum(d.distance), 0.0)::float8 AS dist,
            COALESCE(sum(
                CASE WHEN ({range_diff_sql}) > 0
                     THEN ({range_diff_sql})::float8 * COALESCE(c.efficiency, 0.15)
                     ELSE 0.0 END
            ), 0.0)::float8 AS kwh
         FROM public.drives d
         JOIN public.cars c ON c.id = d.car_id
         WHERE d.car_id = $1 AND d.start_date >= $2 AND d.start_date < $3
         GROUP BY 1"
    );
    let m_drives: Vec<(String, f64, f64)> = sqlx::query_as(&monthly_drives_sql)
        .bind(car_id)
        .bind(utc_start)
        .bind(utc_end)
        .bind(tz_offset_mins)
        .fetch_all(pool)
        .await?;
    let m_charges: Vec<(String, f64, f64)> = sqlx::query_as(
        "SELECT
            to_char(start_date + make_interval(mins => $4), 'YYYY-MM') AS ym,
            COALESCE(sum(charge_energy_added), 0.0)::float8,
            COALESCE(sum(cost), 0.0)::float8
         FROM public.charging_processes
         WHERE car_id = $1 AND start_date >= $2 AND start_date < $3
         GROUP BY 1",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .bind(tz_offset_mins)
    .fetch_all(pool)
    .await?;

    let mut m_map: BTreeMap<String, (f64, f64, f64, f64)> = BTreeMap::new();
    for m in 1..=12u32 {
        m_map.insert(format!("{year:04}-{m:02}"), (0.0, 0.0, 0.0, 0.0));
    }
    for (ym, d, kwh) in m_drives {
        if let Some(e) = m_map.get_mut(&ym) {
            e.0 += d;
            e.1 += kwh;
        }
    }
    for (ym, added, cost) in m_charges {
        if let Some(e) = m_map.get_mut(&ym) {
            e.2 += added;
            e.3 += cost;
        }
    }
    let mut busiest_month: Option<String> = None;
    let mut busiest_month_km: Option<f64> = None;
    let monthly: Vec<YearMonthBucket> = m_map
        .into_iter()
        .map(|(month, (dist, used, added, cost))| {
            if dist > 0.0 && busiest_month_km.is_none_or(|b| dist > b) {
                busiest_month = Some(month.clone());
                busiest_month_km = Some(round1(dist));
            }
            YearMonthBucket {
                month,
                distance_km: round1(dist),
                energy_used_kwh: round2(used),
                energy_added_kwh: round2(added),
                cost: round2(cost),
                efficiency_wh_km: if dist > 0.1 {
                    round1((used / dist) * 1000.0)
                } else {
                    0.0
                },
            }
        })
        .collect();

    let has_place_overrides = if apply_place_overrides {
        sqlx::query_scalar::<_, bool>("SELECT to_regclass('public.tm_place_overrides') IS NOT NULL")
            .fetch_one(pool)
            .await
            .unwrap_or(false)
    } else {
        false
    };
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
         WHERE cp.car_id = $1 AND cp.start_date >= $2 AND cp.start_date < $3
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
         WHERE cp.car_id = $1 AND cp.start_date >= $2 AND cp.start_date < $3
         GROUP BY 1"
    };
    let charge_split: Vec<MonthlySplitBucket> = sqlx::query_as(split_sql)
        .bind(car_id)
        .bind(utc_start)
        .bind(utc_end)
        .fetch_all(pool)
        .await?;

    let longest_drive: Option<(i32, f64)> = sqlx::query_as(
        "SELECT id, COALESCE(distance, 0.0)::float8
         FROM public.drives
         WHERE car_id = $1 AND start_date >= $2 AND start_date < $3 AND distance IS NOT NULL
         ORDER BY distance DESC LIMIT 1",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .fetch_optional(pool)
    .await?;

    let fastest_charge: Option<(Option<i16>,)> = sqlx::query_as(
        "SELECT max(c.charger_power)
         FROM public.charges c
         JOIN public.charging_processes cp ON cp.id = c.charging_process_id
         WHERE cp.car_id = $1 AND cp.start_date >= $2 AND cp.start_date < $3",
    )
    .bind(car_id)
    .bind(utc_start)
    .bind(utc_end)
    .fetch_optional(pool)
    .await?;

    let top_places = crate::analytics::get_frequent_places_ext(
        pool,
        car_id,
        Some(utc_start),
        Some(utc_end),
        5,
        repark,
        apply_place_overrides,
        false,
    )
    .await?;

    let bat: BatteryHealthReport = get_battery_health_v2(pool, car_id).await?;
    let yr_pts: Vec<f64> = bat
        .points
        .iter()
        .filter(|p| {
            DateTime::from_timestamp_millis(p.ts_ms)
                .is_some_and(|dt| (dt.naive_utc() + offset).year() == year)
        })
        .map(|p| p.usable_kwh)
        .collect();
    let start_kwh = yr_pts.first().copied();
    let end_kwh = yr_pts.last().copied();

    Ok(YearReviewReport {
        year,
        available_years,
        overview: YearOverview {
            distance_km: round1(distance_km),
            drive_count,
            drive_duration_min,
            energy_used_kwh: round2(energy_used_kwh),
            efficiency_wh_km: if distance_km > 0.1 {
                round1((energy_used_kwh / distance_km) * 1000.0)
            } else {
                0.0
            },
            active_days,
            longest_streak_days: longest_streak,
            charge_count,
            energy_added_kwh: round2(energy_added_kwh),
            total_cost: round2(total_cost),
            cost_per_kwh: if energy_added_kwh > 0.0 {
                round2(total_cost / energy_added_kwh)
            } else {
                0.0
            },
        },
        charge_split,
        monthly,
        records: YearRecords {
            longest_drive_id: longest_drive.map(|(id, _)| id),
            longest_drive_km: longest_drive.map(|(_, d)| round1(d)),
            busiest_month,
            busiest_month_km,
            busiest_day,
            busiest_day_km,
            top_speed_kmh: top_speed_kmh.map(round1),
            fastest_charge_kw: fastest_charge.and_then(|(v,)| v),
            coldest_temp_c: coldest_temp_c.map(round1),
            hottest_temp_c: hottest_temp_c.map(round1),
        },
        top_places,
        battery_snapshot: YearBatterySnapshot {
            start_kwh,
            end_kwh,
            health_pct: bat.health_pct,
            loss_pct_per_year: bat.loss_pct_per_year,
            loss_pct_per_10k_km: bat.loss_pct_per_10k_km,
            projected_100k_km_pct: bat.projected_100k_km_pct,
            projected_200k_km_pct: bat.projected_200k_km_pct,
            projected_80pct_km: bat.projected_80pct_km,
        },
    })
}

// ---------------------------------------------------------------------------
// Weather Cache (~0.1° grid cell)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WeatherPoint {
    pub grid_lat: i32,
    pub grid_lon: i32,
    pub hour_utc: NaiveDateTime,
    pub temp_c: Option<f32>,
    pub weather_code: Option<i16>,
    pub precip_mm: Option<f32>,
    pub wind_kmh: Option<f32>,
    pub condition: String,
}

#[derive(Clone, Debug)]
pub struct WeatherCacheRow {
    pub grid_lat: i32,
    pub grid_lon: i32,
    pub hour_utc: NaiveDateTime,
    pub temp_c: Option<f32>,
    pub weather_code: Option<i16>,
    pub precip_mm: Option<f32>,
    pub wind_kmh: Option<f32>,
}

pub fn grid_coord(deg: f64) -> i32 {
    (deg * 10.0).round() as i32
}

pub fn wmo_condition(code: Option<i16>) -> &'static str {
    match code {
        Some(0 | 1) => "clear",
        Some(2 | 3) => "partly_cloudy",
        Some(45 | 48) => "fog",
        Some(51..=67 | 80..=82) => "rain",
        Some(71..=77 | 85 | 86) => "snow",
        Some(95..=99) => "storm",
        _ => "unknown",
    }
}

pub async fn get_cached_weather(
    pool: &PgPool,
    grid_lat: i32,
    grid_lon: i32,
    hour_utc: NaiveDateTime,
) -> Result<Option<WeatherPoint>> {
    type WeatherRowTuple = (Option<f32>, Option<i16>, Option<f32>, Option<f32>);
    let row: Option<WeatherRowTuple> = sqlx::query_as(
        "SELECT temp_c, weather_code, precip_mm, wind_kmh
         FROM public.tm_weather_cache
         WHERE grid_lat = $1 AND grid_lon = $2 AND hour_utc = $3",
    )
    .bind(grid_lat)
    .bind(grid_lon)
    .bind(hour_utc)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(temp_c, weather_code, precip_mm, wind_kmh)| WeatherPoint {
        grid_lat,
        grid_lon,
        hour_utc,
        temp_c,
        weather_code,
        precip_mm,
        wind_kmh,
        condition: wmo_condition(weather_code).to_owned(),
    }))
}

pub async fn upsert_weather_batch(pool: &PgPool, rows: &[WeatherCacheRow]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut grid_lats = Vec::with_capacity(rows.len());
    let mut grid_lons = Vec::with_capacity(rows.len());
    let mut hours = Vec::with_capacity(rows.len());
    let mut temps = Vec::with_capacity(rows.len());
    let mut codes = Vec::with_capacity(rows.len());
    let mut precips = Vec::with_capacity(rows.len());
    let mut winds = Vec::with_capacity(rows.len());
    for r in rows {
        grid_lats.push(r.grid_lat);
        grid_lons.push(r.grid_lon);
        hours.push(r.hour_utc);
        temps.push(r.temp_c);
        codes.push(r.weather_code);
        precips.push(r.precip_mm);
        winds.push(r.wind_kmh);
    }
    sqlx::query(
        "INSERT INTO public.tm_weather_cache (
            grid_lat, grid_lon, hour_utc, temp_c, weather_code, precip_mm, wind_kmh, fetched_at
         )
         SELECT *, NOW() AT TIME ZONE 'UTC'
         FROM UNNEST(
            $1::int4[], $2::int4[], $3::timestamp[], $4::float4[], $5::int2[], $6::float4[], $7::float4[]
         )
         ON CONFLICT (grid_lat, grid_lon, hour_utc) DO UPDATE
         SET temp_c = EXCLUDED.temp_c,
             weather_code = EXCLUDED.weather_code,
             precip_mm = EXCLUDED.precip_mm,
             wind_kmh = EXCLUDED.wind_kmh,
             fetched_at = NOW() AT TIME ZONE 'UTC'",
    )
    .bind(&grid_lats)
    .bind(&grid_lons)
    .bind(&hours)
    .bind(&temps)
    .bind(&codes)
    .bind(&precips)
    .bind(&winds)
    .execute(pool)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Multi-device tokens & expiring one-time pairing codes
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct DeviceTokenSummary {
    pub id: i32,
    pub label: String,
    pub token_prefix: String,
    pub scope: String,
    pub created_at: NaiveDateTime,
    pub last_used_at: Option<NaiveDateTime>,
    pub expires_at: Option<NaiveDateTime>,
    pub revoked_at: Option<NaiveDateTime>,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct PairingCodeSummary {
    pub id: i32,
    pub label: String,
    pub scope: String,
    pub expires_at: NaiveDateTime,
    pub redeemed_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
}

pub async fn list_device_tokens(pool: &PgPool) -> Result<Vec<DeviceTokenSummary>> {
    let rows = sqlx::query_as(
        "SELECT id, label, token_prefix, scope, created_at, last_used_at, expires_at, revoked_at
         FROM private.tm_device_tokens
         ORDER BY created_at DESC, id DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_device_token(
    pool: &PgPool,
    label: &str,
    scope: &str,
    token_prefix: &str,
    token_hash: &str,
    expires_at: Option<NaiveDateTime>,
) -> Result<DeviceTokenSummary> {
    let clean_scope = if scope == "mcp" { "mcp" } else { "readonly" };
    let clean_label = label.trim().chars().take(100).collect::<String>();
    let row = sqlx::query_as(
        "INSERT INTO private.tm_device_tokens (label, token_prefix, token_hash, scope, expires_at)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id, label, token_prefix, scope, created_at, last_used_at, expires_at, revoked_at",
    )
    .bind(if clean_label.is_empty() { "Device" } else { &clean_label })
    .bind(token_prefix)
    .bind(token_hash)
    .bind(clean_scope)
    .bind(expires_at)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn revoke_device_token(pool: &PgPool, id: i32) -> Result<bool> {
    let res = sqlx::query(
        "UPDATE private.tm_device_tokens
         SET revoked_at = NOW() AT TIME ZONE 'UTC'
         WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn verify_device_token_hash(
    pool: &PgPool,
    token_hash: &str,
) -> Result<Option<(i32, String, String)>> {
    let row: Option<(i32, String, String, Option<NaiveDateTime>)> = sqlx::query_as(
        "SELECT id, label, scope, last_used_at
         FROM private.tm_device_tokens
         WHERE token_hash = $1
           AND revoked_at IS NULL
           AND (expires_at IS NULL OR expires_at > NOW() AT TIME ZONE 'UTC')",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    if let Some((id, label, scope, last_used)) = row {
        let should_touch = last_used.is_none_or(|t| (Utc::now().naive_utc() - t).num_seconds() > 900);
        if should_touch {
            let _ = sqlx::query(
                "UPDATE private.tm_device_tokens
                 SET last_used_at = NOW() AT TIME ZONE 'UTC'
                 WHERE id = $1
                   AND (last_used_at IS NULL OR last_used_at < NOW() AT TIME ZONE 'UTC' - INTERVAL '15 minutes')",
            )
            .bind(id)
            .execute(pool)
            .await;
        }
        return Ok(Some((id, label, scope)));
    }
    Ok(None)
}

pub async fn list_pairing_codes(pool: &PgPool) -> Result<Vec<PairingCodeSummary>> {
    let rows = sqlx::query_as(
        "SELECT id, label, scope, expires_at, redeemed_at, created_at
         FROM private.tm_pairing_codes
         ORDER BY created_at DESC, id DESC
         LIMIT 50",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_pairing_code(
    pool: &PgPool,
    label: &str,
    scope: &str,
    code_hash: &str,
    expires_at: NaiveDateTime,
) -> Result<PairingCodeSummary> {
    let clean_scope = if scope == "mcp" { "mcp" } else { "readonly" };
    let clean_label = label.trim().chars().take(100).collect::<String>();
    let row = sqlx::query_as(
        "INSERT INTO private.tm_pairing_codes (label, scope, code_hash, expires_at)
         VALUES ($1, $2, $3, $4)
         RETURNING id, label, scope, expires_at, redeemed_at, created_at",
    )
    .bind(if clean_label.is_empty() { "Paired Device" } else { &clean_label })
    .bind(clean_scope)
    .bind(code_hash)
    .bind(expires_at)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn delete_pairing_code(pool: &PgPool, id: i32) -> Result<bool> {
    let res = sqlx::query("DELETE FROM private.tm_pairing_codes WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn redeem_pairing_code(
    pool: &PgPool,
    code_hash: &str,
    new_token_prefix: &str,
    new_token_hash: &str,
) -> Result<Option<DeviceTokenSummary>> {
    let mut tx = pool.begin().await?;
    let claimed: Option<(String, String)> = sqlx::query_as(
        "UPDATE private.tm_pairing_codes
         SET redeemed_at = NOW() AT TIME ZONE 'UTC'
         WHERE code_hash = $1
           AND redeemed_at IS NULL
           AND expires_at > NOW() AT TIME ZONE 'UTC'
         RETURNING label, scope",
    )
    .bind(code_hash)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((label, scope)) = claimed else {
        tx.rollback().await?;
        return Ok(None);
    };
    let tok: DeviceTokenSummary = sqlx::query_as(
        "INSERT INTO private.tm_device_tokens (label, token_prefix, token_hash, scope)
         VALUES ($1, $2, $3, $4)
         RETURNING id, label, token_prefix, scope, created_at, last_used_at, expires_at, revoked_at",
    )
    .bind(&label)
    .bind(new_token_prefix)
    .bind(new_token_hash)
    .bind(&scope)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(tok))
}

// ---------------------------------------------------------------------------
// Web Push storage (VAPID key, subscriptions, deduplication log)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct PushSubRow {
    pub id: i32,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub label: String,
    pub car_id: Option<i16>,
    pub enabled: bool,
    pub created_at: NaiveDateTime,
    pub last_sent_at: Option<NaiveDateTime>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct PushSubSummary {
    pub id: i32,
    pub endpoint_host: String,
    pub label: String,
    pub car_id: Option<i16>,
    pub enabled: bool,
    pub created_at: NaiveDateTime,
    pub last_sent_at: Option<NaiveDateTime>,
    pub last_error: Option<String>,
}

pub async fn get_or_init_vapid<F>(pool: &PgPool, gen_fn: F) -> Result<(Vec<u8>, String, String)>
where
    F: FnOnce() -> Result<(Vec<u8>, String)>,
{
    if let Some(row) = sqlx::query_as::<_, (Vec<u8>, String, String)>(
        "SELECT pkcs8_der, public_key_b64, subject FROM private.tm_web_push_vapid WHERE id = 1",
    )
    .fetch_optional(pool)
    .await?
    {
        return Ok(row);
    }

    let (pkcs8_der, public_key_b64) = gen_fn()?;
    sqlx::query(
        "INSERT INTO private.tm_web_push_vapid (id, pkcs8_der, public_key_b64, subject)
         VALUES (1, $1, $2, 'mailto:admin@localhost')
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(&pkcs8_der)
    .bind(&public_key_b64)
    .execute(pool)
    .await?;

    let row: (Vec<u8>, String, String) = sqlx::query_as(
        "SELECT pkcs8_der, public_key_b64, subject FROM private.tm_web_push_vapid WHERE id = 1",
    )
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn list_push_subs(pool: &PgPool) -> Result<Vec<PushSubRow>> {
    let rows = sqlx::query_as(
        "SELECT id, endpoint, p256dh, auth, label, car_id, enabled, created_at, last_sent_at, last_error
         FROM private.tm_web_push_subs
         ORDER BY created_at DESC, id DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn upsert_push_sub(
    pool: &PgPool,
    endpoint: &str,
    p256dh: &str,
    auth: &str,
    label: &str,
    car_id: Option<i16>,
) -> Result<PushSubRow> {
    let clean_label = label.trim().chars().take(100).collect::<String>();
    let row = sqlx::query_as(
        "INSERT INTO private.tm_web_push_subs (endpoint, p256dh, auth, label, car_id, enabled, last_error)
         VALUES ($1, $2, $3, $4, $5, TRUE, NULL)
         ON CONFLICT (endpoint) DO UPDATE
         SET p256dh = EXCLUDED.p256dh,
             auth = EXCLUDED.auth,
             label = EXCLUDED.label,
             car_id = EXCLUDED.car_id,
             enabled = TRUE,
             last_error = NULL
         RETURNING id, endpoint, p256dh, auth, label, car_id, enabled, created_at, last_sent_at, last_error",
    )
    .bind(endpoint.trim())
    .bind(p256dh.trim())
    .bind(auth.trim())
    .bind(if clean_label.is_empty() { "Browser" } else { &clean_label })
    .bind(car_id)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn delete_push_sub(pool: &PgPool, id: i32) -> Result<bool> {
    let res = sqlx::query("DELETE FROM private.tm_web_push_subs WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn mark_push_sub_result(
    pool: &PgPool,
    id: i32,
    ok: bool,
    err_msg: Option<&str>,
    disable_permanently: bool,
) -> Result<()> {
    if ok {
        sqlx::query(
            "UPDATE private.tm_web_push_subs
             SET last_sent_at = NOW() AT TIME ZONE 'UTC', last_error = NULL
             WHERE id = $1",
        )
        .bind(id)
        .execute(pool)
        .await?;
    } else if disable_permanently {
        sqlx::query(
            "UPDATE private.tm_web_push_subs
             SET enabled = FALSE, last_error = $2
             WHERE id = $1",
        )
        .bind(id)
        .bind(err_msg.map(|s| s.chars().take(240).collect::<String>()))
        .execute(pool)
        .await?;
    } else {
        sqlx::query(
            "UPDATE private.tm_web_push_subs
             SET last_error = $2
             WHERE id = $1",
        )
        .bind(id)
        .bind(err_msg.map(|s| s.chars().take(240).collect::<String>()))
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn claim_push_dedup(pool: &PgPool, dedup_key: &str) -> Result<bool> {
    let row: Option<(String,)> = sqlx::query_as(
        "INSERT INTO private.tm_web_push_log (dedup_key, sent_at)
         VALUES ($1, NOW() AT TIME ZONE 'UTC')
         ON CONFLICT (dedup_key) DO NOTHING
         RETURNING dedup_key",
    )
    .bind(dedup_key)
    .fetch_optional(pool)
    .await?;
    Ok(row.is_some())
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Low-frequency housekeeping pruner (run once per 24h) to keep ephemeral dedup and
/// expired pairing tables compact without unnecessary autovacuum churn.
pub async fn prune_stale_ephemeral_rows(pool: &PgPool) -> Result<u64> {
    let r1 = sqlx::query(
        "DELETE FROM private.tm_pairing_codes
         WHERE expires_at < NOW() AT TIME ZONE 'UTC' - INTERVAL '7 days'",
    )
    .execute(pool)
    .await?
    .rows_affected();

    let r2 = sqlx::query(
        "DELETE FROM private.tm_web_push_log
         WHERE sent_at < NOW() AT TIME ZONE 'UTC' - INTERVAL '90 days'",
    )
    .execute(pool)
    .await?
    .rows_affected();

    Ok(r1 + r2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_prefs_defaults_and_sanitize() {
        let mut p = FeaturePrefs::default();
        assert!(!p.mcp_enabled);
        assert!(p.mcp_require_token);
        assert!(!p.web_push_enabled);
        assert!(p.repark_collapse_enabled);

        p.repark_max_gap_min = 999;
        p.repark_max_distance_km = 50.0;
        p.push_parking_drain_pct = -5.0;
        p.home_tpms_low_bar = 9.0;
        p.home_card_order = vec!["activity".into(), "bogus".into(), "activity".into()];
        p.sanitize();

        assert_eq!(p.repark_max_gap_min, 60);
        assert_eq!(p.repark_max_distance_km, 5.0);
        assert_eq!(p.push_parking_drain_pct, 1.0);
        assert_eq!(p.home_tpms_low_bar, 3.5);
        assert_eq!(p.home_card_order, vec!["activity", "kpis", "temp_efficiency"]);
    }

    #[test]
    fn detect_repark_folds_short_reposition_drives() {
        let spans = vec![
            DriveSpan { id: 6186, start_ms: 0, end_ms: 600_000, distance_km: 6.82 },
            DriveSpan { id: 6187, start_ms: 614_000, end_ms: 620_000, distance_km: 0.047 },
            DriveSpan { id: 6188, start_ms: 3_000_000, end_ms: 3_600_000, distance_km: 4.24 },
            DriveSpan { id: 6189, start_ms: 3_668_000, end_ms: 3_680_000, distance_km: 0.060 },
            DriveSpan { id: 6190, start_ms: 3_800_000, end_ms: 4_100_000, distance_km: 2.90 },
        ];
        let folded = detect_repark_drive_ids(spans, 10, 1.0);
        assert_eq!(folded, HashSet::from([6187, 6189]));
    }

    #[test]
    fn collapse_repark_drive_rows_preserves_totals() {
        let mk = |id: i32, s: i64, e: i64, dist: f64, dur: i16, kwh: f64, addr_e: &str| DriveListRow {
            start_date_ts: Some(Decimal::from(s)),
            end_date_ts: Some(Decimal::from(e)),
            car_id: Some(1),
            start_path: None,
            end_path: None,
            duration_str: Some(format!("00:{dur:02}")),
            drive_id: Some(id),
            start_date: None,
            start_address: Some("A".into()),
            end_address: Some(addr_e.into()),
            duration_min: Some(dur),
            distance: Decimal::from_f64(dist),
            start_battery_level: Some(80),
            end_battery_level: Some(78),
            outside_temp: None,
            speed_avg: Decimal::from_f64(30.0),
            speed_max: Decimal::from_f64(60.0),
            power_max: Some(80),
            has_reduced_range: Some(false),
            efficiency: Some(0.15),
            consumption_kwh: Some(kwh),
            consumption_wh_per_distance: Some(150.0),
            collapsed_count: 0,
            collapsed_drive_ids: Vec::new(),
        };

        let out = collapse_repark_drive_rows(
            vec![
                mk(2, 620_000, 640_000, 0.08, 1, 0.02, "Garage B2"),
                mk(1, 0, 600_000, 6.82, 15, 1.02, "Garage Gate"),
            ],
            10,
            1.0,
            LengthUnit::Km,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].drive_id, Some(1));
        assert_eq!(out[0].collapsed_count, 1);
        assert_eq!(out[0].collapsed_drive_ids, vec![2]);
        assert_eq!(out[0].end_address.as_deref(), Some("Garage B2"));
        assert!((out[0].distance.unwrap().to_f64().unwrap() - 6.90).abs() < 1e-6);
        assert_eq!(out[0].duration_min, Some(16));
        assert!((out[0].consumption_kwh.unwrap() - 1.04).abs() < 1e-6);
    }

    #[test]
    fn grid_coord_and_wmo_codes_work() {
        assert_eq!(grid_coord(24.4798), 245);
        assert_eq!(grid_coord(118.0894), 1181);
        assert_eq!(wmo_condition(Some(0)), "clear");
        assert_eq!(wmo_condition(Some(3)), "partly_cloudy");
        assert_eq!(wmo_condition(Some(63)), "rain");
        assert_eq!(wmo_condition(Some(75)), "snow");
        assert_eq!(wmo_condition(Some(95)), "storm");
    }
}
