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

/// Whether the pack sits in a base-map folder ("basemap" in the folder's
/// path, any case; the file name does not count, as in OpenCPN).
fn is_basemap_path(path: &Path) -> bool {
    path.parent()
        .is_some_and(|d| d.to_string_lossy().to_lowercase().contains("basemap"))
}

/// Whether a tile pack starts switched on, as OpenCPN decides it
/// (`bytes`: the file size, if known; `group_only_packs`: the group holds
/// nothing but packs; `chart_under`: a KAP or ENC lies under the pack).
pub fn pack_starts_on(
    pack: &ChartInfo,
    bytes: Option<u64>,
    group_only_packs: bool,
    chart_under: bool,
) -> bool {
    is_basemap_path(&pack.path)
        || !chart_under
        || (group_only_packs && bytes.is_none_or(|b| (b >> 20) <= 5000))
}

/// The packs in `group` (all charts when `None`), not in `hidden`, that
/// start switched off.
pub fn starting_off(
    active: &[Arc<dyn ChartSource>],
    group: Option<&ChartGroup>,
    hidden: &HashSet<PathBuf>,
) -> HashSet<PathBuf> {
    let in_scope: Vec<&Arc<dyn ChartSource>> = active
        .iter()
        .filter(|c| !hidden.contains(&c.info().path))
        .filter(|c| group.is_none_or(|g| in_group(&c.info().path, g)))
        .collect();
    let group_only_packs = in_scope
        .iter()
        .filter(|c| !is_basemap_path(&c.info().path))
        .all(|c| c.info().kind == ChartKind::MbTiles);
    let fixed: Vec<&ChartInfo> = in_scope
        .iter()
        .map(|c| c.info())
        .filter(|i| fixed_scale(i.kind))
        .collect();
    in_scope
        .iter()
        .filter(|c| c.info().kind == ChartKind::MbTiles)
        .filter(|c| {
            let i = c.info();
            let under = fixed.iter().any(|f| f.bounds.intersects(&i.bounds));
            !pack_starts_on(i, c.file_bytes(), group_only_packs, under)
        })
        .map(|c| c.info().path.clone())
        .collect()
}

/// Scale (1:N) of a tile at zoom `z`.
pub fn view_scale(z: u8) -> f64 {
    Z0_SCALE / 2f64.powi(i32::from(z))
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
}

impl Quilt {
    /// `active`: the charts that may be drawn (base maps are always drawn
    /// and need not be listed). Charts not in it are never drawn, nor are
    /// those outside `settings.group` or in `settings.hidden`; such charts
    /// are dropped before any range is worked out, so they affect no other.
    pub fn new(active: &[Arc<dyn ChartSource>], settings: QuiltSettings) -> Quilt {
        let charts: Vec<&ChartInfo> = active
            .iter()
            .map(|c| c.info())
            .filter(|i| i.kind != ChartKind::Basemap)
            .filter(|i| !settings.hidden.contains(&i.path))
            .filter(|i| settings.group.as_ref().is_none_or(|g| in_group(&i.path, g)))
            .collect();
        let modf = 16f64
            .powf(f64::from(settings.detail) / 5.0)
            .clamp(0.2, 16.0);
        let near = |a: &ChartInfo, b: &ChartInfo| a.bounds.intersects(&b.bounds);
        // Overlapping charts of the same family, other than `c` itself.
        let kin = |c: &ChartInfo| -> Vec<usize> {
            (0..charts.len())
                .filter(|&j| {
                    let o = charts[j];
                    same_family(o.kind, c.kind) && !std::ptr::eq(o, c) && near(o, c)
                })
                .collect()
        };
        let neighbours: Vec<Vec<usize>> = charts.iter().map(|c| kin(c)).collect();

        // OpenCPN GetNomScaleMax / GetNomScaleMin, plus the x24 and the
        // unlimited overzoom of AdjustRefOnZoom.
        let base: Vec<Range> = charts
            .iter()
            .zip(&neighbours)
            .map(|(c, nb)| {
                let s = f64::from(c.scale);
                let finer = charts.iter().any(|o| o.scale < c.scale && near(o, c));
                let coarser = nb.iter().any(|&j| charts[j].scale > c.scale);
                let kap_beside = c.kind == ChartKind::MbTiles
                    && charts.iter().any(|o| fixed_scale(o.kind) && near(o, c));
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
        Quilt { settings, ranges }
    }

    pub fn settings(&self) -> &QuiltSettings {
        &self.settings
    }

    /// The charts to draw at zoom `z`, coarse (largest scale) first, base
    /// maps ahead of everything. `candidates` are the charts that cover the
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
        // A base-map pack gives way to charts once zoomed in past four
        // times its scale, where a KAP or ENC is drawn too.
        if out.iter().any(|c| fixed_scale(c.info().kind)) {
            out.retain(|c| {
                let i = c.info();
                i.kind != ChartKind::MbTiles
                    || !is_basemap_path(&i.path)
                    || v >= f64::from(i.scale) / 4.0
            });
        }

        let mut maps: Vec<Arc<dyn ChartSource>> = candidates
            .iter()
            .filter(|c| c.info().kind == ChartKind::Basemap)
            .cloned()
            .collect();
        maps.sort_by_key(|c| std::cmp::Reverse(c.info().scale));
        out.sort_by_key(|c| std::cmp::Reverse(c.info().scale));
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
