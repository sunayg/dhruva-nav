// SPDX-License-Identifier: GPL-3.0-or-later

//! S-52 presentation library for drawing S-57 charts: colour tables,
//! look-up tables, symbols, line styles and patterns, read from OpenCPN's
//! `chartsymbols.xml` (see `data/NOTICE`).

mod colours;
mod library;

pub use colours::UNKNOWN_COLOUR;
pub use library::{
    DisplayCategory, Library, LineStyleDef, Lookup, LookupTable, PatternDef, RASTER_MM_PER_PX,
    S52Error, SymbolDef,
};
