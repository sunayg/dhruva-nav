// SPDX-License-Identifier: GPL-3.0-or-later

//! Where `chart-query` gets its charts from: a small trait, so the service
//! is tested on charts built in memory and run on the device's catalog.

use dhruva_core::{Bounds, LatLon, TileId, tile_bounds};
use dhruva_s57::PreparedCell;
use std::sync::Arc;

/// One vector chart cell (an ENC or a CM93 cell) as the service sees it.
#[derive(Clone)]
pub struct CellRef {
    /// A name, for the log.
    pub name: String,
    /// How fine the cell is: a larger rank is a finer chart. An ENC ranks by
    /// its compilation scale (a smaller scale denominator is finer); CM93
    /// ranks below every ENC, its levels among themselves coarse to fine.
    /// Cells of an equal rank both count where they overlap (the worse
    /// answer wins); the device's charts give only one copy of a cell that is on
    /// it twice, the newest.
    pub rank: u64,
    pub cell: Arc<PreparedCell>,
}

/// The rank of an ENC cell compiled at 1:`scale`.
pub fn enc_rank(scale: u32) -> u64 {
    (1u64 << 40) + u64::from(u32::MAX - scale)
}

/// The rank of a CM93 cell of level `level` (0 the coarsest).
pub fn cm93_rank(level: u8) -> u64 {
    u64::from(level)
}

/// The charts on the device, as `chart-query` reads them. Calls come from
/// the plugin worker threads, never from the engine's `core` lock.
pub trait ChartData: Send + Sync {
    /// Changes when the charts do (a rescan, a CM93 offset): cached shapes
    /// of an older generation are not used again.
    fn generation(&self) -> u64;

    /// Every vector cell that may meet `bounds`, loaded. A cell that cannot
    /// be read is left out: its area then counts as not covered.
    fn cells_in(&self, bounds: &Bounds) -> Vec<CellRef>;

    /// Every vector cell for one tile of the cut the service makes. The
    /// default is `cells_in` over the tile's box; the device's charts also
    /// ask each CM93 set for its finest cells there.
    fn cells_for_tile(&self, id: TileId) -> Vec<CellRef> {
        self.cells_in(&tile_bounds(id))
    }

    /// Base-map land meeting `bounds`: polygons, each a list of rings read
    /// even-odd. Longitudes -180 to 180.
    fn base_land(&self, bounds: &Bounds) -> Vec<Vec<Vec<LatLon>>>;

    /// How often something that should have been read was left out of an
    /// answer, though a later try may read it. It only grows. A tile
    /// built while it moved is not complete, and no mask made with such a
    /// tile is kept.
    fn load_failures(&self) -> u64 {
        0
    }

    /// The S-52 safety depth the user set, in metres.
    fn safety_depth_m(&self) -> f64;
}
