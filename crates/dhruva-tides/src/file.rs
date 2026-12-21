// SPDX-License-Identifier: GPL-3.0-or-later
//! One entry point for both file formats, chosen by content.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use crate::error::{Place, TideError};
use crate::idx::IdxFile;
use crate::station::{Constants, StationRecord};
use crate::tables::Tables;
use crate::tcd::{TcdFile, is_tcd};

/// A tide data file of either format. Held once per file, so the size
/// difference between the variants does not matter.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum DataFile {
    Tcd(TcdFile),
    Idx(IdxFile),
}

impl DataFile {
    pub fn stations(&self) -> &[StationRecord] {
        match self {
            DataFile::Tcd(f) => f.stations(),
            DataFile::Idx(f) => f.stations(),
        }
    }

    pub fn tables(&self) -> &Arc<Tables> {
        match self {
            DataFile::Tcd(f) => f.tables(),
            DataFile::Idx(f) => f.tables(),
        }
    }

    pub fn constants(&self, record: usize) -> Result<Constants, TideError> {
        match self {
            DataFile::Tcd(f) => f.constants(record),
            DataFile::Idx(f) => f.constants(record),
        }
    }
}

/// The biggest tide file that is read: the built-in ones are about 3.5 MB.
/// A bigger file is a mistake (a chart set, a video) and reading it whole
/// could kill the app.
pub const MAX_TIDE_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Refuse a file over [`MAX_TIDE_FILE_BYTES`], naming it. Call before any
/// whole-file read.
pub fn check_file_size(path: &Path) -> Result<(), TideError> {
    let len = std::fs::metadata(path)
        .map_err(|source| TideError::Io {
            file: path.to_path_buf(),
            source,
        })?
        .len();
    if len > MAX_TIDE_FILE_BYTES {
        return Err(TideError::format(
            path,
            Place::File,
            format!(
                "file is too large for a tide file ({} MB, the limit is {} MB)",
                len / (1024 * 1024),
                MAX_TIDE_FILE_BYTES / (1024 * 1024)
            ),
        ));
    }
    Ok(())
}

/// Open a tide file. A TCD file is recognised by its content; an `.idx`
/// extension (any case) is only a hint for the IDX format, which has no
/// signature. Problems with single index lines come back in the list.
pub fn open_data_file(path: &Path) -> Result<(DataFile, Vec<TideError>), TideError> {
    let io = |source| TideError::Io {
        file: path.to_path_buf(),
        source,
    };
    check_file_size(path)?;
    let mut head = Vec::new();
    std::fs::File::open(path)
        .map_err(io)?
        .take(16)
        .read_to_end(&mut head)
        .map_err(io)?;
    if is_tcd(&head) {
        return Ok((DataFile::Tcd(TcdFile::open(path)?), Vec::new()));
    }
    let is_idx_name = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("idx"));
    if is_idx_name && !head.is_empty() {
        let (f, errs) = IdxFile::open(path)?;
        return Ok((DataFile::Idx(f), errs));
    }
    Err(TideError::format(path, Place::File, "not a tide file"))
}
