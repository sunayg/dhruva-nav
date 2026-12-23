// SPDX-License-Identifier: GPL-3.0-or-later
//! Chart import into the app's own Charts folder.
//!
//! The picker (Kotlin) lists the files and opens them; this module plans the
//! import, checks free space, copies each file into a staging folder
//! (`.importing-<id>`) and moves the staging folder into place with one
//! rename. The catalog skips staging folders, so a cancelled, failed or
//! killed import shows nothing.
//!
//! Only paths under the Charts folder (`root`) are ever written or deleted.
//! Names that come from the picker are untrusted and are checked first.

use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Prefix of a staging folder.
pub const STAGING_PREFIX: &str = ".importing-";
/// Name of the record an import leaves in its folder.
pub const RECORD_NAME: &str = ".dhruva-import";
/// The smallest free-space margin kept after an import.
pub const MIN_MARGIN_BYTES: u64 = 200_000_000;

const CHUNK: usize = 1 << 20;
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// Why an import step failed. Every variant that concerns a file names it.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// A folder or file name from the picker is not allowed.
    #[error("bad name: {0:?}")]
    BadName(String),
    /// A file could not be read or written.
    #[error("{file}: {source}")]
    Io {
        /// Path of the file, relative to the import folder.
        file: String,
        source: io::Error,
    },
    /// A step outside any one file failed (the Charts folder, staging).
    #[error("{what}: {source}")]
    Folder { what: String, source: io::Error },
    /// The user cancelled.
    #[error("import cancelled")]
    Cancelled,
    /// The copy does not fit in the free space.
    #[error("not enough free space: need {need_bytes} bytes, {free_bytes} free")]
    NoRoom { need_bytes: u64, free_bytes: u64 },
    /// `copy_file` was given an index outside the plan.
    #[error("no file {0} in this import")]
    BadIndex(usize),
    /// The folder already holds an import from this source; updating it is
    /// not available yet.
    #[error("{0}: updating an existing import is not supported yet")]
    UpdateUnsupported(String),
}

/// One file the picker found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceEntry {
    /// `/`-separated path below the picked folder.
    pub rel_path: String,
    pub size: u64,
    /// Modification time, ms since the Unix epoch.
    pub modified_ms: i64,
}

/// What an import will do. Made by [`plan`]; nothing is written yet.
#[derive(Debug, Clone)]
pub struct ImportPlan {
    /// A fresh uuid v4.
    pub id: String,
    /// Final folder: `<root>/<name>`.
    pub dest: PathBuf,
    /// `<root>/.importing-<id>`.
    pub staging: PathBuf,
    /// Files to copy.
    pub copy: Vec<SourceEntry>,
    /// Files left alone: same size and time as the copy already there.
    pub skipped: usize,
    /// Total size of `copy`.
    pub bytes: u64,
    pub free_bytes: u64,
    /// `bytes` plus the margin fits in `free_bytes`.
    pub fits: bool,
    /// Where it came from (the picked folder's URI); kept in the record.
    pub source: String,
    /// `dest` already holds an import from `source` (an update).
    pub update: bool,
}

#[derive(Serialize, Deserialize)]
struct Record {
    source: String,
    imported_ms: i64,
}

/// Free space to keep after an import: the larger of 5% of `bytes` and
/// 200 MB.
pub fn margin_bytes(bytes: u64) -> u64 {
    (bytes / 20).max(MIN_MARGIN_BYTES)
}

/// Free bytes available to this app on the volume holding `path`.
#[cfg(unix)]
pub fn free_bytes(path: &Path) -> io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `c` is a valid NUL-terminated string and `st` points to
    // writable memory of the right type.
    let rc = unsafe { libc::statvfs(c.as_ptr(), st.as_mut_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: statvfs returned 0, so it filled `st`.
    let st = unsafe { st.assume_init() };
    #[allow(clippy::unnecessary_cast)]
    Ok((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

/// Free bytes on the volume holding `path` (not available on this platform).
#[cfg(not(unix))]
pub fn free_bytes(_path: &Path) -> io::Result<u64> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "free space is not available here",
    ))
}

/// One path part: not empty, not `.` or `..`, no `/` or NUL, at most 255
/// bytes, and not one of our own names (a staging folder or the record).
fn part_ok(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 255
        && p != "."
        && p != ".."
        && !p.contains(['/', '\0'])
        && p != RECORD_NAME
        && !p.starts_with(STAGING_PREFIX)
}

fn rel_ok(rel: &str) -> bool {
    rel.split('/').all(part_ok)
}

/// Make the data and the folder entries below `dir` durable.
fn sync_tree(dir: &Path) -> io::Result<()> {
    for ent in fs::read_dir(dir)? {
        let ent = ent?;
        if ent.file_type()?.is_dir() {
            sync_tree(&ent.path())?;
        }
    }
    File::open(dir)?.sync_all()
}

fn ms_of(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

fn now_ms() -> i64 {
    ms_of(SystemTime::now())
}

fn read_record(dir: &Path) -> Option<Record> {
    serde_json::from_slice(&fs::read(dir.join(RECORD_NAME)).ok()?).ok()
}

/// Plan an import of `entries` into `<root>/<name>`.
///
/// `source` identifies where the files came from (the picked folder's URI).
/// A folder from the same source is an update: unchanged files are skipped.
/// Any other folder with that name stays untouched and the new one gets
/// ` (2)`, ` (3)`, ... `free` gives the free bytes on the volume holding
/// the given path. Nothing is written.
pub fn plan(
    root: &Path,
    name: &str,
    source: &str,
    entries: Vec<SourceEntry>,
    free: impl Fn(&Path) -> io::Result<u64>,
) -> Result<ImportPlan, ImportError> {
    if !part_ok(name) {
        return Err(ImportError::BadName(name.to_owned()));
    }
    let mut seen = std::collections::HashSet::new();
    for e in &entries {
        if !rel_ok(&e.rel_path) || !seen.insert(e.rel_path.as_str()) {
            return Err(ImportError::BadName(e.rel_path.clone()));
        }
    }

    let mut n = 1u32;
    let (dest, update) = loop {
        let cand = if n == 1 {
            root.join(name)
        } else {
            root.join(format!("{name} ({n})"))
        };
        match fs::symlink_metadata(&cand) {
            Err(_) => break (cand, false),
            Ok(m) if m.is_dir() && read_record(&cand).is_some_and(|r| r.source == source) => {
                break (cand, true);
            }
            Ok(_) => n += 1,
        }
    };

    let mut copy = Vec::new();
    let mut skipped = 0;
    let mut bytes = 0u64;
    for e in entries {
        let same = update
            && fs::metadata(dest.join(&e.rel_path)).is_ok_and(|m| {
                m.is_file()
                    && m.len() == e.size
                    && m.modified().map(ms_of).ok() == Some(e.modified_ms)
            });
        if same {
            skipped += 1;
        } else {
            bytes = bytes.saturating_add(e.size);
            copy.push(e);
        }
    }

    let free_bytes = free(root).map_err(|source| ImportError::Folder {
        what: "free space".to_owned(),
        source,
    })?;
    let id = uuid::Uuid::new_v4().to_string();
    Ok(ImportPlan {
        staging: root.join(format!("{STAGING_PREFIX}{id}")),
        id,
        dest,
        copy,
        skipped,
        bytes,
        free_bytes,
        fits: bytes.saturating_add(margin_bytes(bytes)) <= free_bytes,
        source: source.to_owned(),
        update,
    })
}

/// Copy `src` to `dst` in 1 MB chunks. `file` names the file in errors.
///
/// `cancel` is checked before the first and after each chunk. `progress`
/// gets the bytes copied so far, at most every 250 ms. This is the core of
/// [`copy_file`], public so a failing writer can stand in for a full disk.
pub fn copy_stream(
    file: &str,
    mut src: impl Read,
    mut dst: impl Write,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<u64, ImportError> {
    let io_err = |source| ImportError::Io {
        file: file.to_owned(),
        source,
    };
    let mut buf = vec![0u8; CHUNK];
    let mut total = 0u64;
    let mut last = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(ImportError::Cancelled);
        }
        let n = match src.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(io_err(e)),
        };
        dst.write_all(&buf[..n]).map_err(io_err)?;
        total += n as u64;
        if last.elapsed() >= PROGRESS_EVERY {
            progress(total);
            last = Instant::now();
        }
    }
    dst.flush().map_err(io_err)?;
    Ok(total)
}

/// Copy file `index` of the plan from `src` into the staging folder, keep
/// its modification time and sync it to disk.
///
/// Refused up front when the plan does not fit. On any error the staging
/// folder is left for [`abort`].
pub fn copy_file(
    plan: &ImportPlan,
    index: usize,
    src: impl Read,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), ImportError> {
    let entry = plan.copy.get(index).ok_or(ImportError::BadIndex(index))?;
    if !plan.fits {
        return Err(ImportError::NoRoom {
            need_bytes: plan.bytes.saturating_add(margin_bytes(plan.bytes)),
            free_bytes: plan.free_bytes,
        });
    }
    let file = entry.rel_path.as_str();
    let io_err = |source| ImportError::Io {
        file: file.to_owned(),
        source,
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(ImportError::Cancelled);
    }
    let path = plan.staging.join(file);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_err)?;
    }
    let mut out = File::create(&path).map_err(io_err)?;
    let copied = copy_stream(file, src, &mut out, cancel, progress)?;
    if copied != entry.size {
        // The source ended early or grew while we read it.
        return Err(io_err(io::ErrorKind::UnexpectedEof.into()));
    }
    if let Ok(t) = u64::try_from(entry.modified_ms) {
        // A time we cannot set only costs a re-copy on the next update.
        let _ = out.set_modified(UNIX_EPOCH + Duration::from_millis(t));
    }
    out.sync_all().map_err(io_err)?;
    Ok(())
}

/// Move the finished staging folder into place: write the record, sync the
/// staging folder, rename, sync the Charts folder. Returns the final folder.
///
/// On error the staging folder stays; the caller calls [`abort`].
pub fn commit(plan: &ImportPlan) -> Result<PathBuf, ImportError> {
    let folder = |what: &str| {
        let what = what.to_owned();
        move |source| ImportError::Folder { what, source }
    };
    if plan.update {
        return Err(ImportError::UpdateUnsupported(
            plan.dest.display().to_string(),
        ));
    }
    fs::create_dir_all(&plan.staging).map_err(folder("staging folder"))?;
    let rec = Record {
        source: plan.source.clone(),
        imported_ms: now_ms(),
    };
    let json = serde_json::to_vec(&rec).map_err(|e| ImportError::Folder {
        what: RECORD_NAME.to_owned(),
        source: io::Error::other(e),
    })?;
    let mut f = File::create(plan.staging.join(RECORD_NAME)).map_err(folder(RECORD_NAME))?;
    f.write_all(&json).map_err(folder(RECORD_NAME))?;
    f.sync_all().map_err(folder(RECORD_NAME))?;
    if fs::symlink_metadata(&plan.dest).is_ok() {
        return Err(ImportError::Folder {
            what: plan.dest.display().to_string(),
            source: io::Error::from(io::ErrorKind::AlreadyExists),
        });
    }
    sync_tree(&plan.staging).map_err(folder("staging folder"))?;
    fs::rename(&plan.staging, &plan.dest).map_err(folder("move into place"))?;
    if let Some(root) = plan.dest.parent() {
        // Best effort: the rename is done; this only makes it durable.
        if let Ok(d) = File::open(root) {
            let _ = d.sync_all();
        }
    }
    Ok(plan.dest.clone())
}

/// Remove the plan's staging folder. Never fails loudly, and only touches a
/// folder named like a staging folder.
pub fn abort(plan: &ImportPlan) {
    let is_staging = plan
        .staging
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(STAGING_PREFIX));
    if is_staging {
        let _ = fs::remove_dir_all(&plan.staging);
    }
}

/// Remove staging folders left by an import that was killed. Call at start,
/// before the first scan. Returns what was removed.
pub fn clean_stale(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut gone = Vec::new();
    for ent in rd.flatten() {
        let is_staging = ent
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(STAGING_PREFIX));
        let is_dir = ent.file_type().is_ok_and(|t| t.is_dir());
        if is_staging && is_dir && fs::remove_dir_all(ent.path()).is_ok() {
            gone.push(ent.path());
        }
    }
    gone
}
