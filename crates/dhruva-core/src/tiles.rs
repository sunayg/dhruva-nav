// SPDX-License-Identifier: GPL-3.0-or-later

use crate::geo::{Bounds, LatLon};
use std::f64::consts::PI;

/// Web-Mercator latitude limit.
const MAX_LAT: f64 = 85.051_128_779_806_59;

/// Slippy-map tile, XYZ scheme (y grows southwards).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileId {
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

/// The offsets among `[-world, 0, world]`, in that order, for which the
/// span `[min_x + o, max_x + o]` meets `[view_min, view_max]`: the world
/// copies a shape needs on a tile.
pub fn wrap_offsets(min_x: f64, max_x: f64, world: f64, view_min: f64, view_max: f64) -> Vec<f64> {
    [-world, 0.0, world]
        .into_iter()
        .filter(|o| min_x + o <= view_max && max_x + o >= view_min)
        .collect()
}

fn world_size(z: u8) -> f64 {
    256.0 * (1u64 << z) as f64
}

/// Geographic bounds of a tile.
pub fn tile_bounds(t: TileId) -> Bounds {
    let n = (1u64 << t.z) as f64;
    let lon = |x: f64| x / n * 360.0 - 180.0;
    let lat = |y: f64| (PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
    Bounds {
        south: lat(t.y as f64 + 1.0),
        west: lon(t.x as f64),
        north: lat(t.y as f64),
        east: lon(t.x as f64 + 1.0),
    }
}

/// Lon/lat to world pixel coordinates at zoom `z` (256 px tiles, origin top-left).
pub fn lonlat_to_world_px(p: LatLon, z: u8) -> (f64, f64) {
    let s = world_size(z);
    let lat = p.lat.clamp(-MAX_LAT, MAX_LAT).to_radians();
    let x = (p.lon + 180.0) / 360.0 * s;
    let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / PI) / 2.0 * s;
    (x, y)
}

/// Inverse of [`lonlat_to_world_px`].
pub fn world_px_to_lonlat(x: f64, y: f64, z: u8) -> LatLon {
    let s = world_size(z);
    LatLon {
        lat: (PI * (1.0 - 2.0 * y / s)).sinh().atan().to_degrees(),
        lon: x / s * 360.0 - 180.0,
    }
}

/// Nearest zoom level for a chart scale denominator (559,082,264 is the z0 scale).
pub fn zoom_for_scale(scale: u32) -> u8 {
    let z = (559_082_264.0 / f64::from(scale.max(1))).log2().round();
    z.clamp(0.0, 22.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::LatLon;
    fn ll(lat: f64, lon: f64) -> LatLon {
        LatLon { lat, lon }
    }
    #[test]
    fn zoom0_bounds() {
        let b = tile_bounds(TileId { z: 0, x: 0, y: 0 });
        assert!((b.north - 85.0511).abs() < 1e-4 && b.west == -180. && b.east == 180.);
    }
    #[test]
    fn z1_ne_tile() {
        let b = tile_bounds(TileId { z: 1, x: 1, y: 0 });
        assert!(b.south.abs() < 1e-9 && b.west == 0.);
    }
    #[test]
    fn px_round_trip() {
        let p = ll(18.9, 72.8);
        let (x, y) = lonlat_to_world_px(p, 12);
        let q = world_px_to_lonlat(x, y, 12);
        assert!((p.lat - q.lat).abs() < 1e-9 && (p.lon - q.lon).abs() < 1e-9);
    }
    #[test]
    fn scale_to_zoom() {
        assert_eq!(zoom_for_scale(559_082_264), 0);
        assert_eq!(zoom_for_scale(17_061), 15);
    }
}

#[cfg(test)]
mod wrap_offset_tests {
    use super::wrap_offsets;

    #[test]
    fn wrap_offsets_z0() {
        assert_eq!(
            wrap_offsets(4000.0, 4200.0, 4096.0, 0.0, 4096.0),
            [-4096.0, 0.0]
        );
        assert_eq!(wrap_offsets(100.0, 200.0, 4096.0, 0.0, 4096.0), [0.0]);
        assert_eq!(
            wrap_offsets(-100.0, 50.0, 4096.0, 0.0, 4096.0),
            [0.0, 4096.0]
        );
    }
}
