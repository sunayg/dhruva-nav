// SPDX-License-Identifier: GPL-3.0-or-later

//! Which charts are drawn and yet seen nowhere at some points of the screen,
//! because other charts lie over all of them.
//!
//! It errs on the side of "seen": where it cannot tell that a chart covers
//! another, it does not say so.

use crate::quilt::too_rough;
use crate::source::{ChartKind, ChartSource};
use dhruva_core::{ColourMode, LatLon, TileId, lonlat_to_world_px};
use std::collections::HashMap;
use std::sync::Arc;

/// Most images decoded for one answer (a view's worth of tiles for a few
/// packs).
const MAX_DECODES: u32 = 512;
/// Most charts looked at.
const MAX_CHARTS: usize = 2000;

/// For a chart seen nowhere: its index, and the chart over it at each of its
/// points.
pub type Hidden = Vec<(usize, Vec<usize>)>;

/// Of `charts`, those drawn in tiles of zoom `z`, top first: the ones that
/// hold at least one of `points` and are seen at none. A chart covers a
/// point when its coverage holds it; a tile pack only when the tile there is
/// drawn and that dot is opaque. A CM93 set covers nothing, and neither
/// does a chart too rough for the zoom while a CM93 set is drawn (finer CM93
/// cells lie over it). A base-layer pack never covers an ENC, which the app
/// draws over it. `None` when telling would cost too much.
pub fn hidden_under(charts: &[Arc<dyn ChartSource>], points: &[LatLon], z: u8) -> Option<Hidden> {
    if charts.len() > MAX_CHARTS {
        return None;
    }
    let cm93 = charts.iter().any(|c| c.info().kind == ChartKind::Cm93);
    let rings: Vec<Vec<Vec<LatLon>>> = charts.iter().map(|c| c.coverage()).collect();
    let mut seen = vec![false; charts.len()];
    let mut covers: Vec<Vec<usize>> = vec![Vec::new(); charts.len()];
    let mut dots = Dots {
        z,
        tiles: HashMap::new(),
        left: MAX_DECODES,
    };
    for &at in points {
        // The top chart covering the point: any chart, and a base-layer
        // pack (which ENCs show through).
        let mut over: Option<usize> = None;
        let mut pack: Option<usize> = None;
        for (i, chart) in charts.iter().enumerate() {
            let info = chart.info();
            if !info.bounds.contains(at) || !holds(&rings[i], at) {
                continue;
            }
            let by = over.or(pack.filter(|_| info.kind != ChartKind::Enc));
            match by {
                Some(c) => covers[i].push(c),
                None => seen[i] = true,
            }
            let rough = cm93 && !chart.is_overlay_pack() && too_rough(info.scale, z);
            if over.is_some() || rough || info.kind == ChartKind::Cm93 {
                continue;
            }
            match info.kind {
                ChartKind::MbTiles => {
                    let base = !chart.is_overlay_pack();
                    // A lower base pack adds nothing under a higher one.
                    if !(base && pack.is_some()) && dots.opaque(i, chart, at)? {
                        if base {
                            pack = Some(i);
                        } else {
                            over = Some(i);
                        }
                    }
                }
                _ => over = Some(i),
            }
        }
    }
    Some(
        covers
            .into_iter()
            .enumerate()
            .filter(|(i, c)| !seen[*i] && !c.is_empty())
            .collect(),
    )
}

/// The opaque dots of pack tiles, each tile drawn once.
struct Dots {
    z: u8,
    /// (chart, tile): a bit per dot of the 256 x 256.
    tiles: HashMap<(usize, TileId), Box<[u64; 1024]>>,
    left: u32,
}

impl Dots {
    /// Whether `chart` draws an opaque dot at `at`. `None` past the budget.
    fn opaque(&mut self, i: usize, chart: &Arc<dyn ChartSource>, at: LatLon) -> Option<bool> {
        let (px, py) = lonlat_to_world_px(at, self.z);
        let last = (1u64 << self.z) * 256 - 1;
        let dot = |v: f64| (v.max(0.0) as u64).min(last);
        let (px, py) = (dot(px), dot(py));
        let tile = TileId {
            z: self.z,
            x: (px / 256) as u32,
            y: (py / 256) as u32,
        };
        let bits = match self.tiles.entry((i, tile)) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                self.left = self.left.checked_sub(chart.decode_cost(self.z))?;
                e.insert(draw(chart.as_ref(), tile))
            }
        };
        let n = ((py % 256) * 256 + px % 256) as usize;
        Some(bits[n / 64] & (1 << (n % 64)) != 0)
    }
}

fn draw(chart: &dyn ChartSource, tile: TileId) -> Box<[u64; 1024]> {
    let mut bits = Box::new([0u64; 1024]);
    let Some(mut canvas) = tiny_skia::Pixmap::new(256, 256) else {
        return bits;
    };
    // A failed or panicking reader leaves dots clear: the chart covers less.
    let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = chart.render_into(tile, ColourMode::Day, &mut canvas);
    }));
    if drawn.is_ok() {
        for (n, p) in canvas.pixels().iter().enumerate() {
            if p.alpha() == 255 {
                bits[n / 64] |= 1 << (n % 64);
            }
        }
    }
    bits
}

/// Whether `rings`, read even-odd together, hold `at`. Rings may run past
/// 180 degrees.
fn holds(rings: &[Vec<LatLon>], at: LatLon) -> bool {
    [-360.0, 0.0, 360.0].iter().any(|turn| {
        let x = at.lon + turn;
        let mut inside = false;
        for ring in rings {
            let Some(&last) = ring.last() else { continue };
            let mut a = last;
            for &b in ring {
                if (a.lat > at.lat) != (b.lat > at.lat)
                    && x < a.lon + (at.lat - a.lat) / (b.lat - a.lat) * (b.lon - a.lon)
                {
                    inside = !inside;
                }
                a = b;
            }
        }
        inside
    })
}
