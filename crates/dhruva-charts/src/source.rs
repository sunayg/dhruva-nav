// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::ChartError;
use dhruva_core::{Bounds, ColourMode, TileId};
use std::path::PathBuf;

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

    /// Draw the covered pixels of `tile` into `canvas` (256x256, premultiplied
    /// RGBA). Pixels this chart does not cover are left untouched.
    fn render_into(
        &self,
        tile: TileId,
        mode: ColourMode,
        canvas: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError>;
}
