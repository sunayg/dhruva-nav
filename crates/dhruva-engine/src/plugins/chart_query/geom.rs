// SPDX-License-Identifier: GPL-3.0-or-later

//! Plane geometry on longitude and latitude (degrees) for `chart-query`:
//! sets of polygons (regions) with a grid over their edges, distances in
//! metres, boolean operations, and great-circle arcs.
//!
//! **Distances** are measured on a local flat map: east-west degrees count
//! `cos(lat)` of the *highest* latitude of the things compared. That never
//! over-states a distance (a flat map of a sphere with the smallest scale of
//! the two), so every answer errs on the side of finding a danger. It is
//! exact on a meridian and within a fraction of a percent for the few
//! nautical miles that matter below about 80 degrees of latitude.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;

/// `[lon, lat]`.
pub type Pt = [f64; 2];
pub type Ring = Vec<Pt>;
/// Polygons with holes: each shape is its outer ring, then its holes.
pub type Shapes = Vec<Vec<Ring>>;

/// Metres in a nautical mile.
pub const M_PER_NM: f64 = 1852.0;
/// Earth radius, metres (3440.065 nm).
pub const EARTH_RADIUS_M: f64 = 3440.065 * M_PER_NM;
/// Metres in one degree of latitude.
pub const DEG_M: f64 = EARTH_RADIUS_M * std::f64::consts::PI / 180.0;

/// `[west, south, east, north]`.
pub type BBox = [f64; 4];

pub fn bbox_of_rings(rings: &[Ring]) -> BBox {
    let mut b = [f64::INFINITY, f64::INFINITY, -f64::INFINITY, -f64::INFINITY];
    for p in rings.iter().flatten() {
        b = [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ];
    }
    b
}

pub fn bbox_meets(a: &BBox, b: &BBox) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

pub fn rect(b: BBox) -> Ring {
    vec![[b[0], b[1]], [b[0], b[3]], [b[2], b[3]], [b[2], b[1]]]
}

fn finite_ring(r: &Ring) -> bool {
    r.len() >= 3 && r.iter().all(|p| p[0].is_finite() && p[1].is_finite())
}

// ---------------------------------------------------------------- booleans

/// Rings read even-odd, made into shapes with a clean orientation.
pub fn normalize(rings: &[Ring]) -> Shapes {
    let contours: Vec<Ring> = rings.iter().filter(|r| finite_ring(r)).cloned().collect();
    if contours.is_empty() {
        return Vec::new();
    }
    let none: Vec<Ring> = Vec::new();
    contours.overlay(&none, OverlayRule::Subject, FillRule::EvenOdd)
}

fn flat(shapes: &[&Shapes]) -> Vec<Ring> {
    shapes
        .iter()
        .flat_map(|s| s.iter().flatten())
        .filter(|r| finite_ring(r))
        .cloned()
        .collect()
}

/// The union of normalized shapes (overlapping ones too).
pub fn union(shapes: &[&Shapes]) -> Shapes {
    let contours = flat(shapes);
    if contours.is_empty() {
        return Vec::new();
    }
    let none: Vec<Ring> = Vec::new();
    contours.overlay(&none, OverlayRule::Subject, FillRule::NonZero)
}

/// `a` without `b`, both normalized.
pub fn difference(a: &Shapes, b: &Shapes) -> Shapes {
    let (ca, cb) = (flat(&[a]), flat(&[b]));
    if ca.is_empty() {
        return Vec::new();
    }
    if cb.is_empty() {
        return a.clone();
    }
    ca.overlay(&cb, OverlayRule::Difference, FillRule::NonZero)
}

/// What both normalized shape sets hold.
pub fn intersection(a: &Shapes, b: &Shapes) -> Shapes {
    let (ca, cb) = (flat(&[a]), flat(&[b]));
    if ca.is_empty() || cb.is_empty() {
        return Vec::new();
    }
    ca.overlay(&cb, OverlayRule::Intersect, FillRule::NonZero)
}

pub fn shapes_bbox(s: &Shapes) -> BBox {
    let mut b = [f64::INFINITY, f64::INFINITY, -f64::INFINITY, -f64::INFINITY];
    for sh in s {
        let c = bbox_of_rings(&sh[..sh.len().min(1)]);
        b = [
            b[0].min(c[0]),
            b[1].min(c[1]),
            b[2].max(c[2]),
            b[3].max(c[3]),
        ];
    }
    b
}

/// One feature's rings (read even-odd) as clean shapes. A single ring is
/// only turned the right way round, with no boolean operation.
pub fn canon(rings: &[Ring]) -> Shapes {
    let good: Vec<&Ring> = rings.iter().filter(|r| finite_ring(r)).collect();
    match good.len() {
        0 => Vec::new(),
        1 => {
            let mut r = good[0].clone();
            if signed_area(&r) < 0.0 {
                r.reverse();
            }
            vec![vec![r]]
        }
        _ => normalize(rings),
    }
}

/// The shoelace area, positive for counter-clockwise.
fn signed_area(r: &Ring) -> f64 {
    let n = r.len();
    let mut s = 0.0;
    for i in 0..n {
        let (a, b) = (r[i], r[(i + 1) % n]);
        s += a[0] * b[1] - b[0] * a[1];
    }
    s / 2.0
}

/// Inside one of the shapes.
pub fn shapes_contain(s: &Shapes, p: Pt) -> bool {
    s.iter().any(|sh| in_rings(sh, p))
}

/// The area of a shape in square metres (on the flat map of `pt_seg_m`).
pub fn shape_area_m2(sh: &[Ring]) -> f64 {
    let Some(outer) = sh.first() else {
        return 0.0;
    };
    let top = outer
        .iter()
        .fold(0.0_f64, |m, p| m.max(p[1].abs()))
        .min(89.999);
    let k = top.to_radians().cos() * DEG_M * DEG_M;
    let mut a = signed_area(outer).abs();
    for h in &sh[1..] {
        a -= signed_area(h).abs();
    }
    a.max(0.0) * k
}

/// Without the shapes smaller than `min_m2`: slivers the snapping of a
/// boolean operation leaves along a seam are not water nobody charted.
pub fn drop_small(s: Shapes, min_m2: f64) -> Shapes {
    s.into_iter()
        .filter(|sh| shape_area_m2(sh) >= min_m2)
        .collect()
}

/// Snaps what the boolean operations moved by a rounding (about 3e-10
/// degrees) back onto the edges of the window `w`, so that what was cut to
/// the window meets the window exactly and cutting it from the window leaves
/// no sliver along the edge.
pub fn snap_to(mut s: Shapes, w: BBox) -> Shapes {
    const EPS: f64 = 1e-7;
    for sh in &mut s {
        for ring in sh.iter_mut() {
            for p in ring.iter_mut() {
                for (v, lo, hi) in [(0, w[0], w[2]), (1, w[1], w[3])] {
                    if (p[v] - lo).abs() < EPS {
                        p[v] = lo;
                    } else if (p[v] - hi).abs() < EPS {
                        p[v] = hi;
                    }
                }
            }
        }
    }
    s
}

/// The shapes are the one rectangle `b`.
pub fn is_rect(s: &Shapes, b: BBox) -> bool {
    if s.len() != 1 || s[0].len() != 1 || s[0][0].len() != 4 {
        return false;
    }
    let tol = 1e-9;
    let got = bbox_of_rings(&s[0]);
    (0..4).all(|i| (got[i] - b[i]).abs() < tol)
        && (signed_area(&s[0][0]).abs() - (b[2] - b[0]) * (b[3] - b[1])).abs() < tol * tol + 1e-18
}

// ---------------------------------------------------------------- distance

/// Metres from `p` to the segment `a`-`b`.
pub fn pt_seg_m(p: Pt, a: Pt, b: Pt) -> f64 {
    let top = p[1].abs().max(a[1].abs()).max(b[1].abs()).min(89.999);
    let c = top.to_radians().cos();
    let (ax, bx, px) = (a[0] * c, b[0] * c, p[0] * c);
    let (dx, dy) = (bx - ax, b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((px - ax) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    };
    let (qx, qy) = (ax + t * dx - px, a[1] + t * dy - p[1]);
    qx.hypot(qy) * DEG_M
}

/// Inside the rings read even-odd.
fn in_rings(rings: &[Ring], p: Pt) -> bool {
    let mut inside = false;
    for r in rings {
        let n = r.len();
        let mut j = n.wrapping_sub(1);
        for i in 0..n {
            let (a, b) = (r[i], r[j]);
            if (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
            {
                inside = !inside;
            }
            j = i;
        }
    }
    inside
}

struct Poly {
    rings: Vec<Ring>,
    bbox: BBox,
    tag: f64,
}

struct Edge {
    a: Pt,
    b: Pt,
    tag: f64,
}

struct Grid {
    w: f64,
    s: f64,
    inv_dx: f64,
    inv_dy: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<u32>>,
}

impl Grid {
    fn col(&self, lon: f64) -> usize {
        (((lon - self.w) * self.inv_dx).floor().max(0.0) as usize).min(self.nx - 1)
    }
    fn row(&self, lat: f64) -> usize {
        (((lat - self.s) * self.inv_dy).floor().max(0.0) as usize).min(self.ny - 1)
    }
}

/// A set of polygons, points and lines with a tag each (a depth, for the
/// shallow set; 0 for the rest), and a grid over their edges. Inside a
/// polygon the distance is 0.
#[derive(Default)]
pub struct Region {
    polys: Vec<Poly>,
    edges: Vec<Edge>,
    grid: Option<Grid>,
    bytes: usize,
}

/// Collects what goes into a [`Region`].
#[derive(Default)]
pub struct RegionBuilder {
    polys: Vec<Poly>,
    edges: Vec<Edge>,
}

impl RegionBuilder {
    /// Polygons (outer ring and holes each), all with `tag`.
    pub fn add_shapes(&mut self, shapes: &Shapes, tag: f64) {
        for sh in shapes {
            self.add_rings(sh.clone(), tag);
        }
    }

    /// One polygon as rings read even-odd.
    pub fn add_rings(&mut self, rings: Vec<Ring>, tag: f64) {
        let rings: Vec<Ring> = rings.into_iter().filter(finite_ring).collect();
        if rings.is_empty() {
            return;
        }
        for r in &rings {
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                if a != b {
                    self.edges.push(Edge { a, b, tag });
                }
            }
        }
        let bbox = bbox_of_rings(&rings);
        self.polys.push(Poly { rings, bbox, tag });
    }

    pub fn add_point(&mut self, p: Pt, tag: f64) {
        if p[0].is_finite() && p[1].is_finite() {
            self.edges.push(Edge { a: p, b: p, tag });
        }
    }

    pub fn add_line(&mut self, pts: &[Pt], tag: f64) {
        if pts.iter().any(|p| !p[0].is_finite() || !p[1].is_finite()) {
            return;
        }
        if pts.len() == 1 {
            self.add_point(pts[0], tag);
        }
        for w in pts.windows(2) {
            self.edges.push(Edge {
                a: w[0],
                b: w[1],
                tag,
            });
        }
    }

    pub fn finish(self) -> Region {
        let RegionBuilder { polys, edges } = self;
        let mut bytes = std::mem::size_of::<Region>();
        for p in &polys {
            bytes += std::mem::size_of::<Poly>()
                + p.rings
                    .iter()
                    .map(|r| r.len() * std::mem::size_of::<Pt>() + 24)
                    .sum::<usize>();
        }
        bytes += edges.len() * (std::mem::size_of::<Edge>() + 8);
        let grid = if edges.is_empty() {
            None
        } else {
            let mut b = [f64::INFINITY, f64::INFINITY, -f64::INFINITY, -f64::INFINITY];
            for e in &edges {
                b = [
                    b[0].min(e.a[0]).min(e.b[0]),
                    b[1].min(e.a[1]).min(e.b[1]),
                    b[2].max(e.a[0]).max(e.b[0]),
                    b[3].max(e.a[1]).max(e.b[1]),
                ];
            }
            let n = ((edges.len() as f64 / 4.0).sqrt().ceil() as usize).clamp(1, 64);
            let (w, h) = ((b[2] - b[0]).max(1e-9), (b[3] - b[1]).max(1e-9));
            let mut g = Grid {
                w: b[0],
                s: b[1],
                inv_dx: n as f64 / w,
                inv_dy: n as f64 / h,
                nx: n,
                ny: n,
                cells: vec![Vec::new(); n * n],
            };
            for (i, e) in edges.iter().enumerate() {
                let (c0, c1) = (g.col(e.a[0].min(e.b[0])), g.col(e.a[0].max(e.b[0])));
                let (r0, r1) = (g.row(e.a[1].min(e.b[1])), g.row(e.a[1].max(e.b[1])));
                for r in r0..=r1 {
                    for c in c0..=c1 {
                        g.cells[r * n + c].push(i as u32);
                        bytes += 4;
                    }
                }
            }
            Some(g)
        };
        Region {
            polys,
            edges,
            grid,
            bytes,
        }
    }
}

impl Region {
    /// Rough bytes held, for the cache.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// `p` is inside a polygon whose tag is below `tag_lt`.
    pub fn contains(&self, p: Pt, tag_lt: f64) -> bool {
        self.polys.iter().any(|q| {
            q.tag < tag_lt
                && p[0] >= q.bbox[0]
                && p[0] <= q.bbox[2]
                && p[1] >= q.bbox[1]
                && p[1] <= q.bbox[3]
                && in_rings(&q.rings, p)
        })
    }

    /// Metres from `p` to the nearest edge of what has a tag below
    /// `tag_lt`; `cap_m` if none is nearer.
    pub fn edge_dist_m(&self, p: Pt, cap_m: f64, tag_lt: f64) -> f64 {
        let Some(g) = &self.grid else {
            return cap_m;
        };
        let dlat = cap_m / DEG_M;
        let c = (p[1].abs() + dlat).min(89.9).to_radians().cos().max(1e-6);
        let dlon = dlat / c;
        let (c0, c1) = (g.col(p[0] - dlon), g.col(p[0] + dlon));
        let (r0, r1) = (g.row(p[1] - dlat), g.row(p[1] + dlat));
        // A disk wholly outside the grid's box touches no edge.
        if p[0] + dlon < g.w
            || p[1] + dlat < g.s
            || p[0] - dlon > g.w + g.nx as f64 / g.inv_dx
            || p[1] - dlat > g.s + g.ny as f64 / g.inv_dy
        {
            return cap_m;
        }
        let mut best = cap_m;
        for r in r0..=r1 {
            for cc in c0..=c1 {
                for &i in &g.cells[r * g.nx + cc] {
                    let e = &self.edges[i as usize];
                    if e.tag < tag_lt {
                        best = best.min(pt_seg_m(p, e.a, e.b));
                    }
                }
            }
        }
        best
    }

    /// Metres from `p` to what has a tag below `tag_lt`: 0 inside a polygon;
    /// `cap_m` when it is not nearer than that.
    pub fn dist_m(&self, p: Pt, cap_m: f64, tag_lt: f64) -> f64 {
        if self.contains(p, tag_lt) {
            return 0.0;
        }
        self.edge_dist_m(p, cap_m, tag_lt)
    }
}

// ---------------------------------------------------------------- arcs

type V3 = [f64; 3];

fn to_vec(lat_deg: f64, lon_deg: f64) -> V3 {
    let (la, lo) = (lat_deg.to_radians(), lon_deg.to_radians());
    [la.cos() * lo.cos(), la.cos() * lo.sin(), la.sin()]
}

fn from_vec(v: V3) -> (f64, f64) {
    (
        v[2].atan2(v[0].hypot(v[1])).to_degrees(),
        v[1].atan2(v[0]).to_degrees(),
    )
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// The shorter great-circle arc between two points.
#[derive(Debug, Clone, Copy)]
pub struct Arc {
    a: V3,
    b: V3,
    theta: f64,
}

/// The two ends are exactly opposite: there is no one shorter arc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Antipodal;

impl Arc {
    /// From `(lat, lon)` to `(lat, lon)`, degrees.
    pub fn new(from: (f64, f64), to: (f64, f64)) -> Result<Arc, Antipodal> {
        let a = to_vec(from.0, from.1);
        let b = to_vec(to.0, to.1);
        let sum = [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
        if norm(sum) < 1e-12 {
            return Err(Antipodal);
        }
        let theta = norm(cross(a, b)).atan2(dot(a, b));
        Ok(Arc { a, b, theta })
    }

    pub fn len_m(&self) -> f64 {
        self.theta * EARTH_RADIUS_M
    }

    /// The point `d_m` metres from the start, `(lat, lon)`, longitude -180
    /// to 180.
    pub fn at(&self, d_m: f64) -> (f64, f64) {
        if self.theta < 1e-14 {
            return from_vec(self.a);
        }
        let f = (d_m / self.len_m()).clamp(0.0, 1.0);
        let s = self.theta.sin();
        let wa = ((1.0 - f) * self.theta).sin() / s;
        let wb = (f * self.theta).sin() / s;
        from_vec([
            wa * self.a[0] + wb * self.b[0],
            wa * self.a[1] + wb * self.b[1],
            wa * self.a[2] + wb * self.b[2],
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booleans_cut_a_square() {
        let a = normalize(&[rect([0.0, 0.0, 2.0, 2.0])]);
        let b = normalize(&[rect([1.0, 1.0, 3.0, 3.0])]);
        let i = intersection(&a, &b);
        assert_eq!(i.len(), 1);
        let bb = shapes_bbox(&i);
        assert!((bb[0] - 1.0).abs() < 1e-9 && (bb[2] - 2.0).abs() < 1e-9);
        let d = difference(&a, &b);
        assert_eq!(d.len(), 1);
        let u = union(&[&a, &b]);
        assert_eq!(u.len(), 1);
    }

    #[test]
    fn region_distance_and_containment() {
        let mut b = RegionBuilder::default();
        b.add_rings(vec![rect([0.0, 0.0, 0.01, 0.01])], 0.0);
        b.add_point([0.05, 0.05], 3.0);
        let r = b.finish();
        assert_eq!(r.dist_m([0.005, 0.005], 5000.0, f64::INFINITY), 0.0);
        let d = r.dist_m([0.02, 0.005], 5000.0, f64::INFINITY);
        assert!((d - 0.01 * DEG_M).abs() < 1.0, "{d}");
        // The danger counts only below its tag.
        assert!(r.dist_m([0.05, 0.05], 5000.0, 2.0) > 4000.0);
        assert!(r.dist_m([0.05, 0.05], 5000.0, 4.0) < 1.0);
    }

    #[test]
    fn arc_ends_and_antipodes() {
        let a = Arc::new((10.0, 20.0), (10.0, 21.0)).unwrap();
        let (lat, lon) = a.at(0.0);
        assert!((lat - 10.0).abs() < 1e-9 && (lon - 20.0).abs() < 1e-9);
        let (lat, lon) = a.at(a.len_m());
        assert!((lat - 10.0).abs() < 0.01 && (lon - 21.0).abs() < 1e-9);
        assert!(Arc::new((0.0, 0.0), (0.0, 180.0)).is_err());
    }
}
