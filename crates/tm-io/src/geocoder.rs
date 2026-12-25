use std::time::{Duration, Instant};

use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::PgPool;
use tm_db::queries::{NewAddress, find_address_near, upsert_address};
use tokio::sync::Mutex;

#[derive(Deserialize)]
struct NominatimResponse {
    osm_id: Option<i64>,
    osm_type: Option<String>,
    display_name: Option<String>,
    name: Option<String>,
    address: Option<NominatimAddress>,
}

#[derive(Deserialize)]
struct NominatimAddress {
    house_number: Option<String>,
    road: Option<String>,
    neighbourhood: Option<String>,
    city: Option<String>,
    town: Option<String>,
    municipality: Option<String>,
    village: Option<String>,
    county: Option<String>,
    postcode: Option<String>,
    state: Option<String>,
    state_district: Option<String>,
    country: Option<String>,
}

/// Rate-limited OSM Nominatim reverse geocoder with PostgreSQL `addresses` proximity cache.
pub struct OsmGeocoder {
    http: reqwest::Client,
    last_request: Mutex<Option<Instant>>,
    min_interval: Duration,
}

impl OsmGeocoder {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            last_request: Mutex::new(None),
            min_interval: Duration::from_millis(1100),
        }
    }

    pub async fn find_cached_address(
        &self,
        pool: &PgPool,
        lat: Decimal,
        lon: Decimal,
    ) -> Option<i32> {
        find_address_near(pool, lat, lon, 35.0)
            .await
            .ok()
            .flatten()
            .map(|a| a.id)
    }

    pub async fn find_or_lookup_address(
        &self,
        pool: &PgPool,
        lat: Decimal,
        lon: Decimal,
        lang: &str,
    ) -> Option<i32> {
        if let Some(id) = self.find_cached_address(pool, lat, lon).await {
            return Some(id);
        }

        // Enforce >= 1.1s spacing per Nominatim usage policy & re-check DB cache under lock
        {
            let mut guard = self.last_request.lock().await;
            if let Ok(Some(cached)) = find_address_near(pool, lat, lon, 35.0).await {
                return Some(cached.id);
            }
            if let Some(prev) = *guard {
                let elapsed = prev.elapsed();
                if elapsed < self.min_interval {
                    tokio::time::sleep(self.min_interval - elapsed).await;
                }
            }
            *guard = Some(Instant::now());
        }

        let lat_s = lat.to_string();
        let lon_s = lon.to_string();
        let resp = self
            .http
            .get("https://nominatim.openstreetmap.org/reverse")
            .query(&[
                ("format", "jsonv2"),
                ("lat", lat_s.as_str()),
                ("lon", lon_s.as_str()),
                ("accept-language", lang),
            ])
            .header(reqwest::header::USER_AGENT, "TeslaMate-RS/0.1 (self-hosted)")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let raw_val: serde_json::Value = resp.json().await.ok()?;
        if raw_val.get("error").is_some() {
            return None;
        }
        let parsed: NominatimResponse = serde_json::from_value(raw_val.clone()).ok()?;
        let addr = parsed.address.as_ref();
        let display_name = non_empty(parsed.display_name);
        let name = non_empty(parsed.name);
        let house_number = addr.and_then(|a| non_empty(a.house_number.clone()));
        let road = addr.and_then(|a| non_empty(a.road.clone()));
        let neighbourhood = addr.and_then(|a| non_empty(a.neighbourhood.clone()));
        let city = addr.and_then(|a| {
            non_empty(a.city.clone())
                .or_else(|| non_empty(a.town.clone()))
                .or_else(|| non_empty(a.municipality.clone()))
                .or_else(|| non_empty(a.village.clone()))
        });
        let county = addr.and_then(|a| non_empty(a.county.clone()));
        let postcode = addr.and_then(|a| non_empty(a.postcode.clone()));
        let state = addr.and_then(|a| non_empty(a.state.clone()));
        let state_district = addr.and_then(|a| non_empty(a.state_district.clone()));
        let country = addr.and_then(|a| non_empty(a.country.clone()));

        if [
            &display_name,
            &name,
            &house_number,
            &road,
            &neighbourhood,
            &city,
            &county,
            &postcode,
            &state,
            &state_district,
            &country,
        ]
        .iter()
        .all(|f| f.is_none())
        {
            return None;
        }

        let saved = upsert_address(
            pool,
            &NewAddress {
                display_name,
                latitude: Some(lat),
                longitude: Some(lon),
                name,
                house_number,
                road,
                neighbourhood,
                city,
                county,
                postcode,
                state,
                state_district,
                country,
                raw: Some(raw_val),
                osm_id: parsed.osm_id,
                osm_type: non_empty(parsed.osm_type),
            },
        )
        .await
        .ok()?;
        Some(saved.id)
    }
}

fn non_empty(v: Option<String>) -> Option<String> {
    v.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::non_empty;

    #[test]
    fn non_empty_normalizes_blank_and_whitespace() {
        assert_eq!(non_empty(None), None);
        assert_eq!(non_empty(Some(String::new())), None);
        assert_eq!(non_empty(Some("   \t ".to_owned())), None);
        assert_eq!(
            non_empty(Some("  Huarong Road  ".to_owned())),
            Some("Huarong Road".to_owned())
        );
    }
}
