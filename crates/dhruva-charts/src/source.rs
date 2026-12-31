// SPDX-License-Identifier: GPL-3.0-or-later

use crate::cm93::Cm93Set;
use crate::enc::EncChart;
use crate::error::ChartError;
use dhruva_core::{Bounds, ColourMode, LatLon, TileId};
use std::path::PathBuf;

/// MBTiles packs shrink their tiles at most this many zoom levels
/// (2^4 x 2^4 = 256 tiles into one), so are not drawn coarser than that.
pub const MAX_ZOOM_GAP: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChartKind {
    Bsb,
    MbTiles,
    Basemap,
    /// S-57 ENC base cell, drawn from draw lists, not into raster tiles.
    Enc,
    /// A CM93 set: drawn from draw lists, under every other chart.
    Cm93,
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

/// How new a copy of an ENC cell is: greater is newer, by the fields in
/// order. Only the newest of several copies of a cell is used (see
/// [`crate::copies`]).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct CellEdition {
    pub edition: u32,
    /// The producer has cancelled the cell: this copy knows more.
    pub cancelled: bool,
    /// The last update applied.
    pub update: u32,
}

/// Anything that can draw part of a 256 px Web-Mercator tile.
pub trait ChartSource: Send + Sync {
    fn info(&self) -> &ChartInfo;

    /// The edition of an ENC cell; `None` for other charts, and where it is
    /// not known.
    fn cell_edition(&self) -> Option<CellEdition> {
        None
    }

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

    /// Roughly how many images drawing one tile of zoom `z` decodes.
    fn decode_cost(&self, _z: u8) -> u32 {
        1
    }

    /// Whether the pack is an overlay (metadata `type` is `overlay`), not
    /// a base layer.
    fn is_overlay_pack(&self) -> bool {
        false
    }

    /// Scale (1:N) of the source's coarsest level. Tile packs holding
    /// several zoom levels report their coarsest one; a single-scale chart
    /// reports its own scale.
    fn coarsest_scale(&self) -> u32 {
        self.info().scale
    }

    /// Scale (1:N) of what the source really draws in `tile`, which says
    /// whether it is too rough there. A tile pack that enlarges a coarse
    /// level answers that level's scale; other charts their own.
    fn scale_at(&self, _tile: TileId) -> u32 {
        self.info().scale
    }

    /// Where the chart has data: rings of lat/lon, closed whether or not
    /// the first point is repeated, in any winding, read together
    /// even-odd (a ring inside a ring is a hole). Different charts'
    /// coverages join as a union. By default the bounds rectangle (see
    /// [`bounds_ring`]).
    fn coverage(&self) -> Vec<Vec<LatLon>> {
        vec![bounds_ring(&self.info().bounds)]
    }

    /// The vector chart behind this source, if it is one. Vector charts
    /// draw nothing in [`ChartSource::render_into`]; they are drawn from
    /// draw lists.
    fn as_vector(&self) -> Option<&EncChart> {
        None
    }

    /// The CM93 set behind this source, if it is one.
    fn as_cm93(&self) -> Option<&Cm93Set> {
        None
    }

    /// Land of a base map meeting `bounds`, at the finest level the map has:
    /// polygons, each a list of rings read even-odd (a ring inside a ring is
    /// a hole). Longitudes may be 0 to 360 as the file has them. Charts that
    /// are not base maps give none, and so does a base map that cannot be
    /// read.
    fn land_in(&self, _bounds: &Bounds) -> Vec<Vec<Vec<LatLon>>> {
        Vec::new()
    }

    /// Why the chart could not be opened, for a chart from the saved list
    /// that failed when it was first drawn. `None` otherwise.
    fn open_error(&self) -> Option<String> {
        None
    }

    /// The saved-list record behind a chart from the list.
    #[doc(hidden)]
    fn listed(&self) -> Option<&std::sync::Arc<crate::chart_list::Record>> {
        None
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

/// The ring around `b`: SW, NW, NE, SE. A box crossing 180 degrees runs its
/// east side past 180.
pub fn bounds_ring(b: &Bounds) -> Vec<LatLon> {
    let east = if b.west > b.east {
        b.east + 360.0
    } else {
        b.east
    };
    let p = |lat, lon| LatLon { lat, lon };
    vec![
        p(b.south, b.west),
        p(b.north, b.west),
        p(b.north, east),
        p(b.south, east),
    ]
}
