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
/// How near the boundary counts as on it, in degrees (about 0.1 mm). Used
/// only for dangers (points).
const ON_TOL_DEG: f64 = 1e-9;
/// How far either side of a piece of boundary the side test looks, in
/// degrees (about 1 µm). Two lines closer than this count as one line: that
/// is the "touching charts share exact corners" rule, with room for the
/// rounding of cut points (about 1e-13° at 500°). Anything wider is read as a
/// gap or an overlap, and its edges are kept.
const SIDE_DEG: f64 = 1e-11;
/// A seam with the set on both sides is dropped, and every place this close
/// to it (degrees) counts as in the set. It covers any crack narrower than
/// `SIDE_DEG` that the side test stepped over.
const SEAM_FAT_DEG: f64 = 4e-11;
/// An edge is cut at the projection of every corner (of any polygon of the
/// set, its own included) within this many degrees of it (about 10 cm), and
/// where any other edge crosses it. Along one piece nothing else touches it,
/// so what lies just either side of it is the same all along.
const CUT_TOL_DEG: f64 = 1e-6;
/// Pieces shorter than this (degrees, about 1 mm) are always kept: too short
/// to read their sides.
const SHORT_DEG: f64 = 1e-8;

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
    /// `[west, south, east, north]` of all rings.
    bbox: [f64; 4],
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
        let rings: Vec<Vec<Pt>> = rings.iter().map(|r| unwrap_ring(r)).collect();
        let mut bbox = [f64::INFINITY, f64::INFINITY, -f64::INFINITY, -f64::INFINITY];
        for p in rings.iter().flatten() {
            bbox = [
                bbox[0].min(p[0]),
                bbox[1].min(p[1]),
                bbox[2].max(p[0]),
                bbox[3].max(p[1]),
            ];
        }
        Poly { rings, bbox }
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
        let b = self.bbox;
        if lat < b[1] || lat > b[3] {
            return false;
        }
        [-360.0, 0.0, 360.0].iter().any(|k| {
            let x = lon + k;
            if x < b[0] || x > b[2] {
                return false;
            }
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
    // The nearest point is found on the scaled map, not in plain degrees:
    // the foot of the perpendicular moves when east-west is shrunk.
    for k in [-360.0, 0.0, 360.0] {
        let sh = Seg {
            a: [(s.a[0] + k) * c, s.a[1]],
            b: [(s.b[0] + k) * c, s.b[1]],
        };
        let (dx, dy) = pt_seg_vec(lon * c, lat, &sh);
        best = best.min(dx.hypot(dy));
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

/// `edges[me]` cut where any other of `edges` crosses it, and where a corner
/// of one of them touches it (a T-junction: the corner may sit a rounding
/// error off the edge, and an edge lying along it crosses it nowhere).
/// `edges` holds every edge of the set, the edge's own polygon included: a
/// ring can fold back along itself (a comb under a strip).
fn split_edge(edges: &[Seg], me: usize) -> Vec<Seg> {
    let e = edges[me];
    let mut ts = vec![0.0, 1.0];
    for (j, f) in edges.iter().enumerate() {
        if j == me {
            continue;
        }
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
/// # Boundary and seams
///
/// Every set here is used as a *hazard*: the fake measures distances to its
/// boundary (`pieces`) and treats [`Member::contains`] as distance 0. So the
/// one thing that must hold is that the boundary of what `contains` says is
/// in the set is covered by kept pieces. A spare piece only makes answers
/// more careful; a missing one makes them optimistic.
///
/// Each edge of every polygon of the set is cut at every crossing and nearby
/// corner (`CUT_TOL_DEG`), so along one piece nothing else touches it and the
/// set just either side of it is the same all along. The set is then read
/// `SIDE_DEG` either side of the piece at five places along it:
///
/// - the two sides differ anywhere, or a side changes along the piece: it is
///   boundary, kept;
/// - in the set on both sides everywhere: a seam inside the set (two parts of
///   one feature, two charts side by side for `covered`), dropped. A crack
///   narrower than `SIDE_DEG` may lie under it, outside the set by the
///   polygons. So every place within `SEAM_FAT_DEG` of a dropped seam is in
///   the set too ([`Member::contains`]), and the crack is part of the hazard;
/// - out of the set on both sides everywhere: not boundary (the edge of a
///   chart inside another chart, or a seam between two charts for `unknown`),
///   dropped. A crack narrower than `SIDE_DEG` under it counts as not there:
///   lines that close are the same line (the shared-corner rule).
///
/// A crack or sliver `SIDE_DEG` wide or more is always read as a different
/// side, and its edges are kept. So nothing is dropped on the strength of a
/// probe that stepped over something real.
///
/// Why fattening is the safe way round for each set (all are hazards: more
/// of the set is more careful):
///
/// - land, shallow (depth areas), base-map land: a crack in the middle of
///   land counts as land;
/// - `unknown` (no chart covers): its seams with the set on both sides are a
///   chart narrower than `SIDE_DEG` in uncharted water, which then counts as
///   uncharted;
/// - `covered` (some chart covers), used by the mask only to tell
///   `open-uncharted` from `check`: more covered means more `check`.
///
/// `unknown` is never fattened over a crack between two charts (that would
/// put uncharted water along every exact seam); such a crack is either read
/// (`SIDE_DEG` or wider, its edges kept) or the same line.
#[derive(Debug, Clone)]
pub struct Member {
    pub f: Option<Vec<usize>>,
    pub point: Option<Pt>,
    pub inter: Vec<Vec<usize>>,
    pub excl: Vec<usize>,
    pub pieces: Vec<Seg>,
    /// Dropped seams with the set on both sides, and their box
    /// `[west, south, east, north]` grown by `SEAM_FAT_DEG`.
    seams: Vec<Seg>,
    seam_box: Option<[f64; 4]>,
    /// The depth the feature carries (metres; unused for land).
    pub depth_m: f64,
}

fn in_group_closure(arena: &[Poly], g: &[usize], lon: f64, lat: f64) -> bool {
    g.iter().any(|&i| arena[i].in_closure(lon, lat))
}

fn in_group(arena: &[Poly], g: &[usize], lon: f64, lat: f64) -> bool {
    g.iter().any(|&i| arena[i].contains(lon, lat))
}

/// What the side test found for one piece.
enum Sides {
    Boundary,
    BothIn,
    BothOut,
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
            seams: Vec::new(),
            seam_box: None,
            depth_m,
        };
        m.make_pieces(arena);
        m
    }

    /// The place `m` lies in the closure of the set (inside or on its edge).
    /// For dangers (points) only.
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

    fn make_pieces(&mut self, arena: &[Poly]) {
        if let Some(p) = self.point {
            if self.closure_has(arena, p[0], p[1]) {
                self.pieces.push(Seg { a: p, b: p });
            }
            return;
        }
        // Every polygon that shapes the set.
        let mut ids: Vec<usize> = self.f.iter().flatten().copied().collect();
        ids.extend(self.inter.iter().flatten());
        ids.extend(&self.excl);
        ids.sort_unstable();
        ids.dedup();
        let edges: Vec<Seg> = ids.iter().flat_map(|&i| arena[i].edges()).collect();
        for me in 0..edges.len() {
            for piece in split_edge(&edges, me) {
                match self.sides(arena, &piece) {
                    Sides::Boundary => self.pieces.push(piece),
                    Sides::BothIn => self.seams.push(piece),
                    Sides::BothOut => {}
                }
            }
        }
        self.seam_box = self.seams.iter().fold(None, |b, s| {
            let [w, so, e, n] =
                b.unwrap_or([f64::INFINITY, f64::INFINITY, -f64::INFINITY, -f64::INFINITY]);
            Some([
                w.min(s.a[0]).min(s.b[0]),
                so.min(s.a[1]).min(s.b[1]),
                e.max(s.a[0]).max(s.b[0]),
                n.max(s.a[1]).max(s.b[1]),
            ])
        });
        if let Some(b) = &mut self.seam_box {
            *b = [
                b[0] - SEAM_FAT_DEG,
                b[1] - SEAM_FAT_DEG,
                b[2] + SEAM_FAT_DEG,
                b[3] + SEAM_FAT_DEG,
            ];
        }
    }

    /// The side test of one piece (see [`Member`]). When unsure, boundary.
    fn sides(&self, arena: &[Poly], piece: &Seg) -> Sides {
        let (dx, dy) = (piece.b[0] - piece.a[0], piece.b[1] - piece.a[1]);
        let len = dx.hypot(dy);
        if len <= SHORT_DEG {
            return Sides::Boundary;
        }
        let (nx, ny) = (-dy / len * SIDE_DEG, dx / len * SIDE_DEG);
        let mut seen = None;
        for t in [0.02, 0.25, 0.5, 0.75, 0.98] {
            let (x, y) = (piece.a[0] + t * dx, piece.a[1] + t * dy);
            let left = self.polys_contain(arena, x + nx, y + ny);
            let right = self.polys_contain(arena, x - nx, y - ny);
            if left != right || seen.is_some_and(|s| s != left) {
                return Sides::Boundary;
            }
            seen = Some(left);
        }
        if seen == Some(true) {
            Sides::BothIn
        } else {
            Sides::BothOut
        }
    }

    /// In the set by its polygons alone, with no seams.
    fn polys_contain(&self, arena: &[Poly], lon: f64, lat: f64) -> bool {
        self.f.as_ref().is_none_or(|f| in_group(arena, f, lon, lat))
            && self.inter.iter().all(|g| in_group(arena, g, lon, lat))
            && !self.excl.iter().any(|&i| arena[i].contains(lon, lat))
    }

    /// Within `SEAM_FAT_DEG` of a dropped seam that has the set on both sides.
    fn near_seam(&self, lon: f64, lat: f64) -> bool {
        let Some(b) = self.seam_box else {
            return false;
        };
        if lat < b[1] || lat > b[3] {
            return false;
        }
        [-360.0, 0.0, 360.0].iter().any(|k| {
            let x = lon + k;
            x >= b[0]
                && x <= b[2]
                && self.seams.iter().any(|s| {
                    let (dx, dy) = pt_seg_vec(x, lat, s);
                    dx.hypot(dy) <= SEAM_FAT_DEG
                })
        })
    }

    /// In the set, as every query sees it: by the polygons, or on a seam
    /// inside it (see [`Member`]). A danger contains nothing (it is a piece).
    pub fn contains(&self, arena: &[Poly], lon: f64, lat: f64) -> bool {
        if self.point.is_some() {
            return false;
        }
        self.polys_contain(arena, lon, lat) || self.near_seam(lon, lat)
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
