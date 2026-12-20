// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::ChartError;
use dhruva_core::{Bounds, ColourMode, TileId};
use std::path::PathBuf;

/// MBTiles packs shrink their tiles at most this many zoom levels
/// (2^4 x 2^4 = 256 tiles into one), so are not drawn coarser than that.
pub const MAX_ZOOM_GAP: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartKind {
    Bsb,
    MbTiles,
    Basemap,
}

#[derive(Clone, Debug)]
pub struct ChartInfo {
    pub path: PathBuf,
    pub name: String,
    pub kind: ChartKind,
    pub bounds: Bounds,
    /// Chart scale as 1:N. The base map uses `u32::MAX`.
    pub scale: u32,
}

/// Anything that can draw part of a 256 px Web-Mercator tile.
pub trait ChartSource: Send + Sync {
    fn info(&self) -> &ChartInfo;

    /// Lowest tile zoom this chart draws at; the catalog does not offer it
    /// for coarser tiles. By default no limit: the quilt's scale ranges
    /// bound how far out a chart is drawn, as in OpenCPN. Tile packs limit
    /// it to the levels they can shrink.
    fn min_draw_zoom(&self) -> u8 {
        0
    }

    /// Tiles in the source, if it is a tile pack (OpenCPN counts them to
    /// decide whether a pack is too big to draw far zoomed out).
    fn tile_count(&self) -> Option<u64> {
        None
    }

    /// Scale (1:N) of the source's coarsest level. Tile packs holding
    /// several zoom levels report their coarsest one; a single-scale chart
    /// reports its own scale.
    fn coarsest_scale(&self) -> u32 {
        self.info().scale
    }

    /// Draw the covered pixels of `tile` into `canvas` (256x256, premultiplied
    /// RGBA). Pixels this chart does not cover are left untouched.
    fn render_into(
        &self,
        tile: TileId,
        mode: ColourMode,
        canvas: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError>;
}
