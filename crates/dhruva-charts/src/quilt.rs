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
//! not yet too zoomed out for (a coarser chart, overzoomed) instead.

use crate::source::{ChartKind, ChartSource};
use std::collections::HashSet;
use std::path::PathBuf;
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

/// Scale (1:N) of a tile at zoom `z`.
pub fn view_scale(z: u8) -> f64 {
    Z0_SCALE / 2f64.powi(i32::from(z))
}

/// Usable view-scale range of one chart: shown while `max < view < min`.
struct Range {
    scale: u32,
    min: f64,
    max: f64,
}

/// Ranges for charts of one kind, most detailed first. `first` points at
/// the most detailed chart of any kind (the first of equal scales); only
/// that chart may be overzoomed without limit, as OpenCPN's `i_first`.
fn ranges(charts: &[&Arc<dyn ChartSource>], first: Option<*const ()>, detail: i8) -> Vec<Range> {
    let modf = 16f64.powf(f64::from(detail) / 5.0).clamp(0.2, 16.0);
    let coarsest = charts.iter().map(|c| c.info().scale).max().unwrap_or(0);
    let mut r: Vec<Range> = charts
        .iter()
        .map(|c| {
            let i = c.info();
            let scale = f64::from(i.scale);
            let max = if Some(Arc::as_ptr(c) as *const ()) == first {
                1.0
            } else {
                scale / 4.0
            };
            let mut min = match i.kind {
                // MBTiles: OpenCPN applies no modifier, the renderer changes
                // level instead.
                ChartKind::MbTiles => scale * 4.0,
                _ => scale * modf,
            };
            if i.scale == coarsest {
                min *= 24.0;
            }
            Range {
                scale: i.scale,
                min,
                max,
            }
        })
        .collect();
    // Stretch ranges so neighbours overlap, at most doubling a range.
    let n = r.len();
    if n > 1 {
        for i in 0..n - 1 {
            r[i].min = r[i].min.max(r[i + 1].max + 1.0).min(r[i].min * 2.0);
        }
    }
    if n > 2 {
        for i in (1..=n - 2).rev() {
            r[i].max = r[i].max.min(r[i - 1].min - 1.0);
        }
    }
    r
}

fn fits_out(r: &Range, v: f64) -> bool {
    v < r.min * 1.05 // 5 % leeway, as OpenCPN
}

/// Scale of the reference chart, or `None` when every chart is too far
/// zoomed out of.
fn reference(r: &[Range], v: f64) -> Option<u32> {
    r.iter()
        .find(|r| fits_out(r, v) && v > r.max)
        .or_else(|| r.iter().find(|r| fits_out(r, v)))
        .map(|r| r.scale)
}

/// The charts to draw at zoom `z`, coarse (largest scale) first, base maps
/// ahead of everything. `candidates` are the charts that cover the tile and
/// can draw at `z`. `settings.group` and `settings.hidden` are not used yet.
pub fn select(
    candidates: &[Arc<dyn ChartSource>],
    z: u8,
    settings: &QuiltSettings,
) -> Vec<Arc<dyn ChartSource>> {
    let v = view_scale(z);
    let mut charts: Vec<&Arc<dyn ChartSource>> = candidates
        .iter()
        .filter(|c| c.info().kind != ChartKind::Basemap)
        .collect();
    // Stable: equal scales keep the caller's order.
    charts.sort_by_key(|c| c.info().scale);
    let first = charts.first().map(|c| Arc::as_ptr(c) as *const ());
    let of_kind = |k: ChartKind| -> Vec<&Arc<dyn ChartSource>> {
        charts
            .iter()
            .copied()
            .filter(|c| c.info().kind == k)
            .collect()
    };
    let (bsb, mbt) = (of_kind(ChartKind::Bsb), of_kind(ChartKind::MbTiles));
    let mbt_ranges = ranges(&mbt, first, settings.detail);

    let mut out: Vec<Arc<dyn ChartSource>> = Vec::new();
    if bsb.is_empty() {
        if let Some(rs) = reference(&mbt_ranges, v) {
            out.extend(
                mbt.iter()
                    .filter(|c| c.info().scale >= rs)
                    .map(|c| (*c).clone()),
            );
        }
    } else {
        if let Some(rs) = reference(&ranges(&bsb, first, settings.detail), v) {
            out.extend(
                bsb.iter()
                    .filter(|c| c.info().scale >= rs)
                    .map(|c| (*c).clone()),
            );
        }
        // Packs beside BSB charts: each only inside its own range.
        out.extend(
            mbt.iter()
                .zip(&mbt_ranges)
                .filter(|(_, r)| fits_out(r, v) && v > r.max)
                .map(|(c, _)| (*c).clone()),
        );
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
    out.sort_by_key(|c| std::cmp::Reverse(c.info().scale));
    maps.extend(out);
    maps
}
