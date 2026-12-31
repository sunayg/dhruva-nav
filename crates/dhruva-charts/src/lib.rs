// SPDX-License-Identifier: GPL-3.0-or-later

pub mod auto_groups;
pub mod basemap_gshhs;
pub mod basemap_shp;
pub mod bsb;
pub mod builtin_basemap;
pub mod catalog;
mod chart_list;
pub mod cm93;
mod coast;
pub mod copies;
pub mod enc;
pub mod error;
mod handles;
pub mod mbtiles;
pub mod palette;
pub mod quilt;
pub mod render;
pub mod source;
pub mod under;

pub use basemap_gshhs::GshhsBasemap;
pub use basemap_shp::ShapeBasemap;
pub use bsb::BsbChart;
pub use builtin_basemap::BuiltinBasemap;
pub use catalog::{Catalog, SavedCatalog, ScanOptions, ScanReport};
pub use chart_list::LIST_MAX_ENTRIES;
#[doc(hidden)]
pub use chart_list::save_list_as_older;
pub use cm93::{Cm93Set, Cm93Tile, FinestCells};
pub use enc::{EncChart, PREPARED_CACHE_BYTES, PreparedCache};
pub use error::{ChartError, MISSING_PREFIX, NO_ACCESS_PREFIX};
pub use mbtiles::MbTilesChart;
pub use quilt::{ChartGroup, GroupElement, Quilt, QuiltSettings};
pub use render::{Band, Drawn, TileRenderer};
pub use source::{CellEdition, ChartInfo, ChartKind, ChartSource};

/// Most chart files (KAP files and MBTiles databases together) held open at
/// once; others are closed and reopened when next needed.
pub const MAX_OPEN_CHART_FILES: usize = handles::BSB_FILES + handles::MBTILES_DBS;
