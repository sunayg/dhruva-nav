// SPDX-License-Identifier: GPL-3.0-or-later

//! GRIB1 and GRIB2 reader for plugins: a library built into a plugin, never
//! into the app or the engine. [`grids`] turns what it reads into what the
//! field store takes, and into a file a plugin can keep.
//!
//! The reader never panics on any input: every offset and length is checked,
//! and a bad message is reported as a [`MsgError`] while the others still load.

mod compress;
mod error;
mod fields;
mod gaussian;
pub mod grib1;
pub mod grib2;
pub mod grids;
mod params;
mod scan;

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod grib_common;

/// The most grid points one message may hold, for every reader in this crate
/// (0.05 degree global is 26 million). Checked before anything is allocated
/// for the grid.
pub(crate) const MAX_POINTS: u64 = 50_000_000;

pub use compress::{MAX_OPEN_BYTES, OpenError, open, open_borrowed, open_with_limit};
pub use error::MsgError;
pub use fields::{Field, FieldQuantity, FileResult, read_file, read_file_with_limit};
pub use gaussian::{MAX_GAUSSIAN_N, gaussian_latitudes, gaussian_to_latlon};
pub use grib1::{decode_grib1_meta, unpack_grib1};
pub use grib2::sections::{DrsDef, Grib2Meta, GridDef, Level, ProductDef, decode_grib2_meta};
pub use grib2::unpack::unpack;
pub use params::{Quantity, quantity};
pub use scan::{RawMessage, scan};

/// Read the metadata of a message of either edition.
pub fn decode_meta(m: &RawMessage) -> Result<Grib2Meta, MsgError> {
    match m.edition {
        1 => decode_grib1_meta(m),
        _ => decode_grib2_meta(m),
    }
}

/// Unpack the values of a message of either edition, with the metadata that
/// [`decode_meta`] gave for it.
pub fn unpack_message(m: &RawMessage, meta: &Grib2Meta) -> Result<Vec<f32>, MsgError> {
    match m.edition {
        1 => unpack_grib1(m, meta),
        _ => unpack(m, meta),
    }
}
