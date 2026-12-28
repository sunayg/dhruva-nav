// SPDX-License-Identifier: GPL-3.0-or-later

//! The hazards of one map tile, cut to the finest chart.
//!
//! A tile is a Web Mercator tile at [`TILE_ZOOM`]. Each vector cell that
//! meets it covers a part of it (its `M_COVR`); the part a cell is judged
//! by is its coverage without the coverage of every strictly finer cell.
//! The cell's land, depth areas and dangers count only there, which is the
//! rule "the finest chart decides, place by place". Five sets come out:
//!
//! - `land`: vector land (`LNDARE`; areas, islets, lines) and fixed
//!   structures above the water (`STRUCTURES`);
//! - `shallow`: depth areas (`DEPARE`, `DRGARE`; the tag is `DRVAL1`,
//!   or -1 for ground that covers and uncovers),
//!   dangers (`UWTROC`, `WRECKS`, `OBSTRN`, submerged `STRUCTURES`) and soundings, each with its
//!   depth as the tag. Which are shallow depends on the depth asked;
//! - `gap`: places a vector chart covers but gives no depth for (no
//!   depth area, no land): not charted, so `unknown`. All of a tile where
//!   a chart could not be read is one;
//! - `uncovered`: places no vector chart covers;
//! - `base`: base-map land where no vector chart covers.
//!
//! Clear water is water in none of these (depth areas deep enough, land
//! and gaps are what is left), so nothing is clear by default.

use super::geom::*;
use super::source::{CellRef, ChartData, TileCells};
use dhruva_core::{Bounds, LatLon, TileId, tile_bounds, unwrap_lons};
use dhruva_s57::{Feature, Geometry};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The zoom of the tiles hazards are cut into (about 10 km at the equator).
pub const TILE_ZOOM: u8 = 12;
/// Smaller than this (m²), a piece left by cutting is a sliver of rounding
/// along a shared edge, not a place.
pub(crate) const SLIVER_M2: f64 = 50.0;

pub struct TileHaz {
    /// No vector chart covers any of the tile (open sea, far from charts).
    pub all_uncovered: bool,
    pub land: Region,
    pub shallow: Region,
    pub gap: Region,
    pub uncovered: Region,
    pub base: Region,
}

impl TileHaz {
    pub fn bytes(&self) -> usize {
        self.land.bytes()
            + self.shallow.bytes()
            + self.gap.bytes()
            + self.uncovered.bytes()
            + self.base.bytes()
            + 64
    }
}

/// A ring in this tile's longitudes (a ring across 180 degrees is moved by
/// a turn if need be). `None` for one too wide to mean anything.
fn ring_in_frame(pts: &[LatLon], mid: f64) -> Option<Ring> {
    if pts.len() < 3 {
        return None;
    }
    let un = unwrap_lons(pts, pts[0].lon);
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in &un {
        lo = lo.min(p.lon);
        hi = hi.max(p.lon);
    }
    // (`!(x < 180)` also refuses a NaN.)
    if hi - lo >= 180.0 || hi.is_nan() || lo.is_nan() {
        return None;
    }
    let shift = 360.0 * ((mid - (lo + hi) / 2.0) / 360.0).round();
    Some(un.iter().map(|p| [p.lon + shift, p.lat]).collect())
}

fn pt_in_frame(p: LatLon, mid: f64) -> Pt {
    [p.lon + 360.0 * ((mid - p.lon) / 360.0).round(), p.lat]
}

pub(crate) fn rings_in_frame(rings: &[Vec<LatLon>], mid: f64) -> Vec<Ring> {
    rings.iter().filter_map(|r| ring_in_frame(r, mid)).collect()
}

pub(crate) fn num(f: &Feature, key: &str) -> Option<f64> {
    f.attrs
        .get(key)
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

/// The depth a danger is given: `VALSOU`; when it has none, a danger that
/// dries or is awash (`WATLEV` 1, 2, 4, 5) is above every depth asked for,
/// and any other counts as 0 m.
fn danger_depth(f: &Feature) -> f64 {
    if let Some(v) = num(f, "VALSOU") {
        return v;
    }
    match num(f, "WATLEV") {
        Some(w) if [1.0, 2.0, 4.0, 5.0].contains(&w) => -1.0,
        _ => 0.0,
    }
}

/// The shallowest depth of a depth area: `DRVAL1`. One that covers and
/// uncovers (`WATLEV` 4: CM93's intertidal areas) dries, so it is above
/// every depth asked for, whatever depth it has or lacks. `None`: not known.
pub(crate) fn area_depth(f: &Feature) -> Option<f64> {
    let d = num(f, "DRVAL1");
    if num(f, "WATLEV") == Some(4.0) {
        return Some(d.unwrap_or(-1.0).min(-1.0));
    }
    d
}

/// Fixed structures a vessel can hit, as a point, a line or an area. With
/// a `VALSOU`, or a `WATLEV` of 3 (always under water), 4 (covers and
/// uncovers) or 5 (awash), one is a danger of that depth; with neither it
/// is taken as above water and counts as land. `BRIDGE` is left out (its
/// span is meant to be sailed under; its piers are `PILPNT`), and so are
/// buildings, cranes and landmarks, which stand on land.
pub(crate) const STRUCTURES: &[&str] = &[
    "OFSPLF", "PILPNT", "MORFAC", "SLCONS", "DAMCON", "FSHFAC", "PONTON", "PYLONS", "CAUSWY",
    "HULKES", "FLODOC", "GATCON", "FORSTC", "BCNCAR", "BCNISD", "BCNLAT", "BCNSAW", "BCNSPP",
];

/// The depth of a structure that is under water, `None` when it is above.
pub(crate) fn structure_depth(f: &Feature) -> Option<f64> {
    let under = num(f, "VALSOU").is_some()
        || num(f, "WATLEV").is_some_and(|w| [3.0, 4.0, 5.0].contains(&w));
    under.then(|| danger_depth(f))
}

/// The part of the tile `cell` covers, as clean shapes. A cell with no
/// `M_COVR` covers its bounding box; one that covers nothing, nothing.
fn cover_of(c: &CellRef, mid: f64, w: BBox, wrect: &Shapes) -> Shapes {
    let cell = &c.cell.cell;
    if cell.covers_nothing {
        return Vec::new();
    }
    let rings: Vec<Ring> = if cell.coverage.is_empty() {
        let b = cell.bounds;
        let (west, east) = if b.west <= b.east {
            (b.west, b.east)
        } else {
            (b.west, b.east + 360.0)
        };
        let shift = 360.0 * ((mid - (west + east) / 2.0) / 360.0).round();
        vec![rect([west + shift, b.south, east + shift, b.north])]
    } else {
        rings_in_frame(&cell.coverage, mid)
    };
    if rings.is_empty() || !bbox_meets(&bbox_of_rings(&rings), &w) {
        return Vec::new();
    }
    snap_to(intersection(&canon_even_odd(&rings), wrect), w)
}

/// Rings read even-odd as shapes (a ring inside a ring is a hole).
fn canon_even_odd(rings: &[Ring]) -> Shapes {
    normalize(rings)
}

/// What one cell gives inside its part `f` of the tile.
pub(crate) struct CellOut {
    land_polys: Vec<Vec<Ring>>,
    land_lines: Vec<Vec<Pt>>,
    land_points: Vec<Pt>,
    depth_polys: Vec<(Vec<Ring>, f64)>,
    points: Vec<(Pt, f64)>,
    lines: Vec<(Vec<Pt>, f64)>,
    pub charted: Vec<Shapes>,
}

pub(crate) fn extract(cell: &CellRef, mid: f64, b: &Bounds) -> CellOut {
    let mut out = CellOut {
        land_polys: Vec::new(),
        land_lines: Vec::new(),
        land_points: Vec::new(),
        depth_polys: Vec::new(),
        points: Vec::new(),
        lines: Vec::new(),
        charted: Vec::new(),
    };
    for feat in cell.cell.features_in(b) {
        match (feat.class.as_str(), &feat.geometry) {
            ("LNDARE", Geometry::Area(rings)) => {
                let r = rings_in_frame(rings, mid);
                if !r.is_empty() {
                    out.charted.push(canon(&r));
                    out.land_polys.push(r);
                }
            }
            ("LNDARE", Geometry::Line(parts)) => {
                for p in parts {
                    out.land_lines
                        .push(p.iter().map(|q| pt_in_frame(*q, mid)).collect());
                }
            }
            ("LNDARE", Geometry::Point(p)) => out.land_points.push(pt_in_frame(*p, mid)),
            ("DEPARE" | "DRGARE", Geometry::Area(rings)) => {
                // No depth (a damaged feature): not charted, so a gap.
                if let Some(d) = area_depth(feat) {
                    let r = rings_in_frame(rings, mid);
                    if !r.is_empty() {
                        out.charted.push(canon(&r));
                        out.depth_polys.push((r, d));
                    }
                }
            }
            ("UWTROC" | "WRECKS" | "OBSTRN", g) => {
                let d = danger_depth(feat);
                match g {
                    Geometry::Point(p) => out.points.push((pt_in_frame(*p, mid), d)),
                    Geometry::Area(rings) => {
                        let r = rings_in_frame(rings, mid);
                        if !r.is_empty() {
                            out.depth_polys.push((r, d));
                        }
                    }
                    Geometry::Line(parts) => {
                        for p in parts {
                            out.lines
                                .push((p.iter().map(|q| pt_in_frame(*q, mid)).collect(), d));
                        }
                    }
                    Geometry::Soundings(_) => {}
                }
            }
            (class, g) if STRUCTURES.contains(&class) => {
                let under = structure_depth(feat);
                match g {
                    Geometry::Point(p) => match under {
                        Some(d) => out.points.push((pt_in_frame(*p, mid), d)),
                        None => out.land_points.push(pt_in_frame(*p, mid)),
                    },
                    Geometry::Area(rings) => {
                        let r = rings_in_frame(rings, mid);
                        if !r.is_empty() {
                            match under {
                                Some(d) => out.depth_polys.push((r, d)),
                                None => out.land_polys.push(r),
                            }
                        }
                    }
                    Geometry::Line(parts) => {
                        for p in parts {
                            let l: Vec<Pt> = p.iter().map(|q| pt_in_frame(*q, mid)).collect();
                            match under {
                                Some(d) => out.lines.push((l, d)),
                                None => out.land_lines.push(l),
                            }
                        }
                    }
                    Geometry::Soundings(_) => {}
                }
            }
            ("SOUNDG", Geometry::Soundings(s)) => {
                for (p, d) in s {
                    if d.is_finite() {
                        out.points.push((pt_in_frame(*p, mid), *d));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Which cell decides where, in one window.
pub(crate) struct Judged {
    /// Each cell (an index) with the part of the window it is judged by,
    /// the finest first. Cells of equal rank may overlap.
    pub parts: Vec<(usize, Shapes)>,
    /// What the cells cover together, and the rest of the window.
    pub covered: Shapes,
    pub uncovered: Shapes,
    /// Cells whose coverage could not be read.
    pub bad: Vec<usize>,
}

/// Splits the window `w` (longitudes round `mid`; `wrect` is `w` as shapes)
/// between `cells`: the finest chart decides, place by place. When `stop`
/// says so it ends early, and what it gives then must not be used.
pub(crate) fn judge(
    cells: &[CellRef],
    mid: f64,
    w: BBox,
    wrect: &Shapes,
    stop: &dyn Fn() -> bool,
) -> Judged {
    // Phase 1: what each cell covers here. A cell that cannot be read is
    // dropped: its area counts as not covered.
    struct Cov {
        idx: usize,
        rank: u64,
        shapes: Shapes,
    }
    let mut covs: Vec<Cov> = Vec::new();
    let mut bad = Vec::new();
    for (idx, c) in cells.iter().enumerate() {
        if stop() {
            break;
        }
        let got = catch_unwind(AssertUnwindSafe(|| cover_of(c, mid, w, wrect)));
        match got {
            Ok(shapes) if !shapes.is_empty() => covs.push(Cov {
                idx,
                rank: c.rank,
                shapes,
            }),
            Ok(_) => {}
            Err(_) => {
                eprintln!("dhruva: chart-query: cell {} skipped (bad data)", c.name);
                bad.push(idx);
            }
        }
    }
    covs.sort_by_key(|c| std::cmp::Reverse(c.rank));

    // Phase 2: the part of the tile each cell is judged by.
    let mut finer: Shapes = Vec::new();
    let mut judged: Vec<(usize, Shapes)> = Vec::new();
    let mut i = 0;
    while i < covs.len() && !stop() {
        let rank = covs[i].rank;
        let mut j = i;
        while j < covs.len() && covs[j].rank == rank {
            j += 1;
        }
        for c in &covs[i..j] {
            if stop() {
                break;
            }
            let f = if finer.is_empty() {
                c.shapes.clone()
            } else {
                snap_to(drop_small(difference(&c.shapes, &finer), SLIVER_M2), w)
            };
            if !f.is_empty() {
                judged.push((c.idx, f));
            }
        }
        let mut all: Vec<&Shapes> = covs[i..j].iter().map(|c| &c.shapes).collect();
        all.push(&finer);
        finer = snap_to(union(&all), w);
        i = j;
    }
    let covered = finer;
    let uncovered = drop_small(difference(wrect, &covered), SLIVER_M2);
    Judged {
        parts: judged,
        covered,
        uncovered,
        bad,
    }
}

/// Builds the hazards of `id` from the charts of `data`.
pub fn build_tile(data: &dyn ChartData, id: TileId) -> TileHaz {
    let b = tile_bounds(id);
    let w: BBox = [b.west, b.south, b.east, b.north];
    let mid = (b.west + b.east) / 2.0;
    let wrect = normalize(&[rect(w)]);
    let TileCells { cells, failed } = data.tile_cells(id);

    let Judged {
        parts: judged,
        uncovered,
        bad,
        ..
    } = judge(&cells, mid, w, &wrect, &|| false);
    for idx in &bad {
        data.bad_cell(&cells[*idx].name);
    }
    // A chart here could not be read. A coarser one may show deep water
    // where it shows a danger, so no water in this tile is clear.
    let mut unread = !failed.is_empty() || !bad.is_empty();

    // Phase 3: each cell's features inside its part.
    let mut land = RegionBuilder::default();
    let mut shallow = RegionBuilder::default();
    let mut gap_shapes: Vec<Shapes> = Vec::new();
    for (idx, f) in &judged {
        let cell = &cells[*idx];
        let full = is_rect(f, w);
        let fbox = shapes_bbox(f);
        let got = catch_unwind(AssertUnwindSafe(|| extract(cell, mid, &b)));
        let Ok(out) = got else {
            // Unreadable features: the cell's part is not charted.
            eprintln!("dhruva: chart-query: cell {} skipped (bad data)", cell.name);
            data.bad_cell(&cell.name);
            unread = true;
            continue;
        };
        let inside = |p: Pt| {
            p[0] >= w[0]
                && p[0] <= w[2]
                && p[1] >= w[1]
                && p[1] <= w[3]
                && (full || shapes_contain(f, p))
        };
        let clip = |rings: &[Ring]| clip_area(rings, f, &fbox, w, full);
        for r in &out.land_polys {
            let s = clip(r);
            land.add_shapes(&s, 0.0);
        }
        for l in &out.land_lines {
            add_inside_line(&mut land, l, 0.0, w, f, full);
        }
        for p in &out.land_points {
            if inside(*p) {
                land.add_point(*p, 0.0);
            }
        }
        for (r, d) in &out.depth_polys {
            let s = clip(r);
            shallow.add_shapes(&s, *d);
        }
        for (p, d) in &out.points {
            if inside(*p) {
                shallow.add_point(*p, *d);
            }
        }
        for (l, d) in &out.lines {
            add_inside_line(&mut shallow, l, *d, w, f, full);
        }
        // Water in the part that has no depth area and is not land.
        let charted = if out.charted.is_empty() {
            Vec::new()
        } else {
            union(&out.charted.iter().collect::<Vec<_>>())
        };
        gap_shapes.push(drop_small(difference(f, &charted), SLIVER_M2));
    }

    // The base map counts only where no vector chart covers.
    let mut base = RegionBuilder::default();
    if !uncovered.is_empty() {
        let polys = data.base_land(&b);
        // A base-map polygon is as wide as a continent, so it is not cut by
        // the width rule of chart features; it is tried a turn either side
        // of where its file has it, and kept where it meets the tile.
        let mut shapes: Vec<Shapes> = Vec::new();
        for p in &polys {
            for turn in [-360.0, 0.0, 360.0] {
                let rings: Vec<Ring> = p
                    .iter()
                    .filter(|r| r.len() >= 3)
                    .map(|r| r.iter().map(|q| [q.lon + turn, q.lat]).collect())
                    .collect();
                if !rings.is_empty() && bbox_meets(&bbox_of_rings(&rings), &w) {
                    shapes.push(canon(&rings));
                }
            }
        }
        if !shapes.is_empty() {
            let u = union(&shapes.iter().collect::<Vec<_>>());
            base.add_shapes(&drop_small(intersection(&u, &uncovered), SLIVER_M2), 0.0);
        }
    }

    if unread {
        gap_shapes = vec![wrect.clone()];
    }
    let mut gap = RegionBuilder::default();
    for g in &gap_shapes {
        gap.add_shapes(g, 0.0);
    }
    let mut unc = RegionBuilder::default();
    unc.add_shapes(&uncovered, 0.0);
    let all_uncovered = is_rect(&uncovered, w);
    TileHaz {
        all_uncovered,
        land: land.finish(),
        shallow: shallow.finish(),
        gap: gap.finish(),
        uncovered: unc.finish(),
        base: base.finish(),
    }
}

/// The part of an area (rings read even-odd) inside the cell's part `f` of
/// the window `w`. `fbox` is the box of `f`; `full`: `f` is all of `w`.
pub(crate) fn clip_area(rings: &[Ring], f: &Shapes, fbox: &BBox, w: BBox, full: bool) -> Shapes {
    let bb = bbox_of_rings(rings);
    if !bbox_meets(&bb, fbox) {
        return Vec::new();
    }
    if full && bb[0] >= w[0] && bb[2] <= w[2] && bb[1] >= w[1] && bb[3] <= w[3] {
        // Whole inside the window and the cell: no cutting.
        return vec![rings.to_vec()];
    }
    intersection(&canon(rings), f)
}

/// The part of segment `a`-`b` inside the box `w`, as the two ends of the
/// piece (`None` when it misses the box).
fn clip_to_box(a: Pt, b: Pt, w: BBox) -> Option<(Pt, Pt)> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-dx, a[0] - w[0]),
        (dx, w[2] - a[0]),
        (-dy, a[1] - w[1]),
        (dy, w[3] - a[1]),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    if t0 > t1 {
        return None;
    }
    Some((
        [a[0] + t0 * dx, a[1] + t0 * dy],
        [a[0] + t1 * dx, a[1] + t1 * dy],
    ))
}

/// Where along `a`-`b` (0 to 1) it crosses the edges of the rings of `f`.
fn crossings(a: Pt, b: Pt, f: &Shapes, out: &mut Vec<f64>) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    for ring in f.iter().flatten() {
        for i in 0..ring.len() {
            let (c, d) = (ring[i], ring[(i + 1) % ring.len()]);
            let (ex, ey) = (d[0] - c[0], d[1] - c[1]);
            let den = dx * ey - dy * ex;
            if den == 0.0 {
                continue;
            }
            let t = ((c[0] - a[0]) * ey - (c[1] - a[1]) * ex) / den;
            let u = ((c[0] - a[0]) * dy - (c[1] - a[1]) * dx) / den;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                out.push(t);
            }
        }
    }
}

/// A line's pieces that lie inside the tile `w` and the cell's part `f`
/// (`full`: the part is the whole tile). Each segment is cut at the tile and
/// at the part's edges, however long it is, and a piece is judged by its
/// middle, so a line along a chart edge is kept in the finer chart only.
fn add_inside_line(r: &mut RegionBuilder, pts: &[Pt], tag: f64, w: BBox, f: &Shapes, full: bool) {
    let inside = |p: Pt| full || shapes_contain(f, p);
    cut_line(pts, w, f, full, inside, |piece| r.add_line(piece, tag));
}

/// Gives `emit` the pieces of [`add_inside_line`], each two points (one for
/// a line of one point). `inside` says if a place in `w` is in the part.
pub(crate) fn cut_line(
    pts: &[Pt],
    w: BBox,
    f: &Shapes,
    full: bool,
    inside: impl Fn(Pt) -> bool,
    mut emit: impl FnMut(&[Pt]),
) {
    let inside_pt =
        |p: Pt| p[0] >= w[0] && p[0] <= w[2] && p[1] >= w[1] && p[1] <= w[3] && inside(p);
    if pts.len() == 1 && inside_pt(pts[0]) {
        emit(&[pts[0]]);
    }
    for seg in pts.windows(2) {
        let Some((a, b)) = clip_to_box(seg[0], seg[1], w) else {
            continue;
        };
        if full {
            emit(&[a, b]);
            continue;
        }
        let mut ts = vec![0.0, 1.0];
        crossings(a, b, f, &mut ts);
        ts.sort_by(f64::total_cmp);
        let at = |t: f64| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
        for pair in ts.windows(2) {
            let mid = at((pair[0] + pair[1]) / 2.0);
            if inside_pt(mid) {
                emit(&[at(pair[0]), at(pair[1])]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_s57::{CellSource, PreparedCell, S57Cell};
    use std::cell::Cell;
    use std::sync::Arc;

    #[test]
    fn judging_ends_when_told_to() {
        let w: BBox = [0.0, 0.0, 1.0, 1.0];
        let at = |lat: f64, lon: f64| LatLon { lat, lon };
        let ring = vec![at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)];
        let cell = |rank| CellRef {
            name: "A".into(),
            rank,
            cell: Arc::new(PreparedCell::new(S57Cell {
                name: "A".into(),
                edition: 1,
                update: 0,
                issue_date: String::new(),
                compilation_scale: 1,
                bounds: Bounds {
                    south: 0.0,
                    west: 0.0,
                    north: 1.0,
                    east: 1.0,
                },
                coverage: vec![ring.clone()],
                features: Vec::new(),
                covers_nothing: false,
                update_issues: Vec::new(),
                source: CellSource::S57,
                areas: Vec::new(),
            })),
        };
        let cells = [cell(2), cell(1)];
        let wrect = normalize(&[rect(w)]);
        assert_eq!(judge(&cells, 0.5, w, &wrect, &|| false).parts.len(), 1);
        let asked = Cell::new(0);
        let stop = || {
            asked.set(asked.get() + 1);
            true
        };
        assert!(judge(&cells, 0.5, w, &wrect, &stop).parts.is_empty());
        // Before the first cell; then there is nothing left to judge.
        assert_eq!(asked.get(), 1);
    }
}
