// SPDX-License-Identifier: GPL-3.0-or-later

//! Files for plugins (spec §10.3): downloads the broker writes into a
//! plugin's own folder, and the files a person picks for a plugin.
//!
//! A download counts its own bytes against the plugin's quota
//! (`QuotaCell::reserve`, the same count the storage service keeps), stops at
//! what is left, and leaves no `.part` behind when it stops. A file a person
//! picks stays open in the engine; the plugin reads it by number, in parts.

use std::ffi::CString;
use std::fs::File;
use std::io::Write as _;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Arc;

use dhruva_plugin_protocol::HostError;

use super::services::QuotaCell;
use super::storage::{ENTRY_BYTES, check_name};

/// Longest name `to_file` takes, in bytes.
pub const MAX_NAME_BYTES: usize = 128;

/// A name in `to_file` is one plain file name: the storage rule
/// ([`check_name`](super::storage::check_name)) with one part only and at
/// most 128 bytes.
pub fn safe_file_name(n: &str) -> Result<(), &'static str> {
    if n.len() > MAX_NAME_BYTES {
        return Err("the file name is too long");
    }
    if n.contains('/') || n.contains('\\') {
        return Err("the file name has a folder in it");
    }
    check_name(n)
}

/// Bytes held back from a plugin's quota while a download runs; given back
/// when it ends, whatever way. They count in the same cell as the plugin's
/// files, so storage writes and downloads share one limit.
pub struct Reservation {
    cell: Arc<QuotaCell>,
    limit: u64,
    held: u64,
    /// A place for the new file is held in the cell's entry count.
    entry_held: bool,
}

impl Reservation {
    /// Reserves the 4 KiB the new file costs, and its place among the files
    /// the folder may hold. The folder has been counted
    /// (`QuotaCell::ensure_counted`). `TooLarge`: not even that is left (a
    /// download says so for a full folder of entries too, as it does for
    /// bytes; storage says "no room").
    pub fn new(cell: Arc<QuotaCell>, limit: u64) -> Result<Self, HostError> {
        Self::make(cell, limit, true)
    }

    /// [`new`](Self::new) for a download that replaces a file already there:
    /// it makes no new entry, so a full folder can still take it.
    pub fn replacing(cell: Arc<QuotaCell>, limit: u64) -> Result<Self, HostError> {
        Self::make(cell, limit, false)
    }

    fn make(cell: Arc<QuotaCell>, limit: u64, new_entry: bool) -> Result<Self, HostError> {
        if new_entry && !cell.try_add_entries(1) {
            return Err(HostError::TooLarge);
        }
        if !cell.reserve(ENTRY_BYTES, limit) {
            if new_entry {
                cell.entries_delta(-1);
            }
            return Err(HostError::TooLarge);
        }
        Ok(Reservation {
            cell,
            limit,
            held: ENTRY_BYTES,
            entry_held: new_entry,
        })
    }

    /// Bytes still free for this download.
    pub fn left(&self) -> u64 {
        let (stored, held) = self.cell.used();
        self.limit.saturating_sub(stored).saturating_sub(held)
    }

    fn grow(&mut self, n: u64) -> bool {
        if self.cell.reserve(n, self.limit) {
            self.held += n;
            true
        } else {
            false
        }
    }

    /// The download ended whole: the file (`size` bytes) is in the count,
    /// in place of the one it replaced (`replaced`, a plain file's size).
    fn land(&mut self, size: u64, replaced: Option<u64>) {
        self.cell.settle(self.held, replaced, Some(size));
        self.held = 0;
        // A new name is one more entry; the place held for it (if any) is
        // that one. A file that replaced another adds none.
        let delta = i64::from(replaced.is_none()) - i64::from(self.entry_held);
        if delta != 0 {
            self.cell.entries_delta(delta);
        }
        self.entry_held = false;
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.cell.release(self.held);
        if self.entry_held {
            self.cell.entries_delta(-1);
        }
    }
}

fn io_err(e: &std::io::Error) -> HostError {
    HostError::Failed(format!("cannot write the file: {e}"))
}

/// A download in progress: `<name>.part` in the plugin's data folder, made
/// new (never opened if something is already there, never through a link),
/// renamed to `<name>` when it is whole, removed when it is not.
pub struct Download {
    dir: File,
    name: CString,
    part: CString,
    file: Option<File>,
    written: u64,
    res: Reservation,
}

impl Download {
    /// `dir` is the plugin's data folder. The name has passed
    /// [`safe_file_name`].
    pub fn create(dir: &Path, name: &str, res: Reservation) -> Result<Download, HostError> {
        // The folder is opened by its fd and never by path again: a link the
        // plugin makes inside it cannot send the write anywhere else.
        let dirf = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(dir)
            .map_err(|e| io_err(&e))?;
        let part_name = format!("{name}.part");
        let (Ok(name_c), Ok(part_c)) = (CString::new(name), CString::new(part_name)) else {
            return Err(HostError::InvalidInput("the file name has a NUL".into()));
        };
        let open = || {
            // O_EXCL with O_CREAT refuses a link in the way, even a dangling
            // one; O_NOFOLLOW says it twice.
            let fd = unsafe {
                libc::openat(
                    dirf.as_raw_fd(),
                    part_c.as_ptr(),
                    libc::O_WRONLY
                        | libc::O_CREAT
                        | libc::O_EXCL
                        | libc::O_NOFOLLOW
                        | libc::O_CLOEXEC,
                    0o600 as libc::c_uint,
                )
            };
            if fd < 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(unsafe { File::from_raw_fd(fd) })
            }
        };
        let file = match open() {
            Ok(f) => f,
            Err(e) if e.raw_os_error() == Some(libc::EEXIST) => {
                // A leftover (or something the plugin put there): take it
                // away (a link is removed itself, not followed), once.
                let r = unsafe { libc::unlinkat(dirf.as_raw_fd(), part_c.as_ptr(), 0) };
                if r != 0 {
                    return Err(io_err(&std::io::Error::last_os_error()));
                }
                open().map_err(|e| io_err(&e))?
            }
            Err(e) => return Err(io_err(&e)),
        };
        Ok(Download {
            dir: dirf,
            name: name_c,
            part: part_c,
            file: Some(file),
            written: 0,
            res,
        })
    }

    pub fn left(&self) -> u64 {
        self.res.left()
    }

    /// Add bytes to the file. Over the quota: `TooLarge`.
    pub fn write(&mut self, buf: &[u8]) -> Result<(), HostError> {
        if !self.res.grow(buf.len() as u64) {
            return Err(HostError::TooLarge);
        }
        let f = self
            .file
            .as_mut()
            .ok_or_else(|| HostError::Failed("the file is closed".into()))?;
        f.write_all(buf).map_err(|e| io_err(&e))?;
        self.written += buf.len() as u64;
        Ok(())
    }

    /// The download is whole: the file takes its name (replacing what had
    /// it; a link of that name is replaced, not followed). Returns the size.
    pub fn commit(mut self) -> Result<u64, HostError> {
        if let Some(f) = self.file.take() {
            f.sync_all().map_err(|e| io_err(&e))?;
        }
        let fd = self.dir.as_raw_fd();
        // What the name holds now (a plain file the download replaces; a link
        // is replaced, not followed, and was never counted).
        let replaced = {
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            let r = unsafe {
                libc::fstatat(fd, self.name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW)
            };
            (r == 0 && (st.st_mode & libc::S_IFMT) == libc::S_IFREG).then_some(st.st_size as u64)
        };
        let r = unsafe { libc::renameat(fd, self.part.as_ptr(), fd, self.name.as_ptr()) };
        if r != 0 {
            // `drop` removes the `.part`.
            return Err(io_err(&std::io::Error::last_os_error()));
        }
        // Renamed: nothing to remove. The file goes into the count.
        self.part = CString::default();
        self.res.land(self.written, replaced);
        Ok(self.written)
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.file = None;
        if !self.part.as_bytes().is_empty() {
            unsafe { libc::unlinkat(self.dir.as_raw_fd(), self.part.as_ptr(), 0) };
        }
    }
}

// ---------------------------------------------------------------- picked files

/// Most files waiting to be closed.
const CLOSER_QUEUE: usize = 256;

/// Lets go of a picked file without closing it on the calling thread. A
/// close can block (a file on a network share or a stuck card), and the
/// supervisor, which calls this, must never wait on a disk. The file goes to
/// a small thread of its own that does nothing else (not the file pool: a
/// pool whose workers all wait on a stuck disk would hold the closes up too).
/// The queue is bounded ([`CLOSER_QUEUE`]); if it is full, or the thread is
/// gone, the file is closed right here: the last resort, kept so that a
/// closed file never stays open (a plugin can hold at most four picked
/// files, so the queue is full only if a hundred plugins stop at once while
/// the closer is stuck).
pub fn close_off_thread(file: Arc<File>) {
    use std::sync::OnceLock;
    use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
    static CLOSER: OnceLock<Option<SyncSender<Arc<File>>>> = OnceLock::new();
    let tx = CLOSER.get_or_init(|| {
        let (tx, rx) = sync_channel::<Arc<File>>(CLOSER_QUEUE);
        std::thread::Builder::new()
            .name("dhruva-plugin-closer".into())
            .spawn(move || while rx.recv().is_ok() {})
            .ok()
            .map(|_| tx)
    });
    match tx {
        Some(tx) => match tx.try_send(file) {
            Ok(()) => {}
            // Last resort: close it here.
            Err(TrySendError::Full(f) | TrySendError::Disconnected(f)) => drop(f),
        },
        None => drop(file),
    }
}

/// Why a picked file was not handed over.
pub fn pick_error(why: impl Into<String>) -> HostError {
    HostError::Failed(why.into())
}

/// A file a person chose, open for reading, and the name the plugin is told.
pub struct Picked {
    pub file: OwnedFd,
    pub name: String,
    /// Read here, on the thread that opened the file, never on the
    /// supervisor's.
    pub size_bytes: u64,
}

/// The name of a picked file as the plugin sees it: no control characters,
/// at most 255 bytes (cut on a character boundary), never empty.
pub fn picked_name(raw: &str) -> String {
    let mut name: String = raw.chars().filter(|c| !c.is_control()).collect();
    while name.len() > 255 {
        name.pop();
    }
    if name.trim().is_empty() {
        "file".to_string()
    } else {
        name
    }
}

/// Open the file at `path`, which a person chose, read-only: not through a
/// link in the last place, not a pipe or a device (a pipe would hold the
/// engine), and never wider than the one file.
pub fn open_picked(path: &Path) -> Result<Picked, HostError> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(libc::ELOOP) {
                pick_error("that file is a link; pick the file itself")
            } else {
                pick_error(format!("cannot open that file: {e}"))
            }
        })?;
    let name = path
        .file_name()
        .map(|n| picked_name(&n.to_string_lossy()))
        .unwrap_or_else(|| "file".to_string());
    let (file, size_bytes) = check_picked_fd(OwnedFd::from(f))?;
    Ok(Picked {
        file,
        name,
        size_bytes,
    })
}

/// A handle the app opened for a person's choice (Android's file picker).
/// It must be a regular file open for reading only; it is copied so the
/// app's own copy can be closed whenever. The name is the one the system
/// shows for the handle, if it shows one.
pub fn check_picked(fd: OwnedFd) -> Result<Picked, HostError> {
    let name = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd()))
        .ok()
        .and_then(|p| p.file_name().map(|n| picked_name(&n.to_string_lossy())))
        .unwrap_or_else(|| "file".to_string());
    let (file, size_bytes) = check_picked_fd(fd)?;
    Ok(Picked {
        file,
        name,
        size_bytes,
    })
}

fn check_picked_fd(fd: OwnedFd) -> Result<(OwnedFd, u64), HostError> {
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags < 0 {
        return Err(pick_error("that file handle is not open"));
    }
    if flags & libc::O_ACCMODE != libc::O_RDONLY {
        return Err(pick_error("that file handle is not read-only"));
    }
    let f = File::from(fd);
    let md = f
        .metadata()
        .map_err(|e| pick_error(format!("cannot read that file: {e}")))?;
    if !md.file_type().is_file() {
        return Err(pick_error("that is not a plain file"));
    }
    // A new handle, with the offset at the start (a copy of a handle shares
    // its offset with the original).
    let raw = unsafe { libc::fcntl(f.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 3) };
    if raw < 0 {
        return Err(pick_error("cannot copy the file handle"));
    }
    let dup = unsafe { OwnedFd::from_raw_fd(raw) };
    unsafe { libc::lseek(dup.as_raw_fd(), 0, libc::SEEK_SET) };
    Ok((dup, md.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Does any open file of this process resolve to `path`?
    fn is_open(path: &Path) -> bool {
        let want = path.canonicalize().unwrap();
        std::fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .any(|e| std::fs::read_link(e.path()).is_ok_and(|l| l == want))
    }

    #[test]
    fn a_picked_file_is_closed_by_the_closer_thread() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("picked.bin");
        std::fs::write(&p, b"x").unwrap();
        // The last holder goes through the closer: it is closed, off this
        // thread, soon.
        let f = Arc::new(File::open(&p).unwrap());
        close_off_thread(f);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while is_open(&p) {
            assert!(std::time::Instant::now() < end, "never closed");
            std::thread::yield_now();
        }
    }

    #[test]
    fn names() {
        for ok in ["a.bin", "tiles-1.mbtiles", "a..b", "x_y-1.2", "x.partial"] {
            assert!(safe_file_name(ok).is_ok(), "{ok}");
            // Whatever a download may be called, storage takes it too.
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            ".hidden",
            "..",
            "../x",
            "a/b",
            "a\\b",
            "a\0b",
            "a\nb",
            "a.part",
            ".part",
            "x y",
            "gfs forecast.grb2",
            "ü.txt",
            &"x".repeat(129),
        ] {
            assert!(safe_file_name(bad).is_err(), "{bad:?}");
        }
        assert!(safe_file_name(&"x".repeat(128)).is_ok());
    }
}
