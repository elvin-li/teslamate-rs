use std::time::Duration;

use chrono::{DateTime, NaiveDateTime, Timelike, Utc};
use serde::Deserialize;
use tm_db::extensions::{
    WeatherCacheRow, WeatherPoint, get_cached_weather, grid_coord, upsert_weather_batch,
    wmo_condition,
};

use crate::actor::AppState;

pub type WeatherInflightMap = std::sync::Mutex<
    std::collections::HashMap<(i32, i32, NaiveDateTime), std::sync::Arc<tokio::sync::Notify>>,
>;

#[derive(Deserialize)]
struct OpenMeteoResponse {
    hourly: Option<OpenMeteoHourly>,
}

#[derive(Deserialize)]
struct OpenMeteoHourly {
    time: Vec<String>,
    temperature_2m: Option<Vec<Option<f32>>>,
    weather_code: Option<Vec<Option<i16>>>,
    precipitation: Option<Vec<Option<f32>>>,
    wind_speed_10m: Option<Vec<Option<f32>>>,
}

fn truncate_to_hour_utc(ts_ms: i64) -> Option<NaiveDateTime> {
    let dt = DateTime::from_timestamp_millis(ts_ms)?.naive_utc();
    dt.date().and_hms_opt(dt.hour(), 0, 0)
}

fn build_open_meteo_url(grid_lat: i32, grid_lon: i32, date_str: &str, use_archive: bool) -> String {
    let lat = (grid_lat as f64) / 10.0;
    let lon = (grid_lon as f64) / 10.0;
    let base = if use_archive {
        "https://archive-api.open-meteo.com/v1/archive"
    } else {
        "https://api.open-meteo.com/v1/forecast"
    };
    format!(
        "{base}?latitude={lat:.1}&longitude={lon:.1}&hourly=temperature_2m,weather_code,precipitation,wind_speed_10m&start_date={date_str}&end_date={date_str}&timezone=UTC"
    )
}

/// Fetches hourly weather for a ~0.1° rounded grid cell (never sends exact coordinates)
/// and caches all 24 hours of that UTC date in `public.tm_weather_cache`.
pub async fn fetch_or_get_weather(
    state: &AppState,
    lat: f64,
    lon: f64,
    ts_ms: i64,
) -> Option<WeatherPoint> {
    if !state.feature_prefs.read().await.weather_enabled {
        return None;
    }
    if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
        return None;
    }
    let hour_utc = truncate_to_hour_utc(ts_ms)?;
    let glat = grid_coord(lat);
    let glon = grid_coord(lon);

    if let Ok(Some(cached)) = get_cached_weather(&state.pool, glat, glon, hour_utc).await {
        return Some(cached);
    }

    let date_utc = hour_utc.date();
    let day_anchor = date_utc.and_hms_opt(0, 0, 0)?;
    let flight_key = (glat, glon, day_anchor);
    let waiter_notify = {
        let mut inflight = state
            .weather_inflight
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = inflight.get(&flight_key) {
            Some(std::sync::Arc::clone(existing))
        } else {
            inflight.insert(flight_key, std::sync::Arc::new(tokio::sync::Notify::new()));
            None
        }
    };
    if let Some(notify) = waiter_notify {
        let _ = tokio::time::timeout(Duration::from_secs(6), notify.notified()).await;
        return get_cached_weather(&state.pool, glat, glon, hour_utc)
            .await
            .ok()
            .flatten();
    }
    struct InflightGuard<'a>(&'a WeatherInflightMap, (i32, i32, NaiveDateTime));
    impl Drop for InflightGuard<'_> {
        fn drop(&mut self) {
            if let Some(notify) = self
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.1)
            {
                notify.notify_waiters();
            }
        }
    }
    let _guard = InflightGuard(&state.weather_inflight, flight_key);
    let age_days = (Utc::now().naive_utc().date() - date_utc).num_days();
    if age_days < -1 {
        return None;
    }
    let use_archive = age_days > 2;
    let date_str = date_utc.format("%Y-%m-%d").to_string();
    let url = build_open_meteo_url(glat, glon, &date_str, use_archive);

    let resp = state
        .http
        .get(&url)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: OpenMeteoResponse = resp.json().await.ok()?;
    let hourly = body.hourly?;

    let mut rows = Vec::with_capacity(hourly.time.len());
    for (i, t_str) in hourly.time.iter().enumerate() {
        let Ok(dt) = NaiveDateTime::parse_from_str(t_str, "%Y-%m-%dT%H:%M") else {
            continue;
        };
        rows.push(WeatherCacheRow {
            grid_lat: glat,
            grid_lon: glon,
            hour_utc: dt,
            temp_c: hourly.temperature_2m.as_ref().and_then(|v| v.get(i).copied().flatten()),
            weather_code: hourly.weather_code.as_ref().and_then(|v| v.get(i).copied().flatten()),
            precip_mm: hourly.precipitation.as_ref().and_then(|v| v.get(i).copied().flatten()),
            wind_kmh: hourly.wind_speed_10m.as_ref().and_then(|v| v.get(i).copied().flatten()),
        });
    }

    let found = rows.iter().find(|r| r.hour_utc == hour_utc).map(|r| WeatherPoint {
        grid_lat: r.grid_lat,
        grid_lon: r.grid_lon,
        hour_utc: r.hour_utc,
        temp_c: r.temp_c,
        weather_code: r.weather_code,
        precip_mm: r.precip_mm,
        wind_kmh: r.wind_kmh,
        condition: wmo_condition(r.weather_code).to_owned(),
    });
    let _ = upsert_weather_batch(&state.pool, &rows).await;
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_coordinates_and_selects_endpoint() {
        let glat = grid_coord(24.4798);
        let glon = grid_coord(118.0894);
        assert_eq!(glat, 245);
        assert_eq!(glon, 1181);
        let archive = build_open_meteo_url(glat, glon, "2026-10-01", true);
        assert!(archive.starts_with("https://archive-api.open-meteo.com/v1/archive?"));
        assert!(archive.contains("latitude=24.5&longitude=118.1"));
        let fc = build_open_meteo_url(glat, glon, "2026-12-19", false);
        assert!(fc.starts_with("https://api.open-meteo.com/v1/forecast?"));
    }
}
