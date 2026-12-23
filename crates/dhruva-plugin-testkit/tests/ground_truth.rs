// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The fake `chart-query` against ground truth worked out here, not by the
//! fake: random charts full of seams, hairline gaps and overlaps, combs and
//! notches; a place `u` that is a hazard by construction (well inside land,
//! base-map land, shallow water, or well outside every chart); a point `q`
//! within reach of `u`, mostly picked in the thin places. `check-segments`
//! at `q` must be at least as bad as `u`, and the mask cell around `q` must
//! not be open.

mod common;

use common::*;
use dhruva_plugin_testkit::ChartSet;
use dhruva_plugin_testkit::chart_query::SegmentClass::{Clear, Land, Shallow};
use dhruva_plugin_testkit::chart_query::{MaskArea, SegmentClass};
use dhruva_plugin_testkit::geo::{EARTH_RADIUS_M, M_PER_NM, wrap_lon};
use serde_json::{Value, json};

const OPEN: u8 = 0;
const OPEN_UNCHARTED: u8 = 3;
/// Metres in one degree of latitude.
const DEG_M: f64 = EARTH_RADIUS_M * std::f64::consts::PI / 180.0;
/// A place this far (degrees) from every edge is robustly inside or outside.
const ROBUST_DEG: f64 = 2e-7;

/// SplitMix64: seeded, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn between(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.unit()
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
    /// ±10^U(lo, hi).
    fn tiny(&mut self, lo: f64, hi: f64) -> f64 {
        let s = if self.below(2) == 0 { -1.0 } else { 1.0 };
        s * 10f64.powf(self.between(lo, hi))
    }
}

type Pt = [f64; 2];
/// Rings of `[lon, lat]`, not closed.
type Poly = Vec<Vec<Pt>>;

// ------------------------------------------------------------ ground truth

fn ring_contains(r: &[Pt], x: f64, y: f64) -> bool {
    let mut inside = false;
    let n = r.len();
    for i in 0..n {
        let (a, b) = (r[i], r[(i + n - 1) % n]);
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    inside
}

/// Even-odd over the rings, on either side of the 360° seam.
fn poly_contains(p: &Poly, x: f64, y: f64) -> bool {
    [-360.0, 0.0, 360.0].iter().any(|k| {
        p.iter()
            .fold(false, |acc, r| acc ^ ring_contains(r, x + k, y))
    })
}

fn any_contains(ps: &[Poly], x: f64, y: f64) -> bool {
    ps.iter().any(|p| poly_contains(p, x, y))
}

/// Degrees (plain, no scaling) from a point to a segment.
fn seg_dist_deg(x: f64, y: f64, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((x - a[0]) * dx + (y - a[1]) * dy) / l2).clamp(0.0, 1.0)
    };
    (a[0] + t * dx - x).hypot(a[1] + t * dy - y)
}

/// Great-circle metres.
fn gc_m(a: Pt, b: Pt) -> f64 {
    let (la1, la2) = (a[1].to_radians(), b[1].to_radians());
    let dla = la2 - la1;
    let dlo = (b[0] - a[0]).to_radians();
    let h = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * h.sqrt().min(1.0).asin()
}

struct Chart {
    rank: i64,
    cover: Vec<Poly>,
    /// Land features (each a MultiPolygon).
    land: Vec<Vec<Poly>>,
    /// Depth-area features: shallowest depth, polygons.
    depth: Vec<(f64, Vec<Poly>)>,
}

#[derive(Default)]
struct Layout {
    charts: Vec<Chart>,
    base: Vec<Vec<Poly>>,
    /// Points in thin places (sliver middles, just off edges), unwrapped.
    thin: Vec<Pt>,
    /// Edges worth probing next to.
    hot: Vec<(Pt, Pt)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Truth {
    VectorLand,
    BaseLand,
    Shallow,
    Uncharted,
    Water,
}

impl Layout {
    fn polys(&self) -> impl Iterator<Item = &Poly> {
        self.charts
            .iter()
            .flat_map(|c| {
                c.cover
                    .iter()
                    .chain(c.land.iter().flatten())
                    .chain(c.depth.iter().flat_map(|d| d.1.iter()))
            })
            .chain(self.base.iter().flatten())
    }

    fn edges(&self) -> Vec<(Pt, Pt)> {
        let mut out = Vec::new();
        for p in self.polys() {
            for r in p {
                for i in 0..r.len() {
                    out.push((r[i], r[(i + 1) % r.len()]));
                }
            }
        }
        out
    }

    fn truth(&self, x: f64, y: f64, min_depth_m: f64) -> Truth {
        let covering: Vec<&Chart> = self
            .charts
            .iter()
            .filter(|c| any_contains(&c.cover, x, y))
            .collect();
        let Some(top) = covering.iter().map(|c| c.rank).max() else {
            return if self.base.iter().any(|b| any_contains(b, x, y)) {
                Truth::BaseLand
            } else {
                Truth::Uncharted
            };
        };
        let deciding = covering.iter().filter(|c| c.rank == top);
        let mut t = Truth::Water;
        for c in deciding {
            if c.land.iter().any(|l| any_contains(l, x, y)) {
                return Truth::VectorLand;
            }
            if c.depth
                .iter()
                .any(|(d, ps)| *d < min_depth_m && any_contains(ps, x, y))
            {
                t = Truth::Shallow;
            }
        }
        t
    }
}

// ------------------------------------------------------------ the layouts

fn unit_normal(a: Pt, b: Pt) -> Pt {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx.hypot(dy);
    [-dy / l, dx / l]
}

fn add(p: Pt, v: Pt, k: f64) -> Pt {
    [p[0] + v[0] * k, p[1] + v[1] * k]
}

/// A quadrilateral on one side (`side` ±1, along the left normal) of `a`→`b`.
fn quad(a: Pt, b: Pt, h0: f64, h1: f64, side: f64) -> Poly {
    let n = unit_normal(a, b);
    vec![vec![a, b, add(b, n, side * h1), add(a, n, side * h0)]]
}

/// Two polygons meeting along a line: B's edge lies along part of A's edge
/// (or past its ends), exactly, shifted off it, tilted, or crossing it, by
/// 1e-12 to 1e-5 degrees either way (under 1e-11 the fake takes them for
/// one line). B is on the far side (a seam) or, now and then, on the same
/// side (flush).
fn pair(r: &mut Rng, at: Pt, l: &mut Layout) -> (Poly, Poly) {
    let ang = match r.below(4) {
        0 => 0.0,
        1 => std::f64::consts::FRAC_PI_2,
        _ => r.between(0.0, std::f64::consts::TAU),
    };
    let len = r.between(0.05, 0.3);
    let d = [ang.cos(), ang.sin()];
    let p0 = at;
    let p1 = add(p0, d, len);
    let a = quad(p0, p1, r.between(0.03, 0.15), r.between(0.03, 0.15), 1.0);
    let (s0, s1) = match r.below(3) {
        0 => (0.0, 1.0),
        1 => {
            let s0 = r.between(-0.4, 0.4);
            (s0, s0 + r.between(0.5, 1.2))
        }
        _ => (r.between(0.1, 0.4), r.between(0.6, 0.9)),
    };
    let off = r.tiny(-12.0, -5.0);
    let (o0, o1) = match r.below(6) {
        0 | 1 => (0.0, 0.0),
        2 => (off, off),
        3 => (off, 0.0),
        4 => (0.0, off),
        _ => (off, -off),
    };
    let n = unit_normal(p0, p1);
    let q0 = add(add(p0, d, s0 * len), n, o0);
    let q1 = add(add(p0, d, s1 * len), n, o1);
    let side = if r.below(5) == 0 { 1.0 } else { -1.0 };
    let b = quad(q0, q1, r.between(0.03, 0.15), r.between(0.03, 0.15), side);
    // Middles of the hairline between the two, and points just off A's edge.
    for _ in 0..4 {
        let t = r.between(0.02, 0.98);
        let s = s0 + t * (s1 - s0);
        if (0.0..=1.0).contains(&s) {
            let o = o0 + t * (o1 - o0);
            l.thin.push(add(add(p0, d, s * len), n, o / 2.0));
        }
    }
    l.hot.push((p0, p1));
    l.hot.push((q0, q1));
    (a, b)
}

/// A strip with a comb under it, `g` below its south edge, in one ring
/// (fix round 4, C1), turned by a random angle about `at`.
fn comb(r: &mut Rng, at: Pt, l: &mut Layout) -> Poly {
    let thin_from = l.thin.len();
    let g = if r.below(4) == 0 {
        0.0
    } else {
        r.tiny(-12.0, -5.0).abs()
    };
    let w = r.between(0.2, 0.5);
    let (x0, y0) = (at[0], at[1]);
    let top = y0 - g;
    let mut ring = vec![
        [x0 + w + 0.05, y0 - 0.1],
        [x0 + w + 0.05, y0 + 0.05],
        [x0, y0 + 0.05],
        [x0, y0],
        [x0 + w, y0],
        [x0 + w, top],
    ];
    let k = 1 + r.below(4) as usize;
    let slot = w / k as f64;
    for i in (0..k).rev() {
        let (a, b) = (
            x0 + slot * (i as f64 + r.between(0.1, 0.3)),
            x0 + slot * (i as f64 + r.between(0.6, 0.9)),
        );
        ring.extend([[b, top], [b, y0 - 0.09], [a, y0 - 0.09], [a, top]]);
        let mid = (a + b) / 2.0;
        l.thin.push([mid, y0 + r.between(1e-7, 1e-3)]);
        l.thin.push([mid, y0 - g / 2.0]);
    }
    ring.extend([[x0, top], [x0, y0 - 0.1]]);
    l.thin.push([x0 + r.between(0.0, w), y0 - g / 2.0]);
    l.hot.push(([x0, y0], [x0 + w, y0]));
    turn(r, vec![ring], at, l, thin_from)
}

/// A box with a notch `w` wide (0 to 1e-5°) cut into it from the north.
fn notch(r: &mut Rng, at: Pt, l: &mut Layout) -> Poly {
    let thin_from = l.thin.len();
    let w = if r.below(4) == 0 {
        0.0
    } else {
        r.tiny(-12.0, -5.0).abs()
    };
    let (x0, y0) = (at[0], at[1]);
    let (x1, y1) = (x0 + r.between(0.1, 0.3), y0 + r.between(0.1, 0.3));
    let xm = r.between(x0 + 0.03, x1 - 0.03);
    let deep = y1 - r.between(0.02, y1 - y0 - 0.02);
    let ring = vec![
        [x0, y0],
        [x1, y0],
        [x1, y1],
        [xm + w / 2.0, y1],
        [xm + w / 2.0, deep],
        [xm - w / 2.0, deep],
        [xm - w / 2.0, y1],
        [x0, y1],
    ];
    l.thin.push([xm, r.between(deep, y1)]);
    l.thin.push([xm, r.between(y0, deep)]);
    l.hot.push(([xm, deep], [xm, y1]));
    turn(r, vec![ring], at, l, thin_from)
}

/// Half the time, the polygon (and the thin points from `thin_from` on)
/// turned by a random angle about `c`.
fn turn(r: &mut Rng, p: Poly, c: Pt, l: &mut Layout, thin_from: usize) -> Poly {
    if r.below(2) == 0 {
        return p;
    }
    let a = r.between(0.0, std::f64::consts::TAU);
    let rot = |q: Pt| {
        let (dx, dy) = (q[0] - c[0], q[1] - c[1]);
        [
            c[0] + dx * a.cos() - dy * a.sin(),
            c[1] + dx * a.sin() + dy * a.cos(),
        ]
    };
    for q in &mut l.thin[thin_from..] {
        *q = rot(*q);
    }
    for h in l.hot.iter_mut().rev().take(1) {
        *h = (rot(h.0), rot(h.1));
    }
    p.into_iter()
        .map(|ring| ring.into_iter().map(rot).collect())
        .collect()
}

#[derive(Clone, Copy)]
enum Role {
    Coverage,
    Land,
    Base,
    Shallow,
    /// Finer charts inside a coarse chart that is all land.
    Nested,
}

fn layout(seed: u64) -> (Layout, f64, f64) {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66_D1CE_4E5B);
    let lat0 = match r.below(6) {
        0 => 0.0,
        1 => 35.0,
        2 => 60.0,
        3 => -45.0,
        _ => r.between(70.0, 78.0),
    };
    let lon0 = if r.below(4) == 0 {
        179.75
    } else {
        r.pick(&[3.0, -70.0, 120.0])
    };
    let mut l = Layout::default();
    let big = |w: f64| -> Poly {
        vec![vec![
            [lon0 - w, lat0 - w],
            [lon0 + 0.8 + w, lat0 - w],
            [lon0 + 0.8 + w, lat0 + 0.8 + w],
            [lon0 - w, lat0 + 0.8 + w],
        ]]
    };
    let shapes = 1 + r.below(2);
    for _ in 0..shapes {
        let at = [lon0 + r.between(0.1, 0.4), lat0 + r.between(0.1, 0.4)];
        let polys: Vec<Poly> = match r.below(5) {
            0 | 1 => {
                let (a, b) = pair(&mut r, at, &mut l);
                vec![a, b]
            }
            2 | 3 => vec![comb(&mut r, at, &mut l)],
            _ => vec![notch(&mut r, at, &mut l)],
        };
        let role = r.pick(&[
            Role::Coverage,
            Role::Land,
            Role::Base,
            Role::Shallow,
            Role::Nested,
        ]);
        let (ra, rb) = (1 + r.below(3) as i64, 1 + r.below(3) as i64);
        match role {
            Role::Coverage | Role::Nested => {
                if matches!(role, Role::Nested) {
                    l.charts.push(Chart {
                        rank: 0,
                        cover: vec![big(0.3)],
                        land: vec![vec![big(0.2)]],
                        depth: Vec::new(),
                    });
                }
                // A pair is two charts; a single ring is one.
                for (i, p) in polys.into_iter().enumerate() {
                    l.charts.push(Chart {
                        rank: if i == 0 { ra } else { rb },
                        cover: vec![p],
                        land: Vec::new(),
                        depth: Vec::new(),
                    });
                }
            }
            Role::Land | Role::Shallow => {
                let (land, depth) = if matches!(role, Role::Land) {
                    (vec![polys], Vec::new())
                } else {
                    (Vec::new(), vec![(2.0, polys)])
                };
                l.charts.push(Chart {
                    rank: ra,
                    cover: vec![big(0.3)],
                    land,
                    depth,
                });
            }
            Role::Base => l.base.push(polys),
        }
    }
    let clearance_m = r.pick(&[0.0, 50.0, 185.2, 1000.0, 3000.0]);
    let min_depth_m = 5.0;
    (l, clearance_m, min_depth_m)
}

fn closed(p: &Poly) -> Value {
    let rings: Vec<Value> = p
        .iter()
        .map(|ring| {
            let mut v: Vec<Pt> = ring.clone();
            v.push(ring[0]);
            json!(v)
        })
        .collect();
    json!(rings)
}

fn multi(ps: &[Poly]) -> Value {
    json!({"type": "MultiPolygon", "coordinates": ps.iter().map(closed).collect::<Vec<_>>()})
}

fn geojson(l: &Layout) -> String {
    let mut f = Vec::new();
    for (i, c) in l.charts.iter().enumerate() {
        let name = format!("c{i}");
        f.push(feature(
            json!({"kind": "coverage", "chart": name, "finest": c.rank}),
            multi(&c.cover),
        ));
        for land in &c.land {
            f.push(feature(json!({"kind": "land", "chart": name}), multi(land)));
        }
        for (d, ps) in &c.depth {
            f.push(feature(
                json!({"kind": "depth-area", "chart": name, "depth_m": d}),
                multi(ps),
            ));
        }
    }
    for b in &l.base {
        f.push(feature(json!({"kind": "base-land"}), multi(b)));
    }
    collection(f)
}

// ------------------------------------------------------------ the test

/// What `q` must at least get, from every hazard found within reach.
#[derive(Default, Debug, Clone, Copy)]
struct Need {
    land: bool,
    shallow: bool,
    uncharted: bool,
}

fn worse_or_equal(got: SegmentClass, need: Need) -> bool {
    if need.land {
        got == Land
    } else if need.shallow {
        matches!(got, Land | Shallow)
    } else if need.uncharted {
        got != Clear
    } else {
        true
    }
}

/// Points around `q` at 2.5e-7° up to `reach_deg` away: along the normals of
/// the nearest hot edge and in random directions.
fn candidates(r: &mut Rng, q: Pt, reach_deg: f64, hot: &[(Pt, Pt)]) -> Vec<Pt> {
    let mut out = vec![q];
    let c = q[1].to_radians().cos();
    let span = |r: &mut Rng| 10f64.powf(r.between(ROBUST_DEG.log10() + 0.1, reach_deg.log10()));
    if let Some(&(a, b)) = hot.iter().min_by(|x, y| {
        seg_dist_deg(q[0], q[1], x.0, x.1).total_cmp(&seg_dist_deg(q[0], q[1], y.0, y.1))
    }) {
        let n = unit_normal(a, b);
        for _ in 0..16 {
            let k = span(r) * r.pick(&[-1.0, 1.0]);
            out.push(add(q, n, k));
        }
    }
    for _ in 0..24 {
        let k = span(r);
        let a = r.between(0.0, std::f64::consts::TAU);
        out.push([q[0] + k * a.cos() / c, q[1] + k * a.sin()]);
    }
    out
}

#[test]
fn never_better_than_the_ground_truth() {
    let mut counts = [0u32; 4];
    let mut thin_checked = 0u32;
    for seed in 0..2000u64 {
        let (l, cl, min_depth) = layout(seed);
        let text = geojson(&l);
        let charts =
            ChartSet::from_geojson(&text).unwrap_or_else(|e| panic!("seed {seed}: {e}\n{text}"));
        let o = opts(min_depth, cl);
        let berth = (2.0 * M_PER_NM).max(cl);
        let edges = l.edges();
        let robust = |p: Pt| {
            edges.iter().all(|&(a, b)| {
                [-360.0, 0.0, 360.0]
                    .iter()
                    .all(|k| seg_dist_deg(p[0] + k, p[1], a, b) >= ROBUST_DEG)
            })
        };
        let mut r = Rng(seed ^ 0x1234_5678_9ABC_DEF0);
        // Points to test: the thin places, points just off hot edges, and a
        // few anywhere.
        let mut qs: Vec<(Pt, bool)> = l.thin.iter().map(|&p| (p, true)).collect();
        for _ in 0..6 {
            let (a, b) = l.hot[r.below(l.hot.len() as u64) as usize];
            let t = r.between(0.02, 0.98);
            let p = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
            let k = if r.below(8) == 0 {
                0.0
            } else {
                r.tiny(-11.0, -2.5)
            };
            qs.push((add(p, unit_normal(a, b), k), true));
        }
        for _ in 0..3 {
            let lon0 = l.hot[0].0[0];
            let lat0 = l.hot[0].0[1];
            qs.push((
                [lon0 + r.between(-0.2, 0.4), lat0 + r.between(-0.2, 0.4)],
                false,
            ));
        }
        for (q, thin) in qs {
            if q[1].abs() > 80.0 {
                continue;
            }
            let reach_deg = berth / DEG_M;
            let mut need = Need::default();
            let mut why: Vec<(Truth, Pt, f64)> = Vec::new();
            for u in candidates(&mut r, q, reach_deg, &l.hot) {
                if !robust(u) {
                    continue;
                }
                let t = l.truth(u[0], u[1], min_depth);
                let d = gc_m(q, u);
                let within = |reach: f64| d <= 0.97 * reach;
                match t {
                    Truth::VectorLand if within(cl) => need.land = true,
                    Truth::BaseLand if within(berth) => need.land = true,
                    Truth::Shallow if within(cl) => need.shallow = true,
                    Truth::Uncharted if within(cl) => need.uncharted = true,
                    _ => continue,
                }
                why.push((t, u, d));
            }
            if why.is_empty() {
                continue;
            }
            for (t, ..) in &why {
                counts[match t {
                    Truth::VectorLand => 0,
                    Truth::BaseLand => 1,
                    Truth::Shallow => 2,
                    _ => 3,
                }] += 1;
            }
            if thin {
                thin_checked += 1;
            }
            let ql = (q[1], wrap_lon(q[0]));
            let a = r.between(0.0, std::f64::consts::TAU);
            let far = (
                q[1] + 0.003 * a.sin(),
                wrap_lon(q[0] + 0.003 * a.cos() / q[1].to_radians().cos()),
            );
            let segs = [seg(ql, ql), seg(far, ql)];
            let got = charts.check_segments(&segs, o).unwrap();
            for (s, g) in segs.iter().zip(&got) {
                assert!(
                    worse_or_equal(g.class, need),
                    "seed {seed}: segment {s:?} checks {:?} but needs {need:?}; options {o:?}; \
                     hazards (truth, u, metres): {why:?}\n{text}",
                    g.class
                );
            }
            // The mask cell around q.
            let h = 5e-5;
            let area = MaskArea {
                south_deg: q[1] - h,
                west_deg: wrap_lon(q[0] - h),
                north_deg: q[1] + h,
                east_deg: wrap_lon(q[0] + h),
            };
            let grid = charts.safety_mask(area, 2.0 * h, o).unwrap();
            for i in 0..(grid.rows * grid.columns) as usize {
                let v = (grid.cells[i / 4] >> (2 * (i % 4))) & 3;
                let bad = v == OPEN || (v == OPEN_UNCHARTED && (need.land || need.shallow));
                assert!(
                    !bad,
                    "seed {seed}: the mask cell around {q:?} is {v} but needs {need:?}; \
                     options {o:?}; hazards: {why:?}\n{text}"
                );
            }
        }
    }
    // Not vacuous: every kind of hazard, and many thin places, were checked.
    assert!(
        counts.iter().all(|&c| c > 5000) && thin_checked > 5000,
        "hazards found (land, base land, shallow, uncharted) {counts:?}; thin places {thin_checked}"
    );
}
