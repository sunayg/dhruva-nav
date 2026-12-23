// SPDX-License-Identifier: GPL-3.0-or-later
//! Check that a downloaded MBTiles file is a usable tile database.

use crate::archive::ArchiveError;
use rusqlite::{Connection, OpenFlags};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

/// Open the file read-only and check it: SQLite's quick check passes, a
/// `metadata` table exists, and the first tile has data. Anything else is
/// `Damaged(<file name>)`.
pub fn check_mbtiles(path: &Path) -> Result<(), ArchiveError> {
    let name = path.file_name().map_or_else(
        || "mbtiles".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let ok = catch_unwind(AssertUnwindSafe(|| check(path))).unwrap_or(false);
    if ok {
        Ok(())
    } else {
        Err(ArchiveError::Damaged(name))
    }
}

fn check(path: &Path) -> bool {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(db) = Connection::open_with_flags(path, flags) else {
        return false;
    };
    let quick: Result<String, _> = db.query_row("PRAGMA quick_check", [], |r| r.get(0));
    if quick.as_deref() != Ok("ok") {
        return false;
    }
    let meta: Result<i64, _> = db.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'metadata'",
        [],
        |r| r.get(0),
    );
    if meta != Ok(1) {
        return false;
    }
    let tile: Result<Option<i64>, _> = db.query_row(
        "SELECT zoom_level, tile_column, tile_row, length(tile_data) FROM tiles LIMIT 1",
        [],
        |r| r.get(3),
    );
    matches!(tile, Ok(Some(n)) if n > 0)
}
