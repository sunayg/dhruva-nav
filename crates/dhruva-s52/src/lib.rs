// SPDX-License-Identifier: GPL-3.0-or-later

//! S-52 presentation library for drawing S-57 charts: colour tables,
//! look-up tables, symbols, line styles and patterns, read from OpenCPN's
//! `chartsymbols.xml` (see `data/NOTICE`).

mod build;
mod cache;
mod colours;
pub mod csp;
pub mod drawlist;
mod hpgl;
pub mod instruction;
mod labels;
mod library;
mod lift;
mod paint;
mod pick;
mod plugin_palette;
mod portray;
mod settings;
mod tessellate;
mod thin;

pub use build::{
    LOGICAL_PX_PER_MM, VectorRequest, build_draw_list, build_draw_list_ranked, fill_alpha,
    view_scale,
};
pub use cache::{
    CacheKey, DRAW_LIST_CACHE_BYTES, DRAW_LIST_CACHE_ENTRIES, DrawListCache, settings_hash,
};
pub use colours::UNKNOWN_COLOUR;
pub use csp::{conditional, light_description, sounding};
pub use dhruva_core::RasterClip;
pub use drawlist::{DrawItem, DrawList};
pub use hpgl::{HpglDrawing, HpglFill, HpglStroke, parse_colour_ref};
pub use instruction::{Instruction, LineKind, Rotation};
pub use library::{
    DisplayCategory, Library, LineStyleDef, Lookup, LookupTable, PatternDef, RASTER_MM_PER_PX,
    S52Error, SymbolDef,
};
pub use paint::{paint, paint_with_palette};
pub use pick::{MAX_TILE_ZOOM, PickRequest, Picked, pick, tile_zoom};
pub use plugin_palette::{
    MAX_FILL_VERTICES, MAX_SIMPLE_FILL_VERTICES, fill_ring, plugin_palette, tile_clip_line,
    tile_clip_polygon, tile_clip_ring,
};
pub use portray::{CellContext, portray, portray_lookup, scamin_exempt, select_lookup};
pub use settings::S52Settings;
pub use thin::is_major_light;
