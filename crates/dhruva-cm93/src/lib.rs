// SPDX-License-Identifier: GPL-3.0-or-later

//! CM93 v2 chart cells: a port of the format code in OpenCPN's `cm93.cpp`.

mod build;
mod decode;
mod dict;
mod error;
mod file;
mod level;
mod mapping;
mod parse;

pub use build::{
    Cm93Cell, MAX_AREA_POINTS_PER_CELL, MAX_AREA_TESTS_PER_CELL, MAX_AREAS_PER_CELL,
    MAX_POINTS_PER_CELL, ReadContext, east_north_to_merc, read_cell, shifted_ring,
};
pub use decode::decode_in_place;
#[doc(hidden)]
pub use decode::{DECODE, ENCODE, encode_in_place};
pub use dict::{AttrType, Dictionary};
pub use error::Cm93Error;
pub use file::{MAX_CELL_BYTES, read_cell_file};
pub use level::{Level, cell_index, cell_origin, cell_rel_path, cells_meeting, level_for_zoom};
#[doc(hidden)]
pub use mapping::{attributes, coverage_date, map_feature};
#[doc(hidden)]
pub use parse::{Header, RawCell, RawObject, parse};
