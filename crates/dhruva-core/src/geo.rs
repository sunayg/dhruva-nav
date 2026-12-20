// SPDX-License-Identifier: GPL-3.0-or-later

use serde::{Deserialize, Serialize};

/// Earth radius in nautical miles.
const EARTH_RADIUS_NM: f64 = 3440.065;
/// Metres per nautical mile.
pub const M_PER_NM: f64 = 1852.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

/// Where a raster chart covers, with its scale: vector charts strictly
/// coarser than `scale` do not draw inside `rings` (the raster chart is
/// more detailed there). Shared by the chart catalog and the S-52 builder.
#[derive(Clone, Debug, PartialEq)]
pub struct RasterClip {
    /// The raster chart's scale, 1:N.
    pub scale: u32,
    /// Rings of lat/lon, closed whether or not the first point is repeated.
    pub rings: Vec<Vec<LatLon>>,
}

/// Axis-aligned lat/lon box. `west > east` means the box crosses 180 degrees.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Bounds {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

impl Bounds {
    /// Longitude intervals (west <= east) covering this box, split at 180.
    fn lon_ranges(&self) -> [(f64, f64); 2] {
        if self.west <= self.east {
            [(self.west, self.east), (1.0, 0.0)] // second is empty
        } else {
            [(self.west, 180.0), (-180.0, self.east)]
        }
    }

    pub fn intersects(&self, o: &Bounds) -> bool {
        if self.south > o.north || o.south > self.north {
            return false;
        }
        self.lon_ranges().iter().any(|&(a0, a1)| {
            a0 <= a1
                && o.lon_ranges()
                    .iter()
                    .any(|&(b0, b1)| b0 <= b1 && a0 <= b1 && b0 <= a1)
        })
    }

    pub fn contains(&self, p: LatLon) -> bool {
        p.lat >= self.south
            && p.lat <= self.north
            && self
                .lon_ranges()
                .iter()
                .any(|&(a, b)| a <= b && p.lon >= a && p.lon <= b)
    }
}

/// Great-circle distance in nautical miles (haversine).
pub fn distance_nm(a: LatLon, b: LatLon) -> f64 {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dp = p2 - p1;
    let dl = (b.lon - a.lon).to_radians();
    let h = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_NM * h.sqrt().min(1.0).asin()
}

/// Initial true bearing from `a` to `b`, in degrees, 0 <= x < 360.
pub fn bearing_deg(a: LatLon, b: LatLon) -> f64 {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dl = (b.lon - a.lon).to_radians();
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    let deg = y.atan2(x).to_degrees().rem_euclid(360.0);
    if deg >= 360.0 { 0.0 } else { deg }
}

/// Point reached from `from` going `dist_nm` along the initial `bearing_deg`.
pub fn destination(from: LatLon, bearing_deg: f64, dist_nm: f64) -> LatLon {
    let d = dist_nm / EARTH_RADIUS_NM;
    let th = bearing_deg.to_radians();
    let p1 = from.lat.to_radians();
    let l1 = from.lon.to_radians();
    let p2 = (p1.sin() * d.cos() + p1.cos() * d.sin() * th.cos())
        .clamp(-1.0, 1.0)
        .asin();
    let l2 = l1 + (th.sin() * d.sin() * p1.cos()).atan2(d.cos() - p1.sin() * p2.sin());
    let lon = (l2.to_degrees() + 540.0).rem_euclid(360.0) - 180.0;
    LatLon {
        lat: p2.to_degrees(),
        lon,
    }
}

/// Signed distance of `pos` from the great circle `from`->`to`; positive = right of track.
pub fn cross_track_nm(from: LatLon, to: LatLon, pos: LatLon) -> f64 {
    let d13 = distance_nm(from, pos) / EARTH_RADIUS_NM;
    let t13 = bearing_deg(from, pos).to_radians();
    let t12 = bearing_deg(from, to).to_radians();
    (d13.sin() * (t13 - t12).sin()).clamp(-1.0, 1.0).asin() * EARTH_RADIUS_NM
}

/// Distance along the track `from`->`to` of the point nearest `pos`; negative if behind `from`.
pub fn along_track_nm(from: LatLon, to: LatLon, pos: LatLon) -> f64 {
    let d13 = distance_nm(from, pos) / EARTH_RADIUS_NM;
    let t13 = bearing_deg(from, pos).to_radians();
    let t12 = bearing_deg(from, to).to_radians();
    let dxt = (d13.sin() * (t13 - t12).sin()).clamp(-1.0, 1.0).asin();
    let dat = (d13.cos() / dxt.cos()).clamp(-1.0, 1.0).acos();
    let sign = if (t13 - t12).cos() < 0.0 { -1.0 } else { 1.0 };
    sign * dat * EARTH_RADIUS_NM
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ll(lat: f64, lon: f64) -> LatLon {
        LatLon { lat, lon }
    }
    #[test]
    fn one_degree_of_longitude_on_equator() {
        assert!((distance_nm(ll(0., 0.), ll(0., 1.)) - 60.04).abs() < 0.01);
    }
    #[test]
    fn bearings() {
        assert!((bearing_deg(ll(0., 0.), ll(1., 0.)) - 0.).abs() < 1e-9);
        assert!((bearing_deg(ll(0., 0.), ll(0., 1.)) - 90.).abs() < 1e-9);
        assert!((bearing_deg(ll(0., 0.), ll(0., -1.)) - 270.).abs() < 1e-9);
    }
    #[test]
    fn destination_round_trip() {
        let d = destination(ll(18.9, 72.8), 45., 10.);
        assert!((distance_nm(ll(18.9, 72.8), d) - 10.).abs() < 1e-6);
    }
    #[test]
    fn cross_track_sign() {
        assert!(cross_track_nm(ll(0., 0.), ll(1., 0.), ll(0.5, 0.01)) > 0.);
        assert!(cross_track_nm(ll(0., 0.), ll(1., 0.), ll(0.5, -0.01)) < 0.);
    }
    #[test]
    fn antimeridian_intersects() {
        let a = Bounds {
            south: -20.,
            west: 170.,
            north: -10.,
            east: -170.,
        };
        assert!(a.intersects(&Bounds {
            south: -15.,
            west: -175.,
            north: -14.,
            east: -174.
        }));
        assert!(!a.intersects(&Bounds {
            south: -15.,
            west: 0.,
            north: -14.,
            east: 1.
        }));
    }

    #[test]
    fn along_track_and_contains() {
        let at = along_track_nm(ll(0., 0.), ll(1., 0.), ll(0.5, 0.01));
        assert!((at - 30.0).abs() < 0.1);
        assert!(along_track_nm(ll(0., 0.), ll(1., 0.), ll(-0.5, 0.)) < 0.);
        let a = Bounds {
            south: -20.,
            west: 170.,
            north: -10.,
            east: -170.,
        };
        assert!(
            a.contains(ll(-15., 179.)) && a.contains(ll(-15., -175.)) && !a.contains(ll(-15., 0.))
        );
    }
}
