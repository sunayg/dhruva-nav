// SPDX-License-Identifier: GPL-3.0-or-later

//! Isolines of pressure (isobars every 4 hPa, or 2 hPa) and of wave height
//! (every metre), with labels, and H and L marks for pressure
//! (design §5.2).
//!
//! The approach is the one of OpenCPN's grib_pi isobar overlay
//! (`GribOverlayFactory::RenderGribIsobar`, GPL-2.0-or-later): marching
//! squares on a grid, the lines drawn as polylines with a label in a gap of
//! the line. What differs is where the grid comes from and how tiles join:
//!
//! - The grid is the field sampled with the field store's own sampling (so
//!   chart time, interpolation and the join at 180° are the store's) on a
//!   raster of [`CELL_PX`] world pixels, fixed on the world: every tile
//!   that holds a node holds the same value in it, so the contours of two
//!   tiles are the same lines where they overlap, and meet at the edge with
//!   no gap or seam. A tile draws the cells that reach into it (a painter
//!   cuts lines at the tile edge).
//! - Labels are placed on world blocks, not along each tile's own lines: in
//!   each block, for each level, at most one label, on the line nearest the
//!   block's centre, and only if it is within the middle part of the block.
//!   Every tile works out the same labels, so none is missing or doubled;
//!   the tile that holds a label's anchor draws its text, and every tile
//!   leaves the same gap in the line under it. Two labels of one level are
//!   at least [`MIN_LABEL_SPACING_MM`] apart.
//! - A high or a low is a raster node that is the strict extremum of the
//!   nodes within [`EXTREMUM_MM`] (ties broken by position, so a flat patch
//!   has none). A window that is not all data (the edge of the data) never
//!   gives one. The tile that holds the node draws it.
//!
//! Colours are palette roles: lines `muted`, text `primary`.

use std::collections::{HashMap, VecDeque};

use dhruva_plugin_protocol::FieldQuantity;
use dhruva_s52::drawlist::{DrawItem, LineKind};

use super::{Job, Over, Sink, lat_lon, line_px, ramps, sane_ppm, tile_units};

/// Two labels of the same level are at least this far apart (the larger of
/// their horizontal and vertical distances), in millimetres.
pub const MIN_LABEL_SPACING_MM: f32 = 15.0;

/// The raster's spacing, in world pixels.
const CELL_PX: i64 = 8;
/// The side of a label block, in millimetres.
const LABEL_BLOCK_MM: f32 = 60.0;
/// The part of a block, each side of its centre, in which a label may go.
const WINDOW: f64 = 0.3;
/// How far apart a high or a low must be from a higher or lower point.
pub const EXTREMUM_MM: f32 = 12.0;
/// Text size of labels and of the value under H and L.
const TEXT_MM: f32 = 3.0;
/// Text size of the H and L letters.
const MARK_MM: f32 = 6.0;
/// The most levels of one tile (a field with a wild range).
const MAX_LEVELS: i64 = 200;
/// Palette roles: the lines and the text.
const LINE_COLOUR: u16 = 2;
const TEXT_COLOUR: u16 = 0;

/// How far apart the isobars are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spacing {
    /// 4 hPa for pressure.
    Standard,
    /// 2 hPa for pressure.
    Fine,
}

/// The step between lines in display units (hPa or m); `None` for a
/// quantity with no isolines.
pub fn step_of(q: FieldQuantity, spacing: Spacing) -> Option<f32> {
    match (q, spacing) {
        (FieldQuantity::PressureMslPa, Spacing::Standard) => Some(4.0),
        (FieldQuantity::PressureMslPa, Spacing::Fine) => Some(2.0),
        (FieldQuantity::WaveHeightM, _) => Some(1.0),
        _ => None,
    }
}

type Key = (u8, i64, i64);

/// Raster nodes `(i, j)` at world pixel `(i, j) · CELL_PX`.
pub(super) struct Raster {
    i0: i64,
    j0: i64,
    nx: usize,
    v: Vec<f32>,
}

impl Raster {
    fn at(&self, i: i64, j: i64) -> f32 {
        self.v[(j - self.j0) as usize * self.nx + (i - self.i0) as usize]
    }

    /// Where the contour of `level` crosses the edge `key` (world px).
    pub(super) fn crossing(&self, key: Key, level: f32) -> [f64; 2] {
        let (kind, i, j) = key;
        let (v0, v1, di, dj) = if kind == 0 {
            (self.at(i, j), self.at(i + 1, j), 1, 0)
        } else {
            (self.at(i, j), self.at(i, j + 1), 0, 1)
        };
        let t = f64::from((level - v0) / (v1 - v0));
        let c = CELL_PX as f64;
        [
            (i as f64 + t * f64::from(di)) * c,
            (j as f64 + t * f64::from(dj)) * c,
        ]
    }
}

pub(super) struct Seg {
    a: Key,
    b: Key,
    /// Mid-point, world px.
    pub(super) mid: [f64; 2],
    /// Does its cell reach into the tile?
    pub(super) near: bool,
}

/// The segments of one cell for `level`: pairs of edge keys.
fn cell_segments(r: &Raster, i: i64, j: i64, level: f32) -> Vec<(Key, Key)> {
    let (a, b, c, d) = (
        r.at(i, j),
        r.at(i + 1, j),
        r.at(i + 1, j + 1),
        r.at(i, j + 1),
    );
    if a.is_nan() || b.is_nan() || c.is_nan() || d.is_nan() {
        return Vec::new();
    }
    let idx = u8::from(a >= level)
        | (u8::from(b >= level) << 1)
        | (u8::from(c >= level) << 2)
        | (u8::from(d >= level) << 3);
    let (t, rt, bt, lf) = ((0, i, j), (1, i + 1, j), (0, i, j + 1), (1, i, j));
    let centre_high = (a + b + c + d) / 4.0 >= level;
    match idx {
        0 | 15 => vec![],
        1 | 14 => vec![(lf, t)],
        2 | 13 => vec![(t, rt)],
        3 | 12 => vec![(lf, rt)],
        4 | 11 => vec![(rt, bt)],
        6 | 9 => vec![(t, bt)],
        7 | 8 => vec![(lf, bt)],
        5 => {
            if centre_high {
                vec![(t, rt), (lf, bt)]
            } else {
                vec![(lf, t), (rt, bt)]
            }
        }
        _ => {
            // 10: b and d are high.
            if centre_high {
                vec![(lf, t), (rt, bt)]
            } else {
                vec![(t, rt), (lf, bt)]
            }
        }
    }
}

/// Join segments that share an edge into polylines (closed ones end where
/// they began).
pub(super) fn chains(segs: &[&Seg]) -> Vec<Vec<Key>> {
    let mut adj: HashMap<Key, Vec<usize>> = HashMap::new();
    for (n, s) in segs.iter().enumerate() {
        adj.entry(s.a).or_default().push(n);
        adj.entry(s.b).or_default().push(n);
    }
    let mut used = vec![false; segs.len()];
    let mut out = Vec::new();
    for first in 0..segs.len() {
        if used[first] {
            continue;
        }
        used[first] = true;
        let mut line = VecDeque::from([segs[first].a, segs[first].b]);
        for forward in [true, false] {
            loop {
                let end = if forward {
                    line[line.len() - 1]
                } else {
                    line[0]
                };
                let next = adj
                    .get(&end)
                    .and_then(|v| v.iter().copied().find(|&n| !used[n]));
                let Some(n) = next else { break };
                used[n] = true;
                let other = if segs[n].a == end {
                    segs[n].b
                } else {
                    segs[n].a
                };
                if forward {
                    line.push_back(other);
                } else {
                    line.push_front(other);
                }
            }
        }
        out.push(line.into_iter().collect());
    }
    out
}

/// The field (its speed, for a vector) as `display` gives it, on the raster
/// over the world pixels `x` by `y` and a cell beyond.
pub(super) fn raster(
    job: &Job,
    x: (i64, i64),
    y: (i64, i64),
    display: fn(f32) -> f32,
) -> Result<Raster, Over> {
    let c = CELL_PX;
    let size = 256i64 << job.tile.z;
    let (i0, i1) = (x.0.div_euclid(c) - 1, x.1.div_euclid(c) + 1);
    let (j0, j1) = (y.0.div_euclid(c) - 1, y.1.div_euclid(c) + 1);
    let (nx, ny) = ((i1 - i0 + 1) as usize, (j1 - j0 + 1) as usize);
    let mut r = Raster {
        i0,
        j0,
        nx,
        v: vec![f32::NAN; nx * ny],
    };
    let mut points = Vec::new();
    let mut slots = Vec::new();
    for j in j0..=j1 {
        for i in i0..=i1 {
            if (0..=size).contains(&(j * c)) {
                points.push(lat_lon((i * c) as f64, (j * c) as f64, job.tile.z));
                slots.push((j - j0) as usize * nx + (i - i0) as usize);
            }
        }
    }
    if points.is_empty() {
        return Ok(r);
    }
    let comps = job.q.components();
    let values = job.sample(&points)?;
    for (slot, v) in slots.into_iter().zip(values.chunks_exact(comps)) {
        let d = display(if comps == 2 { v[0].hypot(v[1]) } else { v[0] });
        r.v[slot] = if ramps::is_sane(job.q, d) {
            d
        } else {
            f32::NAN
        };
    }
    Ok(r)
}

/// The segments of the contour of `level` in the cells over `x` by `y`;
/// `near` marks those that reach the tile at `(tx0, ty0)`. `None`: the
/// tile's time or work ran out.
pub(super) fn contour(
    r: &Raster,
    x: (i64, i64),
    y: (i64, i64),
    level: f32,
    (tx0, ty0): (i64, i64),
    sink: &mut Sink,
) -> Option<Vec<Seg>> {
    let c = CELL_PX;
    let near = |ci: i64, cj: i64| {
        ci * c + c > tx0 - c
            && ci * c < tx0 + 256 + c
            && cj * c + c > ty0 - c
            && cj * c < ty0 + 256 + c
    };
    let mut segs = Vec::new();
    for cj in y.0.div_euclid(c)..y.1.div_euclid(c) {
        for ci in x.0.div_euclid(c)..x.1.div_euclid(c) {
            if ci % 64 == 0 && !sink.tick() {
                return None;
            }
            let found = cell_segments(r, ci, cj, level);
            if !sink.work(found.len()) {
                return None;
            }
            for (a, b) in found {
                let (pa, pb) = (r.crossing(a, level), r.crossing(b, level));
                segs.push(Seg {
                    a,
                    b,
                    mid: [(pa[0] + pb[0]) / 2.0, (pa[1] + pb[1]) / 2.0],
                    near: near(ci, cj),
                });
            }
        }
    }
    Some(segs)
}

/// A label's place: the level, and where its anchor is (world px).
struct Label {
    text: String,
    at: [f64; 2],
}

/// The isolines of a tile.
pub(super) fn tile(job: &Job, spacing: Spacing, sink: &mut Sink) -> Result<(), Over> {
    let q = job.q;
    let Some(step) = step_of(q, spacing) else {
        return Ok(());
    };
    let ppm = sane_ppm(job.ppm);
    let c = CELL_PX;
    let size = 256i64 << job.tile.z;
    // A block size that divides the world: the labels are the same on both
    // sides of 180°. A power of two of blocks round the world, so the size
    // stays a multiple of the raster's cell.
    let want = (LABEL_BLOCK_MM * ppm).max(4.0 * c as f32);
    let blocks_round = (2.0f32.powf((size as f32 / want).log2().round())).max(1.0) as i64;
    let block = (size / blocks_round).max(4 * c);
    let w_nodes = (((EXTREMUM_MM * ppm) / c as f32).ceil() as i64).max(2);
    let reach = w_nodes * c + c;
    let (tx0, ty0) = (i64::from(job.tile.x) * 256, i64::from(job.tile.y) * 256);
    let (tx1, ty1) = (tx0 + 256, ty0 + 256);

    // The raster: whole blocks, so every block's labels are the same in
    // every tile that holds the block.
    let b0x = (tx0 - reach).div_euclid(block);
    let b1x = (tx1 + reach).div_euclid(block);
    let b0y = (ty0 - reach).div_euclid(block);
    let b1y = (ty1 + reach).div_euclid(block);
    let (i0, i1) = (b0x * block / c, (b1x + 1) * block / c);
    let (j0, j1) = (b0y * block / c, (b1y + 1) * block / c);
    let (nx, ny) = ((i1 - i0 + 1) as usize, (j1 - j0 + 1) as usize);
    let mut r = Raster {
        i0,
        j0,
        nx,
        v: vec![f32::NAN; nx * ny],
    };
    let mut points = Vec::new();
    let mut slots = Vec::new();
    for j in j0..=j1 {
        for i in i0..=i1 {
            // The raster wraps at 180°: a node past the world's width is
            // the one that many pixels round.
            let (wx, wy) = (i * c, j * c);
            if (0..=size).contains(&wy) {
                points.push(lat_lon(wx as f64, wy as f64, job.tile.z));
                slots.push((j - j0) as usize * nx + (i - i0) as usize);
            }
        }
    }
    if points.is_empty() {
        return Ok(());
    }
    let values = job.sample(&points)?;
    for (slot, v) in slots.into_iter().zip(values) {
        // Garbage is no data, so no contour and no extreme comes from it.
        let d = ramps::to_display(q, v);
        r.v[slot] = if ramps::is_sane(q, d) { d } else { f32::NAN };
    }

    // The levels.
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for v in r.v.iter().filter(|v| v.is_finite()) {
        lo = lo.min(*v);
        hi = hi.max(*v);
    }
    if lo <= hi {
        let k0 = (lo / step).ceil() as i64;
        let k1 = ((hi / step).floor() as i64).min(k0.saturating_add(MAX_LEVELS));
        let text_px = (TEXT_MM * ppm).clamp(9.0, 24.0);
        let near = |ci: i64, cj: i64| {
            ci * c + c > tx0 - c && ci * c < tx1 + c && cj * c + c > ty0 - c && cj * c < ty1 + c
        };
        let win = ((WINDOW * block as f64 / c as f64).floor() as i64 * c) as f64;
        let mut labels: Vec<Label> = Vec::new();
        let mut lines: Vec<Vec<Vec<[f64; 2]>>> = Vec::new();
        let mut line_levels: Vec<f32> = Vec::new();
        for k in k0..=k1 {
            let level = k as f32 * step;
            let mut segs: Vec<Seg> = Vec::new();
            for cj in j0..j1 {
                for ci in i0..i1 {
                    // The time is looked at now and then, and the segments
                    // are counted against the tile's share of work.
                    if (ci - i0) % 64 == 0 && !sink.tick() {
                        return Ok(());
                    }
                    let found = cell_segments(&r, ci, cj, level);
                    if !sink.work(found.len()) {
                        return Ok(());
                    }
                    for (a, b) in found {
                        let (pa, pb) = (r.crossing(a, level), r.crossing(b, level));
                        segs.push(Seg {
                            a,
                            b,
                            mid: [(pa[0] + pb[0]) / 2.0, (pa[1] + pb[1]) / 2.0],
                            near: near(ci, cj),
                        });
                    }
                }
            }
            if segs.is_empty() {
                continue;
            }
            // One label for each block: the segment nearest the centre
            // that is within the middle of the block.
            let mut best: HashMap<(i64, i64), (f64, [f64; 2])> = HashMap::new();
            for s in &segs {
                let (bx, by) = (
                    (s.mid[0] / block as f64).floor() as i64,
                    (s.mid[1] / block as f64).floor() as i64,
                );
                let centre = [
                    (bx * block) as f64 + block as f64 / 2.0,
                    (by * block) as f64 + block as f64 / 2.0,
                ];
                let (dx, dy) = (s.mid[0] - centre[0], s.mid[1] - centre[1]);
                if dx.abs() > win || dy.abs() > win {
                    continue;
                }
                let d = dx * dx + dy * dy;
                let better = match best.get(&(bx, by)) {
                    None => true,
                    Some((bd, bm)) => {
                        d < *bd || (d == *bd && (s.mid[0], s.mid[1]) < (bm[0], bm[1]))
                    }
                };
                if better {
                    best.insert((bx, by), (d, s.mid));
                }
            }
            let text = format!("{}", level.round() as i64);
            for (_, (_, at)) in best {
                labels.push(Label {
                    text: text.clone(),
                    at,
                });
            }
            // The lines of this level that reach the tile.
            let nearby: Vec<&Seg> = segs.iter().filter(|s| s.near).collect();
            let polys = chains(&nearby)
                .into_iter()
                .map(|chain| {
                    chain
                        .into_iter()
                        .map(|key| r.crossing(key, level))
                        .collect::<Vec<[f64; 2]>>()
                })
                .collect();
            lines.push(polys);
            line_levels.push(level);
        }
        // Boxes of the labels, for the gaps they leave in the lines.
        let boxes: Vec<[f64; 4]> = labels
            .iter()
            .map(|l| {
                [
                    l.at[0],
                    l.at[1],
                    f64::from(text_px) * 0.3 * l.text.len() as f64 + 3.0,
                    f64::from(text_px) * 0.6 + 1.0,
                ]
            })
            .collect();
        let width = line_px(ppm);
        for polys in &lines {
            for poly in polys {
                let mut run: Vec<[f32; 2]> = Vec::new();
                let flush = |run: &mut Vec<[f32; 2]>, sink: &mut Sink| {
                    if run.len() >= 2 {
                        sink.push(DrawItem::Line {
                            colour: LINE_COLOUR,
                            width_px: width,
                            dash: LineKind::Solid,
                            points: std::mem::take(run),
                        });
                    } else {
                        run.clear();
                    }
                };
                for p in poly {
                    let hidden = boxes
                        .iter()
                        .any(|b| (p[0] - b[0]).abs() < b[2] && (p[1] - b[1]).abs() < b[3]);
                    if hidden {
                        flush(&mut run, sink);
                    } else {
                        run.push(tile_units(job.tile, p[0], p[1]));
                    }
                }
                flush(&mut run, sink);
            }
        }
        let mut anchored: Vec<&Label> = labels
            .iter()
            .filter(|l| {
                (tx0 as f64..tx1 as f64).contains(&l.at[0])
                    && (ty0 as f64..ty1 as f64).contains(&l.at[1])
            })
            .collect();
        // The same order whichever tile asks.
        anchored.sort_by(|a, b| {
            (a.at[1], a.at[0], &a.text)
                .partial_cmp(&(b.at[1], b.at[0], &b.text))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for l in anchored {
            sink.push(DrawItem::Text {
                text: l.text.clone(),
                at: tile_units(job.tile, l.at[0], l.at[1]),
                offset_px: [0.0, 0.0],
                size_px: text_px,
                colour: TEXT_COLOUR,
                hjust: 1,
                vjust: 2,
                important: false,
            });
        }
    }
    if q == FieldQuantity::PressureMslPa {
        marks(job, &r, w_nodes, (tx0, ty0, tx1, ty1), ppm, sink);
    }
    Ok(())
}

/// H and L at the raster's local extremes in the tile.
fn marks(
    job: &Job,
    r: &Raster,
    w: i64,
    (tx0, ty0, tx1, ty1): (i64, i64, i64, i64),
    ppm: f32,
    sink: &mut Sink,
) {
    let c = CELL_PX;
    let letter_px = (MARK_MM * ppm).clamp(14.0, 40.0);
    let value_px = (TEXT_MM * ppm).clamp(9.0, 24.0);
    for j in (ty0 + c - 1).div_euclid(c)..(ty1 + c - 1).div_euclid(c) {
        for i in (tx0 + c - 1).div_euclid(c)..(tx1 + c - 1).div_euclid(c) {
            // The window is in the raster: it reaches `w` nodes, and the
            // raster reaches `w + 1` beyond the tile.
            let v = r.at(i, j);
            if !v.is_finite() {
                continue;
            }
            let (mut high, mut low) = (true, true);
            'window: for dj in -w..=w {
                for di in -w..=w {
                    if di == 0 && dj == 0 {
                        continue;
                    }
                    let o = r.at(i + di, j + dj);
                    if !o.is_finite() {
                        // The edge of the data: no mark.
                        high = false;
                        low = false;
                        break 'window;
                    }
                    // A tie goes to the node with the smaller (i, j).
                    let first = (j + dj, i + di) < (j, i);
                    if o > v || (o == v && first) {
                        high = false;
                    }
                    if o < v || (o == v && first) {
                        low = false;
                    }
                    if !high && !low {
                        break 'window;
                    }
                }
            }
            if !(high || low) {
                continue;
            }
            let at = tile_units(job.tile, (i * c) as f64, (j * c) as f64);
            sink.push(DrawItem::Text {
                text: if high { "H" } else { "L" }.into(),
                at,
                offset_px: [0.0, 0.0],
                size_px: letter_px,
                colour: TEXT_COLOUR,
                hjust: 1,
                vjust: 2,
                important: true,
            });
            sink.push(DrawItem::Text {
                text: format!("{}", v.round() as i64),
                at,
                offset_px: [0.0, letter_px * 0.55],
                size_px: value_px,
                colour: TEXT_COLOUR,
                hjust: 1,
                vjust: 3,
                important: false,
            });
        }
    }
}
