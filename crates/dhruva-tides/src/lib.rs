// SPDX-License-Identifier: GPL-3.0-or-later
//! Tide and current prediction from XTide TCD files and HARMONIC/IDX files.
//! Pure Rust, offline. Readers never panic on file bytes.

mod bits;
mod error;
mod events;
mod export;
mod file;
mod idx;
mod library;
mod predict;
mod station;
mod subordinate;
mod tables;
mod tcd;
mod zone;

pub use bits::{BitReader, BitsError};
pub use error::{Place, TideError};
pub use events::{Event, EventKind, find_events};
pub use export::write_idx_pair;
pub use file::{DataFile, MAX_TIDE_FILE_BYTES, check_file_size, open_data_file};
pub use idx::IdxFile;
pub use library::{
    Prediction, SourceSpec, SourceStatus, StationId, StationInfo, StationState, TideLibrary,
    TideNow,
};
pub use predict::{Curve, ReferencePredictor};
pub use station::{Constants, Offsets, StationDetail, StationKind, StationRecord, Units};
pub use subordinate::{SubordinatePredictor, build_curve};
pub use tables::{Constituent, Tables};
pub use tcd::{TcdFile, is_tcd, parse_bytes, read_tables};
pub use zone::resolve_zone;

/// The two data files that ship inside the app, in priority order:
/// `(source key, name, file name, bytes)`.
pub fn builtin_files() -> [(&'static str, &'static str, &'static str, &'static [u8]); 2] {
    [
        (
            "builtin:xtide",
            "XTide",
            "harmonics-dwf-20251228-free.tcd",
            include_bytes!("../data/xtide/harmonics-dwf-20251228-free.tcd"),
        ),
        (
            "builtin:ticon",
            "TICON",
            "ticon-europe-global.tcd",
            include_bytes!("../data/ticon/ticon-europe-global.tcd"),
        ),
    ]
}
