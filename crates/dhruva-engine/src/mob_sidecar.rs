// SPDX-License-Identifier: GPL-3.0-or-later
//! The old MOB backup file, `mob.json`, next to the database.
//!
//! Versions before the safety store wrote it before every database save, so
//! a MOB survived a kill even when the database was busy. Nothing writes it
//! now (the safety file is small and quick). It is only read once at open,
//! for a file an older version left behind: while it exists it is the
//! newest state. It is removed after the first successful save.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) const SIDECAR_FILE: &str = "mob.json";
const BAD_SUFFIX: &str = ".bad";

fn sync_dir(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => File::open(dir)?.sync_all(),
        _ => Ok(()),
    }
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
