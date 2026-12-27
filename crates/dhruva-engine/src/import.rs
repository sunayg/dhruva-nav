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
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub use dhruva_core::names::{RECORD_NAME, STAGING_PREFIX};
use dhruva_core::names::{is_work_dir, part_ok};
/// Folder that single files (not a picked folder) are imported into.
pub const FILES_FOLDER: &str = "Imported files";
/// The list of moves in a staging folder; complete once it exists.
const MOVES_NAME: &str = "MOVES";
const MOVES_TMP_NAME: &str = "MOVES.tmp";
/// The record of an import in its staging folder: where it goes, where it
/// came from, and the files. Written whole (`JOB.tmp`, then a rename).
pub const JOB_NAME: &str = "JOB";
const JOB_TMP_NAME: &str = "JOB.tmp";
/// The files copied so far, one JSON line each.
pub const DONE_NAME: &str = "DONE";
/// Marks a staging folder in use. The in-process registry is the guard;
/// `flock` on this file is an extra where the file system supports it.
pub const LOCK_NAME: &str = "LOCK";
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
    /// An update of a set was given another folder than the one the set
    /// was imported from. Holds the set's folder name.
    #[error("{0} came from another folder. Pick the folder it was imported from.")]
    OtherSource(String),
}

/// One file the picker found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceEntry {
    /// `/`-separated path below the picked folder.
    pub rel_path: String,
    pub size: u64,
    /// Modification time, ms since the Unix epoch.
    pub modified_ms: i64,
    /// The provider's document URI of the file (empty in tests).
    pub doc: String,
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
    /// For each file in `copy`, its index in the entries the plan was
    /// made from (the picked files), so the caller opens the right one.
    pub sources: Vec<usize>,
    /// Files left alone: same size and time as the copy already there.
    pub skipped: usize,
    /// For each file in `copy`: already in staging and in `DONE` (a resumed
    /// import), so it is not copied again.
    pub done: Vec<bool>,
    /// Total size of all of `copy`.
    pub total_bytes: u64,
    /// Bytes still to copy: the files of `copy` not `done`.
    pub bytes: u64,
    pub free_bytes: u64,
    /// `bytes` plus the margin fits in `free_bytes`.
    pub fits: bool,
    /// Where it came from (the picked folder's URI); kept in the record.
    pub source: String,
    /// `dest` already holds an import from `source` (an update).
    pub update: bool,
}

/// The record (`.dhruva-import`) in an imported or downloaded folder. The
/// fields after `imported_ms` are written by a download only; a folder
/// import leaves them out.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub(crate) struct Record {
    pub(crate) source: String,
    pub(crate) imported_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) last_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) length: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) edition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) attribution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) licence: Option<String>,
    /// The download job that made this folder: at start, a job found in
    /// its commit with this record in place had its commit done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) job: Option<String>,
}

/// Write `rec` as the record of `dir` and sync it to disk.
pub(crate) fn write_record(dir: &Path, rec: &Record) -> io::Result<()> {
    let json = serde_json::to_vec(rec).map_err(io::Error::other)?;
    let mut f = File::create(dir.join(RECORD_NAME))?;
    f.write_all(&json)?;
    f.sync_all()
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

/// Every part of a source path is safe to use (own names allowed: those
/// files are skipped, not refused).
fn rel_ok(rel: &str) -> bool {
    dhruva_core::names::rel_ok(rel)
        // Our own files at the top of a staging folder.
        && ![
            MOVES_NAME,
            MOVES_TMP_NAME,
            JOB_NAME,
            JOB_TMP_NAME,
            DONE_NAME,
            LOCK_NAME,
        ]
        .iter()
        // The Charts folder on Android is case-insensitive.
        .any(|n| rel.eq_ignore_ascii_case(n))
}

/// Make the data and the folder entries below `dir` durable.
pub(crate) fn sync_tree(dir: &Path) -> io::Result<()> {
    for ent in fs::read_dir(dir)? {
        let ent = ent?;
        if ent.file_type()?.is_dir() {
            sync_tree(&ent.path())?;
        }
    }
    File::open(dir)?.sync_all()
}

/// A modification time a provider did not give (0 or less): such a file
/// never counts as unchanged, and no time is set on its copy.
fn time_known(ms: i64) -> bool {
    ms > 0
}

fn ms_of(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

pub(crate) fn now_ms() -> i64 {
    ms_of(SystemTime::now())
}

/// Where the import in `dir` came from (the picked folder's URI), if `dir`
/// holds an import record.
/// `None` when there is no record or the source is empty (single files
/// have no folder to update from).
pub fn read_source(dir: &Path) -> Option<String> {
    read_record(dir).map(|r| r.source).filter(|s| !s.is_empty())
}

pub(crate) fn read_record(dir: &Path) -> Option<Record> {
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
    let entries = check_entries(entries, false)?;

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
    build_plan(root, dest, update, source, entries, free)
}

/// Plan an update of the existing folder `<root>/<folder>`: only new or
/// changed files are copied. The folder is made by the commit if it is
/// missing (the first file import makes [`FILES_FOLDER`]). Nothing is
/// written.
pub fn plan_update(
    root: &Path,
    folder: &str,
    source: &str,
    entries: Vec<SourceEntry>,
    free: impl Fn(&Path) -> io::Result<u64>,
) -> Result<ImportPlan, ImportError> {
    let entries = check_entries(entries, false)?;
    update_plan(root, folder, source, entries, free)
}

/// Plan an import of single picked files into [`FILES_FOLDER`], next to
/// files imported before. Two picked files with the same name (from two
/// folders) are both kept: the later ones get ` (2)`, ` (3)`, ... before
/// the extension. Nothing is written.
pub fn plan_files(
    root: &Path,
    entries: Vec<SourceEntry>,
    free: impl Fn(&Path) -> io::Result<u64>,
) -> Result<ImportPlan, ImportError> {
    let entries = check_entries(entries, true)?;
    update_plan(root, FILES_FOLDER, "", entries, free)
}

fn update_plan(
    root: &Path,
    folder: &str,
    source: &str,
    entries: Checked,
    free: impl Fn(&Path) -> io::Result<u64>,
) -> Result<ImportPlan, ImportError> {
    if !part_ok(folder) {
        return Err(ImportError::BadName(folder.to_owned()));
    }
    let dest = root.join(folder);
    if fs::symlink_metadata(&dest).is_ok_and(|m| !m.is_dir()) {
        return Err(ImportError::Folder {
            what: dest.display().to_string(),
            source: io::Error::from(io::ErrorKind::AlreadyExists),
        });
    }
    // Picking another folder by mistake must not merge it into the set.
    // A folder with no record (a USB copy) or an empty source (the files
    // folder) takes any pick.
    if let Some(rec) = read_record(&dest)
        && !rec.source.is_empty()
        && !source.is_empty()
        && rec.source != source
    {
        return Err(ImportError::OtherSource(folder.to_owned()));
    }
    build_plan(root, dest, true, source, entries, free)
}

/// Checked entries: the files to plan, each with its index in the
/// picked list, and how many were dropped as our own names.
struct Checked {
    keep: Vec<(usize, SourceEntry)>,
    own: usize,
}

/// Refuse unsafe names. Entries with one of our own names in their path
/// (for example a folder copied out of another Charts folder) are dropped
/// and counted. Two entries at one path are refused, unless `number` is
/// on: then the later ones are renamed (see [`numbered`]).
fn check_entries(entries: Vec<SourceEntry>, number: bool) -> Result<Checked, ImportError> {
    // Compared without case: the Charts folder on Android (and a FAT or
    // exFAT card) is case-insensitive, so `A.KAP` and `a.kap` are one file.
    let mut taken: std::collections::HashSet<String> =
        entries.iter().map(|e| e.rel_path.to_lowercase()).collect();
    let mut seen = std::collections::HashSet::new();
    let mut keep = Vec::new();
    let mut own = 0;
    for (i, mut e) in entries.into_iter().enumerate() {
        if !rel_ok(&e.rel_path) {
            return Err(ImportError::BadName(e.rel_path));
        }
        if !seen.insert(e.rel_path.to_lowercase()) {
            if !number {
                return Err(ImportError::BadName(e.rel_path));
            }
            let new = numbered(&e.rel_path, &taken);
            if !rel_ok(&new) {
                return Err(ImportError::BadName(e.rel_path));
            }
            taken.insert(new.to_lowercase());
            seen.insert(new.to_lowercase());
            e.rel_path = new;
        }
        if e.rel_path
            .split('/')
            .any(|p| p == RECORD_NAME || is_work_dir(p))
        {
            own += 1;
        } else {
            keep.push((i, e));
        }
    }
    Ok(Checked { keep, own })
}

/// The first `name (n).ext`, n from 2, that is not in `taken`. The number
/// goes before the extension, so the chart readers still know the file.
fn numbered(rel: &str, taken: &std::collections::HashSet<String>) -> String {
    let (dir, name) = match rel.rfind('/') {
        Some(i) => (&rel[..=i], &rel[i + 1..]),
        None => ("", rel),
    };
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2u64..)
        .map(|n| format!("{dir}{stem} ({n}){ext}"))
        .find(|c| !taken.contains(&c.to_lowercase()))
        .unwrap_or_default()
}

fn build_plan(
    root: &Path,
    dest: PathBuf,
    update: bool,
    source: &str,
    entries: Checked,
    free: impl Fn(&Path) -> io::Result<u64>,
) -> Result<ImportPlan, ImportError> {
    let mut copy = Vec::new();
    let mut sources = Vec::new();
    let mut skipped = entries.own;
    let mut bytes = 0u64;
    for (i, e) in entries.keep {
        let same = update
            && time_known(e.modified_ms)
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
            sources.push(i);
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
        done: vec![false; copy.len()],
        copy,
        sources,
        skipped,
        total_bytes: bytes,
        bytes,
        free_bytes,
        fits: bytes.saturating_add(margin_bytes(bytes)) <= free_bytes,
        source: source.to_owned(),
        update,
    })
}

/// An error from the source side: never "no room".
fn read_err(file: &str, source: io::Error) -> ImportError {
    ImportError::Io {
        file: file.to_owned(),
        source,
    }
}

/// An error from the writing side: a full disk or quota is `NoRoom` (the
/// sizes are filled in by [`copy_file`]), anything else names the file.
pub(crate) fn write_err(file: &str, source: io::Error) -> ImportError {
    if matches!(
        source.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    ) {
        return ImportError::NoRoom {
            need_bytes: 0,
            free_bytes: 0,
        };
    }
    read_err(file, source)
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
    // One buffer per thread, not a new megabyte per file.
    thread_local! {
        static BUF: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    BUF.with(|b| {
        let mut b = b.borrow_mut();
        if b.len() != CHUNK {
            b.resize(CHUNK, 0);
        }
        copy_chunks(file, &mut src, &mut dst, cancel, progress, &mut b)
    })
}

fn copy_chunks(
    file: &str,
    src: &mut impl Read,
    dst: &mut impl Write,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
    buf: &mut [u8],
) -> Result<u64, ImportError> {
    let io_err = |source| write_err(file, source);
    let mut total = 0u64;
    let mut last = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(ImportError::Cancelled);
        }
        let n = match src.read(&mut *buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(read_err(file, e)),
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
    copy_file_inner(plan, index, src, cancel, progress).map_err(|e| match e {
        // The disk filled up while writing: say what the plan needed.
        ImportError::NoRoom { need_bytes: 0, .. } => ImportError::NoRoom {
            need_bytes: plan.bytes.saturating_add(margin_bytes(plan.bytes)),
            free_bytes: plan.free_bytes,
        },
        e => e,
    })
}

fn copy_file_inner(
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
    let io_err = |source| write_err(file, source);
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
    if time_known(entry.modified_ms)
        && let Ok(t) = u64::try_from(entry.modified_ms)
    {
        // A time we cannot set only costs a re-copy on the next update.
        let _ = out.set_modified(UNIX_EPOCH + Duration::from_millis(t));
    }
    out.sync_all().map_err(io_err)?;
    Ok(())
}

/// Move the finished staging folder into place: write the record, sync the
/// staging folder, rename, sync the Charts folder. Returns the final folder.
///
/// An update plan goes to [`commit_update`]. On error the staging folder
/// stays; the caller calls [`abort`].
pub fn commit(plan: &ImportPlan) -> Result<PathBuf, ImportError> {
    let folder = |what: &str| {
        let what = what.to_owned();
        move |source| ImportError::Folder { what, source }
    };
    if plan.update {
        return commit_update(plan);
    }
    fs::create_dir_all(&plan.staging).map_err(folder("staging folder"))?;
    check_staged(plan)?;
    let rec = Record {
        source: plan.source.clone(),
        imported_ms: now_ms(),
        ..Record::default()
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
    // The held lock follows the folder. Best effort: start-up strips what
    // is left.
    let _ = strip_journal(&plan.dest);
    Ok(plan.dest.clone())
}

/// Remove the journal files (`JOB`, `JOB.tmp`, `DONE`, `LOCK`) from the top
/// of a set that was just moved into place, and make that durable. Done
/// after the rename, so a crash or a failed rename leaves a whole resumable
/// import; a crash before this ends leaves journal files that the next start
/// strips ([`strip_journal_leftovers`]). The set never needs them.
fn strip_journal(dir: &Path) -> io::Result<()> {
    for name in [DONE_NAME, LOCK_NAME, JOB_TMP_NAME, JOB_NAME] {
        match fs::remove_file(dir.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    File::open(dir)?.sync_all()
}

/// Strip journal files left in a committed import after a crash. Only a
/// folder that holds an import record (and is not a download, and has no held
/// `LOCK`) is touched: a hand-made set may have a file of that name.
pub fn strip_journal_leftovers(dir: &Path) {
    let Some(rec) = read_record(dir) else { return };
    if rec.source.starts_with("download:") || is_locked(dir) {
        return;
    }
    if [DONE_NAME, LOCK_NAME, JOB_TMP_NAME, JOB_NAME]
        .iter()
        .any(|n| fs::symlink_metadata(dir.join(n)).is_ok())
    {
        let _ = strip_journal(dir);
    }
}

/// Every file of the plan is in the staging folder, else an error naming
/// the first one missing.
fn check_staged(plan: &ImportPlan) -> Result<(), ImportError> {
    for e in &plan.copy {
        let ok = fs::symlink_metadata(plan.staging.join(&e.rel_path)).is_ok_and(|m| m.is_file());
        if !ok {
            return Err(ImportError::Io {
                file: e.rel_path.clone(),
                source: io::ErrorKind::NotFound.into(),
            });
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct MovesHeader {
    /// Name of the destination folder, directly below the Charts folder.
    dest: String,
}

/// Move the files of an update into the existing folder.
///
/// First the list of moves (`MOVES`, one JSON string per line below a
/// header) is written and synced; it appears whole or not at all. Then each
/// file is renamed into place and the staging folder is removed. If the app
/// dies in between, [`clean_stale`] finds the list and finishes the moves,
/// so the folder ends all new. Without the list the staging folder is just
/// deleted and the folder is as it was. The record is written only when the
/// folder has none. Every file in `copy` must be in staging first, else it
/// is an error naming the file and nothing changes. If a rename fails after
/// the list is written, the staging folder stays and [`abort`] rolls the
/// update forward like [`clean_stale`].
pub fn commit_update(plan: &ImportPlan) -> Result<PathBuf, ImportError> {
    commit_update_limited(plan, usize::MAX)
}

/// Like [`commit_update`] but stops after `stop_after` renames, leaving the
/// staging folder as a killed app would. For tests only.
#[doc(hidden)]
pub fn commit_update_partial(plan: &ImportPlan, stop_after: usize) -> Result<PathBuf, ImportError> {
    commit_update_limited(plan, stop_after)
}

fn commit_update_limited(plan: &ImportPlan, limit: usize) -> Result<PathBuf, ImportError> {
    let folder = |what: &str| {
        let what = what.to_owned();
        move |source| ImportError::Folder { what, source }
    };
    let dest_name = plan
        .dest
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| part_ok(n))
        .ok_or_else(|| ImportError::BadName(plan.dest.display().to_string()))?;
    fs::create_dir_all(&plan.staging).map_err(folder("staging folder"))?;
    // Once MOVES exists a missing file means "already moved", so this is
    // the last chance to tell.
    check_staged(plan)?;
    if fs::symlink_metadata(&plan.dest).is_ok_and(|m| !m.is_dir()) {
        return Err(ImportError::Folder {
            what: plan.dest.display().to_string(),
            source: io::Error::other("not a folder"),
        });
    }
    // A link or a file where a folder belongs, or a folder at a file's
    // name: refuse now, with nothing changed (after MOVES it is too late).
    for e in &plan.copy {
        if place_blocked(&plan.dest, &e.rel_path) {
            return Err(ImportError::Io {
                file: e.rel_path.clone(),
                source: io::Error::other("a link or a file is where its folder belongs"),
            });
        }
    }
    let mut moves: Vec<String> = plan.copy.iter().map(|e| e.rel_path.clone()).collect();
    if !plan.dest.join(RECORD_NAME).exists() {
        let rec = Record {
            source: plan.source.clone(),
            imported_ms: now_ms(),
            ..Record::default()
        };
        let json = serde_json::to_vec(&rec).map_err(|e| ImportError::Folder {
            what: RECORD_NAME.to_owned(),
            source: io::Error::other(e),
        })?;
        let mut f = File::create(plan.staging.join(RECORD_NAME)).map_err(folder(RECORD_NAME))?;
        f.write_all(&json).map_err(folder(RECORD_NAME))?;
        f.sync_all().map_err(folder(RECORD_NAME))?;
        moves.push(RECORD_NAME.to_owned());
    }
    sync_tree(&plan.staging).map_err(folder("staging folder"))?;
    let mut list = serde_json::to_string(&MovesHeader {
        dest: dest_name.to_owned(),
    })
    .map_err(|e| folder(MOVES_NAME)(io::Error::other(e)))?;
    list.push('\n');
    for m in &moves {
        list.push_str(
            &serde_json::to_string(m).map_err(|e| folder(MOVES_NAME)(io::Error::other(e)))?,
        );
        list.push('\n');
    }
    let tmp = plan.staging.join(MOVES_TMP_NAME);
    let mut f = File::create(&tmp).map_err(folder(MOVES_NAME))?;
    f.write_all(list.as_bytes()).map_err(folder(MOVES_NAME))?;
    f.sync_all().map_err(folder(MOVES_NAME))?;
    fs::rename(&tmp, plan.staging.join(MOVES_NAME)).map_err(folder(MOVES_NAME))?;
    sync_tree(&plan.staging).map_err(folder("staging folder"))?;
    // From here on the move is committed: a restart finishes it.
    let root = plan
        .staging
        .parent()
        .ok_or_else(|| ImportError::BadName(plan.staging.display().to_string()))?;
    let blocked = apply_moves(&plan.staging, root, dest_name, &moves, limit, true)
        .map_err(folder("move into place"))?;
    if let Some(file) = blocked.into_iter().next() {
        // Everything else is in place and the staging folder is gone.
        return Err(ImportError::Io {
            file,
            source: io::Error::other("a link or a file is where its folder belongs"),
        });
    }
    Ok(plan.dest.clone())
}

/// Rename each listed file from `staging` into `<root>/<dest_name>`, skipping
/// files already moved, then remove the staging folder. Stops quietly after
/// `limit` renames.
///
/// A file whose place is blocked (a link or a file where one of its
/// folders belongs, or a folder at its own name) is left out, so the rest
/// still goes in and a restart does not fail on it again. Returns those
/// files.
///
/// With `finish` off only the renames are done: syncing and removing the
/// staging folder (slow on a phone) are left for a later call, so the
/// list stays until the moves are durable.
fn apply_moves(
    staging: &Path,
    root: &Path,
    dest_name: &str,
    moves: &[String],
    limit: usize,
    finish: bool,
) -> io::Result<Vec<String>> {
    let dest = root.join(dest_name);
    if fs::symlink_metadata(&dest).is_ok_and(|m| !m.is_dir()) {
        return Err(io::Error::other("destination is not a real folder"));
    }
    if fs::symlink_metadata(&dest).is_err() {
        fs::create_dir(&dest)?;
    }
    let mut done = 0usize;
    let mut blocked = Vec::new();
    for rel in moves {
        let from = staging.join(rel);
        if fs::symlink_metadata(&from).is_err() {
            continue; // moved before the restart
        }
        if done >= limit {
            return Ok(blocked);
        }
        let to = dest.join(rel);
        if !make_real_dirs(&dest, rel)? || fs::symlink_metadata(&to).is_ok_and(|m| m.is_dir()) {
            blocked.push(rel.clone());
            continue;
        }
        fs::rename(&from, &to)?;
        done += 1;
    }
    if !finish {
        return Ok(blocked);
    }
    let _ = sync_tree(&dest);
    let _ = File::open(root).and_then(|d| d.sync_all());
    fs::remove_dir_all(staging)?;
    Ok(blocked)
}

/// Something already below `base` is in the way of `rel`: a link or a file
/// where one of its folders belongs, or a folder at its own name.
fn place_blocked(base: &Path, rel: &str) -> bool {
    let mut cur = base.to_path_buf();
    let parts: Vec<&str> = rel.split('/').collect();
    for part in &parts[..parts.len() - 1] {
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return true,
            Err(_) => return false, // made by the move
        }
    }
    fs::symlink_metadata(base.join(rel)).is_ok_and(|m| m.is_dir())
}

/// Make the folders for `rel` below `base`, one part at a time. False when
/// a link or a file is where a folder belongs (nothing is made through it).
fn make_real_dirs(base: &Path, rel: &str) -> io::Result<bool> {
    let mut cur = base.to_path_buf();
    let parts: Vec<&str> = rel.split('/').collect();
    for part in &parts[..parts.len() - 1] {
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Ok(false),
            Err(_) => fs::create_dir(&cur)?,
        }
    }
    Ok(true)
}

/// Read a complete `MOVES` list: the destination folder name and the files.
/// `None` for anything that is not a well-formed list of safe names.
fn read_moves(staging: &Path) -> Option<(String, Vec<String>)> {
    let text = fs::read_to_string(staging.join(MOVES_NAME)).ok()?;
    let mut lines = text.lines();
    let header: MovesHeader = serde_json::from_str(lines.next()?).ok()?;
    if !part_ok(&header.dest) {
        return None;
    }
    let mut moves = Vec::new();
    for l in lines {
        let rel: String = serde_json::from_str(l).ok()?;
        if !(rel_ok(&rel) || rel == RECORD_NAME) {
            return None;
        }
        moves.push(rel);
    }
    Some((header.dest, moves))
}

/// Finish or delete one staging folder: a complete `MOVES` list is rolled
/// forward (the folder ends all new); anything else is deleted. True when
/// the staging folder is gone.
fn recover_staging(root: &Path, staging: &Path) -> bool {
    let done = match read_moves(staging) {
        Some((dest, moves)) => match apply_moves(staging, root, &dest, &moves, usize::MAX, true) {
            Ok(blocked) => {
                report_blocked(&dest, &blocked);
                true
            }
            Err(_) => false,
        },
        None => fs::remove_dir_all(staging).is_ok(),
    };
    done && !staging.exists()
}

/// Name the files a roll-forward had to leave out.
fn report_blocked(dest: &str, blocked: &[String]) {
    for f in blocked {
        eprintln!("dhruva: {dest}/{f} left out of the update: its folder is a link or a file");
    }
}

/// Give up on the plan's staging folder. Never fails loudly, and only
/// touches a folder named like a staging folder.
///
/// Before the move list exists the folder is deleted and the Charts folder
/// is as it was. Once the list exists the update is committed: abort rolls
/// it forward like [`clean_stale`] does, and if that fails again the staging
/// folder stays for the next start.
pub fn abort(plan: &ImportPlan) {
    let name_ok = plan
        .staging
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(STAGING_PREFIX));
    if !name_ok {
        return;
    }
    match plan.staging.parent() {
        Some(root) => {
            recover_staging(root, &plan.staging);
        }
        None => {
            let _ = fs::remove_dir_all(&plan.staging);
        }
    }
}

/// Deal with staging folders left by an import that was killed. Call at
/// start, before the first scan. A folder with a complete `MOVES` list has
/// its moves finished first; any other is deleted. Returns the staging
/// folders that are gone.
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
        if is_staging && is_dir && recover_staging(root, &ent.path()) {
            gone.push(ent.path());
        }
    }
    gone
}

/// Start-up half of [`clean_stale`], cheap enough to run before `open`
/// returns: roll every staging folder with a complete `MOVES` list forward
/// (renames only, no sync) so the first scan sees the update whole, and
/// return every staging folder. One `read_dir`. The caller finishes exactly
/// these with [`remove_stale`], later and off the main thread (it syncs the
/// moves, then deletes); a folder made after this call (a new import) is
/// never in the list.
pub fn list_stale(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut left = Vec::new();
    // The newest readable `JOB` is a stopped import: kept, not returned.
    let mut keep: Option<(i64, PathBuf)> = None;
    for ent in rd.flatten() {
        let is_staging = ent
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(STAGING_PREFIX));
        let is_dir = ent.file_type().is_ok_and(|t| t.is_dir());
        if is_dir && !is_staging {
            strip_journal_leftovers(&ent.path());
        }
        if !(is_staging && is_dir) {
            continue;
        }
        let path = ent.path();
        // An import still running (here or in another process): not ours.
        if is_locked(&path) {
            continue;
        }
        if let Some((dest, moves)) = read_moves(&path) {
            // A complete list wins over `JOB`: the update is committed.
            // If a rename fails, the folder stays for the next start;
            // `remove_stale` tries once more.
            let _ = apply_moves(&path, root, &dest, &moves, usize::MAX, false);
        } else if let Some(created) = job_created_ms(&path) {
            match keep.take() {
                Some((t, old)) if t >= created => {
                    keep = Some((t, old));
                    left.push(path);
                }
                Some((_, old)) => {
                    left.push(old);
                    keep = Some((created, path));
                }
                None => keep = Some((created, path)),
            }
            continue;
        }
        left.push(path);
    }
    left
}

/// Finish the staging folders `list_stale` returned: one with a complete
/// `MOVES` list is rolled forward and synced, then removed (it stays if
/// that fails, for the next start); any other is deleted. Anything not
/// named like a staging folder is left alone. Never fails loudly.
pub fn remove_stale(dirs: &[PathBuf]) {
    for d in dirs {
        let ok = d
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(STAGING_PREFIX));
        if !ok {
            continue;
        }
        match d.parent() {
            Some(root) => {
                recover_staging(root, d);
            }
            None => {
                let _ = fs::remove_dir_all(d);
            }
        }
    }
}

// ---- The journal: JOB, DONE, LOCK ------------------------------------------

#[derive(Serialize, Deserialize)]
struct JobHeader {
    v: u32,
    id: String,
    /// Name of the destination folder below the Charts folder.
    dest: String,
    update: bool,
    source: String,
    created_ms: i64,
}

#[derive(Serialize, Deserialize)]
struct JobLine {
    p: String,
    s: u64,
    m: i64,
    #[serde(default)]
    d: String,
}

#[derive(Serialize, Deserialize)]
struct DoneLine {
    p: String,
    s: u64,
    m: i64,
}

/// The import recorded in a staging folder's `JOB`.
#[derive(Debug, Clone)]
pub struct JobFile {
    pub id: String,
    pub dest: PathBuf,
    pub update: bool,
    pub source: String,
    pub entries: Vec<SourceEntry>,
}

fn folder_err(what: &str) -> impl FnOnce(io::Error) -> ImportError {
    let what = what.to_owned();
    move |source| ImportError::Folder { what, source }
}

/// Write the plan's `JOB` into its staging folder (made if missing): whole
/// and synced, or not there at all.
pub fn write_job(plan: &ImportPlan) -> Result<(), ImportError> {
    let err = |e: serde_json::Error| ImportError::Folder {
        what: JOB_NAME.to_owned(),
        source: io::Error::other(e),
    };
    let dest = plan
        .dest
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| part_ok(n))
        .ok_or_else(|| ImportError::BadName(plan.dest.display().to_string()))?;
    let head = JobHeader {
        v: 1,
        id: plan.id.clone(),
        dest: dest.to_owned(),
        update: plan.update,
        source: plan.source.clone(),
        created_ms: now_ms(),
    };
    let mut text = serde_json::to_string(&head).map_err(err)?;
    text.push('\n');
    for e in &plan.copy {
        let line = JobLine {
            p: e.rel_path.clone(),
            s: e.size,
            m: e.modified_ms,
            d: e.doc.clone(),
        };
        text.push_str(&serde_json::to_string(&line).map_err(err)?);
        text.push('\n');
    }
    fs::create_dir_all(&plan.staging).map_err(folder_err("staging folder"))?;
    let tmp = plan.staging.join(JOB_TMP_NAME);
    let mut f = File::create(&tmp).map_err(folder_err(JOB_NAME))?;
    f.write_all(text.as_bytes()).map_err(folder_err(JOB_NAME))?;
    f.sync_all().map_err(folder_err(JOB_NAME))?;
    fs::rename(&tmp, plan.staging.join(JOB_NAME)).map_err(folder_err(JOB_NAME))?;
    File::open(&plan.staging)
        .and_then(|d| d.sync_all())
        .map_err(folder_err("staging folder"))
}

/// Read the `JOB` of a staging folder. `None` for anything missing,
/// malformed, cut short, or naming a path that is not safe.
pub fn read_job(staging: &Path) -> Option<JobFile> {
    let text = fs::read_to_string(staging.join(JOB_NAME)).ok()?;
    let mut lines = text.lines();
    let head: JobHeader = serde_json::from_str(lines.next()?).ok()?;
    if head.v != 1 {
        return None;
    }
    // The folder is named for its job, and the destination sits next to it.
    let name = staging.file_name()?.to_str()?;
    if name.strip_prefix(STAGING_PREFIX)? != head.id {
        return None;
    }
    if !part_ok(&head.dest) {
        return None;
    }
    let dest = staging.parent()?.join(&head.dest);
    let mut entries = Vec::new();
    for l in lines {
        let j: JobLine = serde_json::from_str(l).ok()?;
        if !rel_ok(&j.p) {
            return None;
        }
        entries.push(SourceEntry {
            rel_path: j.p,
            size: j.s,
            modified_ms: j.m,
            doc: j.d,
        });
    }
    Some(JobFile {
        id: head.id,
        dest,
        update: head.update,
        source: head.source,
        entries,
    })
}

fn job_created_ms(staging: &Path) -> Option<i64> {
    read_job(staging)?;
    let text = fs::read_to_string(staging.join(JOB_NAME)).ok()?;
    let head: JobHeader = serde_json::from_str(text.lines().next()?).ok()?;
    Some(head.created_ms)
}

/// Appends finished files to `DONE`. Not synced: the caller syncs the file
/// first, and a line lost in a crash only costs one copy again.
pub struct DoneLog {
    file: File,
}

impl DoneLog {
    /// Make the lines written so far durable.
    pub fn sync(&self) -> io::Result<()> {
        self.file.sync_all()
    }

    pub fn open(staging: &Path) -> io::Result<DoneLog> {
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(staging.join(DONE_NAME))?;
        Ok(DoneLog { file })
    }

    /// Record `e` as copied: one line, written in one call.
    pub fn add(&mut self, e: &SourceEntry) -> io::Result<()> {
        let mut line = serde_json::to_string(&DoneLine {
            p: e.rel_path.clone(),
            s: e.size,
            m: e.modified_ms,
        })
        .map_err(io::Error::other)?;
        line.push('\n');
        self.file.write_all(line.as_bytes())
    }
}

/// The files named in `DONE` as (path, size, time). A line cut short by a
/// crash, or any other bad line, is ignored.
pub fn read_done(staging: &Path) -> HashSet<(String, u64, i64)> {
    let Ok(bytes) = fs::read(staging.join(DONE_NAME)) else {
        return HashSet::new();
    };
    String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|l| serde_json::from_str::<DoneLine>(l).ok())
        .map(|d| (d.p, d.s, d.m))
        .collect()
}

/// An import that stopped and can be resumed.
#[derive(Debug, Clone)]
pub struct StoppedImport {
    pub id: String,
    pub staging: PathBuf,
    pub dest: PathBuf,
    pub update: bool,
    pub source: String,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub files: usize,
    pub files_done: usize,
}

/// The newest staging folder below `root` with a readable `JOB`, no held
/// `LOCK` and no committed `MOVES` list.
pub fn stopped_import(root: &Path) -> Option<StoppedImport> {
    let mut best: Option<(i64, PathBuf)> = None;
    for ent in fs::read_dir(root).ok()?.flatten() {
        let ok = ent
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(STAGING_PREFIX))
            && ent.file_type().is_ok_and(|t| t.is_dir());
        let path = ent.path();
        if !ok || is_locked(&path) || read_moves(&path).is_some() {
            continue;
        }
        if let Some(t) = job_created_ms(&path)
            && best.as_ref().is_none_or(|(b, _)| t > *b)
        {
            best = Some((t, path));
        }
    }
    let (_, staging) = best?;
    let job = read_job(&staging)?;
    let done = read_done(&staging);
    let mut s = StoppedImport {
        id: job.id,
        staging: staging.clone(),
        dest: job.dest,
        update: job.update,
        source: job.source,
        total_bytes: 0,
        done_bytes: 0,
        files: job.entries.len(),
        files_done: 0,
    };
    for e in &job.entries {
        s.total_bytes = s.total_bytes.saturating_add(e.size);
        if done.contains(&(e.rel_path.clone(), e.size, e.modified_ms)) {
            s.done_bytes = s.done_bytes.saturating_add(e.size);
            s.files_done += 1;
        }
    }
    Some(s)
}

/// Plan the rest of a stopped import from a new listing of the source.
///
/// The plan keeps the old `id` and staging folder. A file is `done` when
/// `DONE` names it with the same size and time and it is in staging. A
/// file of the old `JOB` that the listing no longer has is left out, and
/// its copy in staging is deleted, so the set equals the listing. An empty
/// listing is an error. Nothing else is written.
pub fn resume_plan(
    root: &Path,
    id: &str,
    entries: Vec<SourceEntry>,
    free: impl Fn(&Path) -> io::Result<u64>,
) -> Result<ImportPlan, ImportError> {
    if !part_ok(&format!("x{id}")) || id.contains('/') {
        return Err(ImportError::BadName(id.to_owned()));
    }
    let staging = root.join(format!("{STAGING_PREFIX}{id}"));
    let job = read_job(&staging).ok_or_else(|| ImportError::Folder {
        what: JOB_NAME.to_owned(),
        source: io::ErrorKind::NotFound.into(),
    })?;
    // A committed update is rolled forward at start, never resumed.
    if staging.join(MOVES_NAME).exists() {
        return Err(ImportError::Folder {
            what: "import".to_owned(),
            source: io::Error::other("the import is already being moved into place"),
        });
    }
    if entries.is_empty() {
        return Err(ImportError::Io {
            file: job
                .entries
                .first()
                .map(|e| e.rel_path.clone())
                .unwrap_or_default(),
            source: io::ErrorKind::NotFound.into(),
        });
    }
    let number = job.dest.file_name().is_some_and(|n| n == FILES_FOLDER);
    let checked = check_entries(entries, number)?;
    let done_set = read_done(&staging);
    let mut copy = Vec::new();
    let mut sources = Vec::new();
    let mut done = Vec::new();
    let mut skipped = checked.own;
    let (mut bytes, mut total, mut reclaim) = (0u64, 0u64, 0u64);
    for (i, e) in checked.keep {
        let same = job.update
            && time_known(e.modified_ms)
            && fs::metadata(job.dest.join(&e.rel_path)).is_ok_and(|m| {
                m.is_file()
                    && m.len() == e.size
                    && m.modified().map(ms_of).ok() == Some(e.modified_ms)
            });
        if same {
            skipped += 1;
            continue;
        }
        let on_disk = fs::metadata(staging.join(&e.rel_path))
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len());
        let staged = on_disk == Some(e.size);
        let is_done = staged && done_set.contains(&(e.rel_path.clone(), e.size, e.modified_ms));
        total = total.saturating_add(e.size);
        if !is_done {
            bytes = bytes.saturating_add(e.size);
            // Copied again from the start over the same file: its bytes on
            // disk now are space the copy gets back.
            reclaim = reclaim.saturating_add(on_disk.unwrap_or(0));
        }
        done.push(is_done);
        copy.push(e);
        sources.push(i);
    }
    // The staging folder must hold exactly what the plan copies.
    let wanted: HashSet<&str> = copy.iter().map(|e| e.rel_path.as_str()).collect();
    for old in &job.entries {
        if !wanted.contains(old.rel_path.as_str()) {
            let _ = fs::remove_file(staging.join(&old.rel_path));
        }
    }
    // Free space plus what the files to copy again already take.
    let free_bytes = free(root)
        .map_err(|source| ImportError::Folder {
            what: "free space".to_owned(),
            source,
        })?
        .saturating_add(reclaim);
    Ok(ImportPlan {
        id: job.id,
        dest: job.dest,
        staging,
        copy,
        sources,
        skipped,
        done,
        total_bytes: total,
        bytes,
        free_bytes,
        fits: bytes.saturating_add(margin_bytes(bytes)) <= free_bytes,
        source: job.source,
        update: job.update,
    })
}

/// Test hook: make the `flock` call for `staging` fail with `errno`, as the
/// FUSE storage of Android does (ENOSYS). For tests only.
#[doc(hidden)]
pub fn force_lock_errno(staging: &Path, errno: i32) {
    if let Ok(mut v) = FORCED.lock() {
        v.push((norm_path(staging), errno));
    }
}

static FORCED: Mutex<Vec<(PathBuf, i32)>> = Mutex::new(Vec::new());

fn norm_path(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The `flock` call, or the error a test forced.
#[cfg(unix)]
fn try_flock(f: &File, key: &Path) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let forced = FORCED
        .lock()
        .ok()
        .and_then(|v| v.iter().find(|(p, _)| p == key).map(|(_, e)| *e));
    if let Some(e) = forced {
        return Err(io::Error::from_raw_os_error(e));
    }
    // SAFETY: `f` is an open file for the whole call.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Staging folders held by a live job of this process. This, not `flock`,
/// is what keeps start-up cleanup away from a running import: all jobs live
/// in this one process, and Android's FUSE storage has no `flock`.
static HELD: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn held() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// A taken staging folder. Dropping it gives the folder back.
#[derive(Debug)]
pub struct StagingLock {
    key: PathBuf,
    _file: File,
}

impl Drop for StagingLock {
    fn drop(&mut self) {
        held().retain(|p| *p != self.key);
    }
}

/// Take the staging folder (its `LOCK` file is made if missing). `WouldBlock`
/// when a live job already holds it. A `flock` on `LOCK` is taken too, as a
/// best effort against another process; when the storage cannot do it
/// (ENOSYS and the like) the import goes on without. The hold lasts as long
/// as the returned guard.
pub fn lock_staging(staging: &Path) -> io::Result<StagingLock> {
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(staging.join(LOCK_NAME))?;
    let key = norm_path(staging);
    {
        let mut h = held();
        if h.contains(&key) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        h.push(key.clone());
    }
    let lock = StagingLock { key, _file: f };
    #[cfg(unix)]
    if let Err(e) = try_flock(&lock._file, &lock.key)
        && !flock_unsupported(&e)
    {
        // `lock` drops here and gives the folder back.
        return Err(e);
    }
    Ok(lock)
}

/// `flock` is not there on this storage: not a reason to stop an import.
#[cfg(unix)]
fn flock_unsupported(e: &io::Error) -> bool {
    e.raw_os_error().is_some_and(|n| {
        [
            libc::ENOSYS,
            libc::EOPNOTSUPP,
            libc::ENOTSUP,
            libc::EINVAL,
            libc::ENOLCK,
        ]
        .contains(&n)
    })
}

/// A live job has the staging folder (or another process holds its `LOCK`).
/// No holder means free: a dead process has no job.
fn is_locked(staging: &Path) -> bool {
    if held().contains(&norm_path(staging)) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let Ok(f) = File::open(staging.join(LOCK_NAME)) else {
            return false;
        };
        // SAFETY: `f` is an open file for the whole call.
        let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        rc != 0 && io::Error::last_os_error().kind() == io::ErrorKind::WouldBlock
    }
    #[cfg(not(unix))]
    {
        let _ = staging;
        false
    }
}
