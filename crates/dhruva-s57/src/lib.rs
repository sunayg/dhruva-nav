// SPDX-License-Identifier: GPL-3.0-or-later

//! Reader for S-57 electronic navigational charts (ISO/IEC 8211 files).

mod error;
pub mod iso8211;

pub use error::S57Error;
pub use iso8211::{DdrField, Field, Iso8211, Record, SubfieldFormat, Value};
