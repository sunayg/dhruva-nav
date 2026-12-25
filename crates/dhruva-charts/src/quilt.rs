// SPDX-License-Identifier: GPL-3.0-or-later

//! Picks the charts a tile draws, by OpenCPN's quilt rules
//! (`gui/src/quilt.cpp`: `GetNomScaleMin`, `GetNomScaleMax`,
//! `AdjustRefOnZoom`; `gui/src/mbtiles/mbtiles.cpp` for the pack cut-off).
//!
//! Each chart gets a usable range of view scales. The reference chart is the
//! most detailed one whose range holds the view; it is drawn with every less
//! detailed chart under it. More detailed charts wait until zoomed into.
//!
//! OpenCPN picks one reference for the whole screen and keeps it when a zoom
//! lands between two ranges. Tiles here are drawn on their own and have no
//! such memory, so a zoom that falls in a gap uses the most detailed chart
//! not yet too zoomed out for (a coarser chart, overzoomed) instead. Ranges
//! are worked out per chart, not per tile: see [`Quilt`].
//!
//! ENC cells are treated as KAPs: the same ranges, and they join KAPs as
//! candidates for the reference chart. This is Dhruva's design, not
//! OpenCPN's: OpenCPN quilts raster and vector charts separately, and
//! gives vector charts a zoom-out limit of native x 4 x modifier, where
//! here they get a KAP's native x modifier (the plan asks for KAP ranges).
//! Charts are compared by scale whatever their kind; which of a KAP and an
//! ENC draws where is decided when drawing (see [`crate::TileRenderer`]).

use crate::source::{ChartInfo, ChartKind, ChartSource};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Scale denominator of a zoom-0 tile (see `dhruva_core::zoom_for_scale`).
const Z0_SCALE: f64 = 559_082_264.0;

/// A named set of chart folders and single charts (OpenCPN chart group).
#[derive(Clone, Debug, PartialEq)]
pub struct ChartGroup {
    pub id: String,
    pub name: String,
    pub elements: Vec<GroupElement>,
}

/// A folder or single chart in a [`ChartGroup`], minus `excluded` paths.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupElement {
    pub path: PathBuf,
    pub excluded: Vec<PathBuf>,
}

/// Whether the chart at `chart_path` is in `group`: under (or equal to) one
/// of its elements and not under (or equal to) that element's exclusions.
/// Paths are compared as given, by components.
pub fn in_group(chart_path: &Path, group: &ChartGroup) -> bool {
    group.elements.iter().any(|e| {
        chart_path.starts_with(&e.path) && !e.excluded.iter().any(|x| chart_path.starts_with(x))
    })
}

/// User choices that change which charts are drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuiltSettings {
    /// OpenCPN's chart zoom modifier, -5 (less detail) to +5 (more).
    pub detail: i8,
    /// Only charts in this group are drawn; `None` is all charts.
    pub group: Option<ChartGroup>,
    /// Charts the user hid from the quilt.
    pub hidden: HashSet<PathBuf>,
    /// Folder rank of each chart: 0 draws on top. A chart not listed ranks
    /// below every listed one.
    pub rank: HashMap<PathBuf, u32>,
}

/// KAPs and ENCs: single-scale charts that quilt together (OpenCPN's
/// reference kinds). Tile packs and base maps are not.
fn fixed_scale(k: ChartKind) -> bool {
    matches!(k, ChartKind::Bsb | ChartKind::Enc)
}

/// Charts of one quilting family: KAPs and ENCs together, else by kind.
fn same_family(a: ChartKind, b: ChartKind) -> bool {
    a == b || (fixed_scale(a) && fixed_scale(b))
}

/// Scale (1:N) of a tile at zoom `z`.
pub fn view_scale(z: u8) -> f64 {
    Z0_SCALE / 2f64.powi(i32::from(z))
}

/// Grid cells (one degree) a chart is filed under; a chart over more
/// cells than this is checked against every chart instead.
const MAX_GRID_CELLS: usize = 1024;

/// The one-degree cells (lat row, lon column) `b` covers, edges included,
/// or `None` past [`MAX_GRID_CELLS`]. Clamped to the world: clamping keeps
/// order, so two boxes that overlap share a cell.
fn grid_cells(b: &dhruva_core::Bounds) -> Option<Vec<(i32, i32)>> {
    let cell = |v: f64, lo: f64, hi: f64| v.clamp(lo, hi).floor() as i32;
    let (r0, r1) = (cell(b.south, -90.0, 90.0), cell(b.north, -90.0, 90.0));
    let lons: Vec<(i32, i32)> = if b.west <= b.east {
        vec![(cell(b.west, -180.0, 180.0), cell(b.east, -180.0, 180.0))]
    } else {
        vec![
            (cell(b.west, -180.0, 180.0), 180),
            (-180, cell(b.east, -180.0, 180.0)),
        ]
    };
    let rows = usize::try_from(r1 - r0 + 1).unwrap_or(0);
    let cols: usize = lons
        .iter()
        .map(|(a, z)| usize::try_from(z - a + 1).unwrap_or(0))
        .sum();
    if rows.saturating_mul(cols) > MAX_GRID_CELLS {
        return None;
    }
    let mut out = Vec::with_capacity(rows * cols);
    for r in r0..=r1 {
        for &(a, z) in &lons {
            for c in a..=z {
                out.push((r, c));
            }
        }
    }
    Some(out)
}

/// For each chart, the other charts whose bounds intersect its own, in
/// index order. Charts are filed in a one-degree grid so that each is
/// checked only against those near it (a large chart set is thousands of
/// charts); the answer is that of checking every pair.
fn overlapping(charts: &[&ChartInfo]) -> Vec<Vec<usize>> {
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    let mut big: Vec<usize> = Vec::new();
    let cells: Vec<Option<Vec<(i32, i32)>>> =
        charts.iter().map(|c| grid_cells(&c.bounds)).collect();
    for (i, cs) in cells.iter().enumerate() {
        match cs {
            Some(cs) => cs.iter().for_each(|k| grid.entry(*k).or_default().push(i)),
            None => big.push(i),
        }
    }
    let mut mark = vec![usize::MAX; charts.len()];
    (0..charts.len())
        .map(|i| {
            let mut out = Vec::new();
            let mut consider = |j: usize, out: &mut Vec<usize>| {
                if j != i && mark[j] != i {
                    mark[j] = i;
                    if charts[i].bounds.intersects(&charts[j].bounds) {
                        out.push(j);
                    }
                }
            };
            match &cells[i] {
                Some(cs) => {
                    for k in cs {
                        for &j in grid.get(k).into_iter().flatten() {
                            consider(j, &mut out);
                        }
                    }
                    for &j in &big {
                        consider(j, &mut out);
                    }
                }
                None => (0..charts.len()).for_each(|j| consider(j, &mut out)),
            }
            out.sort_unstable();
            out
        })
        .collect()
}

/// Usable view-scale range of one chart: shown while `max < view < min`.
#[derive(Clone, Copy, Debug)]
struct Range {
    min: f64,
    max: f64,
}

impl Range {
    /// Not too far zoomed out for the chart (5 % leeway, as OpenCPN).
    fn fits_out(&self, v: f64) -> bool {
        v < self.min * 1.05
    }
    fn holds(&self, v: f64) -> bool {
        self.fits_out(v) && v > self.max
    }
}

/// The quilt for one set of active charts and settings: every chart's usable
/// range, worked out once so that each tile only looks them up.
///
/// OpenCPN works the ranges out per screen from the charts in view. Here
/// each chart's neighbours are the active charts whose bounds overlap its
/// own, so a chart has the same range in every tile and tiles join without
/// seams:
/// - the zoomed-out x24 goes to a chart with no coarser chart of its kind
///   overlapping it; a tile pack also needs no KAP or ENC overlapping it
///   (beside them only they, OpenCPN's reference kinds, get it). KAPs and
///   ENCs count as one kind here;
/// - unlimited overzoom goes to a chart with no more detailed chart of any
///   kind overlapping it;
/// - hole filling stretches a chart's range against the next coarser and
///   next more detailed overlapping chart of its kind.
pub struct Quilt {
    settings: QuiltSettings,
    ranges: HashMap<PathBuf, Range>,
    /// CM93 sets that may be drawn (not hidden, in the group). They have no
    /// range: a set fills the whole tile under every other chart.
    cm93: HashSet<PathBuf>,
}

impl Quilt {
    /// `active`: the charts that may be drawn (base maps are always drawn
    /// and need not be listed; CM93 sets are drawn under every other chart
    /// and never change another chart's range). Charts not in it are never drawn, nor are
    /// those outside `settings.group` or in `settings.hidden`; such charts
    /// are dropped before any range is worked out, so they affect no other.
    pub fn new(active: &[Arc<dyn ChartSource>], settings: QuiltSettings) -> Quilt {
        let shown: Vec<&ChartInfo> = active
            .iter()
            .map(|c| c.info())
            .filter(|i| i.kind != ChartKind::Basemap)
            .filter(|i| !settings.hidden.contains(&i.path))
            .filter(|i| settings.group.as_ref().is_none_or(|g| in_group(&i.path, g)))
            .collect();
        // CM93 sets are not quilt charts: they never limit or cut another
        // chart's range, and are never a reference chart.
        let cm93: HashSet<PathBuf> = shown
            .iter()
            .filter(|i| i.kind == ChartKind::Cm93)
            .map(|i| i.path.clone())
            .collect();
        let charts: Vec<&ChartInfo> = shown
            .into_iter()
            .filter(|i| i.kind != ChartKind::Cm93)
            .collect();
        let modf = 16f64
            .powf(f64::from(settings.detail) / 5.0)
            .clamp(0.2, 16.0);
        // Every other chart whose bounds overlap each chart's.
        let near = overlapping(&charts);
        // Those of the same family.
        let neighbours: Vec<Vec<usize>> = near
            .iter()
            .enumerate()
            .map(|(i, nb)| {
                nb.iter()
                    .copied()
                    .filter(|&j| same_family(charts[j].kind, charts[i].kind))
                    .collect()
            })
            .collect();

        // OpenCPN GetNomScaleMax / GetNomScaleMin, plus the x24 and the
        // unlimited overzoom of AdjustRefOnZoom.
        let base: Vec<Range> = charts
            .iter()
            .zip(neighbours.iter().zip(&near))
            .map(|(c, (nb, all))| {
                let s = f64::from(c.scale);
                let finer = all.iter().any(|&j| charts[j].scale < c.scale);
                let coarser = nb.iter().any(|&j| charts[j].scale > c.scale);
                let kap_beside = c.kind == ChartKind::MbTiles
                    && all.iter().any(|&j| fixed_scale(charts[j].kind));
                let mut min = match c.kind {
                    // OpenCPN applies no modifier to MBTiles: its renderer
                    // changes level instead.
                    ChartKind::MbTiles => s * 4.0,
                    _ => s * modf,
                };
                if !coarser && !kap_beside {
                    min *= 24.0;
                }
                Range {
                    min,
                    max: if finer { s / 4.0 } else { 1.0 },
                }
            })
            .collect();

        // Nearest coarser / more detailed overlapping charts of the kind.
        let next = |i: usize, coarser: bool| -> Vec<usize> {
            let s = charts[i].scale;
            let side: Vec<usize> = neighbours[i]
                .iter()
                .copied()
                .filter(|&j| (charts[j].scale > s) == coarser && charts[j].scale != s)
                .collect();
            let best = if coarser {
                side.iter().map(|&j| charts[j].scale).min()
            } else {
                side.iter().map(|&j| charts[j].scale).max()
            };
            side.into_iter()
                .filter(|&j| Some(charts[j].scale) == best)
                .collect()
        };
        // Step 1: reach out to just past the next coarser chart's zoom-in
        // limit, at most doubling the range.
        let step1: Vec<Range> = (0..charts.len())
            .map(|i| {
                let mut r = base[i];
                if let Some(m) = next(i, true).iter().map(|&j| base[j].max).reduce(f64::max) {
                    r.min = r.min.max(m + 1.0).min(base[i].min * 2.0);
                }
                r
            })
            .collect();
        // Step 2: for charts between a finer and a coarser one, reach in to
        // just past the finer chart's zoomed-out limit.
        let ranges = (0..charts.len())
            .map(|i| {
                let mut r = step1[i];
                if !next(i, true).is_empty()
                    && let Some(m) = next(i, false)
                        .iter()
                        .map(|&j| step1[j].min)
                        .reduce(f64::min)
                {
                    r.max = r.max.min(m - 1.0);
                }
                (charts[i].path.clone(), r)
            })
            .collect();
        Quilt {
            settings,
            ranges,
            cm93,
        }
    }

    /// Whether the quilt has any chart (base maps are not counted).
    pub fn has_charts(&self) -> bool {
        !self.ranges.is_empty()
    }

    pub fn settings(&self) -> &QuiltSettings {
        &self.settings
    }

    /// Folder rank of a chart (0 is the top); `u32::MAX` if it has none.
    pub fn rank_of(&self, path: &Path) -> u32 {
        self.settings.rank.get(path).copied().unwrap_or(u32::MAX)
    }

    /// The charts to draw at zoom `z`, coarse (largest scale) first, base
    /// maps ahead of everything, then the rest by folder rank. `candidates` are the charts that cover the
    /// tile and can draw at `z` (`min_draw_zoom`).
    pub fn select(&self, candidates: &[Arc<dyn ChartSource>], z: u8) -> Vec<Arc<dyn ChartSource>> {
        let v = view_scale(z);
        let mut charts: Vec<(&Arc<dyn ChartSource>, Range)> = candidates
            .iter()
            .filter_map(|c| self.ranges.get(&c.info().path).map(|r| (c, *r)))
            .collect();
        // Most detailed first; stable, so equal scales keep the caller's order.
        charts.sort_by_key(|(c, _)| c.info().scale);
        let of = |f: &dyn Fn(ChartKind) -> bool| -> Vec<(&Arc<dyn ChartSource>, Range)> {
            charts
                .iter()
                .copied()
                .filter(|(c, _)| f(c.info().kind))
                .collect()
        };
        // KAPs and ENCs together.
        let fixed = of(&fixed_scale);
        let mbt = of(&|k| k == ChartKind::MbTiles);

        let mut out: Vec<Arc<dyn ChartSource>> = Vec::new();
        if let Some(rs) = reference(&fixed, v) {
            out.extend(coarser_than(&fixed, rs));
            // Beside KAPs or ENCs a pack stays while not too far zoomed out
            // for it, however far in (OpenCPN keeps any pack whose zoom
            // factor is above 0.2).
            out.extend(
                mbt.iter()
                    .filter(|(_, r)| r.fits_out(v))
                    .map(|(c, _)| (*c).clone()),
            );
        } else if let Some(rs) = reference(&mbt, v) {
            out.extend(coarser_than(&mbt, rs));
        }
        // Large packs are not drawn far underzoomed (mbtiles.cpp: more than
        // 500 tiles and view beyond 20x the scale of the coarsest level).
        out.retain(|c| {
            c.info().kind != ChartKind::MbTiles
                || v <= 20.0 * f64::from(c.coarsest_scale())
                || c.tile_count().is_none_or(|n| n <= 500)
        });

        let mut maps: Vec<Arc<dyn ChartSource>> = candidates
            .iter()
            .filter(|c| c.info().kind == ChartKind::Basemap)
            .cloned()
            .collect();
        maps.sort_by_key(|c| std::cmp::Reverse(c.info().scale));
        // CM93 sets join the ranked sort (they still must be shown).
        out.extend(
            candidates
                .iter()
                .filter(|c| c.info().kind == ChartKind::Cm93 && self.cm93.contains(&c.info().path))
                .cloned(),
        );
        // Draw first to last: lowest folder (highest rank number) first;
        // in a folder CM93, then packs, then KAP/ENC, coarse to fine.
        // Stable, so equal keys keep their order.
        let tier = |k: ChartKind| match k {
            ChartKind::Cm93 => 0u8,
            ChartKind::MbTiles => 1,
            _ => 2,
        };
        out.sort_by_key(|c| {
            let i = c.info();
            (
                std::cmp::Reverse(self.rank_of(&i.path)),
                tier(i.kind),
                std::cmp::Reverse(i.scale),
            )
        });
        maps.extend(out);
        maps
    }
}

/// Scale of the reference chart: the most detailed whose range holds `v`.
/// If `v` falls between ranges, the most detailed chart not too far zoomed
/// out for (a coarser chart, overzoomed). `None` when every chart is.
fn reference(list: &[(&Arc<dyn ChartSource>, Range)], v: f64) -> Option<u32> {
    list.iter()
        .find(|(_, r)| r.holds(v))
        .or_else(|| list.iter().find(|(_, r)| r.fits_out(v)))
        .map(|(c, _)| c.info().scale)
}

fn coarser_than(
    list: &[(&Arc<dyn ChartSource>, Range)],
    scale: u32,
) -> impl Iterator<Item = Arc<dyn ChartSource>> {
    list.iter()
        .filter(move |(c, _)| c.info().scale >= scale)
        .map(|(c, _)| (*c).clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_core::Bounds;

    /// The grid finds exactly the overlaps of checking every pair: small
    /// and large boxes, boxes across 180 degrees, touching edges, the
    /// poles and a box with no area.
    #[test]
    fn grid_overlaps_match_every_pair() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 1_000_000) as f64 / 1_000_000.0
        };
        let mut infos = Vec::new();
        for i in 0..600 {
            let size = match i % 4 {
                0 => 0.05,
                1 => 1.0,
                2 => 12.0,
                _ => 70.0,
            };
            let s = -90.0 + next() * 180.0;
            let w = -180.0 + next() * 360.0;
            let n = (s + next() * size).min(90.0);
            let mut e = w + next() * size;
            if e > 180.0 {
                e -= 360.0;
            }
            infos.push(ChartInfo {
                path: PathBuf::from(format!("c{i}")),
                name: String::new(),
                kind: ChartKind::Bsb,
                bounds: Bounds {
                    south: s,
                    west: w,
                    north: n,
                    east: e,
                },
                scale: 50_000,
            });
        }
        let first = infos[0].clone();
        let edge = |s, w, n, e| ChartInfo {
            bounds: Bounds {
                south: s,
                west: w,
                north: n,
                east: e,
            },
            ..first.clone()
        };
        infos.push(edge(10.0, 20.0, 11.0, 21.0));
        infos.push(edge(11.0, 21.0, 12.0, 22.0));
        infos.push(edge(5.0, 5.0, 5.0, 5.0));
        infos.push(edge(-90.0, 179.0, 90.0, -179.0));
        infos.push(edge(85.0, -180.0, 90.0, 180.0));
        let refs: Vec<&ChartInfo> = infos.iter().collect();
        let got = overlapping(&refs);
        for (i, a) in refs.iter().enumerate() {
            let want: Vec<usize> = (0..refs.len())
                .filter(|&j| j != i && a.bounds.intersects(&refs[j].bounds))
                .collect();
            assert_eq!(got[i], want, "chart {i}: {:?}", a.bounds);
        }
    }
}
