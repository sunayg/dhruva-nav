// SPDX-License-Identifier: GPL-3.0-or-later
//! The MOB backup file, `mob.json`, next to the database.
//!
//! It holds the same JSON as the `mob` setting. It is written (temp file,
//! fsync, rename, folder fsync) before every database save, takes no
//! database lock, and is removed once the database holds the same state.
//! So a MOB survives an app kill even when the database was busy for the
//! whole time. While the file exists it is the newest state: every database
//! save is preceded by a write of it, and a clear removes it first.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub(crate) const SIDECAR_FILE: &str = "mob.json";
const BAD_SUFFIX: &str = ".bad";

fn tmp_of(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".tmp");
    PathBuf::from(s)
}

fn sync_dir(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => File::open(dir)?.sync_all(),
        _ => Ok(()),
    }
}

/// Write `json` atomically and durably.
pub(crate) fn write(path: &Path, json: &str) -> io::Result<()> {
    let tmp = tmp_of(path);
    let r = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(json.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        sync_dir(path)
    })();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

/// Remove the file (no file is fine) and make the removal durable.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => sync_dir(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// The file's text, or `None` when there is no file.
pub(crate) fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Keep an unusable file for diagnosis: `mob.json.bad` (a later one
/// replaces it only through a rename, never a partial write).
pub(crate) fn keep_bad(path: &Path) -> io::Result<PathBuf> {
    let mut s = path.as_os_str().to_owned();
    s.push(BAD_SUFFIX);
    let bad = PathBuf::from(s);
    fs::rename(path, &bad)?;
    let _ = sync_dir(path);
    Ok(bad)
}
