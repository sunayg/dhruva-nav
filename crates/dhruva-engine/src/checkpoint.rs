// SPDX-License-Identifier: GPL-3.0-or-later

//! WAL checkpoints, off every engine lock (issue #43).
//!
//! SQLite's own auto-checkpoint runs inside the commit that takes the WAL
//! past 1,000 pages, on that connection: under `core` for the safety file,
//! under `data` for main, inside the import's pacing. Its I/O (copying the
//! WAL into the file, then an fsync) then delays whoever waits on that lock.
//!
//! Every connection the engine opens replaces it with [`install`]: a WAL
//! hook that, once the WAL holds [`CHECKPOINT_PAGES`] pages, asks the
//! checkpoint thread for a checkpoint of that file. The thread runs a
//! PASSIVE checkpoint on a connection of its own, holding no engine lock
//! (it never waits for a writer or a reader). A writer then starts the WAL
//! over, so it stays bounded. Requests for one file are merged.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Condvar, Mutex, OnceLock};

use rusqlite::{Connection, OpenFlags};

/// The WAL size, in pages, that asks for a checkpoint (SQLite's default
/// auto-checkpoint size, about 4 MB).
pub(crate) const CHECKPOINT_PAGES: i32 = 1_000;

struct Checkpointer {
    tx: Mutex<Sender<PathBuf>>,
    /// Checkpoints run per file (test hook).
    done: Mutex<HashMap<PathBuf, u64>>,
    done_cv: Condvar,
}

fn checkpointer() -> &'static Checkpointer {
    static C: OnceLock<Checkpointer> = OnceLock::new();
    C.get_or_init(|| {
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new()
            .name("dhruva-checkpoint".into())
            .spawn(move || run(rx));
        if let Err(e) = spawned {
            // The WAL then grows until the engine closes (SQLite checkpoints
            // when the last connection goes): a bigger file, never a lost
            // write.
            eprintln!("dhruva: could not start the checkpoint thread: {e}");
        }
        Checkpointer {
            tx: Mutex::new(tx),
            done: Mutex::new(HashMap::new()),
            done_cv: Condvar::new(),
        }
    })
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Turn off SQLite's auto-checkpoint on `conn` and ask the checkpoint
/// thread instead. An in-memory or temporary database is left as it is.
pub(crate) fn install(conn: &mut Connection) -> rusqlite::Result<()> {
    let Some(path) = conn.path().filter(|p| !p.is_empty()).map(PathBuf::from) else {
        return Ok(());
    };
    conn.wal_hook(Some(move |_: &mut rusqlite::hooks::Wal, pages| {
        if pages >= CHECKPOINT_PAGES {
            request(&path);
        }
        Ok(())
    }))
}

/// For a connection that holds no engine lock and paces its own writes
/// (the GPX import): instead of asking the checkpoint thread, the hook
/// sets `due`, and the owner runs the checkpoint itself between two
/// transactions. A checkpoint thread copying pages while the import writes
/// more made both slower.
pub(crate) fn install_own(
    conn: &mut Connection,
    due: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> rusqlite::Result<()> {
    conn.wal_hook(Some(move |_: &mut rusqlite::hooks::Wal, pages| {
        if pages >= CHECKPOINT_PAGES {
            due.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }))
}

/// A PASSIVE checkpoint on `conn`, now: it never waits for a writer or a
/// reader. For the owner of [`install_own`], with no transaction open.
pub(crate) fn run_own(conn: &Connection) -> rusqlite::Result<()> {
    conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))
}

/// Ask for a checkpoint of the database at `path`. Never waits.
pub(crate) fn request(path: &Path) {
    let _ = lock(&checkpointer().tx).send(path.to_path_buf());
}

fn run(rx: Receiver<PathBuf>) {
    while let Ok(first) = rx.recv() {
        let mut paths: HashSet<PathBuf> = HashSet::from([first]);
        paths.extend(rx.try_iter());
        for path in paths {
            if let Err(e) = checkpoint(&path) {
                eprintln!("dhruva: checkpoint of {} failed: {e}", path.display());
            }
            let c = checkpointer();
            *lock(&c.done).entry(path).or_default() += 1;
            c.done_cv.notify_all();
        }
    }
}

fn checkpoint(path: &Path) -> rusqlite::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    // PASSIVE never waits; a busy file is tried again at the next request.
    conn.busy_timeout(std::time::Duration::ZERO)?;
    conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))
}

/// Test hook: checkpoints the thread has run for `path` so far.
#[cfg(test)]
pub(crate) fn runs(path: &Path) -> u64 {
    lock(&checkpointer().done).get(path).copied().unwrap_or(0)
}

/// Test hook: wait until the thread has run more than `after` checkpoints
/// for `path`, or `timeout`. True if it has.
#[cfg(test)]
pub(crate) fn wait_for_run(path: &Path, after: u64, timeout: std::time::Duration) -> bool {
    let c = checkpointer();
    let deadline = std::time::Instant::now() + timeout;
    let mut done = lock(&c.done);
    loop {
        if done.get(path).copied().unwrap_or(0) > after {
            return true;
        }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return false;
        }
        done = c
            .done_cv
            .wait_timeout(done, left)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn wal_bytes(db: &Path) -> u64 {
        let mut wal = db.as_os_str().to_owned();
        wal.push("-wal");
        std::fs::metadata(PathBuf::from(wal))
            .map(|m| m.len())
            .unwrap_or(0)
    }

    /// Commits of about 4.5 MB each, every one past 1,000 pages: the hook
    /// asks for a checkpoint, the thread runs it, and the next writer starts
    /// the WAL over, so it never grows past about one commit.
    #[test]
    fn the_wal_stays_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("dhruva.sqlite");
        let store = Store::open(&db).unwrap();
        let path = PathBuf::from(store.conn().path().unwrap());
        store
            .conn()
            .execute_batch("CREATE TABLE blobs (b BLOB)")
            .unwrap();
        let blob = vec![7u8; 4_500_000];
        let mut seen = runs(&path);
        for round in 0..8 {
            store
                .conn()
                .execute("INSERT INTO blobs (b) VALUES (?1)", [&blob])
                .unwrap();
            assert!(
                wait_for_run(&path, seen, std::time::Duration::from_secs(60)),
                "no checkpoint ran after round {round}"
            );
            seen = runs(&path);
        }
        // 36 MB were written; without checkpoints the WAL would hold it all.
        let wal = wal_bytes(&db);
        assert!(wal < 10_000_000, "the WAL grew to {wal} bytes");
    }
}
