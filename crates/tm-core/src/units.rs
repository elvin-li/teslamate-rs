/// Shared unit conversion and geodesic helpers.
pub const KM_PER_MILE: f64 = 1.609_344;
const EARTH_RADIUS_M: f64 = 6_371_000.0;

#[inline]
pub fn miles_to_km(miles: f64) -> f64 {
    miles * KM_PER_MILE
}

#[inline]
pub fn mph_to_kmh(mph: f64) -> f64 {
    mph * KM_PER_MILE
}

#[inline]
pub fn round_1(val: f64) -> f64 {
    (val * 10.0).round() / 10.0
}

#[inline]
pub fn round_2(val: f64) -> f64 {
    (val * 100.0).round() / 100.0
}

/// Spherical haversine surface distance in meters between two WGS-84 coordinates.
pub fn haversine_meters(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    if !lat1.is_finite() || !lon1.is_finite() || !lat2.is_finite() || !lon2.is_finite() {
        return f64::INFINITY;
    }
    let d_lat = (lat2 - lat1).to_radians();
    let d_lon = (lon2 - lon1).to_radians();
    let r_lat1 = lat1.to_radians();
    let r_lat2 = lat2.to_radians();
    let a = (d_lat / 2.0).sin().powi(2)
        + r_lat1.cos() * r_lat2.cos() * (d_lon / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * a.clamp(0.0, 1.0).sqrt().asin()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haversine_returns_infinity_for_non_finite_coords() {
        assert_eq!(haversine_meters(f64::NAN, 0.0, 0.0, 0.0), f64::INFINITY);
        assert_eq!(haversine_meters(0.0, f64::INFINITY, 0.0, 0.0), f64::INFINITY);
        assert_eq!(haversine_meters(0.0, 0.0, f64::NEG_INFINITY, 0.0), f64::INFINITY);
        assert_eq!(haversine_meters(0.0, 0.0, 0.0, f64::NAN), f64::INFINITY);
    }
}
