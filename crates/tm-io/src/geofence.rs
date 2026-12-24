use rust_decimal::prelude::ToPrimitive;
pub use tm_core::units::haversine_meters;
use tm_db::types::GeofenceRow;

/// Finds the nearest geofence containing `(lat, lon)` (matching upstream `earth_distance < radius`).
pub fn match_geofence<'a>(
    geofences: &'a [GeofenceRow],
    lat: f64,
    lon: f64,
) -> Option<&'a GeofenceRow> {
    if !lat.is_finite() || !lon.is_finite() {
        return None;
    }
    let mut best: Option<(f64, &'a GeofenceRow)> = None;
    for gf in geofences {
        let Some(glat) = gf.latitude.to_f64().filter(|v| v.is_finite()) else {
            continue;
        };
        let Some(glon) = gf.longitude.to_f64().filter(|v| v.is_finite()) else {
            continue;
        };
        let dist = haversine_meters(lat, lon, glat, glon);
        if dist < f64::from(gf.radius) {
            match best {
                Some((best_dist, _)) if dist >= best_dist => {}
                _ => best = Some((dist, gf)),
            }
        }
    }
    best.map(|(_, gf)| gf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use tm_db::types::BillingType;

    #[test]
    fn picks_nearest_matching_geofence() {
        let now = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap();
        let gfs = vec![
            GeofenceRow {
                id: 1,
                name: "City".to_owned(),
                latitude: Decimal::new(31230000, 6),
                longitude: Decimal::new(121470000, 6),
                radius: 2000,
                cost_per_unit: None,
                session_fee: None,
                billing_type: BillingType::PerKwh,
                inserted_at: now,
                updated_at: now,
            },
            GeofenceRow {
                id: 2,
                name: "Home".to_owned(),
                latitude: Decimal::new(31230416, 6),
                longitude: Decimal::new(121473701, 6),
                radius: 100,
                cost_per_unit: None,
                session_fee: None,
                billing_type: BillingType::PerKwh,
                inserted_at: now,
                updated_at: now,
            },
        ];

        let matched = match_geofence(&gfs, 31.23042, 121.47371).unwrap();
        assert_eq!(matched.id, 2);
        assert!(match_geofence(&gfs, 35.0, 139.0).is_none());
        assert!(match_geofence(&gfs, f64::NAN, 121.47371).is_none());
        assert!(match_geofence(&gfs, 31.23042, f64::INFINITY).is_none());
    }
}
