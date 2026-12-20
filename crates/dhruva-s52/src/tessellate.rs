// SPDX-License-Identifier: GPL-3.0-or-later

//! Plane geometry for the draw-list builder: clipping rings and lines to a
//! square, cutting areas into triangles (with `lyon_tessellation`, even-odd
//! fill), and finding a point inside an area.
//!
//! Points are `[x, y]` in `f64`, y down. Nothing here panics on bad input:
//! non-finite points are dropped, degenerate rings give nothing.

use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
};

pub(crate) type P = [f64; 2];

/// Flattening tolerance for lyon, in tile units (the input has no curves,
/// so it does not change the result).
const TOLERANCE: f32 = 0.5;

/// A square `[min, max]` on both axes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Square {
    pub min: f64,
    pub max: f64,
}

impl Square {
    pub fn contains(&self, p: P) -> bool {
        (self.min..=self.max).contains(&p[0]) && (self.min..=self.max).contains(&p[1])
    }

    /// Whether the box from `a` to `b` misses the square.
    fn misses(&self, a: P, b: P) -> bool {
        a[0].max(b[0]) < self.min
            || a[0].min(b[0]) > self.max
            || a[1].max(b[1]) < self.min
            || a[1].min(b[1]) > self.max
    }
}

/// Sutherland–Hodgman: the part of a closed ring inside `sq`, closed again
/// (last point = first). Concave rings may come back with zero-width
/// slivers along the square's edges; they add no area under even-odd fill.
/// Empty when less than a triangle is left.
pub(crate) fn clip_ring(ring: &[P], sq: Square) -> Vec<P> {
    let mut pts: Vec<P> = ring
        .iter()
        .copied()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .collect();
    if pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    if pts.len() < 3 {
        return Vec::new();
    }
    // Quick ways out: all inside, or the ring's box misses the square.
    if pts.iter().all(|p| sq.contains(*p)) {
        pts.push(pts[0]);
        return pts;
    }
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in &pts {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if sq.misses(lo, hi) {
        return Vec::new();
    }
    for (axis, keep_above, bound) in [
        (0, true, sq.min),
        (0, false, sq.max),
        (1, true, sq.min),
        (1, false, sq.max),
    ] {
        let inside = |p: &P| {
            if keep_above {
                p[axis] >= bound
            } else {
                p[axis] <= bound
            }
        };
        let mut out = Vec::with_capacity(pts.len() + 4);
        for i in 0..pts.len() {
            let cur = pts[i];
            let prev = pts[(i + pts.len() - 1) % pts.len()];
            let (ci, pi) = (inside(&cur), inside(&prev));
            if ci != pi {
                let t = (bound - prev[axis]) / (cur[axis] - prev[axis]);
                let mut q = [
                    prev[0] + t * (cur[0] - prev[0]),
                    prev[1] + t * (cur[1] - prev[1]),
                ];
                q[axis] = bound;
                out.push(q);
            }
            if ci {
                out.push(cur);
            }
        }
        pts = out;
        if pts.len() < 3 {
            return Vec::new();
        }
    }
    pts.push(pts[0]);
    pts
}

/// The parts of a polyline inside `sq` (Liang–Barsky per segment, joined
/// where they meet). Non-finite points break the line.
pub(crate) fn clip_line(points: &[P], sq: Square) -> Vec<Vec<P>> {
    let mut parts: Vec<Vec<P>> = Vec::new();
    let mut cur: Vec<P> = Vec::new();
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let finite = a.iter().chain(&b).all(|v| v.is_finite());
        let clipped = if finite { clip_segment(a, b, sq) } else { None };
        match clipped {
            Some((p, q)) => {
                if cur.last() != Some(&p) {
                    if cur.len() >= 2 {
                        parts.push(std::mem::take(&mut cur));
                    }
                    cur.clear();
                    cur.push(p);
                }
                cur.push(q);
            }
            None => {
                if cur.len() >= 2 {
                    parts.push(std::mem::take(&mut cur));
                }
                cur.clear();
            }
        }
    }
    if cur.len() >= 2 {
        parts.push(cur);
    }
    parts
}

fn clip_segment(a: P, b: P, sq: Square) -> Option<(P, P)> {
    if sq.misses(a, b) {
        return None;
    }
    let d = [b[0] - a[0], b[1] - a[1]];
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for k in 0..2 {
        for (p, q) in [(-d[k], a[k] - sq.min), (d[k], sq.max - a[k])] {
            if p == 0.0 {
                if q < 0.0 {
                    return None;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
            }
        }
    }
    if t0 > t1 {
        return None;
    }
    let at = |t: f64| [a[0] + t * d[0], a[1] + t * d[1]];
    Some((
        if t0 == 0.0 { a } else { at(t0) },
        if t1 == 1.0 { b } else { at(t1) },
    ))
}

/// Triangles (three vertices each) filling `rings` by the even-odd rule.
/// None if lyon refuses the shape (it is then skipped, never a panic).
pub(crate) fn tessellate(rings: &[Vec<P>]) -> Option<Vec<[f32; 2]>> {
    let mut b = Path::builder();
    let mut any = false;
    for ring in rings {
        let pts: Vec<_> = ring
            .iter()
            .map(|p| point(p[0] as f32, p[1] as f32))
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .collect();
        if pts.len() < 3 {
            continue;
        }
        b.begin(pts[0]);
        for p in &pts[1..] {
            b.line_to(*p);
        }
        b.end(true);
        any = true;
    }
    if !any {
        return Some(Vec::new());
    }
    let path = b.build();
    let run = || {
        let mut buffers: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
        let options = FillOptions::tolerance(TOLERANCE).with_fill_rule(FillRule::EvenOdd);
        FillTessellator::new()
            .tessellate_path(
                &path,
                &options,
                &mut BuffersBuilder::new(&mut buffers, |v: FillVertex| v.position().to_array()),
            )
            .ok()?;
        let mut out = Vec::with_capacity(buffers.indices.len());
        for &i in &buffers.indices {
            out.push(*buffers.vertices.get(i as usize)?);
        }
        Some(out)
    };
    // lyon reports bad input as an error; a panic on some odd shape is
    // still caught, so one feature can never take the tile down.
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).ok()?;
    if out.is_none() {
        log::debug!("lyon could not fill an area; skipped");
    }
    out
}

/// Even-odd test over all rings (holes included).
pub(crate) fn inside(rings: &[Vec<P>], p: P) -> bool {
    let mut odd = false;
    for ring in rings {
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            if (a[1] > p[1]) != (b[1] > p[1]) {
                let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                if p[0] < x {
                    odd = !odd;
                }
            }
        }
    }
    odd
}

/// Twice the signed area of a ring (closed or not).
fn signed_area2(ring: &[P]) -> f64 {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// Area of a ring (closed or not).
pub(crate) fn area(ring: &[P]) -> f64 {
    signed_area2(ring).abs() / 2.0
}

/// A point inside the area: the centroid of its first (outer) ring when
/// that is inside, else the middle of the widest stretch of a horizontal
/// line through the centroid (or through the middle of the ring's box).
pub(crate) fn inside_point(rings: &[Vec<P>]) -> Option<P> {
    let outer = rings.first()?;
    let a2 = signed_area2(outer);
    let c = if a2.abs() > 1e-12 {
        let n = outer.len();
        let (mut cx, mut cy) = (0.0, 0.0);
        for i in 0..n {
            let (a, b) = (outer[i], outer[(i + 1) % n]);
            let cross = a[0] * b[1] - b[0] * a[1];
            cx += (a[0] + b[0]) * cross;
            cy += (a[1] + b[1]) * cross;
        }
        [cx / (3.0 * a2), cy / (3.0 * a2)]
    } else {
        *outer.first()?
    };
    if c.iter().all(|v| v.is_finite()) && inside(rings, c) {
        return Some(c);
    }
    let (lo, hi) = outer.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
        (lo.min(p[1]), hi.max(p[1]))
    });
    for y in [
        c[1],
        (lo + hi) / 2.0,
        lo + (hi - lo) / 4.0,
        lo + 3.0 * (hi - lo) / 4.0,
    ] {
        if let Some(p) = widest_stretch(rings, y) {
            return Some(p);
        }
    }
    None
}

fn widest_stretch(rings: &[Vec<P>], y: f64) -> Option<P> {
    if !y.is_finite() {
        return None;
    }
    let mut xs = Vec::new();
    for ring in rings {
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            if (a[1] > y) != (b[1] > y) {
                xs.push(a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
            }
        }
    }
    xs.retain(|x| x.is_finite());
    xs.sort_by(f64::total_cmp);
    xs.as_chunks::<2>()
        .0
        .iter()
        .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
        .filter(|w| w[1] > w[0])
        .map(|w| [(w[0] + w[1]) / 2.0, y])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQ: Square = Square {
        min: 0.0,
        max: 10.0,
    };

    #[test]
    fn ring_clipped_to_square() {
        let ring = [
            [-5.0, -5.0],
            [5.0, -5.0],
            [5.0, 5.0],
            [-5.0, 5.0],
            [-5.0, -5.0],
        ];
        let c = clip_ring(&ring, SQ);
        assert_eq!(c.first(), c.last());
        assert!((area(&c) - 25.0).abs() < 1e-9);
        let away = [[20.0, 20.0], [30.0, 20.0], [30.0, 30.0]];
        assert!(clip_ring(&away, SQ).is_empty());
    }

    #[test]
    fn line_clipped_in_parts() {
        let l = [[-5.0, 5.0], [15.0, 5.0], [15.0, 7.0], [-5.0, 7.0]];
        let parts = clip_line(&l, SQ);
        assert_eq!(
            parts,
            [vec![[0.0, 5.0], [10.0, 5.0]], vec![[10.0, 7.0], [0.0, 7.0]]]
        );
        assert!(clip_line(&[[0.0, f64::NAN], [5.0, 5.0]], SQ).is_empty());
    }

    #[test]
    fn even_odd_hole_is_not_filled() {
        let outer = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let hole = vec![[2.0, 2.0], [8.0, 2.0], [8.0, 8.0], [2.0, 8.0]];
        let t = tessellate(&[outer, hole]).unwrap();
        let sum: f64 = t
            .chunks(3)
            .map(|v| {
                let v: Vec<P> = v
                    .iter()
                    .map(|p| [f64::from(p[0]), f64::from(p[1])])
                    .collect();
                area(&v)
            })
            .sum();
        assert!((sum - 64.0).abs() < 1e-3, "{sum}");
    }

    #[test]
    fn inside_point_of_a_u() {
        let u = vec![vec![
            [0.0, 0.0],
            [3.0, 0.0],
            [3.0, 10.0],
            [7.0, 10.0],
            [7.0, 0.0],
            [10.0, 0.0],
            [10.0, 12.0],
            [0.0, 12.0],
        ]];
        let p = inside_point(&u).unwrap();
        assert!(inside(&u, p), "{p:?}");
        assert!(inside_point(&[vec![]]).is_none());
        assert!(inside_point(&[vec![[f64::NAN, 0.0], [1.0, 1.0], [2.0, 0.0]]]).is_none());
    }
}
