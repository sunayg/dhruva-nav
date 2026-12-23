// SPDX-License-Identifier: GPL-3.0-or-later
//! Check that a downloaded MBTiles file is a usable tile database.

use crate::archive::ArchiveError;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Open the file read-only and check it: SQLite's quick check passes, a
/// `metadata` table exists, and the first tile has data. Anything else is
/// `Damaged(<file name>)`. The file is untrusted: its schema is not trusted
/// and the connection is defensive. `stop` aborts the check (`Stopped`).
pub fn check_mbtiles(path: &Path, stop: &AtomicBool) -> Result<(), ArchiveError> {
    let name = path.file_name().map_or_else(
        || "mbtiles".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let ok = catch_unwind(AssertUnwindSafe(|| check(path, stop))).unwrap_or(false);
    if ok {
        Ok(())
    } else if stop.load(Ordering::Relaxed) {
        Err(ArchiveError::Stopped)
    } else {
        Err(ArchiveError::Damaged(name))
    }
}

fn check(path: &Path, stop: &AtomicBool) -> bool {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(mut db) = Connection::open_with_flags(path, flags) else {
        return false;
    };
    if db.pragma_update(None, "trusted_schema", false).is_err()
        || db
            .set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
            .is_err()
    {
        return false;
    }
    // The handler must be 'static, but `db` is dropped before this function
    // returns (the handler goes with it), so `stop` outlives every call.
    let stop_at = stop as *const AtomicBool as usize;
    let handler = move || {
        // SAFETY: see above; AtomicBool is Sync.
        unsafe { &*(stop_at as *const AtomicBool) }.load(Ordering::Relaxed)
    };
    if db.progress_handler(1000, Some(handler)).is_err() {
        return false;
    }
    let ok = run_checks(&db);
    drop(db);
    ok
}

fn run_checks(db: &Connection) -> bool {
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
