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

    pub async fn find_or_lookup_address(
        &self,
        pool: &PgPool,
        lat: Decimal,
        lon: Decimal,
        lang: &str,
    ) -> Option<i32> {
        if let Ok(Some(cached)) = find_address_near(pool, lat, lon, 35.0).await {
            return Some(cached.id);
        }

        // Enforce >= 1.1s spacing per Nominatim usage policy
        {
            let mut guard = self.last_request.lock().await;
            if let Some(prev) = *guard {
                let elapsed = prev.elapsed();
                if elapsed < self.min_interval {
                    tokio::time::sleep(self.min_interval - elapsed).await;
                }
            }
            *guard = Some(Instant::now());
        }

        let url = format!(
            "https://nominatim.openstreetmap.org/reverse?format=jsonv2&lat={lat}&lon={lon}&accept-language={lang}"
        );
        let resp = self
            .http
            .get(&url)
            .header(reqwest::header::USER_AGENT, "TeslaMate-RS/0.1 (self-hosted)")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let raw_val: serde_json::Value = resp.json().await.ok()?;
        let parsed: NominatimResponse = serde_json::from_value(raw_val.clone()).ok()?;
        let addr = parsed.address.as_ref();
        let city = addr.and_then(|a| {
            non_empty(a.city.clone())
                .or_else(|| non_empty(a.town.clone()))
                .or_else(|| non_empty(a.municipality.clone()))
                .or_else(|| non_empty(a.village.clone()))
        });

        let saved = upsert_address(
            pool,
            &NewAddress {
                display_name: non_empty(parsed.display_name),
                latitude: Some(lat),
                longitude: Some(lon),
                name: non_empty(parsed.name),
                house_number: addr.and_then(|a| non_empty(a.house_number.clone())),
                road: addr.and_then(|a| non_empty(a.road.clone())),
                neighbourhood: addr.and_then(|a| non_empty(a.neighbourhood.clone())),
                city,
                county: addr.and_then(|a| non_empty(a.county.clone())),
                postcode: addr.and_then(|a| non_empty(a.postcode.clone())),
                state: addr.and_then(|a| non_empty(a.state.clone())),
                state_district: addr.and_then(|a| non_empty(a.state_district.clone())),
                country: addr.and_then(|a| non_empty(a.country.clone())),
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
