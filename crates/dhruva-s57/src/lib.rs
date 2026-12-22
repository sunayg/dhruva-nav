// SPDX-License-Identifier: GPL-3.0-or-later

//! Reader for S-57 electronic navigational charts (ISO/IEC 8211 files).

pub mod catalogue;
mod cell;
mod error;
mod geometry;
pub mod iso8211;
mod prepared;
mod raw;
#[cfg(test)]
#[path = "../tests/support/s57_writer.rs"]
mod raw_test_writer;
mod update;

pub use cell::{
    CM93_RANK, CellArea, CellSource, EdgeSpan, Feature, Geometry, PACK_OVER_CM93_RANK, Prim,
    S57Cell, StrokePart,
};
pub use error::S57Error;
pub use iso8211::{DdrField, Field, Iso8211, Record, SubfieldFormat, Value};
pub use prepared::{
    CellMeta, PREPARED_VERSION, PreparedCell, SourceStamp, depth_contours, open_prepared,
    prepared_meta, prune_prepared,
};
pub use update::{UpdateIssue, UpdateIssueKind, update_files};
