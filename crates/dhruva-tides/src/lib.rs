// SPDX-License-Identifier: GPL-3.0-or-later
//! Tide and current prediction from XTide TCD files (and, later, HARMONIC/IDX
//! files). Pure Rust, offline. Readers never panic on file bytes.

mod bits;
mod error;
mod file;
mod idx;
mod station;
mod tables;
mod tcd;

pub use bits::{BitReader, BitsError};
pub use error::{Place, TideError};
pub use file::{DataFile, open_data_file};
pub use idx::IdxFile;
pub use station::{Constants, Offsets, StationDetail, StationKind, StationRecord, Units};
pub use tables::{Constituent, Tables};
pub use tcd::{TcdFile, is_tcd, read_tables};
