// SPDX-License-Identifier: GPL-3.0-or-later
//
// Ported from OpenCPN gui/src/cm93.cpp (commit bf400eb).
//
// Copyright (C) 2010 by David S. Register
//
// This program is free software; you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation; either version 2 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program; if not, see <https://www.gnu.org/licenses/>.

//! A parsed CM93 cell as an S-57 cell: geometry, the Mercator transform,
//! soundings and coverage (`BuildGeom`, 2543-2911; `Transform`, 2913-2927;
//! `CreateS57Obj`, 3180-3866).
//!
//! Two passes: the coverage areas first (each is a data area with its own
//! user offset), then the features.
//!
//! An offset is ground metres east and north. It becomes Mercator metres
//! (`/ cos(mid_lat)`, `OnOffSetSet`, 6565-6572) and is *added* to the CM93
//! Mercator position before the inverse to lat/lon, in the same space as
//! `Transform`. OpenCPN subtracts both X and Y (`cm93.cpp:2921-2922`), so
//! its positive X and Y move the chart west and south; Dhruva's offsets are
//! east and north. The chart's own WGS 84 shift is reported, never applied:
//! as the east/north offset that would apply it (OpenCPN subtracts it, so
//! the sign flips; Mercator metres times cos(mid_lat) give ground metres).

use crate::level::{Level, cell_origin};
use crate::mapping::{attributes, coverage_date, map_feature};
use crate::parse::{RawCell, RawObject, parse};
use crate::{Cm93Error, Dictionary};
use dhruva_core::{Bounds, LatLon, unwrap_lons};
use dhruva_s57::{CellArea, CellSource, Feature, Geometry, Prim, S57Cell, StrokePart};
use geo::{BooleanOps, Coord, LineString, MultiPolygon, Polygon};
use std::collections::{BTreeMap, HashSet};

/// Earth radius of CM93 Mercator, metres (`cm93.h:104`).
const RADIUS_M: f64 = 6_378_388.0;
/// Coverage band, degrees (north edge as in `cell_index`).
const LAT_MIN_DEG: f64 = -80.0;
const LAT_MAX_DEG: f64 = 79.99999;

/// Most points one cell may give out: area rings, lines, stroked runs,
/// soundings, points and coverage rings, counted per edge reference before
/// any is copied. An edge can be referenced many times, so a small file
/// could otherwise grow to billions of points. About 5 times the largest
/// real cell (780,000 points in the 2015 set).
pub const MAX_POINTS_PER_CELL: usize = 4_000_000;
/// Most coverage (`M_COVR`) areas in one cell (18 at most in the 2015 set).
pub const MAX_AREAS_PER_CELL: usize = 1024;
/// Most points in all the coverage areas' outer rings of one cell (1,949 at
/// most in the 2015 set).
pub const MAX_AREA_POINTS_PER_CELL: usize = 100_000;
/// Most ring points one cell may test to find which area each object is
/// in. Each object and sounding scans the rings, so many areas and many
/// soundings could otherwise run for hours (14.4 million at most in the
/// 2015 set).
pub const MAX_AREA_TESTS_PER_CELL: usize = 500_000_000;

/// What is left of a cell's limits while it is built.
struct Budget {
    points: usize,
    tests: usize,
}

impl Budget {
    fn new() -> Budget {
        Budget {
            points: MAX_POINTS_PER_CELL,
            tests: MAX_AREA_TESTS_PER_CELL,
        }
    }

    /// Take `n` points, or fail when the cell would give out too many.
    fn take(&mut self, n: usize) -> Result<(), Cm93Error> {
        match self.points.checked_sub(n) {
            Some(left) => {
                self.points = left;
                Ok(())
            }
            None => Err(Cm93Error::Corrupt(format!(
                "cell geometry is too large (over {MAX_POINTS_PER_CELL} points)"
            ))),
        }
    }

    /// Take `n` ring-point tests, or fail.
    fn test(&mut self, n: usize) -> Result<(), Cm93Error> {
        match self.tests.checked_sub(n) {
            Some(left) => {
                self.tests = left;
                Ok(())
            }
            None => Err(Cm93Error::Corrupt(
                "cell has too many coverage areas to place its objects".into(),
            )),
        }
    }
}

/// What `read_cell` needs to know about where a cell sits in its set.
pub struct ReadContext<'a> {
    pub dict: &'a Dictionary,
    pub level: Level,
    pub cell_index: u32,
    pub subcell: char,
    pub set_id: &'a str,
    /// Area key to (east_m, north_m); `(0.0, 0.0)` when none is set.
    pub offsets: &'a dyn Fn(&str) -> (f64, f64),
}

/// A cell read from a CM93 file.
#[derive(Debug, Clone)]
pub struct Cm93Cell {
    pub cell: S57Cell,
}

/// File units to lat/lon (`Transform`, 2913-2927, without the WGS 84 shift).
struct Transform {
    x0: f64,
    x_rate: f64,
    y0: f64,
    y_rate: f64,
}

impl Transform {
    fn new(cell: &RawCell) -> Result<Transform, Cm93Error> {
        let h = &cell.header;
        let mut dx = h.easting_max - h.easting_min;
        if dx < 0.0 {
            dx += RADIUS_M * 2.0 * std::f64::consts::PI; // one trip round
        }
        let tf = Transform {
            x0: h.easting_min,
            x_rate: dx / 65535.0,
            y0: h.northing_min,
            y_rate: (h.northing_max - h.northing_min) / 65535.0,
        };
        // Two finite header values can still overflow when subtracted.
        let far = tf.apply((65535, 65535));
        let near = tf.apply((0, 0));
        let ok = [
            tf.x_rate,
            tf.y_rate,
            tf.x0 + 65535.0 * tf.x_rate,
            tf.y0 + 65535.0 * tf.y_rate,
            far.lat,
            far.lon,
            near.lat,
            near.lon,
        ]
        .iter()
        .all(|v| v.is_finite());
        if ok {
            Ok(tf)
        } else {
            Err(Cm93Error::Corrupt("cell box does not fit the map".into()))
        }
    }

    fn apply(&self, p: (u16, u16)) -> LatLon {
        self.apply_shift(p, (0.0, 0.0))
    }

    /// With a Mercator shift (metres, added), as for a user offset.
    fn apply_shift(&self, (x, y): (u16, u16), (mx, my): (f64, f64)) -> LatLon {
        let vx = f64::from(x) * self.x_rate + self.x0 + mx;
        let vy = f64::from(y) * self.y_rate + self.y0 + my;
        merc_to_latlon(vx, vy)
    }
}

fn merc_to_latlon(vx: f64, vy: f64) -> LatLon {
    let lat = (2.0 * (vy / RADIUS_M).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees();
    LatLon {
        lat,
        lon: wrap_lon((vx / RADIUS_M).to_degrees()),
    }
}

/// Ground metres east and north to CM93 Mercator metres at `mid_lat`
/// (`OnOffSetSet`, 6565-6572): both are divided by `cos(mid_lat)`.
pub fn east_north_to_merc(east_m: f64, north_m: f64, mid_lat: f64) -> (f64, f64) {
    let c = mid_lat.to_radians().cos();
    (east_m / c, north_m / c)
}

/// The Mercator shift of an offset, or none when it is not a finite number.
fn safe_shift(east_m: f64, north_m: f64, mid_lat: f64) -> (f64, f64) {
    let (x, y) = east_north_to_merc(east_m, north_m, mid_lat);
    if x.is_finite() && y.is_finite() {
        (x, y)
    } else {
        (0.0, 0.0)
    }
}

/// An area's outer ring moved by an offset (east, north in ground metres),
/// the same way `read_cell` moves it. Used for the trial outline.
pub fn shifted_ring(area: &CellArea, east_m: f64, north_m: f64) -> Vec<LatLon> {
    let (mx, my) = safe_shift(east_m, north_m, area.mid_lat);
    if mx == 0.0 && my == 0.0 {
        return area.ring_raw.clone();
    }
    area.ring_raw
        .iter()
        .map(|p| {
            let vx = RADIUS_M * p.lon.to_radians();
            let vy = RADIUS_M
                * (std::f64::consts::FRAC_PI_4 + p.lat.to_radians() / 2.0)
                    .tan()
                    .ln();
            let q = merc_to_latlon(vx + mx, vy + my);
            if q.lat.is_finite() && q.lon.is_finite() {
                q
            } else {
                *p
            }
        })
        .collect()
}

/// A run of points in file units.
type Run = Vec<(u16, u16)>;

/// The data areas of a cell, in cell units, with their Mercator shifts.
struct AreaSet {
    rings: Vec<Vec<(u16, u16)>>,
    shifts: Vec<(f64, f64)>,
}

impl AreaSet {
    /// The area an object belongs to (`FindM_COVR_InWorkingSet`, 3870-3890):
    /// with one area, every object; otherwise the first area holding `at`.
    fn find(&self, at: Option<(f64, f64)>, b: &mut Budget) -> Result<Option<usize>, Cm93Error> {
        if self.rings.len() == 1 {
            return Ok(Some(0));
        }
        let Some((x, y)) = at else { return Ok(None) };
        for (i, r) in self.rings.iter().enumerate() {
            b.test(r.len())?;
            if inside(r, x, y) {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    fn shift(&self, area: Option<usize>) -> (f64, f64) {
        area.and_then(|i| self.shifts.get(i))
            .copied()
            .unwrap_or((0.0, 0.0))
    }
}

/// Even-odd point in polygon, in cell units.
fn inside(ring: &[(u16, u16)], x: f64, y: f64) -> bool {
    let mut inside = false;
    let Some(&last) = ring.last() else {
        return false;
    };
    let mut j = last;
    for &i in ring {
        let (xi, yi) = (f64::from(i.0), f64::from(i.1));
        let (xj, yj) = (f64::from(j.0), f64::from(j.1));
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Longitude into -180..180 (180 stays 180).
fn wrap_lon(lon: f64) -> f64 {
    let v = (lon + 180.0).rem_euclid(360.0) - 180.0;
    if v == -180.0 && lon > 0.0 { 180.0 } else { v }
}

/// Twice the signed area, lon as x: negative when clockwise. Follows
/// longitudes across 180.
fn signed_area(ring: &[LatLon]) -> f64 {
    let Some(first) = ring.first() else {
        return 0.0;
    };
    let pts = unwrap_lons(ring, first.lon);
    pts.windows(2)
        .map(|w| w[0].lon * w[1].lat - w[1].lon * w[0].lat)
        .sum()
}

/// The box round a run of points, followed from point to point so a run
/// across 180 gives `west > east`.
fn bounds_of<'a>(points: impl IntoIterator<Item = &'a LatLon>) -> Option<Bounds> {
    let mut it = points.into_iter();
    let first = it.next()?;
    let (mut south, mut north) = (first.lat, first.lat);
    let (mut west, mut east, mut prev) = (first.lon, first.lon, first.lon);
    for p in it {
        let mut lon = p.lon;
        if lon - prev > 180.0 {
            lon -= 360.0;
        } else if lon - prev < -180.0 {
            lon += 360.0;
        }
        south = south.min(p.lat);
        north = north.max(p.lat);
        west = west.min(lon);
        east = east.max(lon);
        prev = lon;
    }
    if east - west >= 360.0 {
        return Some(Bounds {
            south,
            west: -180.0,
            north,
            east: 180.0,
        });
    }
    let wrap = |l: f64| {
        if l < -180.0 {
            l + 360.0
        } else if l > 180.0 {
            l - 360.0
        } else {
            l
        }
    };
    Some(Bounds {
        south,
        west: wrap(west),
        north,
        east: wrap(east),
    })
}

/// The points of one edge reference, reversed when bit 15 is set. Bits 13
/// and 14 are ignored here (see `stroke_runs` for bit 13).
fn edge_points(cell: &RawCell, r: u16) -> Option<impl Iterator<Item = (u16, u16)> + '_> {
    let pts = cell.edges.get(usize::from(r & 0x1fff))?;
    let back = r & 0x8000 != 0;
    let it: Box<dyn Iterator<Item = (u16, u16)>> = if back {
        Box::new(pts.iter().rev().copied())
    } else {
        Box::new(pts.iter().copied())
    };
    Some(it)
}

/// The points an object's edge references give out, counted without
/// copying any. `keep` picks the references counted.
fn ref_points(cell: &RawCell, obj: &RawObject, keep: impl Fn(u16) -> bool) -> usize {
    obj.edges
        .iter()
        .filter(|&&r| keep(r))
        .filter_map(|&r| cell.edges.get(usize::from(r & 0x1fff)))
        .map(Vec::len)
        .fold(0usize, usize::saturating_add)
}

/// Closed rings of an area in file units, in file order (`BuildGeom`
/// case 3). A ring is closed when its end meets its start; rings that
/// never close are dropped.
fn area_rings(
    cell: &RawCell,
    obj: &RawObject,
    b: &mut Budget,
) -> Result<Vec<Vec<(u16, u16)>>, Cm93Error> {
    b.take(ref_points(cell, obj, |_| true))?;
    let mut rings = Vec::new();
    let mut cur: Vec<(u16, u16)> = Vec::new();
    for &r in &obj.edges {
        let Some(it) = edge_points(cell, r) else {
            // An index past the table: parse checks them, so skip quietly.
            continue;
        };
        for p in it {
            // A segment starts where the last one ended: keep one copy.
            if cur.last() != Some(&p) {
                cur.push(p);
            }
        }
        if cur.len() >= 2 && cur.first() == cur.last() {
            if cur.len() >= 4 {
                rings.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    Ok(rings)
}

/// Lines in file units: edges in order, joined while each starts where the
/// last ended.
fn line_parts(
    cell: &RawCell,
    obj: &RawObject,
    b: &mut Budget,
) -> Result<Vec<Vec<(u16, u16)>>, Cm93Error> {
    b.take(ref_points(cell, obj, |_| true))?;
    let mut parts: Vec<Vec<(u16, u16)>> = Vec::new();
    for &r in &obj.edges {
        let Some(it) = edge_points(cell, r) else {
            continue;
        };
        let pts: Vec<(u16, u16)> = it.collect();
        let Some(&first) = pts.first() else { continue };
        match parts.last_mut() {
            Some(last) if last.last() == Some(&first) => last.extend(pts.into_iter().skip(1)),
            _ => parts.push(pts),
        }
    }
    parts.retain(|p| p.len() >= 2);
    Ok(parts)
}

/// Whether edge reference `r` has bit 13 set (and names an edge).
fn flagged(cell: &RawCell, r: u16) -> bool {
    r & 0x2000 != 0 && cell.edges.get(usize::from(r & 0x1fff)).is_some()
}

type Mapped = Option<(String, BTreeMap<String, String>)>;

fn is_danger(class: &str) -> bool {
    matches!(class, "OBSTRN" | "WRECKS" | "UWTROC")
}

/// The edges that already have a line, so a danger area leaves them when they
/// are flagged: those of shore lines and those another danger area strokes.
/// Shore lines are coasts, shore constructions and zero metre contours
/// (`ZEMCNT`, the edge of drying ground), which Standard shows; other depth
/// contours it does not. `None` when no danger area has a flagged edge, so
/// nobody asks.
fn lined_edges(cell: &RawCell, mapped: &[Mapped]) -> Option<HashSet<u16>> {
    let objects = || {
        let classes = mapped.iter().map(|m| m.as_ref().map(|(c, _)| c.as_str()));
        cell.objects
            .iter()
            .zip(classes)
            .filter_map(|(o, c)| Some((o, c?)))
    };
    objects()
        .any(|(o, c)| o.kind() == 4 && is_danger(c) && o.edges.iter().any(|&r| flagged(cell, r)))
        .then(|| {
            objects()
                .flat_map(|(o, c)| {
                    let shore = o.kind() == 2 && matches!(c, "COALNE" | "SLCONS" | "ZEMCNT");
                    let danger = o.kind() == 4 && is_danger(c);
                    o.edges
                        .iter()
                        .filter(move |&&r| shore || danger && !flagged(cell, r))
                        .map(|r| r & 0x1fff)
                })
                .collect()
        })
}

/// The runs of an area's outline that are stroked, in file units. An edge
/// with bit 13 set is left out (another feature owns it, like S-57 MASK),
/// except that with `lined` (see [`lined_edges`]) only those among them are.
/// Kept edges join while each starts where the last ended; a skipped edge
/// breaks the run. `None` when no edge is skipped: the whole ring is
/// stroked.
fn stroke_runs(
    cell: &RawCell,
    obj: &RawObject,
    lined: Option<&HashSet<u16>>,
    b: &mut Budget,
) -> Result<Option<Vec<Run>>, Cm93Error> {
    let owned = |r: u16| flagged(cell, r) && lined.is_none_or(|used| used.contains(&(r & 0x1fff)));
    if !obj.edges.iter().any(|&r| owned(r)) {
        return Ok(None);
    }
    b.take(ref_points(cell, obj, |r| !owned(r)))?;
    let mut runs: Vec<Vec<(u16, u16)>> = Vec::new();
    let mut open = false;
    for &r in &obj.edges {
        if owned(r) {
            open = false;
            continue;
        }
        let Some(it) = edge_points(cell, r) else {
            continue;
        };
        let pts: Vec<(u16, u16)> = it.collect();
        let Some(&first) = pts.first() else { continue };
        match runs.last_mut() {
            Some(last) if open && last.last() == Some(&first) => {
                last.extend(pts.into_iter().skip(1));
            }
            _ => runs.push(pts),
        }
        open = true;
    }
    runs.retain(|p| p.len() >= 2);
    Ok(Some(runs))
}

/// A ring wound clockwise (outer) or counter-clockwise (hole).
fn wind(mut ring: Vec<LatLon>, clockwise: bool) -> Vec<LatLon> {
    let a = signed_area(&ring);
    if (clockwise && a > 0.0) || (!clockwise && a < 0.0) {
        ring.reverse();
    }
    ring
}

/// The outer ring of an area in file units, if it has one.
fn outer_raw(
    cell: &RawCell,
    obj: &RawObject,
    b: &mut Budget,
) -> Result<Option<Vec<(u16, u16)>>, Cm93Error> {
    Ok(area_rings(cell, obj, b)?.into_iter().next())
}

/// The centre of an object's raw box, in cell units.
fn box_centre(obj: &RawObject) -> Option<(f64, f64)> {
    let (x0, y0, x1, y1) = obj.raw_box?;
    Some((
        (f64::from(x0) + f64::from(x1)) / 2.0,
        (f64::from(y0) + f64::from(y1)) / 2.0,
    ))
}

#[allow(clippy::too_many_arguments)]
fn build_feature(
    cell: &RawCell,
    tf: &Transform,
    areas: &AreaSet,
    obj: &RawObject,
    class: String,
    attrs: BTreeMap<String, String>,
    lined: Option<&HashSet<u16>>,
    b: &mut Budget,
) -> Result<Option<Feature>, Cm93Error> {
    let member: Option<usize>;
    let mut strokes: Option<Vec<StrokePart>> = None;
    let (prim, geometry, all): (Prim, Geometry, Vec<LatLon>) = match obj.kind() {
        1 => {
            let Some(&q) = obj.point.and_then(|i| cell.points2d.get(usize::from(i))) else {
                return Ok(None);
            };
            b.take(1)?;
            member = areas.find(Some((f64::from(q.0), f64::from(q.1))), b)?;
            let p = tf.apply_shift(q, areas.shift(member));
            (Prim::Point, Geometry::Point(p), vec![p])
        }
        2 => {
            member = areas.find(box_centre(obj), b)?;
            let sh = areas.shift(member);
            let parts: Vec<Vec<LatLon>> = line_parts(cell, obj, b)?
                .into_iter()
                .map(|p| p.into_iter().map(|q| tf.apply_shift(q, sh)).collect())
                .collect();
            if parts.is_empty() {
                return Ok(None);
            }
            let all = parts.iter().flatten().copied().collect();
            (Prim::Line, Geometry::Line(parts), all)
        }
        4 => {
            member = areas.find(box_centre(obj), b)?;
            let sh = areas.shift(member);
            let rings: Vec<Vec<LatLon>> = area_rings(cell, obj, b)?
                .into_iter()
                .enumerate()
                .map(|(i, r)| {
                    wind(
                        r.into_iter().map(|q| tf.apply_shift(q, sh)).collect(),
                        i == 0,
                    )
                })
                .collect();
            if rings.is_empty() {
                return Ok(None);
            }
            // A danger area's flagged edge is often shared only with the
            // depth area round it, which draws no line: stroke it unless a
            // shore line or another danger does. (Standard hides most depth
            // contours.)
            let lined = lined.filter(|_| is_danger(&class));
            strokes = stroke_runs(cell, obj, lined, b)?.map(|runs| {
                runs.into_iter()
                    .map(|r| StrokePart {
                        points: r.into_iter().map(|q| tf.apply_shift(q, sh)).collect(),
                        quapos: None,
                        // CM93 skips shared edges its own way (bit 13).
                        shared: Vec::new(),
                    })
                    .collect()
            });
            let all = rings.iter().flatten().copied().collect();
            (Prim::Area, Geometry::Area(rings), all)
        }
        8 => {
            let Some(rec) = obj.record3d.and_then(|i| cell.points3d.get(usize::from(i))) else {
                return Ok(None);
            };
            b.take(rec.len())?;
            // The feature keeps the first sounding's area; each sounding
            // moves by its own (3716-3727).
            member = match rec.first() {
                Some(&(x, y, _)) => areas.find(Some((f64::from(x), f64::from(y))), b)?,
                None => None,
            };
            let mut s: Vec<(LatLon, f64)> = Vec::with_capacity(rec.len());
            for &(x, y, z) in rec {
                let depth = if z >= 12000 {
                    f64::from(z - 12000)
                } else {
                    f64::from(z) / 10.0
                };
                let own = areas.find(Some((f64::from(x), f64::from(y))), b)?;
                s.push((tf.apply_shift((x, y), areas.shift(own)), depth));
            }
            if s.is_empty() {
                return Ok(None);
            }
            let all = s.iter().map(|(p, _)| *p).collect();
            (Prim::Point, Geometry::Soundings(s), all)
        }
        _ => return Ok(None),
    };
    let Some(bounds) = bounds_of(&all) else {
        return Ok(None);
    };
    Ok(Some(Feature {
        class,
        prim,
        attrs,
        geometry,
        bounds,
        scamin: None,
        strokes,
        area: member.and_then(|i| u16::try_from(i).ok()),
    }))
}

fn to_polygon(ring: &[LatLon]) -> Option<Polygon<f64>> {
    if ring.len() < 4 {
        return None;
    }
    let ls: LineString<f64> = ring.iter().map(|p| Coord { x: p.lon, y: p.lat }).collect();
    Some(Polygon::new(ls, Vec::new()))
}

fn ring_of(ls: &LineString<f64>) -> Vec<LatLon> {
    let mut r: Vec<LatLon> = ls
        .coords()
        .map(|c| LatLon {
            lat: c.y,
            lon: wrap_lon(c.x),
        })
        .collect();
    if r.first() != r.last()
        && let Some(&f) = r.first()
    {
        r.push(f);
    }
    r
}

/// The union of the outer rings, as closed rings (outer rings and holes).
/// Across 180 the longitudes are followed, not jumped, for the union.
fn union_rings(outers: &[Vec<LatLon>], ref_lon: f64) -> Vec<Vec<LatLon>> {
    let mut acc: Option<MultiPolygon<f64>> = None;
    for ring in outers {
        if ring
            .iter()
            .any(|p| !p.lat.is_finite() || !p.lon.is_finite())
        {
            continue; // never hand geo a non-finite point
        }
        // Follow longitudes round the cell's middle, so an east edge that
        // wrapped to -180 stays east of the west edge.
        let ring = unwrap_lons(ring, ref_lon);
        let Some(poly) = to_polygon(&ring) else {
            continue;
        };
        let mp = MultiPolygon::new(vec![poly]);
        acc = Some(match acc {
            None => mp,
            Some(a) => a.union(&mp),
        });
    }
    let mut out = Vec::new();
    for poly in acc.into_iter().flat_map(|m| m.0) {
        let outer = ring_of(poly.exterior());
        if outer.len() >= 4 {
            out.push(wind(outer, true));
        }
        for hole in poly.interiors() {
            let h = ring_of(hole);
            if h.len() >= 4 {
                out.push(wind(h, false));
            }
        }
    }
    out
}

/// Turn a decoded cell file into an S-57 cell.
pub fn read_cell(bytes: &[u8], ctx: &ReadContext) -> Result<Cm93Cell, Cm93Error> {
    let raw = parse(bytes)?;
    let tf = Transform::new(&raw)?;
    let h = &raw.header;

    // The cell's box. Header longitudes run 0..360 east.
    if h.lon_max - h.lon_min >= 360.0
        || h.lat_min > h.lat_max
        || h.lat_min < -90.0
        || h.lat_max > 90.0
    {
        return Err(Cm93Error::Corrupt("cell box is impossible".into()));
    }
    let width = (h.lon_max - h.lon_min).max(0.0);
    let lon_min_n = h.lon_min.rem_euclid(360.0);
    let west = if lon_min_n >= 180.0 {
        lon_min_n - 360.0
    } else {
        lon_min_n
    };
    let east = if lon_min_n + width > 180.0 {
        lon_min_n + width - 360.0
    } else {
        lon_min_n + width
    };
    let bounds = Bounds {
        south: h.lat_min,
        west,
        north: h.lat_max,
        east,
    };

    // Final S-57 class and attributes of each object; an object whose
    // class is not in the dictionary is dropped. A bad attribute block
    // makes the cell bad.
    let mut mapped: Vec<Mapped> = Vec::with_capacity(raw.objects.len());
    for o in &raw.objects {
        let Some(name) = ctx.dict.class(o.class) else {
            mapped.push(None);
            continue;
        };
        let mut attrs = attributes(o.n_attrs, &o.attrs, ctx.dict)?;
        let class = map_feature(name, o.kind(), &mut attrs);
        mapped.push(Some((class, attrs)));
    }

    // Pass 1: coverage areas (and the cell's edition, from their date).
    // `object_no` counts every object in the file, dropped ones too.
    let mut areas: Vec<CellArea> = Vec::new();
    let mut set = AreaSet {
        rings: Vec::new(),
        shifts: Vec::new(),
    };
    let mut date: Option<(u32, String)> = None;
    let mut budget = Budget::new();
    let mut area_points = 0usize;
    for (object_no, (o, m)) in raw.objects.iter().zip(&mapped).enumerate() {
        let Some((class, attrs)) = m else { continue };
        if class != "M_COVR" {
            continue;
        }
        if let Some(d) = coverage_date(attrs)
            && date.as_ref().is_none_or(|best| d.1 > best.1)
        {
            date = Some(d);
        }
        if o.kind() != 4 {
            continue;
        }
        if let Some(cell_ring) = outer_raw(&raw, o, &mut budget)? {
            if areas.len() >= MAX_AREAS_PER_CELL {
                return Err(Cm93Error::Corrupt(format!(
                    "more than {MAX_AREAS_PER_CELL} coverage areas"
                )));
            }
            area_points += cell_ring.len();
            if area_points > MAX_AREA_POINTS_PER_CELL {
                return Err(Cm93Error::Corrupt(format!(
                    "more than {MAX_AREA_POINTS_PER_CELL} coverage area points"
                )));
            }
            let ring_raw = wind(cell_ring.iter().map(|&p| tf.apply(p)).collect(), true);
            let (lo, hi) = ring_raw.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                (lo.min(p.lat), hi.max(p.lat))
            });
            let mid_lat = (lo + hi) / 2.0;
            let tag = format!("{}{:08}{}", ctx.level.letter(), ctx.cell_index, ctx.subcell);
            let key = format!("{}|{tag}#{object_no}", ctx.set_id);
            let (e, n) = (ctx.offsets)(&key);
            let offset_m = if e.is_finite() && n.is_finite() {
                (e, n)
            } else {
                (0.0, 0.0)
            };
            let num = |k: &str| attrs.get(k).and_then(|v| v.parse::<f64>().ok());
            // OpenCPN subtracts `_wgsox`/`_wgsoy` (Mercator metres) from
            // the position (`Transform`, 2913-2927). As an offset that
            // applies it: the sign flipped, and ground metres (x cos).
            let cos = mid_lat.to_radians().cos();
            let ground = |v: Option<f64>| {
                let g = -v.filter(|v| v.is_finite()).unwrap_or(0.0) * cos;
                if g.is_finite() { g + 0.0 } else { 0.0 }
            };
            let wgs = match (num("_wgsox"), num("_wgsoy")) {
                (None, None) => None,
                (x, y) => Some((ground(x), ground(y))),
            };
            set.rings.push(cell_ring);
            set.shifts.push(safe_shift(offset_m.0, offset_m.1, mid_lat));
            areas.push(CellArea {
                key,
                label: format!(
                    "{} {:08}{}",
                    ctx.level.letter(),
                    ctx.cell_index,
                    ctx.subcell
                ),
                ring_raw,
                mid_lat,
                offset_m,
                wgs_shift_m: wgs,
            });
        }
    }
    // Each area's ring is moved by its own offset before the union.
    let outers: Vec<Vec<LatLon>> = areas
        .iter()
        .map(|a| shifted_ring(a, a.offset_m.0, a.offset_m.1))
        .collect();

    // Pass 2: features.
    let mut features = Vec::with_capacity(raw.objects.len());
    let lined = lined_edges(&raw, &mapped);
    for (o, m) in raw.objects.iter().zip(mapped) {
        let Some((class, attrs)) = m else { continue };
        if let Some(f) = build_feature(
            &raw,
            &tf,
            &set,
            o,
            class,
            attrs,
            lined.as_ref(),
            &mut budget,
        )? {
            features.push(f);
        }
    }

    let ref_lon = west + width / 2.0;
    let mut coverage = union_rings(&outers, ref_lon);
    if coverage.is_empty() {
        coverage = vec![cell_square(ctx)];
    }

    Ok(Cm93Cell {
        cell: S57Cell {
            name: format!("{}{:08}{}", ctx.level.letter(), ctx.cell_index, ctx.subcell),
            edition: date.as_ref().map_or(0, |d| d.0),
            update: 0,
            issue_date: date.map(|d| d.1).unwrap_or_default(),
            compilation_scale: 0,
            coverage,
            covers_nothing: false,
            bounds,
            features,
            update_issues: Vec::new(),
            source: CellSource::Cm93,
            areas,
        },
    })
}

/// The cell's square as a closed clockwise ring, within the coverage band.
fn cell_square(ctx: &ReadContext) -> Vec<LatLon> {
    let (lat, lon) = cell_origin(ctx.cell_index, ctx.level);
    let size = f64::from(ctx.level.dval()) / 3.0;
    let s = lat.clamp(LAT_MIN_DEG, LAT_MAX_DEG);
    let n = (lat + size).clamp(LAT_MIN_DEG, LAT_MAX_DEG);
    let p = |la: f64, lo: f64| LatLon {
        lat: la,
        lon: wrap_lon(lo),
    };
    wind(
        vec![
            p(s, lon),
            p(n, lon),
            p(n, lon + size),
            p(s, lon + size),
            p(s, lon),
        ],
        true,
    )
}
