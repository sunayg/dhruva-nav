// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Plane geometry on longitude and latitude (degrees) for the fake chart
//! service: polygons, the pieces of boundary that matter for a set, and
//! distances in metres.
//!
//! Edges are straight lines in lon/lat, which is what GeoJSON means. Longitudes
//! are *unwrapped*: a polygon that crosses 180° has longitudes past 180 (or
//! it was cut at 180 in two polygons; both work). Every test and distance
//! also tries the polygon shifted by ±360°.
//!
//! **Distances** are measured on a local flat map: east-west degrees count
//! `cos(lat)` of the *highest* latitude of the two things compared. That
//! never over-states a distance (a flat map of a sphere with the smallest
//! scale of the two), so the fake errs on the side of finding land. It is
//! exact on a meridian and within a fraction of a percent for the few
//! nautical miles that matter below about 80° latitude.

use crate::geo::EARTH_RADIUS_M;

/// Metres in one degree of latitude.
pub const DEG_M: f64 = EARTH_RADIUS_M * std::f64::consts::PI / 180.0;
/// How near the boundary counts as on it, in degrees (about 0.1 mm).
const ON_TOL_DEG: f64 = 1e-9;
/// How far from an edge the side test looks, in degrees (about 1 cm).
const PROBE_DEG: f64 = 1e-7;
/// An edge is cut at the projection of every other corner within this many
/// degrees of it (about 10 cm). It is larger than `PROBE_DEG` on purpose: a
/// corner the side test could step over is always a cut, so no piece's
/// middle can sit in a hairline gap that the probes jump across.
const CUT_TOL_DEG: f64 = 1e-6;

pub type Pt = [f64; 2];

/// A straight piece of boundary, `[lon, lat]` ends. `a == b` is a point.
#[derive(Debug, Clone, Copy)]
pub struct Seg {
    pub a: Pt,
    pub b: Pt,
}

/// A polygon with holes: rings of `[lon, lat]`, closing point not repeated,
/// longitudes continuous along each ring.
#[derive(Debug, Clone)]
pub struct Poly {
    pub rings: Vec<Vec<Pt>>,
}

fn unwrap_ring(r: &[Pt]) -> Vec<Pt> {
    let mut pts: Vec<Pt> = r.to_vec();
    if pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    for i in 1..pts.len() {
        let mut d = pts[i][0] - pts[i - 1][0];
        while d > 180.0 {
            pts[i][0] -= 360.0;
            d -= 360.0;
        }
        while d < -180.0 {
            pts[i][0] += 360.0;
            d += 360.0;
        }
    }
    pts
}

impl Poly {
    pub fn new(rings: &[Vec<Pt>]) -> Poly {
        Poly {
            rings: rings.iter().map(|r| unwrap_ring(r)).collect(),
        }
    }

    pub fn edges(&self) -> Vec<Seg> {
        let mut out = Vec::new();
        for r in &self.rings {
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                if a != b {
                    out.push(Seg { a, b });
                }
            }
        }
        out
    }

    /// Inside (even-odd over all rings), whatever the side of the 360° seam.
    pub fn contains(&self, lon: f64, lat: f64) -> bool {
        [-360.0, 0.0, 360.0].iter().any(|k| {
            let x = lon + k;
            let mut inside = false;
            for r in &self.rings {
                let n = r.len();
                let mut j = n.wrapping_sub(1);
                for i in 0..n {
                    let (a, b) = (r[i], r[j]);
                    if (a[1] > lat) != (b[1] > lat)
                        && x < (b[0] - a[0]) * (lat - a[1]) / (b[1] - a[1]) + a[0]
                    {
                        inside = !inside;
                    }
                    j = i;
                }
            }
            inside
        })
    }

    fn near_boundary(&self, lon: f64, lat: f64) -> bool {
        self.edges().iter().any(|e| {
            [-360.0, 0.0, 360.0].iter().any(|k| {
                let (dx, dy) = pt_seg_vec(lon + k, lat, e);
                dx.hypot(dy) <= ON_TOL_DEG
            })
        })
    }

    pub fn in_closure(&self, lon: f64, lat: f64) -> bool {
        self.contains(lon, lat) || self.near_boundary(lon, lat)
    }

    pub fn in_interior(&self, lon: f64, lat: f64) -> bool {
        self.contains(lon, lat) && !self.near_boundary(lon, lat)
    }
}

/// The vector from a point to the nearest point of a segment (degrees, no
/// scaling).
fn pt_seg_vec(px: f64, py: f64, s: &Seg) -> (f64, f64) {
    let (dx, dy) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((px - s.a[0]) * dx + (py - s.a[1]) * dy) / l2).clamp(0.0, 1.0)
    };
    (s.a[0] + t * dx - px, s.a[1] + t * dy - py)
}

fn scale_for(lat_a: f64, lat_b: f64, seg: &Seg) -> f64 {
    let top = lat_a
        .abs()
        .max(lat_b.abs())
        .max(seg.a[1].abs())
        .max(seg.b[1].abs());
    top.min(89.999).to_radians().cos()
}

/// Metres from a point to a piece.
pub fn point_seg_m(lon: f64, lat: f64, s: &Seg) -> f64 {
    let c = scale_for(lat, lat, s);
    let mut best = f64::INFINITY;
    for k in [-360.0, 0.0, 360.0] {
        let sh = Seg {
            a: [s.a[0] + k, s.a[1]],
            b: [s.b[0] + k, s.b[1]],
        };
        let (dx, dy) = pt_seg_vec(lon, lat, &sh);
        best = best.min((dx * c).hypot(dy));
    }
    best * DEG_M
}

/// Where a segment meets the box `[x0, x1] × [y0, y1]`: the distance is 0.
fn seg_hits_rect(a: Pt, b: Pt, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
    let inside = |p: Pt| p[0] >= x0 && p[0] <= x1 && p[1] >= y0 && p[1] <= y1;
    if inside(a) || inside(b) {
        return true;
    }
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    (0..4).any(|i| {
        let e = Seg {
            a: corners[i],
            b: corners[(i + 1) % 4],
        };
        seg_param(Seg { a, b }, e).is_some()
    })
}

/// Metres from a box `(south, west, north, east)` (degrees, longitudes
/// unwrapped, `east >= west`) to a piece; 0 if they meet.
pub fn box_seg_m(bx: (f64, f64, f64, f64), s: &Seg) -> f64 {
    let (south, west, north, east) = bx;
    let c = scale_for(south, north, s);
    let (x0, y0, x1, y1) = (0.0, 0.0, (east - west) * c, north - south);
    let mut best = f64::INFINITY;
    for k in [-360.0, 0.0, 360.0] {
        let a = [(s.a[0] + k - west) * c, s.a[1] - south];
        let b = [(s.b[0] + k - west) * c, s.b[1] - south];
        if seg_hits_rect(a, b, x0, y0, x1, y1) {
            return 0.0;
        }
        let to_rect = |p: Pt| {
            let dx = (x0 - p[0]).max(0.0).max(p[0] - x1);
            let dy = (y0 - p[1]).max(0.0).max(p[1] - y1);
            dx.hypot(dy)
        };
        best = best.min(to_rect(a)).min(to_rect(b));
        let sg = Seg { a, b };
        for corner in [[x0, y0], [x1, y0], [x1, y1], [x0, y1]] {
            let (dx, dy) = pt_seg_vec(corner[0], corner[1], &sg);
            best = best.min(dx.hypot(dy));
        }
    }
    best * DEG_M
}

/// The parameter along `e` (0 to 1) where it crosses `f`, if it does.
///
/// Edges that are parallel to within rounding (the cross product is tiny
/// next to the product of their lengths) do not cross at a point: where they
/// overlap is found from the vertices instead (see [`split_edge`]).
fn seg_param(e: Seg, f: Seg) -> Option<f64> {
    let r = [e.b[0] - e.a[0], e.b[1] - e.a[1]];
    let s = [f.b[0] - f.a[0], f.b[1] - f.a[1]];
    let denom = r[0] * s[1] - r[1] * s[0];
    if denom.abs() <= 1e-12 * r[0].hypot(r[1]) * s[0].hypot(s[1]) {
        return None;
    }
    let qp = [f.a[0] - e.a[0], f.a[1] - e.a[1]];
    let t = (qp[0] * s[1] - qp[1] * s[0]) / denom;
    let u = (qp[0] * r[1] - qp[1] * r[0]) / denom;
    // A little slack on `u`: a corner of `f` that touches `e` can land just
    // outside its edge by rounding.
    ((0.0..=1.0).contains(&t) && (-1e-9..=1.0 + 1e-9).contains(&u)).then_some(t)
}

/// The parameter along `e` of the point of `e` nearest to `p`, if `p` is
/// within `CUT_TOL_DEG` of `e` (clamped to the edge).
fn vertex_param(e: Seg, p: Pt) -> Option<f64> {
    let r = [e.b[0] - e.a[0], e.b[1] - e.a[1]];
    let len2 = r[0] * r[0] + r[1] * r[1];
    if len2 <= 0.0 {
        return None;
    }
    let t = (((p[0] - e.a[0]) * r[0] + (p[1] - e.a[1]) * r[1]) / len2).clamp(0.0, 1.0);
    let q = [e.a[0] + t * r[0], e.a[1] + t * r[1]];
    ((p[0] - q[0]).hypot(p[1] - q[1]) <= CUT_TOL_DEG).then_some(t)
}

/// `e` cut where any of `others` crosses it, and where a corner of one of
/// them touches it (a T-junction: the corner may sit a rounding error off
/// the edge, and an edge lying along `e` crosses it nowhere).
fn split_edge(e: Seg, others: &[Seg]) -> Vec<Seg> {
    let mut ts = vec![0.0, 1.0];
    for f in others {
        for k in [-360.0, 0.0, 360.0] {
            let sh = Seg {
                a: [f.a[0] + k, f.a[1]],
                b: [f.b[0] + k, f.b[1]],
            };
            if let Some(t) = seg_param(e, sh)
                && t > 0.0
                && t < 1.0
            {
                ts.push(t);
            }
            for corner in [sh.a, sh.b] {
                if let Some(t) = vertex_param(e, corner)
                    && t > 0.0
                    && t < 1.0
                {
                    ts.push(t);
                }
            }
        }
    }
    ts.sort_by(f64::total_cmp);
    ts.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
    let at = |t: f64| {
        [
            e.a[0] + t * (e.b[0] - e.a[0]),
            e.a[1] + t * (e.b[1] - e.a[1]),
        ]
    };
    ts.windows(2)
        .map(|w| Seg {
            a: at(w[0]),
            b: at(w[1]),
        })
        .collect()
}

/// A set of places `F ∩ I₁ ∩ I₂ … ∖ E`, described by polygon ids in an arena.
///
/// - `f`: the feature (a union of polygons); `None` means everywhere.
/// - `inter`: groups the place must be inside (each a union of polygons).
/// - `excl`: polygons (a union) the place must be outside.
/// - `point`: a single point (a danger) that must lie in the `inter` groups
///   and outside `excl`.
///
/// `pieces` is the boundary of the set, as straight pieces: the parts of the
/// polygons' edges with the set on one side only. A seam between two members
/// of one union has the set on both sides and is not boundary. Where the data
/// is degenerate the pieces are a *superset* of the true boundary, never less.
#[derive(Debug, Clone)]
pub struct Member {
    pub f: Option<Vec<usize>>,
    pub point: Option<Pt>,
    pub inter: Vec<Vec<usize>>,
    pub excl: Vec<usize>,
    pub pieces: Vec<Seg>,
    /// The depth the feature carries (metres; unused for land).
    pub depth_m: f64,
}

fn in_group_closure(arena: &[Poly], g: &[usize], lon: f64, lat: f64) -> bool {
    g.iter().any(|&i| arena[i].in_closure(lon, lat))
}

fn in_group(arena: &[Poly], g: &[usize], lon: f64, lat: f64) -> bool {
    g.iter().any(|&i| arena[i].contains(lon, lat))
}

impl Member {
    pub fn build(
        arena: &[Poly],
        f: Option<Vec<usize>>,
        point: Option<Pt>,
        inter: Vec<Vec<usize>>,
        excl: Vec<usize>,
        depth_m: f64,
    ) -> Member {
        let mut m = Member {
            f,
            point,
            inter,
            excl,
            pieces: Vec::new(),
            depth_m,
        };
        m.pieces = m.make_pieces(arena);
        m
    }

    /// The place `m` lies in the closure of the set (inside or on its edge).
    fn closure_has(&self, arena: &[Poly], lon: f64, lat: f64) -> bool {
        self.f
            .as_ref()
            .is_none_or(|f| in_group_closure(arena, f, lon, lat))
            && self
                .inter
                .iter()
                .all(|g| in_group_closure(arena, g, lon, lat))
            && !self.excl.iter().any(|&i| arena[i].in_interior(lon, lat))
    }

    fn make_pieces(&self, arena: &[Poly]) -> Vec<Seg> {
        if let Some(p) = self.point {
            return if self.closure_has(arena, p[0], p[1]) {
                vec![Seg { a: p, b: p }]
            } else {
                Vec::new()
            };
        }
        // Every polygon that shapes the set, with the group it belongs to.
        let mut groups: Vec<Vec<usize>> = Vec::new();
        if let Some(f) = &self.f {
            groups.push(f.clone());
        }
        groups.extend(self.inter.iter().cloned());
        if !self.excl.is_empty() {
            groups.push(self.excl.clone());
        }
        let mut ids: Vec<usize> = groups.iter().flatten().copied().collect();
        ids.sort_unstable();
        ids.dedup();
        let edges_of: Vec<Vec<Seg>> = ids.iter().map(|&i| arena[i].edges()).collect();
        let mut out = Vec::new();
        for pos in 0..ids.len() {
            let others: Vec<Seg> = edges_of
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != pos)
                .flat_map(|(_, e)| e.iter().copied())
                .collect();
            for e in &edges_of[pos] {
                for piece in split_edge(*e, &others) {
                    let (lon, lat) = (
                        (piece.a[0] + piece.b[0]) / 2.0,
                        (piece.a[1] + piece.b[1]) / 2.0,
                    );
                    if !self.closure_has(arena, lon, lat) {
                        continue;
                    }
                    // Keep a piece unless the set is on both sides of it, or
                    // on neither, all along it: a seam between two members of
                    // one union has the set on both sides and goes; an edge
                    // where two members lie on the same side (charts flush
                    // against each other) is still boundary. When unsure, keep
                    // it: a spare boundary only makes the results more careful.
                    // So the set is looked at on both sides at several places
                    // along the piece, and one difference keeps it. The corners
                    // that could fool the test are cuts (`CUT_TOL_DEG`).
                    let (dx, dy) = (piece.b[0] - piece.a[0], piece.b[1] - piece.a[1]);
                    let len = dx.hypot(dy);
                    if len <= 2.0 * CUT_TOL_DEG {
                        out.push(piece);
                        continue;
                    }
                    let (nx, ny) = (-dy / len * PROBE_DEG, dx / len * PROBE_DEG);
                    let differs = [0.02, 0.25, 0.5, 0.75, 0.98].iter().any(|&t| {
                        let (x, y) = (piece.a[0] + t * dx, piece.a[1] + t * dy);
                        self.contains(arena, x + nx, y + ny) != self.contains(arena, x - nx, y - ny)
                    });
                    if differs {
                        out.push(piece);
                    }
                }
            }
        }
        out
    }

    pub fn contains(&self, arena: &[Poly], lon: f64, lat: f64) -> bool {
        if self.point.is_some() {
            return false;
        }
        self.f.as_ref().is_none_or(|f| in_group(arena, f, lon, lat))
            && self.inter.iter().all(|g| in_group(arena, g, lon, lat))
            && !self.excl.iter().any(|&i| arena[i].contains(lon, lat))
    }
}

/// Some members taken together: one hazard for one class.
pub struct Hazard<'a> {
    pub arena: &'a [Poly],
    pub members: Vec<&'a Member>,
}

impl Hazard<'_> {
    pub fn contains(&self, lon: f64, lat: f64) -> bool {
        self.members
            .iter()
            .any(|m| m.contains(self.arena, lon, lat))
    }

    /// Metres from a point to the hazard: 0 inside, `INFINITY` if empty.
    pub fn level_m(&self, lon: f64, lat: f64) -> f64 {
        if self.contains(lon, lat) {
            return 0.0;
        }
        let mut best = f64::INFINITY;
        for m in &self.members {
            for s in &m.pieces {
                best = best.min(point_seg_m(lon, lat, s));
            }
        }
        best
    }

    /// Metres from a box to the nearest piece of the hazard's boundary
    /// (0 if one touches the box).
    pub fn edge_box_m(&self, bx: (f64, f64, f64, f64)) -> f64 {
        let mut best = f64::INFINITY;
        for m in &self.members {
            for s in &m.pieces {
                best = best.min(box_seg_m(bx, s));
            }
        }
        best
    }

    /// Metres from a box to the hazard: 0 if they meet, never more than the
    /// distance from any point of the box (see the module notes).
    pub fn box_level_m(&self, bx: (f64, f64, f64, f64)) -> f64 {
        let (south, west, north, east) = bx;
        if self.contains((west + east) / 2.0, (south + north) / 2.0) {
            return 0.0;
        }
        self.edge_box_m(bx)
    }
}
