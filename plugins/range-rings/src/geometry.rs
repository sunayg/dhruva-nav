// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Circles on the chart, as plain geometry. No SDK, so it builds and tests
//! on the host.

/// 1 nm = 1852 m.
pub const M_PER_NM: f64 = 1852.0;
/// Earth radius in nautical miles.
pub const EARTH_RADIUS_NM: f64 = 3440.065;
/// Points in one ring (the polyline repeats the first to close it).
pub const RING_POINTS: usize = 64;

/// A position in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pos {
    pub lat_deg: f64,
    pub lon_deg: f64,
}

/// `RING_POINTS` points on the circle of `radius_nm` around `centre`, the
/// first one due north, going clockwise. Great-circle maths on a sphere, so
/// it is right for any radius that fits on the chart.
///
/// Returns nothing for a radius that is not a positive, finite number.
pub fn ring_points(centre: Pos, radius_nm: f64) -> Vec<Pos> {
    if !radius_nm.is_finite() || radius_nm <= 0.0 {
        return Vec::new();
    }
    let angle = radius_nm / EARTH_RADIUS_NM; // angular distance, radians
    let lat = centre.lat_deg.to_radians();
    let lon = centre.lon_deg.to_radians();
    (0..RING_POINTS)
        .map(|i| {
            let bearing = std::f64::consts::TAU * i as f64 / RING_POINTS as f64;
            let lat2 = (lat.sin() * angle.cos() + lat.cos() * angle.sin() * bearing.cos())
                .clamp(-1.0, 1.0)
                .asin();
            let lon2 = lon
                + (bearing.sin() * angle.sin() * lat.cos())
                    .atan2(angle.cos() - lat.sin() * lat2.sin());
            Pos {
                lat_deg: lat2.to_degrees(),
                lon_deg: wrap_deg(lon2.to_degrees()),
            }
        })
        .collect()
}

/// A longitude brought into -180 to 180.
fn wrap_deg(lon_deg: f64) -> f64 {
    (lon_deg + 180.0).rem_euclid(360.0) - 180.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Haversine distance in metres, with the same sphere as `ring_points`.
    fn dist_m(a: Pos, b: Pos) -> f64 {
        let (la, lb) = (a.lat_deg.to_radians(), b.lat_deg.to_radians());
        let dlat = lb - la;
        let dlon = (b.lon_deg - a.lon_deg).to_radians();
        let h = (dlat / 2.0).sin().powi(2) + la.cos() * lb.cos() * (dlon / 2.0).sin().powi(2);
        2.0 * EARTH_RADIUS_NM * h.sqrt().asin() * M_PER_NM
    }

    const CENTRE: Pos = Pos {
        lat_deg: 50.0,
        lon_deg: -4.0,
    };

    #[test]
    fn one_nm_ring_is_1852_m_from_the_centre() {
        let ring = ring_points(CENTRE, 1.0);
        assert_eq!(ring.len(), RING_POINTS);
        for p in &ring {
            let d = dist_m(CENTRE, *p);
            assert!((d - 1852.0).abs() < 1.0, "point {p:?} is {d} m away");
        }
    }

    #[test]
    fn ten_nm_ring_is_18520_m_from_the_centre() {
        let ring = ring_points(CENTRE, 10.0);
        assert_eq!(ring.len(), RING_POINTS);
        for p in ring {
            let d = dist_m(CENTRE, p);
            assert!((d - 18_520.0).abs() < 1.0, "{d}");
        }
    }

    #[test]
    fn first_point_is_north_and_points_go_round() {
        let ring = ring_points(CENTRE, 1.0);
        assert!(ring[0].lat_deg > CENTRE.lat_deg);
        assert!((ring[0].lon_deg - CENTRE.lon_deg).abs() < 1e-9);
        // A quarter of the way round is due east of the centre.
        let east = ring[RING_POINTS / 4];
        assert!(east.lon_deg > CENTRE.lon_deg);
        assert!((east.lat_deg - CENTRE.lat_deg).abs() < 0.001);
    }

    #[test]
    fn longitude_stays_in_range_across_the_date_line() {
        let c = Pos {
            lat_deg: 10.0,
            lon_deg: 179.99,
        };
        let ring = ring_points(c, 5.0);
        assert_eq!(ring.len(), RING_POINTS);
        for p in ring {
            assert!((-180.0..=180.0).contains(&p.lon_deg), "{p:?}");
            assert!((dist_m(c, p) - 5.0 * 1852.0).abs() < 1.0);
        }
    }

    #[test]
    fn zero_or_bad_radius_gives_no_ring() {
        assert!(ring_points(CENTRE, 0.0).is_empty());
        assert!(ring_points(CENTRE, f64::NAN).is_empty());
        assert!(ring_points(CENTRE, -1.0).is_empty());
    }
}
