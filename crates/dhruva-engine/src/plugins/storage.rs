// SPDX-License-Identifier: GPL-3.0-or-later

//! A plugin's data folder, served by name (spec §10.3).
//!
//! The plugin host holds no file handle. It asks the engine to read and
//! write `name` in parts, and the engine does the file work here, on every
//! platform. Every part of a name is opened from the plugin's folder down
//! with `openat(.., O_NOFOLLOW)` (folders with `O_DIRECTORY` as well), so a
//! link planted in the folder never leads out of it, and anything that is
//! not a plain file or folder (a FIFO, a device) is refused. No `openat2`:
//! old Android kernels lack it.
//!
//! The quota counts bytes plus 4 KiB per file and is checked before a write
//! touches the disk. The count lives in the plugin's [`QuotaCell`], next to
//! what the broker's downloads hold back, so there is one count. After every
//! change the count is corrected from what the disk says, so a write that
//! fails half way (a full disk) leaves the count equal to the files.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use dhruva_plugin_protocol::HostError;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;

pub use dhruva_plugin_protocol::MAX_FILE_PART_BYTES;

use super::services::QuotaCell;

/// Most picked files a plugin has open at once.
pub const MAX_PICKED_OPEN: usize = 4;
/// Longest name, in bytes.
pub const MAX_NAME_BYTES: usize = 255;
/// Most parts in a name (so most folders deep, plus the file).
pub const MAX_NAME_PARTS: usize = 8;
/// Most files `list` gives back.
pub const MAX_LIST: usize = 10_000;
/// What each file costs besides its bytes.
pub const ENTRY_BYTES: u64 = 4096;
/// Entries the start-up count looks at before it gives up (and counts the
/// folder as full).
const MAX_WALK_ENTRIES: usize = 100_000;
const MAX_WALK_DEPTH: usize = 16;

/// A file name of a plugin: 1–255 bytes, parts joined by `/`, at most 8
/// parts; each part is `[A-Za-z0-9._-]+`, does not start with a dot and does
/// not end in `.part` (that is what a download is written to).
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("the file name is empty");
    }
    if name.len() > MAX_NAME_BYTES {
        return Err("the file name is too long");
    }
    let mut n = 0;
    for part in name.split('/') {
        n += 1;
        if n > MAX_NAME_PARTS {
            return Err("the file name has too many folders");
        }
        if part.is_empty() {
            return Err("the file name has an empty part");
        }
        if part.starts_with('.') {
            return Err("a part of the file name starts with a dot");
        }
        if part.ends_with(".part") {
            return Err("a part of the file name ends in .part");
        }
        if !part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err("the file name may only have letters, digits, . _ - and /");
        }
    }
    Ok(())
}

fn bad(m: &'static str) -> HostError {
    HostError::InvalidInput(m.into())
}

fn no_room() -> HostError {
    HostError::Unavailable("no room on the disk".into())
}

fn errno(e: Errno) -> HostError {
    match e {
        Errno::NOSPC | Errno::DQUOT | Errno::FBIG => no_room(),
        // A link, a file where a folder should be, a folder where a file
        // should be, a FIFO: not ours to follow.
        Errno::LOOP | Errno::NOTDIR | Errno::ISDIR | Errno::NXIO | Errno::MLINK => {
            bad("not a plain file or folder")
        }
        Errno::NOENT => bad("no such file"),
        Errno::NAMETOOLONG => bad("the file name is too long"),
        e => HostError::Failed(format!("cannot use the file: {e}")),
    }
}

fn split(name: &str) -> Result<Vec<&str>, HostError> {
    check_name(name).map_err(bad)?;
    Ok(name.split('/').collect())
}

fn is_file(st: &Stat) -> bool {
    FileType::from_raw_mode(st.st_mode) == FileType::RegularFile
}

fn open_dir_at(parent: BorrowedFd<'_>, name: &str) -> Result<OwnedFd, Errno> {
    rustix::fs::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
}

/// A plugin's data folder. Reads run side by side; changes one at a time.
pub struct Folder {
    /// `None`: quota 0, the plugin has no storage.
    dir: Option<OwnedFd>,
    cell: Arc<QuotaCell>,
    limit: u64,
    changes: Mutex<()>,
    #[cfg(feature = "test-hooks")]
    full: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for Folder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Folder")
            .field("limit", &self.limit)
            .finish()
    }
}

struct Opened {
    /// The folders from the plugin's folder down; the last holds the leaf.
    chain: Vec<OwnedFd>,
    /// How many folders at the end of `chain` this call made.
    made: usize,
}

impl Folder {
    /// Opens the plugin's folder (made if missing) and counts what is in it
    /// into `cell`. `limit_bytes` 0: no storage, every call is refused.
    pub fn open(dir: &Path, cell: Arc<QuotaCell>, limit_bytes: u64) -> Result<Folder, HostError> {
        let folder = |dir: Option<OwnedFd>, limit| Folder {
            dir,
            cell: cell.clone(),
            limit,
            changes: Mutex::new(()),
            #[cfg(feature = "test-hooks")]
            full: std::sync::atomic::AtomicBool::new(false),
        };
        if limit_bytes == 0 {
            cell.set_stored(0);
            return Ok(folder(None, 0));
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| HostError::Failed(format!("cannot make the folder: {e}")))?;
        let fd = rustix::fs::open(
            dir,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(errno)?;
        let mut found = Vec::new();
        let mut budget = MAX_WALK_ENTRIES;
        let complete = walk(fd.as_fd(), "", 0, &mut found, &mut budget);
        let counted = if complete {
            found.iter().fold(0u64, |a, e| {
                a.saturating_add(e.size).saturating_add(ENTRY_BYTES)
            })
        } else {
            // Fail safe: a folder too big to count is full.
            u64::MAX / 2
        };
        cell.set_stored(counted);
        Ok(folder(Some(fd), limit_bytes))
    }

    /// Test hook: the next write fails as if the disk were full (`ENOSPC`).
    #[cfg(feature = "test-hooks")]
    pub fn fail_next_write_full(&self) {
        self.full.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn root(&self) -> Result<BorrowedFd<'_>, HostError> {
        match &self.dir {
            Some(d) => Ok(d.as_fd()),
            // No quota, no folder.
            None => Err(HostError::NotAllowed),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.changes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Opens the folders of `parts` (all but the last), one `openat` each,
    /// making the missing ones when `create`.
    fn walk_dirs(&self, parts: &[&str], create: bool) -> Result<Opened, HostError> {
        let root = self.root()?;
        let mut chain: Vec<OwnedFd> = Vec::new();
        let mut made = 0;
        for part in &parts[..parts.len() - 1] {
            let cur = chain.last().map(|f| f.as_fd()).unwrap_or(root);
            let next = match open_dir_at(cur, part) {
                Ok(f) => f,
                Err(Errno::NOENT) if create => {
                    let r = rustix::fs::mkdirat(cur, *part, Mode::from_raw_mode(0o700))
                        .map_err(errno)
                        .and_then(|()| open_dir_at(cur, part).map_err(errno));
                    match r {
                        Ok(f) => {
                            made += 1;
                            f
                        }
                        Err(e) => {
                            // Take back the folders this call made.
                            self.unmake(parts, &mut chain, made);
                            return Err(e);
                        }
                    }
                }
                Err(e) => {
                    self.unmake(parts, &mut chain, made);
                    return Err(errno(e));
                }
            };
            chain.push(next);
        }
        Ok(Opened { chain, made })
    }

    /// Removes the last `made` folders of the chain `parts` opened, deepest
    /// first, while they are empty.
    fn unmake(&self, parts: &[&str], chain: &mut [OwnedFd], made: usize) {
        let Ok(root) = self.root() else { return };
        let depth = chain.len();
        for i in 0..made.min(depth) {
            let level = depth - 1 - i; // index in chain of the folder to drop
            let parent = if level == 0 {
                root
            } else {
                chain[level - 1].as_fd()
            };
            if rustix::fs::unlinkat(parent, parts[level], AtFlags::REMOVEDIR).is_err() {
                break;
            }
        }
    }

    fn stat_leaf(&self, parent: BorrowedFd<'_>, leaf: &str) -> Result<Option<Stat>, HostError> {
        match rustix::fs::statat(parent, leaf, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(st) if is_file(&st) => Ok(Some(st)),
            Ok(_) => Err(bad("not a plain file or folder")),
            Err(Errno::NOENT) => Ok(None),
            Err(e) => Err(errno(e)),
        }
    }

    fn open_file(
        &self,
        parent: BorrowedFd<'_>,
        leaf: &str,
        write: bool,
        create: bool,
    ) -> Result<(OwnedFd, Stat), HostError> {
        let mut flags = OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        flags |= if write { OFlags::RDWR } else { OFlags::RDONLY };
        if create {
            flags |= OFlags::CREATE;
        }
        let fd =
            rustix::fs::openat(parent, leaf, flags, Mode::from_raw_mode(0o600)).map_err(errno)?;
        let st = rustix::fs::fstat(&fd).map_err(errno)?;
        if !is_file(&st) {
            return Err(bad("not a plain file or folder"));
        }
        Ok((fd, st))
    }

    /// Bytes of `name` from `offset`, at most `len` (fewer at the end of the
    /// file, none past it).
    pub fn read(&self, name: &str, offset: u64, len: u32) -> Result<Vec<u8>, HostError> {
        let parts = split(name)?;
        self.root()?;
        if len as usize > MAX_FILE_PART_BYTES {
            return Err(HostError::TooLarge);
        }
        let o = self.walk_dirs(&parts, false)?;
        let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(self.root()?);
        let (fd, st) = self.open_file(parent, parts[parts.len() - 1], false, false)?;
        let size = st.st_size.max(0) as u64;
        if offset >= size {
            return Ok(Vec::new());
        }
        let want = (len as u64).min(size - offset) as usize;
        let mut buf = vec![0u8; want];
        let mut got = 0;
        while got < want {
            match rustix::io::pread(&fd, &mut buf[got..], offset + got as u64) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(Errno::INTR) => {}
                Err(e) => return Err(errno(e)),
            }
        }
        buf.truncate(got);
        Ok(buf)
    }

    /// The size of `name`; `None` if it is not a plain file here.
    pub fn size(&self, name: &str) -> Option<u64> {
        let parts = split(name).ok()?;
        self.root().ok()?;
        let o = self.walk_dirs(&parts, false).ok()?;
        let parent = o
            .chain
            .last()
            .map(|f| f.as_fd())
            .or(self.dir.as_ref().map(|d| d.as_fd()))?;
        let st = self.stat_leaf(parent, parts[parts.len() - 1]).ok()??;
        Some(st.st_size.max(0) as u64)
    }

    /// Everything the quota would count, besides this file, plus `delta`
    /// bytes, must fit.
    fn room(&self, delta: u64) -> Result<(), HostError> {
        let all = self
            .cell
            .stored()
            .saturating_add(self.cell.reserved())
            .saturating_add(delta);
        if all > self.limit {
            Err(HostError::TooLarge)
        } else {
            Ok(())
        }
    }

    /// Puts the count right after a change: `before` and `after` are the
    /// file's size (`None`: not there) as the disk said.
    fn recount(&self, before: Option<u64>, after: Option<u64>) {
        let cost = |s: Option<u64>| s.map(|n| n.saturating_add(ENTRY_BYTES)).unwrap_or(0);
        let (b, a) = (cost(before), cost(after));
        let cur = self.cell.stored();
        self.cell
            .set_stored(cur.saturating_sub(b).saturating_add(a));
    }

    /// Writes `data` at `offset` in `name`, making the file and its folders.
    /// `offset` past the end of the file is refused. Nothing is written if it
    /// would pass the quota.
    pub fn write(&self, name: &str, offset: u64, data: &[u8]) -> Result<(), HostError> {
        let parts = split(name)?;
        self.root()?;
        if data.len() > MAX_FILE_PART_BYTES {
            return Err(HostError::TooLarge);
        }
        let _g = self.lock();
        let leaf = parts[parts.len() - 1];
        // What is there now, without making anything.
        let before = match self.walk_dirs(&parts, false) {
            Ok(o) => {
                let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(self.root()?);
                self.stat_leaf(parent, leaf)?
                    .map(|s| s.st_size.max(0) as u64)
            }
            Err(HostError::InvalidInput(m)) if m == "no such file" => None,
            Err(e) => return Err(e),
        };
        let old = before.unwrap_or(0);
        if before.is_none() && offset != 0 || offset > old {
            return Err(bad("the write starts past the end of the file"));
        }
        let end = offset.saturating_add(data.len() as u64);
        let grow = end.saturating_sub(old) + if before.is_none() { ENTRY_BYTES } else { 0 };
        self.room(grow)?;
        let mut o = self.walk_dirs(&parts, true)?;
        let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(self.root()?);
        let opened = self.open_file(parent, leaf, true, true);
        let (fd, _) = match opened {
            Ok(x) => x,
            Err(e) => {
                let made = o.made;
                self.unmake(&parts, &mut o.chain, made);
                return Err(e);
            }
        };
        let res = self.put(&fd, offset, data);
        // What the disk says now, whatever happened.
        let after = rustix::fs::fstat(&fd).ok().map(|s| s.st_size.max(0) as u64);
        if res.is_err() && before.is_none() && after == Some(0) {
            // Made by this call and still empty: take it back.
            let _ = rustix::fs::unlinkat(parent, leaf, AtFlags::empty());
            drop(fd);
            let made = o.made;
            self.unmake(&parts, &mut o.chain, made);
            self.recount(before, None);
        } else {
            self.recount(before, after);
        }
        res
    }

    fn put(&self, fd: &OwnedFd, offset: u64, data: &[u8]) -> Result<(), HostError> {
        #[cfg(feature = "test-hooks")]
        if self.full.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return Err(errno(Errno::NOSPC));
        }
        let mut done = 0;
        while done < data.len() {
            match rustix::io::pwrite(fd, &data[done..], offset + done as u64) {
                Ok(0) => return Err(no_room()),
                Ok(n) => done += n,
                Err(Errno::INTR) => {}
                Err(e) => return Err(errno(e)),
            }
        }
        Ok(())
    }

    /// Cuts or extends (with zeros) `name` to `size`. The file must exist.
    pub fn set_size(&self, name: &str, size: u64) -> Result<(), HostError> {
        let parts = split(name)?;
        self.root()?;
        let _g = self.lock();
        let o = self.walk_dirs(&parts, false)?;
        let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(self.root()?);
        let (fd, st) = self.open_file(parent, parts[parts.len() - 1], true, false)?;
        let old = st.st_size.max(0) as u64;
        if size > old {
            self.room(size - old)?;
        }
        let res = rustix::fs::ftruncate(&fd, size).map_err(errno);
        let after = rustix::fs::fstat(&fd).ok().map(|s| s.st_size.max(0) as u64);
        self.recount(Some(old), after);
        res
    }

    /// Every plain file, with its size, by name (at most 10,000). Links and
    /// other things are not listed and not followed.
    pub fn list(&self) -> Vec<(String, u64)> {
        let Ok(root) = self.root() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut budget = MAX_WALK_ENTRIES;
        walk(root, "", 0, &mut found, &mut budget);
        let mut out: Vec<(String, u64)> = found
            .into_iter()
            .filter(|e| check_name(&e.name).is_ok())
            .map(|e| (e.name, e.size))
            .collect();
        out.sort();
        out.truncate(MAX_LIST);
        out
    }

    /// Removes `name`, and the folders above it that are left empty.
    pub fn remove(&self, name: &str) -> Result<(), HostError> {
        let parts = split(name)?;
        self.root()?;
        let _g = self.lock();
        let mut o = self.walk_dirs(&parts, false)?;
        let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(self.root()?);
        let leaf = parts[parts.len() - 1];
        let Some(st) = self.stat_leaf(parent, leaf)? else {
            return Err(bad("no such file"));
        };
        rustix::fs::unlinkat(parent, leaf, AtFlags::empty()).map_err(errno)?;
        self.recount(Some(st.st_size.max(0) as u64), None);
        let n = o.chain.len();
        self.unmake(&parts, &mut o.chain, n);
        Ok(())
    }

    /// Moves `from` to `to` (making its folders), replacing a plain file
    /// that is there.
    pub fn rename(&self, from: &str, to: &str) -> Result<(), HostError> {
        let fp = split(from)?;
        let tp = split(to)?;
        self.root()?;
        let _g = self.lock();
        let mut fo = self.walk_dirs(&fp, false)?;
        let fparent = fo.chain.last().map(|f| f.as_fd()).unwrap_or(self.root()?);
        let fleaf = fp[fp.len() - 1];
        if self.stat_leaf(fparent, fleaf)?.is_none() {
            return Err(bad("no such file"));
        }
        if from == to {
            return Ok(());
        }
        let mut to_o = self.walk_dirs(&tp, true)?;
        let tparent = to_o.chain.last().map(|f| f.as_fd()).unwrap_or(self.root()?);
        let tleaf = tp[tp.len() - 1];
        let replaced = match self.stat_leaf(tparent, tleaf) {
            Ok(r) => r,
            Err(e) => {
                let made = to_o.made;
                self.unmake(&tp, &mut to_o.chain, made);
                return Err(e);
            }
        };
        if let Err(e) = rustix::fs::renameat(fparent, fleaf, tparent, tleaf) {
            let made = to_o.made;
            self.unmake(&tp, &mut to_o.chain, made);
            return Err(errno(e));
        }
        if let Some(r) = replaced {
            self.recount(Some(r.st_size.max(0) as u64), None);
        }
        let n = fo.chain.len();
        self.unmake(&fp, &mut fo.chain, n);
        Ok(())
    }
}

struct Found {
    name: String,
    size: u64,
}

/// Every plain file under `dir`, by `/`-joined name; links and other things
/// are skipped, never followed. False: the walk was cut short.
fn walk(
    dir: BorrowedFd<'_>,
    prefix: &str,
    depth: usize,
    out: &mut Vec<Found>,
    budget: &mut usize,
) -> bool {
    if depth >= MAX_WALK_DEPTH {
        return false;
    }
    let Ok(rd) = Dir::read_from(dir) else {
        return false;
    };
    let mut complete = true;
    for e in rd {
        let Ok(e) = e else {
            complete = false;
            continue;
        };
        let raw = e.file_name().to_bytes();
        if raw == b"." || raw == b".." {
            continue;
        }
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let Ok(st) = rustix::fs::statat(dir, e.file_name(), AtFlags::SYMLINK_NOFOLLOW) else {
            complete = false;
            continue;
        };
        let Ok(leaf) = std::str::from_utf8(raw) else {
            // Not a name a plugin can use; its bytes still count.
            if is_file(&st) {
                out.push(Found {
                    name: String::from("\u{0}"),
                    size: st.st_size.max(0) as u64,
                });
            }
            continue;
        };
        let full = if prefix.is_empty() {
            leaf.to_string()
        } else {
            format!("{prefix}/{leaf}")
        };
        match FileType::from_raw_mode(st.st_mode) {
            FileType::RegularFile => out.push(Found {
                name: full,
                size: st.st_size.max(0) as u64,
            }),
            FileType::Directory => match open_dir_at(dir, leaf) {
                Ok(sub) => {
                    if !walk(sub.as_fd(), &full, depth + 1, out, budget) {
                        complete = false;
                    }
                }
                Err(_) => complete = false,
            },
            _ => {}
        }
    }
    complete
}
