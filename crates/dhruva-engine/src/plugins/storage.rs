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
/// Most files and folders together a plugin's data folder holds. A change
/// that would make an entry past this is refused ("no room"), a storage
/// write and a download alike.
pub const MAX_ENTRIES: usize = 10_000;
/// Most files `list` gives back: all of them, as the cap is the same.
pub const MAX_LIST: usize = MAX_ENTRIES;
/// What each file costs besides its bytes.
pub const ENTRY_BYTES: u64 = 4096;
/// Entries every measuring of a data folder looks at before it gives up (and
/// counts the folder as over): the start-up count, `list`, the 5-second
/// scan, a download's first count and the size on the plugin's page. Twice
/// [`MAX_ENTRIES`], for a folder that got past the cap another way (a
/// restored copy): it is measured whole, and is not stopped for it.
pub const MEASURE_MAX_ENTRIES: usize = 2 * MAX_ENTRIES;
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
    HostError::NoRoom
}

fn too_many() -> HostError {
    HostError::NoRoom
}

fn errno(e: Errno) -> HostError {
    match e {
        Errno::NOSPC | Errno::DQUOT | Errno::FBIG => no_room(),
        // A link, a file where a folder should be, a folder where a file
        // should be, a FIFO: not ours to follow.
        Errno::LOOP | Errno::NOTDIR | Errno::ISDIR | Errno::NXIO | Errno::MLINK => {
            bad("not a plain file or folder")
        }
        Errno::NOENT => HostError::NotFound,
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

/// Why a walk down the folders stopped.
enum Fail {
    /// A folder on the way is not there.
    Missing,
    Host(HostError),
}

impl From<HostError> for Fail {
    fn from(e: HostError) -> Self {
        Fail::Host(e)
    }
}

impl From<Fail> for HostError {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Missing => HostError::NotFound,
            Fail::Host(e) => e,
        }
    }
}

/// A plugin's data folder. Reads run side by side; changes one at a time.
pub struct Folder {
    /// `None`: quota 0, the plugin has no storage.
    dir: Option<OwnedFd>,
    cell: Arc<QuotaCell>,
    /// Counted into `cell` when it opened (so it counts itself out).
    attached: bool,
    limit: u64,
    changes: Mutex<()>,
    /// Test hook: bytes the next write puts down before it fails as a full
    /// disk; `u64::MAX`: no failure.
    #[cfg(feature = "test-hooks")]
    full_after: std::sync::atomic::AtomicU64,
}

impl std::fmt::Debug for Folder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Folder")
            .field("limit", &self.limit)
            .finish()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if self.attached {
            self.cell.folder_closed();
        }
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
    /// into `cell`; from then on this `Folder` keeps that count right.
    /// `limit_bytes` 0: no storage, every call is refused.
    pub fn open(dir: &Path, cell: Arc<QuotaCell>, limit_bytes: u64) -> Result<Folder, HostError> {
        Folder::open_sweeping(dir, cell, limit_bytes, &[])
    }

    /// [`open`](Self::open) for a plugin that starts: first the `.part` files
    /// a crash left in the top of the folder are removed (a download that
    /// died; nothing else writes them), except the names in `running`,
    /// which belong to downloads of an earlier run still on their way out.
    /// So the count that follows is what is on the disk.
    pub fn open_sweeping(
        dir: &Path,
        cell: Arc<QuotaCell>,
        limit_bytes: u64,
        running: &[String],
    ) -> Result<Folder, HostError> {
        let folder = |dir: Option<OwnedFd>, limit, attached| Folder {
            dir,
            cell: cell.clone(),
            attached,
            limit,
            changes: Mutex::new(()),
            #[cfg(feature = "test-hooks")]
            full_after: std::sync::atomic::AtomicU64::new(u64::MAX),
        };
        if limit_bytes == 0 {
            return Ok(folder(None, 0, false));
        }
        std::fs::create_dir_all(dir).map_err(|e| {
            HostError::Failed(format!(
                "cannot make the plugin's data folder {}: {e}",
                dir.display()
            ))
        })?;
        let fd = rustix::fs::open(
            dir,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|e| match e {
            // The folder is the plugin's whole storage: a link or a file in
            // its place is the engine's own breakage, said with the folder's
            // name (not "not a plain file or folder", which is about names).
            Errno::LOOP | Errno::NOTDIR => HostError::Failed(format!(
                "the plugin's data folder {} is a link or not a folder",
                dir.display()
            )),
            e => HostError::Failed(format!(
                "cannot open the plugin's data folder {}: {e}",
                dir.display()
            )),
        })?;
        sweep_parts(fd.as_fd(), running);
        // Measured again if a download landed meanwhile (see
        // `QuotaCell::count_with`).
        cell.count_folder(|| {
            let mut found = Vec::new();
            let mut dirs = 0u64;
            let mut budget = MEASURE_MAX_ENTRIES;
            if !walk(fd.as_fd(), "", 0, &mut found, &mut dirs, &mut budget) {
                return None;
            }
            // A `.part` file in the top folder is a download's: it counts
            // itself in the cell while it runs (a name in storage never
            // ends in `.part`).
            let mut files = 0u64;
            let bytes = found
                .iter()
                .filter(|e| !e.name.ends_with(".part"))
                .fold(0u64, |a, e| {
                    files += 1;
                    a.saturating_add(e.size).saturating_add(ENTRY_BYTES)
                });
            Some((bytes, files + dirs))
        });
        Ok(folder(Some(fd), limit_bytes, true))
    }

    /// Test hook: the next write fails as if the disk were full (`ENOSPC`).
    #[cfg(feature = "test-hooks")]
    pub fn fail_next_write_full(&self) {
        self.fail_next_write_full_after(0);
    }

    /// Test hook: the next write puts down `bytes` and then fails as if the
    /// disk were full.
    #[cfg(feature = "test-hooks")]
    pub fn fail_next_write_full_after(&self, bytes: u64) {
        self.full_after
            .store(bytes, std::sync::atomic::Ordering::SeqCst);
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
    /// making the missing ones when `create`. Folders this call made are
    /// taken back when it fails.
    fn walk_dirs(&self, parts: &[&str], create: bool) -> Result<Opened, Fail> {
        let root = self.root()?;
        let mut chain: Vec<OwnedFd> = Vec::new();
        let mut made = 0;
        for part in &parts[..parts.len() - 1] {
            let cur = chain.last().map(|f| f.as_fd()).unwrap_or(root);
            let mut fresh = false;
            let mut r = open_dir_at(cur, part);
            if matches!(r, Err(Errno::NOENT)) && create {
                match rustix::fs::mkdirat(cur, *part, Mode::from_raw_mode(0o700)) {
                    Ok(()) => fresh = true,
                    // Made by someone else meanwhile: open theirs.
                    Err(Errno::EXIST) => {}
                    Err(e) => {
                        self.rmdirs(parts, &chain, chain.len(), made);
                        return Err(Fail::Host(errno(e)));
                    }
                }
                r = open_dir_at(cur, part);
            }
            match r {
                Ok(f) => {
                    if fresh {
                        made += 1;
                    }
                    chain.push(f);
                }
                Err(e) => {
                    // A folder made just now but not opened is ours to take
                    // back too.
                    let upto = chain.len() + usize::from(fresh);
                    self.rmdirs(parts, &chain, upto, made + usize::from(fresh));
                    return Err(match e {
                        Errno::NOENT => Fail::Missing,
                        e => Fail::Host(errno(e)),
                    });
                }
            }
        }
        Ok(Opened { chain, made })
    }

    /// Removes folders `parts[upto - count..upto]`, deepest first, stopping
    /// at the first that is not empty. `chain` holds the folders opened
    /// above them.
    /// Returns how many it removed.
    fn rmdirs(&self, parts: &[&str], chain: &[OwnedFd], upto: usize, count: usize) -> usize {
        let Ok(root) = self.root() else { return 0 };
        let mut removed = 0;
        for i in 0..count.min(upto) {
            let level = upto - 1 - i;
            let parent = if level == 0 {
                root
            } else {
                chain[level - 1].as_fd()
            };
            if rustix::fs::unlinkat(parent, parts[level], AtFlags::REMOVEDIR).is_err() {
                break;
            }
            removed += 1;
        }
        removed
    }

    /// The folders `o` made, taken back (and out of the entry count, which
    /// had them in).
    fn unmake(&self, parts: &[&str], o: &Opened) {
        self.rmdirs(parts, &o.chain, o.chain.len(), o.made);
    }

    /// [`unmake`](Self::unmake) for folders that were counted in.
    fn unmake_counted(&self, parts: &[&str], o: &Opened) {
        let n = self.rmdirs(parts, &o.chain, o.chain.len(), o.made);
        self.cell.entries_delta(-(n as i64));
    }

    /// How many of the folders above the last part of `parts` are not there.
    fn missing_dirs(&self, parts: &[&str]) -> Result<u64, HostError> {
        let root = self.root()?;
        let dirs = &parts[..parts.len() - 1];
        let mut cur: Option<OwnedFd> = None;
        for (i, part) in dirs.iter().enumerate() {
            let parent = cur.as_ref().map(|f| f.as_fd()).unwrap_or(root);
            match open_dir_at(parent, part) {
                Ok(f) => cur = Some(f),
                Err(Errno::NOENT) => return Ok((dirs.len() - i) as u64),
                Err(e) => return Err(errno(e)),
            }
        }
        Ok(0)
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
        if write {
            one_link(&st)?;
        }
        Ok((fd, st))
    }

    /// Bytes of `name` from `offset`, at most `len` (fewer at the end of the
    /// file, none past it).
    pub fn read(&self, name: &str, offset: u64, len: u32) -> Result<Vec<u8>, HostError> {
        let parts = split(name)?;
        let root = self.root()?;
        if len as usize > MAX_FILE_PART_BYTES {
            return Err(HostError::TooLarge);
        }
        let o = self.walk_dirs(&parts, false)?;
        let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(root);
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
        let root = self.root().ok()?;
        let o = self.walk_dirs(&parts, false).ok()?;
        let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(root);
        let st = self.stat_leaf(parent, parts[parts.len() - 1]).ok()??;
        Some(st.st_size.max(0) as u64)
    }

    /// Writes `data` at `offset` in `name`, making the file and its folders.
    /// `offset` past the end of the file is refused. Nothing is written if it
    /// would pass the quota; the room is held until the write is settled, so
    /// a download cannot take it meanwhile.
    pub fn write(&self, name: &str, offset: u64, data: &[u8]) -> Result<(), HostError> {
        let parts = split(name)?;
        let root = self.root()?;
        if data.len() > MAX_FILE_PART_BYTES {
            return Err(HostError::TooLarge);
        }
        let _g = self.lock();
        let leaf = parts[parts.len() - 1];
        // What is there now, without making anything.
        let mut missing = 0u64;
        let before = match self.walk_dirs(&parts, false) {
            Ok(o) => {
                let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(root);
                match self.stat_leaf(parent, leaf)? {
                    Some(st) => {
                        one_link(&st)?;
                        Some(st.st_size.max(0) as u64)
                    }
                    None => None,
                }
            }
            Err(Fail::Missing) => {
                missing = self.missing_dirs(&parts)?;
                None
            }
            Err(Fail::Host(e)) => return Err(e),
        };
        let old = before.unwrap_or(0);
        if (before.is_none() && offset != 0) || offset > old {
            return Err(bad("the write starts past the end of the file"));
        }
        let end = offset.saturating_add(data.len() as u64);
        let grow = end.saturating_sub(old) + if before.is_none() { ENTRY_BYTES } else { 0 };
        // The places this write may take: the file and the folders above it
        // that are not there. Refused before anything is touched.
        let places = missing + u64::from(before.is_none());
        if places > 0 && !self.cell.try_add_entries(places) {
            return Err(too_many());
        }
        if !self.cell.reserve(grow, self.limit) {
            self.cell.entries_delta(-(places as i64));
            return Err(HostError::TooLarge);
        }
        let mut after = before;
        let mut kept_dirs = 0u64;
        let r = self.write_held(&parts, before, offset, data, &mut after, &mut kept_dirs);
        // What the disk says now, whatever happened.
        self.cell.settle(grow, before, after);
        let took = kept_dirs + u64::from(before.is_none() && after.is_some());
        if took != places {
            self.cell.entries_delta(took as i64 - places as i64);
        }
        r
    }

    /// The write itself, with the room held. `after` is left as the file's
    /// size on disk at the end, `kept_dirs` as the folders this call made
    /// and left.
    fn write_held(
        &self,
        parts: &[&str],
        before: Option<u64>,
        offset: u64,
        data: &[u8],
        after: &mut Option<u64>,
        kept_dirs: &mut u64,
    ) -> Result<(), HostError> {
        let root = self.root()?;
        let leaf = parts[parts.len() - 1];
        let o = self.walk_dirs(parts, true)?;
        let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(root);
        let (fd, _) = match self.open_file(parent, leaf, true, true) {
            Ok(x) => x,
            Err(e) => {
                self.unmake(parts, &o);
                return Err(e);
            }
        };
        let res = self.put(&fd, offset, data);
        *after = rustix::fs::fstat(&fd).ok().map(|s| s.st_size.max(0) as u64);
        if res.is_err() && before.is_none() && *after == Some(0) {
            // Made by this call and still empty: take it back.
            let _ = rustix::fs::unlinkat(parent, leaf, AtFlags::empty());
            drop(fd);
            self.unmake(parts, &o);
            *after = None;
        } else {
            *kept_dirs = o.made as u64;
        }
        res
    }

    fn put(&self, fd: &OwnedFd, offset: u64, data: &[u8]) -> Result<(), HostError> {
        #[cfg(feature = "test-hooks")]
        {
            let n = self
                .full_after
                .swap(u64::MAX, std::sync::atomic::Ordering::SeqCst);
            if n != u64::MAX {
                put_bytes(fd, offset, &data[..(n as usize).min(data.len())])?;
                return Err(errno(Errno::NOSPC));
            }
        }
        put_bytes(fd, offset, data)
    }

    /// Cuts or extends (with zeros) `name` to `size`. The file must exist.
    pub fn set_size(&self, name: &str, size: u64) -> Result<(), HostError> {
        let parts = split(name)?;
        let root = self.root()?;
        let _g = self.lock();
        let o = self.walk_dirs(&parts, false)?;
        let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(root);
        let (fd, st) = self.open_file(parent, parts[parts.len() - 1], true, false)?;
        let old = st.st_size.max(0) as u64;
        let grow = size.saturating_sub(old);
        if grow > 0 && !self.cell.reserve(grow, self.limit) {
            return Err(HostError::TooLarge);
        }
        let res = rustix::fs::ftruncate(&fd, size).map_err(errno);
        let after = rustix::fs::fstat(&fd).ok().map(|s| s.st_size.max(0) as u64);
        self.cell.settle(grow, Some(old), after);
        res
    }

    /// Every plain file, with its size, by name (at most [`MAX_LIST`], the
    /// same as the most entries a folder may hold). Links and
    /// other things are not listed and not followed.
    pub fn list(&self) -> Vec<(String, u64)> {
        let Ok(root) = self.root() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut dirs = 0u64;
        let mut budget = MEASURE_MAX_ENTRIES;
        walk(root, "", 0, &mut found, &mut dirs, &mut budget);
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
        let root = self.root()?;
        let _g = self.lock();
        let o = self.walk_dirs(&parts, false)?;
        let parent = o.chain.last().map(|f| f.as_fd()).unwrap_or(root);
        let leaf = parts[parts.len() - 1];
        let Some(st) = self.stat_leaf(parent, leaf)? else {
            return Err(HostError::NotFound);
        };
        rustix::fs::unlinkat(parent, leaf, AtFlags::empty()).map_err(errno)?;
        self.cell.settle(0, Some(st.st_size.max(0) as u64), None);
        let gone = 1 + self.rmdirs(&parts, &o.chain, o.chain.len(), o.chain.len());
        self.cell.entries_delta(-(gone as i64));
        Ok(())
    }

    /// Moves `from` to `to` (making its folders), replacing a plain file
    /// that is there.
    pub fn rename(&self, from: &str, to: &str) -> Result<(), HostError> {
        let fp = split(from)?;
        let tp = split(to)?;
        let root = self.root()?;
        let _g = self.lock();
        let fo = self.walk_dirs(&fp, false)?;
        let fparent = fo.chain.last().map(|f| f.as_fd()).unwrap_or(root);
        let fleaf = fp[fp.len() - 1];
        let Some(src) = self.stat_leaf(fparent, fleaf)? else {
            return Err(HostError::NotFound);
        };
        one_link(&src)?;
        if from == to {
            return Ok(());
        }
        let to_o = self.walk_dirs(&tp, true)?;
        // The folders made for the new name take places; the file itself
        // only moves.
        let made = to_o.made as u64;
        if made > 0 && !self.cell.try_add_entries(made) {
            self.unmake(&tp, &to_o);
            return Err(too_many());
        }
        let tparent = to_o.chain.last().map(|f| f.as_fd()).unwrap_or(root);
        let tleaf = tp[tp.len() - 1];
        let replaced = match self.stat_leaf(tparent, tleaf) {
            Ok(r) => r,
            Err(e) => {
                self.unmake_counted(&tp, &to_o);
                return Err(e);
            }
        };
        if replaced
            .as_ref()
            .is_some_and(|r| r.st_ino == src.st_ino && r.st_dev == src.st_dev)
        {
            // The same file: nothing moves, nothing changes.
            self.unmake_counted(&tp, &to_o);
            return Ok(());
        }
        if let Err(e) = rustix::fs::renameat(fparent, fleaf, tparent, tleaf) {
            self.unmake_counted(&tp, &to_o);
            return Err(errno(e));
        }
        let mut gone = 0usize;
        if let Some(r) = replaced {
            self.cell.settle(0, Some(r.st_size.max(0) as u64), None);
            // The file that was there is gone; the moved one stands in.
            gone += 1;
        }
        gone += self.rmdirs(&fp, &fo.chain, fo.chain.len(), fo.chain.len());
        if gone > 0 {
            self.cell.entries_delta(-(gone as i64));
        }
        Ok(())
    }
}

fn put_bytes(fd: &OwnedFd, offset: u64, data: &[u8]) -> Result<(), HostError> {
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

/// A file with another name (a hard link) is not the plugin's alone:
/// writing it would change a file outside the folder.
fn one_link(st: &Stat) -> Result<(), HostError> {
    if st.st_nlink != 1 {
        return Err(bad("the file has another link"));
    }
    Ok(())
}

/// Removes the `*.part` entries in the top of the folder `dir` that are not
/// folders and not in `running`. A link of that name goes itself, never what
/// it points to. Failures are left: the count still sees what stays.
fn sweep_parts(dir: BorrowedFd<'_>, running: &[String]) {
    let Ok(rd) = Dir::read_from(dir) else { return };
    let mut doomed = Vec::new();
    for e in rd.flatten() {
        let raw = e.file_name().to_bytes();
        if !raw.ends_with(b".part") {
            continue;
        }
        if std::str::from_utf8(raw).is_ok_and(|n| running.iter().any(|r| r == n)) {
            continue;
        }
        let Ok(st) = rustix::fs::statat(dir, e.file_name(), AtFlags::SYMLINK_NOFOLLOW) else {
            continue;
        };
        if FileType::from_raw_mode(st.st_mode) != FileType::Directory {
            doomed.push(e.file_name().to_owned());
        }
    }
    for name in doomed {
        let _ = rustix::fs::unlinkat(dir, name.as_c_str(), AtFlags::empty());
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
    dirs: &mut u64,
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
        let st = match rustix::fs::statat(dir, e.file_name(), AtFlags::SYMLINK_NOFOLLOW) {
            Ok(st) => st,
            // Removed since it was listed: it holds nothing.
            Err(Errno::NOENT) => continue,
            Err(_) => {
                complete = false;
                continue;
            }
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
                    *dirs += 1;
                    if !walk(sub.as_fd(), &full, depth + 1, out, dirs, budget) {
                        complete = false;
                    }
                }
                Err(Errno::NOENT) => {}
                Err(_) => complete = false,
            },
            _ => {}
        }
    }
    complete
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_removed_during_a_walk_does_not_cut_it_short() {
        // A download's `.part` file can go while the folder is counted, and a
        // walk that is cut short counts the folder as full.
        let d = tempfile::tempdir().unwrap();
        for i in 0..2000 {
            std::fs::write(d.path().join(format!("f{i}")), b"").unwrap();
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let churn = {
            let (stop, dir) = (stop.clone(), d.path().to_path_buf());
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    for i in 0..2000 {
                        let p = dir.join(format!("f{i}"));
                        std::fs::remove_file(&p).unwrap();
                        std::fs::write(&p, b"").unwrap();
                    }
                }
            })
        };
        let root = std::fs::File::open(d.path()).unwrap();
        let cut = (0..200)
            .filter(|_| {
                let (mut found, mut dirs, mut budget) = (Vec::new(), 0, MEASURE_MAX_ENTRIES);
                !walk(root.as_fd(), "", 0, &mut found, &mut dirs, &mut budget)
            })
            .count();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        churn.join().unwrap();
        assert_eq!(cut, 0, "of 200 walks");
    }
}
