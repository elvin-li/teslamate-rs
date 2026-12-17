use chrono::{DateTime, Datelike, FixedOffset, Timelike, Utc};
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};

use crate::error::{DbError, Result};
use crate::types::BillingType;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TariffRule {
    pub id: i32,
    pub geofence_id: i32,
    pub label: String,
    pub start_minute: i16,
    pub end_minute: i16,
    pub cost_per_kwh: f64,
    pub days_mask: i16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TariffRuleInput {
    pub label: String,
    pub start_minute: i16,
    pub end_minute: i16,
    pub cost_per_kwh: f64,
    #[serde(default = "default_days_mask")]
    pub days_mask: i16,
}

fn default_days_mask() -> i16 {
    127
}

/// Ensures the optional Time-of-Use tariff table exists alongside official Ecto tables.
pub async fn ensure_tou_tariff_schema(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS public.tm_geofence_tariffs (
            id SERIAL PRIMARY KEY,
            geofence_id INTEGER NOT NULL REFERENCES public.geofences(id) ON DELETE CASCADE,
            label TEXT NOT NULL DEFAULT '',
            start_minute SMALLINT NOT NULL CHECK (start_minute >= 0 AND start_minute < 1440),
            end_minute SMALLINT NOT NULL CHECK (end_minute >= 0 AND end_minute < 1440),
            cost_per_kwh NUMERIC(8,4) NOT NULL,
            days_mask SMALLINT NOT NULL DEFAULT 127
        )",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS tm_geofence_tariffs_geofence_id_idx
         ON public.tm_geofence_tariffs (geofence_id)",
    )
    .execute(pool)
    .await?;

    Ok(())
}

/// Resolves a timezone string into a UTC offset in seconds (defaults to host local offset).
pub fn parse_tz_offset_secs(tz: &str) -> i32 {
    let t = tz.trim();
    if t.eq_ignore_ascii_case("UTC") || t.eq_ignore_ascii_case("Etc/UTC") {
        return 0;
    }
    if t == "Asia/Shanghai"
        || t == "Asia/Hong_Kong"
        || t == "Asia/Taipei"
        || t == "Asia/Singapore"
        || t == "PRC"
    {
        return 8 * 3600;
    }
    if t == "Asia/Tokyo" || t == "Asia/Seoul" {
        return 9 * 3600;
    }
    if let Some(sign) = t.strip_prefix('+') {
        if let Some((hh, mm)) = sign.split_once(':')
            && hh.len() <= 2
            && mm.len() == 2
            && hh.bytes().all(|b| b.is_ascii_digit())
            && mm.bytes().all(|b| b.is_ascii_digit())
            && let (Ok(h), Ok(m)) = (hh.parse::<i32>(), mm.parse::<i32>())
            && (0..=14).contains(&h)
            && (0..=59).contains(&m)
            && !(h == 14 && m > 0)
        {
            return h * 3600 + m * 60;
        }
    } else if let Some(sign) = t.strip_prefix('-')
        && let Some((hh, mm)) = sign.split_once(':')
        && hh.len() <= 2
        && mm.len() == 2
        && hh.bytes().all(|b| b.is_ascii_digit())
        && mm.bytes().all(|b| b.is_ascii_digit())
        && let (Ok(h), Ok(m)) = (hh.parse::<i32>(), mm.parse::<i32>())
        && (0..=14).contains(&h)
        && (0..=59).contains(&m)
        && !(h == 14 && m > 0)
    {
        return -(h * 3600 + m * 60);
    }
    chrono::Local::now().offset().local_minus_utc()
}

fn rule_matches(local_dt: DateTime<FixedOffset>, rule: &TariffRule) -> bool {
    let wd = local_dt.weekday().num_days_from_monday() as i16;
    let m = (local_dt.hour() * 60 + local_dt.minute()) as i16;
    if rule.start_minute == rule.end_minute {
        (rule.days_mask & (1 << wd)) != 0
    } else if rule.start_minute < rule.end_minute {
        (rule.days_mask & (1 << wd)) != 0 && m >= rule.start_minute && m < rule.end_minute
    } else if m >= rule.start_minute {
        (rule.days_mask & (1 << wd)) != 0
    } else if m < rule.end_minute {
        let prev_wd = (wd + 6) % 7;
        (rule.days_mask & (1 << prev_wd)) != 0
    } else {
        false
    }
}

/// Computes Time-of-Use energy cost across `(utc_timestamp, delta_kwh)` intervals.
pub fn compute_tou_cost(
    samples: &[(DateTime<Utc>, f64)],
    rules: &[TariffRule],
    fallback_per_kwh: Option<f64>,
    tz_offset_secs: i32,
) -> f64 {
    let offset = FixedOffset::east_opt(tz_offset_secs)
        .unwrap_or_else(|| FixedOffset::east_opt(0).unwrap());
    let fb = fallback_per_kwh.unwrap_or(0.0);
    let mut total = 0.0;
    for &(ts, kwh) in samples {
        if !kwh.is_finite() || kwh <= 0.0 {
            continue;
        }
        let local = ts.with_timezone(&offset);
        let rate = rules
            .iter()
            .find(|r| rule_matches(local, r))
            .map(|r| r.cost_per_kwh)
            .unwrap_or(fb);
        total += kwh * rate;
    }
    total
}

pub async fn list_geofence_tariffs(pool: &PgPool, geofence_id: i32) -> Result<Vec<TariffRule>> {
    let rows = sqlx::query(
        "SELECT id, geofence_id, label, start_minute, end_minute,
                cost_per_kwh::float8 AS cost_per_kwh, days_mask
         FROM public.tm_geofence_tariffs
         WHERE geofence_id = $1
         ORDER BY start_minute ASC, id ASC",
    )
    .bind(geofence_id)
    .fetch_all(pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        out.push(TariffRule {
            id: r.try_get("id")?,
            geofence_id: r.try_get("geofence_id")?,
            label: r.try_get("label")?,
            start_minute: r.try_get("start_minute")?,
            end_minute: r.try_get("end_minute")?,
            cost_per_kwh: r.try_get("cost_per_kwh")?,
            days_mask: r.try_get("days_mask")?,
        });
    }
    Ok(out)
}

pub async fn replace_geofence_tariffs(
    pool: &PgPool,
    geofence_id: i32,
    rules: &[TariffRuleInput],
) -> Result<Vec<TariffRule>> {
    for rule in rules {
        if !rule.cost_per_kwh.is_finite() || rule.cost_per_kwh < 0.0 {
            return Err(DbError::Config(
                "cost_per_kwh must be a finite non-negative number".to_owned(),
            ));
        }
        if (rule.days_mask & 127) == 0 {
            return Err(DbError::Config(
                "days_mask must enable at least one weekday bit (1..127)".to_owned(),
            ));
        }
    }

    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM public.tm_geofence_tariffs WHERE geofence_id = $1")
        .bind(geofence_id)
        .execute(&mut *tx)
        .await?;

    for rule in rules {
        let start_m = rule.start_minute.clamp(0, 1439);
        let end_m = rule.end_minute.clamp(0, 1439);
        let mask = rule.days_mask & 127;
        let rate = Decimal::from_f64(rule.cost_per_kwh).unwrap_or(Decimal::ZERO);
        sqlx::query(
            "INSERT INTO public.tm_geofence_tariffs
                (geofence_id, label, start_minute, end_minute, cost_per_kwh, days_mask)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(geofence_id)
        .bind(rule.label.trim())
        .bind(start_m)
        .bind(end_m)
        .bind(rate)
        .bind(mask)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    list_geofence_tariffs(pool, geofence_id).await
}

/// Applies Time-of-Use tariff pricing to a completed charging process if its geofence has TOU rules.
pub async fn apply_tou_cost_for_charge(
    pool: &PgPool,
    charging_process_id: i32,
    tz_offset_secs: i32,
) -> Result<Option<f64>> {
    apply_tou_cost_for_charge_with_rules(pool, charging_process_id, tz_offset_secs, None).await
}

async fn apply_tou_cost_for_charge_with_rules(
    pool: &PgPool,
    charging_process_id: i32,
    tz_offset_secs: i32,
    preloaded_rules: Option<&[TariffRule]>,
) -> Result<Option<f64>> {
    let cp_row = sqlx::query(
        "SELECT
            cp.geofence_id,
            cp.charge_energy_used::float8 AS energy_used,
            cp.charge_energy_added::float8 AS energy_added,
            cs.free_supercharging,
            g.cost_per_unit::float8 AS cost_per_unit,
            g.session_fee::float8 AS session_fee,
            g.billing_type
         FROM public.charging_processes cp
         JOIN public.cars c ON c.id = cp.car_id
         JOIN public.car_settings cs ON cs.id = c.settings_id
         LEFT JOIN public.geofences g ON g.id = cp.geofence_id
         WHERE cp.id = $1",
    )
    .bind(charging_process_id)
    .fetch_optional(pool)
    .await?;

    let Some(cp) = cp_row else {
        return Ok(None);
    };
    let Some(geofence_id) = cp.try_get::<Option<i32>, _>("geofence_id")? else {
        return Ok(None);
    };
    let billing: Option<BillingType> = cp.try_get("billing_type")?;
    if billing == Some(BillingType::PerMinute) {
        return Ok(None);
    }

    let owned_rules;
    let rules = match preloaded_rules {
        Some(r) => r,
        None => {
            owned_rules = list_geofence_tariffs(pool, geofence_id).await?;
            &owned_rules
        }
    };
    if rules.is_empty() {
        return Ok(None);
    }

    let free_sc: bool = cp.try_get("free_supercharging")?;
    if free_sc {
        let is_supercharger: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                 SELECT 1 FROM public.charges
                 WHERE charging_process_id = $1
                   AND charger_power > 0
                   AND (fast_charger_brand = 'Tesla' OR fast_charger_type LIKE 'Tesla%')
             )",
        )
        .bind(charging_process_id)
        .fetch_one(pool)
        .await?;
        if is_supercharger {
            return Ok(None);
        }
    }

    let sample_rows = sqlx::query(
        "SELECT
            (date AT TIME ZONE 'UTC') AS utc_dt,
            charger_power::float8 AS pwr_kw,
            charge_energy_added::float8 AS added_kwh
         FROM public.charges
         WHERE charging_process_id = $1
         ORDER BY date ASC",
    )
    .bind(charging_process_id)
    .fetch_all(pool)
    .await?;

    if sample_rows.is_empty() {
        return Ok(None);
    }

    let mut intervals: Vec<(DateTime<Utc>, f64)> = Vec::with_capacity(sample_rows.len());
    let mut prev_dt: Option<DateTime<Utc>> = None;
    let mut prev_added: Option<f64> = None;
    let mut raw_sum = 0.0f64;

    for r in sample_rows {
        let dt: DateTime<Utc> = r.try_get("utc_dt")?;
        let pwr_kw: Option<f64> = r.try_get("pwr_kw")?;
        let added: Option<f64> = r.try_get("added_kwh")?;
        if let Some(t0) = prev_dt {
            let dt_h = (dt - t0).num_milliseconds() as f64 / 3_600_000.0;
            let kwh = if let Some(p) = pwr_kw.filter(|v| *v > 0.0 && dt_h > 0.0 && dt_h < 1.0) {
                p * dt_h
            } else if let (Some(a0), Some(a1)) = (prev_added, added) {
                (a1 - a0).max(0.0)
            } else {
                0.0
            };
            if kwh > 0.0 {
                let mid = t0 + chrono::Duration::milliseconds((dt - t0).num_milliseconds() / 2);
                intervals.push((mid, kwh));
                raw_sum += kwh;
            }
        }
        prev_dt = Some(dt);
        if added.is_some() {
            prev_added = added;
        }
    }

    let target_kwh = cp
        .try_get::<Option<f64>, _>("energy_used")?
        .filter(|v| v.is_finite() && *v > 0.0)
        .or_else(|| {
            cp.try_get::<Option<f64>, _>("energy_added")
                .ok()
                .flatten()
                .filter(|v| v.is_finite() && *v > 0.0)
        })
        .unwrap_or(raw_sum);

    if raw_sum <= 0.0 && target_kwh > 0.0 {
        let first_dt: DateTime<Utc> = sqlx::query_scalar(
            "SELECT (start_date AT TIME ZONE 'UTC') FROM public.charging_processes WHERE id = $1",
        )
        .bind(charging_process_id)
        .fetch_one(pool)
        .await?;
        intervals.push((first_dt, target_kwh));
    } else if raw_sum > 0.0 && target_kwh > 0.0 {
        let scale = target_kwh / raw_sum;
        for (_, kwh) in &mut intervals {
            *kwh *= scale;
        }
    }

    let fallback = cp.try_get::<Option<f64>, _>("cost_per_unit")?;
    let session_fee = cp.try_get::<Option<f64>, _>("session_fee")?.unwrap_or(0.0);
    let energy_cost = compute_tou_cost(&intervals, rules, fallback, tz_offset_secs);
    let total_cost = ((energy_cost + session_fee) * 100.0).round() / 100.0;

    if let Some(dec) = Decimal::from_f64(total_cost).and_then(|d| d.round_dp(2).to_f64()) {
        let dec_val = Decimal::from_f64(dec).unwrap_or(Decimal::ZERO).round_dp(2);
        sqlx::query("UPDATE public.charging_processes SET cost = $1 WHERE id = $2")
            .bind(dec_val)
            .bind(charging_process_id)
            .execute(pool)
            .await?;
        return Ok(Some(dec));
    }
    Ok(None)
}

pub async fn recalculate_geofence_tou_costs(
    pool: &PgPool,
    geofence_id: i32,
    tz_offset_secs: i32,
) -> Result<u64> {
    let rules = list_geofence_tariffs(pool, geofence_id).await?;
    if rules.is_empty() {
        return Ok(0);
    }

    let ids: Vec<i32> = sqlx::query_scalar(
        "SELECT id FROM public.charging_processes
         WHERE geofence_id = $1 AND end_date IS NOT NULL
         ORDER BY id DESC",
    )
    .bind(geofence_id)
    .fetch_all(pool)
    .await?;

    let mut updated = 0u64;
    for id in ids {
        if apply_tou_cost_for_charge_with_rules(pool, id, tz_offset_secs, Some(&rules))
            .await?
            .is_some()
        {
            updated += 1;
        }
    }
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn compute_tou_cost_handles_overnight_windows_and_fallback() {
        let rules = vec![
            TariffRule {
                id: 1,
                geofence_id: 1,
                label: "Valley".to_owned(),
                start_minute: 22 * 60, // 22:00
                end_minute: 8 * 60,    // 08:00 (overnight wrap)
                cost_per_kwh: 0.30,
                days_mask: 127,
            },
            TariffRule {
                id: 2,
                geofence_id: 1,
                label: "Peak".to_owned(),
                start_minute: 8 * 60,
                end_minute: 22 * 60,
                cost_per_kwh: 0.65,
                days_mask: 127,
            },
        ];

        // UTC+8: 2026-12-16 15:30 UTC == 23:30 CST (Valley 0.30)
        // UTC+8: 2026-12-17 02:00 UTC == 10:00 CST (Peak 0.65)
        let samples = vec![
            (Utc.with_ymd_and_hms(2026, 12, 16, 15, 30, 0).unwrap(), 10.0),
            (Utc.with_ymd_and_hms(2026, 12, 17, 2, 0, 0).unwrap(), 10.0),
        ];
        let cost = compute_tou_cost(&samples, &rules, Some(0.50), 8 * 3600);
        assert!((cost - 9.50).abs() < 1e-6, "got {cost}");

        // Weekday mask check (only Monday = 1 << 0; 2026-12-17 is Thursday)
        let mon_only = vec![TariffRule {
            id: 3,
            geofence_id: 1,
            label: "Mon".to_owned(),
            start_minute: 0,
            end_minute: 0,
            cost_per_kwh: 0.20,
            days_mask: 1,
        }];
        let fb_cost = compute_tou_cost(&samples[1..2], &mon_only, Some(0.55), 8 * 3600);
        assert!((fb_cost - 5.50).abs() < 1e-6, "got {fb_cost}");
    }
}
