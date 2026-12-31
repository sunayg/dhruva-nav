// SPDX-License-Identifier: GPL-3.0-or-later

//! Picks the charts a tile draws, after OpenCPN's quilt rules
//! (`gui/src/quilt.cpp`: `GetNomScaleMin`, `AdjustRefOnZoom`;
//! `gui/src/mbtiles/mbtiles.cpp` for the pack cut-off).
//!
//! Each chart gets a reach: how far out it may be drawn. A tile draws every
//! chart over it that reaches the tile's zoom, the most detailed on top.
//! More detailed charts wait until zoomed into.
//!
//! Where this differs from OpenCPN:
//! - OpenCPN picks one reference chart for the whole screen and draws it
//!   with the coarser charts. Tiles here are drawn on their own, so there is
//!   no reference and no zoom-in limit: a chart is never dropped for being
//!   zoomed far into, and reaches are worked out per chart, not per screen:
//!   see [`Quilt`].
//! - A chart gives up the far reach (x24) only to one that really takes
//!   over from it: a clearly coarser chart over more than a strip of it.
//!   Charts that only touch, or differ a little in scale, keep it, so a
//!   set of detailed charts side by side draws as far out as one chart.
//!
//! ENC cells are treated as KAPs: the same reach, and they quilt with KAPs.
//! This is Dhruva's design, not OpenCPN's: OpenCPN quilts raster and vector
//! charts separately, and gives vector charts a zoom-out limit of native x 4
//! x modifier, where here they get a KAP's native x modifier. Charts are
//! compared by scale whatever their kind; which of a KAP and an ENC draws
//! where is decided when drawing (see [`crate::TileRenderer`]).
//!
//! Of several copies of one ENC cell only the newest is in the quilt
//! (see [`crate::copies`]).

use crate::copies::copies;
use crate::source::{ChartInfo, ChartKind, ChartSource};
use dhruva_core::M_PER_NM;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A coarser chart takes over only if its scale is this many times larger.
const COARSER: f64 = 1.25;

/// ...and it covers more than this much of the chart's height and width.
const STRIP: f64 = 0.05;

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

/// A chart stretched more than this many times past its own scale is too
/// rough for the view: it goes under every finer chart.
pub const TOO_ROUGH: f64 = 4.0;

/// Whether a chart of 1:`scale` is too rough for tiles of zoom `z`. It asks
/// only the zoom, never the latitude, so every tile of one zoom agrees.
pub fn too_rough(scale: u32, z: u8) -> bool {
    f64::from(scale) > TOO_ROUGH * view_scale(z)
}

/// The order charts are drawn in at zoom `z`, smallest first (bottom):
/// - 0 base maps; 1 CM93 and the KAPs, ENCs and tile packs too rough for
///   the zoom; 2 tile packs; 3 KAPs and ENCs; 4 overlay packs (`overlay`);
/// - then coarse under fine (a CM93 set counts as the coarsest);
/// - then the larger area under the smaller;
/// - then by path.
///
/// `scale` is the chart's own, or for a tile pack what it draws in the tile
/// ([`ChartSource::scale_at`]).
pub fn draw_key(
    info: &ChartInfo,
    scale: u32,
    overlay: bool,
    z: u8,
) -> (u8, Reverse<u32>, Reverse<u64>, PathBuf) {
    (
        tier(info, scale, overlay, z),
        Reverse(scale),
        Reverse(area_m2(&info.bounds)),
        info.path.clone(),
    )
}

/// [`draw_key`] without the path, for listing charts, top drawn greatest
/// (equal: by path, as there): of an ENC and a KAP of one scale the ENC is
/// above, as the KAP is cut where the ENC covers.
pub fn stack_key(info: &ChartInfo, overlay: bool, z: u8) -> (u8, Reverse<u32>, bool, Reverse<u64>) {
    (
        tier(info, info.scale, overlay, z),
        Reverse(info.scale),
        info.kind == ChartKind::Enc,
        Reverse(area_m2(&info.bounds)),
    )
}

fn tier(info: &ChartInfo, scale: u32, overlay: bool, z: u8) -> u8 {
    match info.kind {
        _ if overlay => 4,
        ChartKind::Basemap => 0,
        ChartKind::Cm93 => 1,
        _ if too_rough(scale, z) => 1,
        ChartKind::MbTiles => 2,
        ChartKind::Bsb | ChartKind::Enc => 3,
    }
}

/// The size of `b` in square metres, roughly; a box whose west is past its
/// east crosses 180 degrees. Bad numbers give 0.
fn area_m2(b: &dhruva_core::Bounds) -> u64 {
    const M_PER_DEG: f64 = 60.0 * M_PER_NM;
    let east = if b.west > b.east {
        b.east + 360.0
    } else {
        b.east
    };
    let mid = ((b.south + b.north) / 2.0).to_radians();
    // `as` saturates, and gives 0 for a number that is none.
    ((b.north - b.south) * M_PER_DEG * (east - b.west) * M_PER_DEG * mid.cos()) as u64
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

/// Whether a chart with this reach is not too far zoomed out at view scale
/// `v` (5 % leeway, as OpenCPN).
fn fits_out(reach: f64, v: f64) -> bool {
    v < reach * 1.05
}

/// Large packs are not drawn far underzoomed (mbtiles.cpp: more than 500
/// tiles and view beyond 20x the scale of the coarsest level).
pub fn too_far_out(c: &dyn ChartSource, z: u8) -> bool {
    c.info().kind == ChartKind::MbTiles
        && view_scale(z) > 20.0 * f64::from(c.coarsest_scale())
        && c.tile_count().is_some_and(|n| n > 500)
}

/// The quilt for one set of active charts and settings: every chart's reach,
/// worked out once so that each tile only looks them up.
///
/// OpenCPN works this out per screen from the charts in view. Here each
/// chart's neighbours are the active charts whose bounds overlap its own by
/// more than a strip (5 % of its height and of its width), so a chart has
/// the same reach in every tile and tiles join without seams:
/// - the zoomed-out x24 goes to a chart with no neighbour of its kind more
///   than 1.25 times its scale. KAPs and ENCs count as one kind here;
/// - a tile pack also needs no KAP or ENC over it (beside them only they,
///   OpenCPN's reference kinds, get it). The strip is measured on either
///   box, so a small KAP in a large pack counts;
/// - hole filling stretches a chart's reach, at most doubled, to just past
///   the zoom at which the next coarser of those charts is zoomed far in.
///
/// OpenCPN's zoom-in limit is not used: a tile draws more detailed charts
/// over coarser ones, so it never changed what was drawn where they overlap.
pub struct Quilt {
    settings: QuiltSettings,
    reach: HashMap<PathBuf, f64>,
    /// CM93 sets that may be drawn (not hidden, in the group). They have no
    /// reach: a set fills the whole tile under every other chart.
    cm93: HashSet<PathBuf>,
    /// Older copies of ENC cells, each with the copy used instead.
    replaced: HashMap<PathBuf, PathBuf>,
}

impl Quilt {
    /// `active`: the charts that may be drawn (base maps are always drawn
    /// and need not be listed; CM93 sets are drawn under every other chart
    /// and never change another chart's range). Charts not in it are never drawn, nor are
    /// those outside `settings.group` or in `settings.hidden`; such charts
    /// are dropped before any range is worked out, so they affect no other.
    /// So are the older copies of an ENC cell among those left.
    pub fn new(active: &[Arc<dyn ChartSource>], settings: QuiltSettings) -> Quilt {
        let usable: Vec<Arc<dyn ChartSource>> = active
            .iter()
            .filter(|c| {
                let i = c.info();
                i.kind != ChartKind::Basemap
                    && !settings.hidden.contains(&i.path)
                    && settings.group.as_ref().is_none_or(|g| in_group(&i.path, g))
            })
            .cloned()
            .collect();
        let replaced: HashMap<PathBuf, PathBuf> = copies(&usable)
            .into_iter()
            .flat_map(|g| {
                let newest = usable[g[0]].info().path.clone();
                let usable = &usable;
                g.into_iter()
                    .skip(1)
                    .map(move |i| (usable[i].info().path.clone(), newest.clone()))
            })
            .collect();
        let shown: Vec<&ChartInfo> = usable
            .iter()
            .map(|c| c.info())
            .filter(|i| !replaced.contains_key(&i.path))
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
        // Whether `j` is over more than a strip of `i`.
        let over = |i: usize, j: usize| {
            let b = &charts[i].bounds;
            b.overlaps_by_more_than(&charts[j].bounds, STRIP)
        };
        // The charts that take over from it further out.
        let coarser: Vec<Vec<usize>> = near
            .iter()
            .enumerate()
            .map(|(i, nb)| {
                nb.iter()
                    .copied()
                    .filter(|&j| over(i, j))
                    .filter(|&j| same_family(charts[j].kind, charts[i].kind))
                    .filter(|&j| f64::from(charts[j].scale) > f64::from(charts[i].scale) * COARSER)
                    .collect()
            })
            .collect();

        // OpenCPN GetNomScaleMin, plus the x24 of AdjustRefOnZoom.
        let base: Vec<f64> = charts
            .iter()
            .enumerate()
            .zip(coarser.iter().zip(&near))
            .map(|((i, c), (up, all))| {
                let s = f64::from(c.scale);
                let kap_beside = c.kind == ChartKind::MbTiles
                    && all
                        .iter()
                        .any(|&j| fixed_scale(charts[j].kind) && (over(i, j) || over(j, i)));
                let reach = match c.kind {
                    // OpenCPN applies no modifier to MBTiles: its renderer
                    // changes level instead.
                    ChartKind::MbTiles => s * 4.0,
                    _ => s * modf,
                };
                if up.is_empty() && !kap_beside {
                    reach * 24.0
                } else {
                    reach
                }
            })
            .collect();
        // Hole filling: reach out to just past a quarter of the next coarser
        // chart's scale, at most doubling.
        let reach = (0..charts.len())
            .map(|i| {
                let mut r = base[i];
                if let Some(next) = coarser[i].iter().map(|&j| charts[j].scale).min() {
                    r = r.max(f64::from(next) / 4.0 + 1.0).min(base[i] * 2.0);
                }
                (charts[i].path.clone(), r)
            })
            .collect();
        Quilt {
            settings,
            reach,
            cm93,
            replaced,
        }
    }

    /// Whether the quilt has any chart (base maps are not counted).
    pub fn has_charts(&self) -> bool {
        !self.reach.is_empty()
    }

    /// The newer copy of the ENC cell used instead of the chart at `path`;
    /// `None` when it is not an older copy of a cell in the quilt.
    pub fn replaced_by(&self, path: &Path) -> Option<&Path> {
        self.replaced.get(path).map(PathBuf::as_path)
    }

    pub fn settings(&self) -> &QuiltSettings {
        &self.settings
    }

    /// The lowest zoom at which the chart is within its reach: `None` if it
    /// is not in the quilt, or only past zoom 22. A CM93 set: 0.
    pub fn first_zoom(&self, path: &Path) -> Option<u8> {
        if self.cm93.contains(path) {
            return Some(0);
        }
        let r = *self.reach.get(path)?;
        (0..=22).find(|&z| fits_out(r, view_scale(z)))
    }

    /// Whether a tile of zoom `z` over the chart draws it: what
    /// [`Quilt::select`] and the catalog ask of it, wherever the tile is.
    pub fn draws(&self, c: &dyn ChartSource, z: u8) -> bool {
        if z < c.min_draw_zoom() {
            return false;
        }
        let i = c.info();
        match i.kind {
            ChartKind::Basemap => true,
            ChartKind::Cm93 => self.cm93.contains(&i.path),
            _ => {
                let r = self.reach.get(&i.path);
                r.is_some_and(|&r| fits_out(r, view_scale(z))) && !too_far_out(c, z)
            }
        }
    }

    /// Folder rank of a chart (0 is the top); `u32::MAX` if it has none.
    pub fn rank_of(&self, path: &Path) -> u32 {
        self.settings.rank.get(path).copied().unwrap_or(u32::MAX)
    }

    /// The charts to draw at zoom `z`, bottom first: base maps, then the
    /// rest by folder rank, and within a rank by [`draw_key`]. `candidates`
    /// are the charts that cover the tile and can draw at `z`
    /// (`min_draw_zoom`).
    pub fn select(&self, candidates: &[Arc<dyn ChartSource>], z: u8) -> Vec<Arc<dyn ChartSource>> {
        let v = view_scale(z);
        let mut out: Vec<Arc<dyn ChartSource>> = candidates
            .iter()
            .filter(|c| {
                let r = self.reach.get(&c.info().path);
                r.is_some_and(|&r| fits_out(r, v))
            })
            .cloned()
            .collect();
        out.retain(|c| !too_far_out(c.as_ref(), z));

        out.extend(
            candidates
                .iter()
                .filter(|c| match c.info().kind {
                    ChartKind::Basemap => true,
                    // CM93 sets join the sort (they still must be shown).
                    ChartKind::Cm93 => self.cm93.contains(&c.info().path),
                    _ => false,
                })
                .cloned(),
        );
        // Lowest folder (highest rank number) first.
        out.sort_by_cached_key(|c| {
            let i = c.info();
            (
                i.kind != ChartKind::Basemap,
                Reverse(self.rank_of(&i.path)),
                draw_key(i, i.scale, c.is_overlay_pack(), z),
            )
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_core::Bounds;

    #[test]
    fn an_overlay_pack_is_on_top_whatever_its_scale() {
        let info = |kind, scale| ChartInfo {
            path: PathBuf::from("c"),
            name: String::new(),
            kind,
            bounds: Bounds {
                south: 0.0,
                west: 0.0,
                north: 1.0,
                east: 1.0,
            },
            scale,
        };
        // Zoom 16: the overlay and the KAP below are far too rough.
        let overlay = draw_key(&info(ChartKind::MbTiles, 1_000_000), 1_000_000, true, 16);
        for under in [
            info(ChartKind::Cm93, u32::MAX - 1),
            info(ChartKind::MbTiles, 1_000),
            info(ChartKind::Enc, 1_000),
            info(ChartKind::Bsb, 1_000_000),
        ] {
            assert!(
                draw_key(&under, under.scale, false, 16) < overlay,
                "{:?}",
                under.kind
            );
        }
    }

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
