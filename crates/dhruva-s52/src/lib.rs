// SPDX-License-Identifier: GPL-3.0-or-later

//! S-52 presentation library for drawing S-57 charts: colour tables,
//! look-up tables, symbols, line styles and patterns, read from OpenCPN's
//! `chartsymbols.xml` (see `data/NOTICE`).

mod colours;
pub mod csp;
pub mod drawlist;
pub mod instruction;
mod library;
mod portray;
mod settings;

pub use colours::UNKNOWN_COLOUR;
pub use csp::{conditional, sounding};
pub use drawlist::{DrawItem, DrawList};
pub use instruction::{Instruction, LineKind, Rotation};
pub use library::{
    DisplayCategory, Library, LineStyleDef, Lookup, LookupTable, PatternDef, RASTER_MM_PER_PX,
    S52Error, SymbolDef,
};
pub use portray::{CellContext, portray, select_lookup};
pub use settings::S52Settings;
