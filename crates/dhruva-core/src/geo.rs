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
    /// The raster chart's scale, 1:N, or for a tile pack the rank that cuts
    /// CM93 only.
    pub scale: u32,
    /// The raster chart's real scale, 1:N.
    pub chart_scale: u32,
    /// The raster chart is far too rough for the tile's zoom: it cuts a CM93
    /// cell only when it is finer than the cell's level (`chart_scale` below
    /// the cell's scale). A folder put above the cell's (a smaller `rank`)
    /// still wins.
    pub rough: bool,
    /// The raster chart's folder rank (0 is the top; `u32::MAX` when no
    /// order is kept). It cuts only vector cells whose own rank is not
    /// smaller: a raster chart below a cell's folder never cuts it.
    pub rank: u32,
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

    /// Width in degrees of longitude, `0..=360`.
    pub fn lon_span_deg(&self) -> f64 {
        let d = if self.west <= self.east {
            self.east - self.west
        } else {
            self.east - self.west + 360.0
        };
        d.clamp(0.0, 360.0)
    }

    /// The smallest box (`west > east` allowed) holding both. When the
    /// boxes are apart, the shorter way round is taken.
    pub fn union(&self, o: &Bounds) -> Bounds {
        let south = self.south.min(o.south);
        let north = self.north.max(o.north);
        let a0 = self.west;
        let a1 = a0 + self.lon_span_deg();
        let b_w = o.west;
        let b_span = o.lon_span_deg();
        let mut best: Option<(f64, f64)> = None;
        for k in [-360.0, 0.0, 360.0] {
            let (b0, b1) = (b_w + k, b_w + k + b_span);
            let (lo, hi) = (a0.min(b0), a1.max(b1));
            if best.is_none_or(|(l, h)| hi - lo < h - l) {
                best = Some((lo, hi));
            }
        }
        let (lo, hi) = best.unwrap_or((a0, a1));
        if hi - lo >= 360.0 {
            return Bounds {
                south,
                west: -180.0,
                north,
                east: 180.0,
            };
        }
        let east = if (hi - 180.0).rem_euclid(360.0) == 0.0 {
            180.0
        } else {
            norm_lon(hi)
        };
        Bounds {
            south,
            west: norm_lon(lo),
            north,
            east,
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

    /// Whether the two boxes overlap by more than a strip: their common
    /// part is more than `frac` of this box's height and of its width.
    /// Boxes that only touch do not.
    pub fn overlaps_by_more_than(&self, o: &Bounds, frac: f64) -> bool {
        let height = self.north.min(o.north) - self.south.max(o.south);
        let mut width = 0.0;
        for (a0, a1) in self.lon_ranges() {
            for (b0, b1) in o.lon_ranges() {
                if a0 <= a1 && b0 <= b1 {
                    width += (a1.min(b1) - a0.max(b0)).max(0.0);
                }
            }
        }
        height > frac * (self.north - self.south) && width > frac * self.lon_span_deg()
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

/// Longitude moved by whole turns into `[-180, 180)`. A value that is not
/// finite is returned unchanged.
pub fn norm_lon(lon: f64) -> f64 {
    if !lon.is_finite() {
        return lon;
    }
    let v = (lon + 180.0).rem_euclid(360.0) - 180.0;
    // rem_euclid can round up to exactly 360 for tiny negative inputs.
    if v >= 180.0 { -180.0 } else { v }
}

/// Moves `lon` by whole turns to within 180 degrees of `reference`.
fn nearest_turn(reference: f64, lon: f64) -> f64 {
    let d = lon - reference;
    if d.is_finite() {
        lon - 360.0 * (d / 360.0).round()
    } else {
        lon
    }
}

/// Follows a run of points across 180 degrees: the first point is moved by
/// whole turns to within 180 degrees of `reference_lon`, each later point to
/// within 180 degrees of the one before it. The result may leave
/// `[-180, 180]`.
pub fn unwrap_lons(points: &[LatLon], reference_lon: f64) -> Vec<LatLon> {
    let mut prev = reference_lon;
    points
        .iter()
        .map(|p| {
            let lon = nearest_turn(prev, p.lon);
            prev = lon;
            LatLon { lat: p.lat, lon }
        })
        .collect()
}

/// Even-odd point-in-rings test with longitude as x, correct across 180
/// degrees. Each ring is unwrapped from its own first point and tests `p` at
/// `p.lon + k * 360` for the k in -1..=1 that puts it inside that ring's
/// longitude range. An open ring is closed implicitly.
pub fn rings_contain(rings: &[Vec<LatLon>], p: LatLon) -> bool {
    let mut inside = false;
    for ring in rings {
        let Some(first) = ring.first() else { continue };
        let pts = unwrap_lons(ring, first.lon);
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for q in &pts {
            lo = lo.min(q.lon);
            hi = hi.max(q.lon);
        }
        let Some(x) = [-1.0, 0.0, 1.0]
            .iter()
            .map(|k| p.lon + k * 360.0)
            .find(|x| *x >= lo && *x <= hi)
        else {
            continue;
        };
        let mut j = pts.len() - 1;
        let mut ring_in = false;
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[j]);
            if (a.lat > p.lat) != (b.lat > p.lat)
                && x < (b.lon - a.lon) * (p.lat - a.lat) / (b.lat - a.lat) + a.lon
            {
                ring_in = !ring_in;
            }
            j = i;
        }
        inside ^= ring_in;
    }
    inside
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

#[cfg(test)]
mod wrap_tests {
    use super::*;

    fn ll(lat: f64, lon: f64) -> LatLon {
        LatLon { lat, lon }
    }

    fn square(lat0: f64, lat1: f64) -> Vec<LatLon> {
        vec![
            ll(lat0, 179.9),
            ll(lat0, -179.9),
            ll(lat1, -179.9),
            ll(lat1, 179.9),
        ]
    }

    #[test]
    fn norm_lon_ranges() {
        assert_eq!(norm_lon(180.0), -180.0);
        assert!((norm_lon(190.0) + 170.0).abs() < 1e-9);
        assert_eq!(norm_lon(-540.0), -180.0);
        assert_eq!(norm_lon(10.0), 10.0);
        assert!(norm_lon(f64::NAN).is_nan());
        assert_eq!(norm_lon(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn unwrap_lons_continuous() {
        let pts = [ll(0.0, 179.9), ll(0.0, -179.9), ll(0.0, -179.8)];
        let out = unwrap_lons(&pts, 179.9);
        let lons: Vec<f64> = out.iter().map(|p| p.lon).collect();
        for (a, b) in lons.iter().zip([179.9, 180.1, 180.2]) {
            assert!((a - b).abs() < 1e-9, "{lons:?}");
        }
    }

    #[test]
    fn unwrap_lons_first_point_near_reference() {
        let out = unwrap_lons(&[ll(0.0, -179.0)], 181.0);
        assert!((out[0].lon - 181.0).abs() < 1e-9);
        assert!(unwrap_lons(&[], 0.0).is_empty());
    }

    #[test]
    fn union_across_180() {
        let a = Bounds {
            south: 0.0,
            west: 179.0,
            north: 1.0,
            east: 179.5,
        };
        let b = Bounds {
            south: -1.0,
            west: -179.5,
            north: 0.5,
            east: -179.0,
        };
        let u = a.union(&b);
        assert_eq!((u.west, u.east), (179.0, -179.0));
        assert_eq!((u.south, u.north), (-1.0, 1.0));
        let c = Bounds {
            south: 0.0,
            west: 10.0,
            north: 1.0,
            east: 20.0,
        };
        let d = Bounds {
            south: 0.0,
            west: 30.0,
            north: 1.0,
            east: 40.0,
        };
        let u = c.union(&d);
        assert_eq!((u.west, u.east), (10.0, 40.0));
    }

    #[test]
    fn union_with_wrapped_and_span() {
        let a = Bounds {
            south: 0.0,
            west: 170.0,
            north: 1.0,
            east: -170.0,
        };
        let b = Bounds {
            south: 0.0,
            west: 175.0,
            north: 1.0,
            east: 178.0,
        };
        let u = a.union(&b);
        assert_eq!((u.west, u.east), (170.0, -170.0));
        assert!((a.lon_span_deg() - 20.0).abs() < 1e-9);
        let w = Bounds {
            south: 0.0,
            west: -180.0,
            north: 1.0,
            east: 180.0,
        };
        assert_eq!(w.lon_span_deg(), 360.0);
        let p = Bounds {
            south: 0.0,
            west: 5.0,
            north: 1.0,
            east: 5.0,
        };
        assert_eq!(p.lon_span_deg(), 0.0);
    }

    #[test]
    fn overlaps_by_more_than_a_strip() {
        let b = |south, west, north, east| Bounds {
            south,
            west,
            north,
            east,
        };
        let a = b(0.0, 0.0, 1.0, 1.0);
        let over = |o: Bounds| a.overlaps_by_more_than(&o, 0.05);
        assert!(!over(b(0.0, 1.0, 1.0, 2.0)));
        assert!(!over(b(0.0, 0.96, 1.0, 2.0)));
        assert!(over(b(0.0, 0.9, 1.0, 2.0)));
        assert!(!over(b(0.96, 0.0, 2.0, 1.0)));
        assert!(!over(b(2.0, 0.0, 3.0, 1.0)));
        assert!(over(a));
        // Across 180 degrees, either piece.
        let w = b(0.0, 179.0, 1.0, -179.0);
        assert!(w.overlaps_by_more_than(&b(0.0, -179.5, 1.0, -178.0), 0.05));
        assert!(w.overlaps_by_more_than(&b(0.0, 178.0, 1.0, 179.5), 0.05));
        assert!(w.overlaps_by_more_than(&w, 0.99));
        assert!(!w.overlaps_by_more_than(&b(0.0, -179.0, 1.0, -178.0), 0.05));
    }

    #[test]
    fn rings_contain_across_180() {
        let rings = vec![square(-17.0, -16.0)];
        assert!(rings_contain(&rings, ll(-16.5, 179.95)));
        assert!(rings_contain(&rings, ll(-16.5, -179.95)));
        assert!(!rings_contain(&rings, ll(-16.5, 0.0)));
        assert!(!rings_contain(&rings, ll(-16.5, 179.8)));
    }

    #[test]
    fn rings_contain_hole() {
        let hole = vec![
            ll(-16.6, 179.98),
            ll(-16.6, -179.98),
            ll(-16.4, -179.98),
            ll(-16.4, 179.98),
        ];
        let rings = vec![square(-17.0, -16.0), hole];
        assert!(!rings_contain(&rings, ll(-16.5, 180.0)));
        assert!(rings_contain(&rings, ll(-16.9, 180.0)));
    }

    #[test]
    fn rings_contain_plain_and_degenerate() {
        let r = vec![vec![ll(0.0, 0.0), ll(0.0, 10.0), ll(10.0, 10.0)]]; // open
        assert!(rings_contain(&r, ll(2.0, 8.0)));
        assert!(!rings_contain(&r, ll(8.0, 2.0)));
        assert!(!rings_contain(&[], ll(0.0, 0.0)));
        assert!(!rings_contain(&[vec![]], ll(0.0, 0.0)));
    }
}
