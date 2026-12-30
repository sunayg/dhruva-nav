// SPDX-License-Identifier: GPL-3.0-or-later

//! Pick: the objects drawn under a point, for "what is this?" on a tap.
//!
//! Pick lists what the draw lists draw there, by the same rules
//! ([`crate::build`]): the finest cell whose coverage holds the point
//! (each cell's coverage read even-odd on its own; a cell without coverage
//! covers its bounds rectangle, ruling R7a), nothing where a raster
//! more detailed than that cell wins, and in that cell only the features
//! [`shown`] at this view (lookup, display category, SCAMIN).

use crate::build::{CLIP_MARGIN, Frame, Shown, UNITS_PER_PX, feature_index, sane_px_per_mm, shown};
use crate::tessellate::{self, P};
use crate::{CellContext, Library, S52Settings, view_scale};
use dhruva_core::{
    Bounds, LatLon, RasterClip, TileId, lonlat_to_world_px, norm_lon, world_px_to_lonlat,
};
use dhruva_s57::{Feature, Geometry, PACK_OVER_CM93_RANK, PreparedCell};

/// Most objects one pick lists.
const MAX_PICKED: usize = 50;
/// Deepest tile zoom the vector layer draws.
pub const MAX_TILE_ZOOM: u8 = 22;

/// The zoom of the vector tiles drawn at map zoom `zoom`: `round(zoom)`
/// kept in 0..=[`MAX_TILE_ZOOM`]. This mirrors the app's vector layer
/// (`app/lib/map/vector/vector_layer.dart`, `camera.zoom.round().clamp(0,
/// 22)`), so pick decides SCAMIN at the view the map shows (ruling R7b).
/// Both round halves away from zero. Not finite: 0.
pub fn tile_zoom(zoom: f64) -> u8 {
    if zoom.is_finite() {
        zoom.round().clamp(0.0, f64::from(MAX_TILE_ZOOM)) as u8
    } else {
        0
    }
}

/// Where to pick and how the chart is seen there.
#[derive(Clone, Debug, PartialEq)]
pub struct PickRequest {
    pub at: LatLon,
    /// The map's zoom, fractional (Web Mercator, 256 px tiles). The view
    /// scale is that of the tiles drawn at it ([`tile_zoom`]); `radius_px`
    /// is in pixels at this zoom.
    pub zoom: f64,
    /// How near a point or line must be, in pixels at `zoom`.
    pub radius_px: f32,
    /// Pixels per millimetre, as for the draw lists (SCAMIN depends on it).
    pub px_per_mm: f32,
    pub settings: S52Settings,
    /// Where raster charts win, each with its scale (as
    /// [`crate::VectorRequest::clip_out`]).
    pub clip_out: Vec<RasterClip>,
    /// The scale of each cell (as [`crate::VectorRequest::cell_scales`]).
    pub cell_scales: Vec<u32>,
    /// The folder rank of each cell (as `cell_ranks` of
    /// [`crate::build_draw_list_ranked`]; a missing one is `u32::MAX`).
    pub cell_ranks: Vec<u32>,
}

/// One object under the point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picked {
    /// Index into the `cells` given to [`pick`].
    pub cell: usize,
    /// Index into that cell's `cell.features`.
    pub feature: usize,
    /// For a sounding feature: the depth of the sounding hit (the nearest).
    pub depth_m: Option<f64>,
}

/// The objects drawn at `req.at`, from `cells` (coarse to fine, as for
/// [`crate::build_draw_list`]): points (soundings included) within
/// `radius_px`, then lines within `radius_px`, then areas holding the
/// point; within each, higher display priority first, then file order. At
/// most 50. Never panics on bad geometry or values.
pub fn pick(cells: &[&PreparedCell], req: &PickRequest, lib: &Library) -> Vec<Picked> {
    if !req.zoom.is_finite() || !req.at.lat.is_finite() || !req.at.lon.is_finite() {
        return Vec::new();
    }
    // The tile zoom sets the view scale (SCAMIN); the map's own zoom sets
    // how far a pixel reaches.
    let zoom = req.zoom;
    let z = tile_zoom(zoom);
    let tile = tile_at(req.at, z);
    let px_per_mm = sane_px_per_mm(req.px_per_mm);
    let fr = Frame::new(tile, px_per_mm);
    // World units (at zoom `z`) per pixel at `zoom`.
    let units_per_px = UNITS_PER_PX / 2f64.powf(zoom - f64::from(z));
    let Some(at) = fr.world_of(req.at) else {
        return Vec::new();
    };
    let radius = f64::from(req.radius_px).max(0.0) * units_per_px;

    // The finest cell whose coverage holds the point (ruling R7a: a cell
    // without coverage covers its bounds rectangle). A raster that wins
    // over it (each ring alone) is what is drawn there, so nothing is
    // picked; but a tile pack hides only CM93, so an ENC under a CM93 cell
    // it hides is still drawn, and asked, unless the pack's folder is above
    // the ENC's: then the pack is drawn over it.
    let holding = cells
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, c)| covers(&fr, c, at, req.at));
    let mut found = None;
    // The top folder of the packs met so far.
    let mut pack_rank = u32::MAX;
    for (index, cell) in holding {
        let scale = cell.cell.rank_scale();
        let cell_scale = req.cell_scales.get(index).copied().unwrap_or(scale);
        let cell_rank = req.cell_ranks.get(index).copied().unwrap_or(u32::MAX);
        if pack_rank < cell_rank {
            break;
        }
        let winners: Vec<&RasterClip> = req
            .clip_out
            .iter()
            .filter(|c| crate::build::wins(c, scale, cell_scale, cell_rank))
            .filter(|c| {
                c.rings
                    .iter()
                    .any(|r| inside(&fr, std::slice::from_ref(r), at))
            })
            .collect();
        if winners.is_empty() {
            found = Some((index, cell));
            break;
        }
        if winners.iter().any(|c| c.scale != PACK_OVER_CM93_RANK) {
            break;
        }
        pack_rank = winners.iter().map(|c| c.rank).fold(pack_rank, u32::min);
    }
    let Some((index, cell)) = found else {
        return Vec::new();
    };

    let ctx = CellContext::new(cell);
    let view = view_scale(tile, px_per_mm as f32);
    let near = around(z, at, radius);
    // (kind: 0 points, 1 lines, 2 areas; priority; file index; depth).
    let mut hits: Vec<(u8, u8, usize, Option<f64>)> = Vec::new();
    for f in cell.features_in(&near) {
        let Some(how) = shown(f, lib, &req.settings, &ctx, view) else {
            continue;
        };
        if let Some((kind, depth_m)) = hit(&fr, f, &how, at, radius) {
            hits.push((kind, how.priority(), feature_index(cell, f), depth_m));
        }
    }
    hits.sort_by_key(|&(kind, priority, i, _)| (kind, std::cmp::Reverse(priority), i));
    hits.truncate(MAX_PICKED);
    hits.into_iter()
        .map(|(_, _, feature, depth_m)| Picked {
            cell: index,
            feature,
            depth_m,
        })
        .collect()
}

/// The tile at zoom `z` that holds `p`.
fn tile_at(p: LatLon, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(p, z);
    let n = 2f64.powi(i32::from(z));
    let last = n - 1.0;
    TileId {
        z,
        x: (x / 256.0).floor().clamp(0.0, last) as u32,
        y: (y / 256.0).floor().clamp(0.0, last) as u32,
    }
}

/// Rings in world units, without points that are not finite, as the
/// builder draws them: all in one phase, once per world copy that reaches
/// the tile (so a ring across 180 degrees holds points on both sides).
fn world_rings(fr: &Frame, rings: &[Vec<LatLon>]) -> Vec<Vec<P>> {
    fr.world_paths(rings, CLIP_MARGIN)
}

/// Whether `rings`, read even-odd, hold the world point `at`.
fn inside(fr: &Frame, rings: &[Vec<LatLon>], at: P) -> bool {
    !rings.is_empty() && tessellate::inside(&world_rings(fr, rings), at)
}

/// Whether `cell` covers the world point `at` (`at_ll` in degrees): its
/// coverage, read even-odd, or its bounds box if it has no coverage or
/// covers nothing (a cell too wide for a ring: its band).
fn covers(fr: &Frame, cell: &PreparedCell, at: P, at_ll: LatLon) -> bool {
    if !cell.cell.coverage.is_empty() {
        return inside(fr, &cell.cell.coverage, at);
    }
    // A box is tested as a box, so one across 180 degrees or wider than
    // 180 needs no ring.
    cell.cell.bounds.contains(LatLon {
        lat: at_ll.lat,
        lon: norm_lon(at_ll.lon),
    })
}

/// The box `radius` world units (at zoom `z`) round `at`, in degrees.
fn around(z: u8, at: P, radius: f64) -> Bounds {
    let px = |v: f64| v / UNITS_PER_PX;
    let nw = world_px_to_lonlat(px(at[0] - radius), px(at[1] - radius), z);
    let se = world_px_to_lonlat(px(at[0] + radius), px(at[1] + radius), z);
    let (mut west, mut east) = (nw.lon, se.lon);
    if east - west >= 360.0 {
        (west, east) = (-180.0, 180.0);
    } else {
        if west < -180.0 {
            west += 360.0;
        }
        if east > 180.0 {
            east -= 360.0;
        }
    }
    Bounds {
        south: se.lat,
        west,
        north: nw.lat,
        east,
    }
}

/// Whether `f`, drawn as `how`, is hit at world point `at`: its kind
/// (0 point, 1 line, 2 area) and, for soundings, the nearest depth hit.
fn hit(fr: &Frame, f: &Feature, how: &Shown, at: P, radius: f64) -> Option<(u8, Option<f64>)> {
    match &f.geometry {
        Geometry::Point(p) => {
            let w = fr.world_of(*p)?;
            (dist(w, at) <= radius).then_some((0, None))
        }
        Geometry::Soundings(soundings) => {
            if !matches!(how, Shown::Soundings { .. }) {
                return None;
            }
            soundings
                .iter()
                .filter_map(|(p, depth_m)| Some((dist(fr.world_of(*p)?, at), *depth_m)))
                .filter(|(d, _)| *d <= radius)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, depth_m)| (0, Some(depth_m)))
        }
        Geometry::Line(parts) => world_rings(fr, parts)
            .iter()
            .any(|part| {
                part.windows(2)
                    .any(|w| segment_dist(at, w[0], w[1]) <= radius)
            })
            .then_some((1, None)),
        Geometry::Area(rings) => {
            tessellate::inside(&world_rings(fr, rings), at).then_some((2, None))
        }
    }
}

fn dist(a: P, b: P) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// Distance from `p` to the segment `a`–`b`.
fn segment_dist(p: P, a: P, b: P) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    let t = if len2 > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    dist(p, [a[0] + t * d[0], a[1] + t * d[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_to_a_segment() {
        assert_eq!(segment_dist([0.0, 1.0], [-1.0, 0.0], [1.0, 0.0]), 1.0);
        assert_eq!(segment_dist([3.0, 0.0], [-1.0, 0.0], [1.0, 0.0]), 2.0);
        assert_eq!(segment_dist([0.0, 2.0], [0.0, 0.0], [0.0, 0.0]), 2.0);
    }
}
