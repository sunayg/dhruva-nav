// SPDX-License-Identifier: GPL-3.0-or-later

//! Files for plugins (spec §10.3): downloads the broker writes into a
//! plugin's own folder, and the files a person picks for a plugin.
//!
//! The host counts every byte a plugin writes through WASI, but never sees
//! what the engine writes. So a download counts its own bytes against the
//! plugin's quota (`QuotaCell::reserve`), stops at what is left, and leaves
//! no `.part` behind when it stops.

use std::ffi::CString;
use std::fs::File;
use std::io::Write as _;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Arc;

use dhruva_plugin_protocol::HostError;

use super::services::{QuotaCell, RunGuard};

/// Longest name `to_file` takes, in bytes.
pub const MAX_NAME_BYTES: usize = 128;

/// A name in `to_file` is one plain file name: no folders, no `..`, nothing
/// hidden, no control characters.
pub fn safe_file_name(n: &str) -> Result<(), &'static str> {
    if n.is_empty() {
        return Err("the file name is empty");
    }
    if n.len() > MAX_NAME_BYTES {
        return Err("the file name is too long");
    }
    // `<name>.part` is what a download is written to; no file of a plugin's
    // may look like one.
    if n.ends_with(".part") {
        return Err("the file name ends in .part");
    }
    if n.starts_with('.') {
        return Err("the file name starts with a dot");
    }
    if n.contains('/') || n.contains('\\') {
        return Err("the file name has a folder in it");
    }
    if n.chars().any(|c| c.is_control()) {
        return Err("the file name has a control character in it");
    }
    Ok(())
}

/// Bytes held back from a plugin's quota while a download runs; given back
/// when it ends, whatever way.
pub struct Reservation {
    cell: Arc<QuotaCell>,
    /// Dropped last: when it is the last download, the parked bytes go.
    _running: RunGuard,
    /// What the folder held when the download began.
    base: u64,
    limit: u64,
    held: u64,
}

impl Reservation {
    /// `running` was taken before the folder was measured (`base`).
    pub fn new(cell: Arc<QuotaCell>, running: RunGuard, base: u64, limit: u64) -> Self {
        Reservation {
            _running: running,
            cell,
            base,
            limit,
            held: 0,
        }
    }

    /// Bytes still free for this download.
    pub fn left(&self) -> u64 {
        self.limit
            .saturating_sub(self.base)
            .saturating_sub(self.cell.reserved())
    }

    fn grow(&mut self, n: u64) -> bool {
        if self.cell.reserve(n, self.base, self.limit) {
            self.held += n;
            true
        } else {
            false
        }
    }
}

impl Reservation {
    /// The download ended whole: its bytes stay counted while other
    /// downloads of the plugin run (they measured the folder without it).
    fn park(&mut self) {
        self.cell.park(self.held);
        self.held = 0;
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.cell.release(self.held);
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
        let r = unsafe { libc::renameat(fd, self.part.as_ptr(), fd, self.name.as_ptr()) };
        if r != 0 {
            // `drop` removes the `.part`.
            return Err(io_err(&std::io::Error::last_os_error()));
        }
        // Renamed: nothing to remove. (The quota hold is parked until the
        // plugin's other downloads are over; then a scan counts the file.)
        self.part = CString::default();
        self.res.park();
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

/// Why a picked file was not handed over.
pub fn pick_error(why: impl Into<String>) -> HostError {
    HostError::Failed(why.into())
}

/// Open the file at `path`, which a person chose, read-only: not through a
/// link in the last place, not a pipe or a device (a pipe would hold the
/// engine), and never wider than the one file.
pub fn open_picked(path: &Path) -> Result<OwnedFd, HostError> {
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
    check_picked(OwnedFd::from(f))
}

/// A handle the app opened for a person's choice (Android's file picker).
/// It must be a regular file open for reading only; it is copied so the
/// app's own copy can be closed whenever.
pub fn check_picked(fd: OwnedFd) -> Result<OwnedFd, HostError> {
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
    Ok(dup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for ok in ["a.bin", "tiles-1.mbtiles", "x y", "ü.txt", "a..b"] {
            assert!(safe_file_name(ok).is_ok(), "{ok}");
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
            &"x".repeat(129),
        ] {
            assert!(safe_file_name(bad).is_err(), "{bad:?}");
        }
        assert!(safe_file_name(&"x".repeat(128)).is_ok());
    }
}
