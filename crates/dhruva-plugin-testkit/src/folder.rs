// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The kit's stand-in for the engine's data folder and picked files.
//!
//! A real folder on disk (the author's, or a temp one the kit makes and
//! removes) with the engine's rules (spec §10.3): the same names, the same
//! parts of at most 1 MiB, the same quota (bytes plus 4 KiB a file, refused
//! before anything is written, "no room") and the same cap on entries (10,000
//! files and folders together, "no room" too). A download that passes the
//! quota or the cap is `TooLarge`, as in the engine. The engine's own code is GPL and
//! the kit is not, so the rules are written out again here; the tests in
//! `tests/storage.rs` hold the two together by name and by number.
//!
//! Picked files are held in memory: the author gives a name and bytes.

use dhruva_plugin_protocol::{HostError, MAX_FILE_PART_BYTES, Reply, StorageOp, StoredFile};
use std::collections::BTreeMap;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Most picked files a plugin has open at once.
pub const MAX_PICKED_OPEN: usize = 4;
const MAX_NAME_BYTES: usize = 255;
const MAX_NAME_PARTS: usize = 8;
/// What each file costs besides its bytes.
const ENTRY_BYTES: u64 = 4096;
/// Most files and folders together in the data folder (the engine's
/// `MAX_ENTRIES`); `list` therefore never cuts.
const MAX_ENTRIES: usize = 10_000;
const MAX_LIST: usize = MAX_ENTRIES;
/// Longest name in a download's `to-file` (the engine's `safe_file_name`).
const MAX_DOWNLOAD_NAME_BYTES: usize = 128;

/// The engine's rule for a name (§10.3): 1–255 bytes, parts joined by `/`, at
/// most 8 parts; each part is `[A-Za-z0-9._-]+`, does not start with a dot and
/// does not end in `.part`.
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

fn bad(m: &str) -> HostError {
    HostError::InvalidInput(m.into())
}

fn no_room() -> HostError {
    HostError::Unavailable("no room".into())
}

fn io(e: std::io::Error) -> HostError {
    HostError::Failed(format!("cannot use the file: {e}"))
}

/// The engine's rule for the name of a download (`to-file`): one plain file
/// name, at most 128 bytes, no `/` or `\`, and the storage rule above.
pub fn safe_file_name(n: &str) -> Result<(), &'static str> {
    if n.len() > MAX_DOWNLOAD_NAME_BYTES {
        return Err("the file name is too long");
    }
    if n.contains('/') || n.contains('\\') {
        return Err("the file name has a folder in it");
    }
    check_name(n)
}

/// Which folder, and whether the kit made it.
pub struct KitFolder {
    root: PathBuf,
    limit_bytes: u64,
    made_by_kit: bool,
}

static NEXT: AtomicU64 = AtomicU64::new(0);

impl KitFolder {
    /// A folder the author gave (made if it is not there).
    pub fn at(root: &Path, limit_bytes: u64) -> Result<KitFolder, String> {
        std::fs::create_dir_all(root)
            .map_err(|e| format!("cannot make the data folder {}: {e}", root.display()))?;
        Ok(KitFolder {
            root: root.to_path_buf(),
            limit_bytes,
            made_by_kit: false,
        })
    }

    /// A new folder in the system's temp folder, removed when the kit ends.
    pub fn temp(limit_bytes: u64) -> Result<KitFolder, String> {
        let root = std::env::temp_dir().join(format!(
            "dhruva-kit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let mut f = KitFolder::at(&root, limit_bytes)?;
        f.made_by_kit = true;
        Ok(f)
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Files and folders in the folder now, what the entry cap counts.
    pub fn entries(&self) -> usize {
        count_entries(&self.root)
    }

    /// How many folders above `p` (up to the root) are not there yet.
    fn missing_dirs(&self, p: &Path) -> usize {
        let mut n = 0;
        let mut dir = p.parent();
        while let Some(d) = dir {
            if d == self.root || d.symlink_metadata().is_ok() {
                break;
            }
            n += 1;
            dir = d.parent();
        }
        n
    }

    /// Would `places` more files and folders pass the cap?
    fn past_cap(&self, places: usize) -> bool {
        places > 0 && self.entries() + places > MAX_ENTRIES
    }

    /// Bytes plus 4 KiB a file, what the quota counts now.
    pub fn used_bytes(&self) -> u64 {
        let mut total = 0;
        walk(&self.root, "", &mut |_, size| total += size + ENTRY_BYTES);
        total
    }

    fn path_of(&self, name: &str) -> Result<PathBuf, HostError> {
        check_name(name).map_err(bad)?;
        Ok(self.root.join(name))
    }

    /// One storage call. A quota of 0 refuses everything.
    pub fn serve(&self, op: StorageOp) -> Result<Reply, HostError> {
        if self.limit_bytes == 0 {
            return Err(HostError::NotAllowed);
        }
        match op {
            StorageOp::Read { name, offset, len } => self
                .read(&name, offset, len.min(MAX_FILE_PART_BYTES as u32))
                .map(Reply::Bytes),
            StorageOp::Write { name, offset, data } => {
                self.write(&name, offset, &data).map(|()| Reply::Done)
            }
            StorageOp::SetSize { name, size_bytes } => {
                self.set_size(&name, size_bytes).map(|()| Reply::Done)
            }
            StorageOp::Size { name } => {
                let p = self.path_of(&name)?;
                Ok(Reply::Size(plain_len(&p)))
            }
            StorageOp::List => {
                let mut found = Vec::new();
                walk(&self.root, "", &mut |name, size| {
                    if check_name(name).is_ok() {
                        found.push(StoredFile {
                            name: name.to_string(),
                            size_bytes: size,
                        });
                    }
                });
                found.sort_by(|a, b| a.name.cmp(&b.name));
                found.truncate(MAX_LIST);
                Ok(Reply::Stored(found))
            }
            StorageOp::Remove { name } => self.remove(&name).map(|()| Reply::Done),
            StorageOp::Rename { from, to } => self.rename(&from, &to).map(|()| Reply::Done),
        }
    }

    fn read(&self, name: &str, offset: u64, len: u32) -> Result<Vec<u8>, HostError> {
        let p = self.path_of(name)?;
        let size = plain_len(&p).ok_or_else(|| bad("no such file"))?;
        if offset >= size {
            return Ok(Vec::new());
        }
        let want = u64::from(len).min(size - offset) as usize;
        let f = std::fs::File::open(&p).map_err(io)?;
        let mut buf = vec![0u8; want];
        let mut got = 0;
        while got < want {
            match f.read_at(&mut buf[got..], offset + got as u64) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io(e)),
            }
        }
        buf.truncate(got);
        Ok(buf)
    }

    fn write(&self, name: &str, offset: u64, data: &[u8]) -> Result<(), HostError> {
        let p = self.path_of(name)?;
        if data.len() > MAX_FILE_PART_BYTES {
            return Err(HostError::TooLarge);
        }
        let before = plain_len(&p);
        if p.exists() && before.is_none() {
            return Err(bad("not a plain file or folder"));
        }
        let old = before.unwrap_or(0);
        if offset > old {
            return Err(bad("the write starts past the end of the file"));
        }
        let end = offset + data.len() as u64;
        let grow = end.saturating_sub(old) + if before.is_none() { ENTRY_BYTES } else { 0 };
        if self.used_bytes() + grow > self.limit_bytes {
            return Err(no_room());
        }
        if self.past_cap(self.missing_dirs(&p) + usize::from(before.is_none())) {
            return Err(no_room());
        }
        self.put(&p, offset, data)
    }

    fn put(&self, p: &Path, offset: u64, data: &[u8]) -> Result<(), HostError> {
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir).map_err(|e| self.full_or(e))?;
        }
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(p)
            .map_err(|e| self.full_or(e))?;
        f.write_all_at(data, offset).map_err(|e| self.full_or(e))
    }

    fn full_or(&self, e: std::io::Error) -> HostError {
        if e.kind() == std::io::ErrorKind::StorageFull {
            no_room()
        } else {
            io(e)
        }
    }

    fn set_size(&self, name: &str, size: u64) -> Result<(), HostError> {
        let p = self.path_of(name)?;
        let old = plain_len(&p).ok_or_else(|| bad("no such file"))?;
        if size > old && self.used_bytes() + (size - old) > self.limit_bytes {
            return Err(no_room());
        }
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(&p)
            .map_err(io)?;
        f.set_len(size).map_err(|e| self.full_or(e))
    }

    fn remove(&self, name: &str) -> Result<(), HostError> {
        let p = self.path_of(name)?;
        plain_len(&p).ok_or_else(|| bad("no such file"))?;
        std::fs::remove_file(&p).map_err(io)?;
        self.prune(&p);
        Ok(())
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), HostError> {
        let (a, b) = (self.path_of(from)?, self.path_of(to)?);
        plain_len(&a).ok_or_else(|| bad("no such file"))?;
        if from == to {
            return Ok(());
        }
        if b.exists() && plain_len(&b).is_none() {
            return Err(bad("not a plain file or folder"));
        }
        if self.past_cap(self.missing_dirs(&b)) {
            return Err(no_room());
        }
        if let Some(dir) = b.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        std::fs::rename(&a, &b).map_err(io)?;
        self.prune(&a);
        Ok(())
    }

    /// Removes the folders above a gone file that are left empty.
    fn prune(&self, gone: &Path) {
        let mut dir = gone.parent();
        while let Some(d) = dir {
            if d == self.root || std::fs::remove_dir(d).is_err() {
                break;
            }
            dir = d.parent();
        }
    }

    /// What the engine checks before it fetches into a file: the folder has
    /// room at all, and the name is one plain name.
    pub fn precheck_download(&self, name: &str) -> Result<(), HostError> {
        safe_file_name(name).map_err(bad)?;
        if self.limit_bytes == 0 {
            return Err(HostError::NotAllowed);
        }
        Ok(())
    }

    /// A finished download: the whole body, under the same rules, with the
    /// name rule of `to-file` ([`safe_file_name`]). Over the quota or the cap
    /// on entries it is `TooLarge`, as in the engine (storage says "no
    /// room"; a download says too large). One difference from the
    /// engine: the engine writes a download beside the old file and swaps, so
    /// it needs room for the whole new body while the old file is still there;
    /// the kit counts only what the file grows by, so a replacing download
    /// that the engine would refuse for room can pass here.
    pub fn write_whole(&self, name: &str, body: &[u8]) -> Result<(), HostError> {
        if self.limit_bytes == 0 {
            return Err(HostError::NotAllowed);
        }
        safe_file_name(name).map_err(bad)?;
        let p = self.path_of(name)?;
        let old = plain_len(&p);
        let grow = (body.len() as u64).saturating_sub(old.unwrap_or(0))
            + if old.is_none() { ENTRY_BYTES } else { 0 };
        if self.used_bytes() + grow > self.limit_bytes || self.past_cap(usize::from(old.is_none()))
        {
            return Err(HostError::TooLarge);
        }
        self.put(&p, 0, body)?;
        // A shorter body replaces a longer old file.
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(&p)
            .map_err(io)?;
        f.set_len(body.len() as u64).map_err(io)
    }
}

impl Drop for KitFolder {
    fn drop(&mut self) {
        if self.made_by_kit {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

/// The size of a plain file (not a link, not a folder).
fn plain_len(p: &Path) -> Option<u64> {
    let m = std::fs::symlink_metadata(p).ok()?;
    m.is_file().then_some(m.len())
}

/// Files and folders under `dir` (links and other things are not counted).
fn count_entries(dir: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let Ok(m) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        if m.is_file() {
            n += 1;
        } else if m.is_dir() {
            n += 1 + count_entries(&e.path());
        }
    }
    n
}

/// Calls `f(name, size)` for every plain file under `dir`.
fn walk(dir: &Path, prefix: &str, f: &mut dyn FnMut(&str, u64)) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let Ok(m) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        let leaf = e.file_name().to_string_lossy().into_owned();
        let name = if prefix.is_empty() {
            leaf
        } else {
            format!("{prefix}/{leaf}")
        };
        if m.is_file() {
            f(&name, m.len());
        } else if m.is_dir() {
            walk(&e.path(), &name, f);
        }
    }
}

/// Picked files, held in memory: the author queues them, the plugin's
/// `pick-file` takes the next one, up to four are open at once.
#[derive(Default)]
pub struct PickedFiles {
    queue: std::collections::VecDeque<(String, std::sync::Arc<Vec<u8>>)>,
    open: BTreeMap<u64, (String, std::sync::Arc<Vec<u8>>)>,
    next: u64,
}

impl PickedFiles {
    pub fn queue(&mut self, name: &str, bytes: Vec<u8>) {
        self.queue
            .push_back((name.to_string(), std::sync::Arc::new(bytes)));
    }

    /// The next file, or `Cancelled` when the queue is empty.
    pub fn pick(&mut self) -> Result<Reply, HostError> {
        if self.open.len() >= MAX_PICKED_OPEN {
            return Err(HostError::Unavailable(format!(
                "too many picked files are open (at most {MAX_PICKED_OPEN}): drop one first"
            )));
        }
        let Some((name, bytes)) = self.queue.pop_front() else {
            return Ok(Reply::Cancelled);
        };
        self.next += 1;
        let size_bytes = bytes.len() as u64;
        self.open.insert(self.next, (name.clone(), bytes));
        Ok(Reply::Picked {
            pick: self.next,
            name,
            size_bytes,
        })
    }

    pub fn read(&self, pick: u64, offset: u64, len: u32) -> Result<Reply, HostError> {
        let (_, bytes) = self
            .open
            .get(&pick)
            .ok_or_else(|| bad("this picked file is not open"))?;
        let from = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let to = from
            .saturating_add(len.min(MAX_FILE_PART_BYTES as u32) as usize)
            .min(bytes.len());
        Ok(Reply::Bytes(bytes[from..to].to_vec()))
    }

    pub fn close(&mut self, pick: u64) {
        self.open.remove(&pick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_engines_rule() {
        for ok in ["a", "a.b", "a_b-c", "d/e/f.txt", "A1.tar.gz", "x.partial"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        let long = "a".repeat(256);
        for bad in [
            "", "/", "/a", "a/", "a//b", "..", ".", ".a", "a/.b", "a/../b", "a\\b", "a b", "é",
            "x.part", "d/x.part", "a\0",
        ] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        assert!(check_name(&long).is_err());
        assert!(check_name(&["a"; 8].join("/")).is_ok());
        assert!(check_name(&["a"; 9].join("/")).is_err());
    }

    #[test]
    fn a_download_name_is_one_plain_name_of_128_bytes_at_most() {
        let f = KitFolder::temp(1 << 20).unwrap();
        assert!(f.write_whole("gfs.grb2", b"x").is_ok());
        assert!(f.write_whole(&"a".repeat(128), b"x").is_ok());
        for bad in [
            "forecasts/gfs.grb2",
            "a\\b",
            &"a".repeat(200),
            "../x",
            "",
            "d.part",
        ] {
            assert!(f.write_whole(bad, b"x").is_err(), "{bad:?}");
        }
        assert!(!f.path().join("forecasts").exists());
    }

    fn fill(dir: &Path, n: usize) {
        for i in 0..n {
            std::fs::File::create(dir.join(format!("f{i}"))).unwrap();
        }
    }

    #[test]
    fn the_cap_on_entries_is_the_engines_and_refuses_the_same_way() {
        let f = KitFolder::temp(1 << 30).unwrap();
        fill(f.path(), MAX_ENTRIES);
        assert_eq!(f.entries(), 10_000);
        let no_room_err = |r: Result<(), HostError>| matches!(r, Err(HostError::Unavailable(ref m)) if m == "no room");
        // A new file, a new file in a new folder, a move into a new folder.
        assert!(no_room_err(f.write("new", 0, b"x")));
        assert!(no_room_err(f.write("dir/new", 0, b"x")));
        assert!(no_room_err(f.rename("f0", "dir/f0")));
        assert!(!f.path().join("new").exists() && !f.path().join("dir").exists());
        // What makes no entry is fine.
        f.write("f1", 0, b"abc").unwrap();
        f.rename("f2", "f3").unwrap();
        // One place is free: a file takes it, a file with a folder does not.
        assert!(no_room_err(f.write("dir/new", 0, b"x")));
        f.write("new", 0, b"x").unwrap();
        assert!(no_room_err(f.write("other", 0, b"x")));
        f.remove("new").unwrap();
        f.write("other", 0, b"x").unwrap();
        // `list` has them all.
        let Ok(Reply::Stored(all)) = f.serve(StorageOp::List) else {
            panic!("a list")
        };
        assert_eq!(all.len(), 10_000);
    }

    #[test]
    fn a_download_over_the_room_is_too_large_as_in_the_engine() {
        // The quota: a body that does not fit.
        let f = KitFolder::temp(4096 + 100).unwrap();
        assert_eq!(
            f.write_whole("a.bin", &[0u8; 101]),
            Err(HostError::TooLarge)
        );
        assert!(!f.path().join("a.bin").exists());
        f.write_whole("a.bin", &[0u8; 100]).unwrap();
        // Storage, for the same shortage, says "no room".
        assert_eq!(f.write("b", 0, b"x"), Err(no_room()));
        // The cap on entries: a new name is too large; a replacing one is not.
        let f = KitFolder::temp(1 << 30).unwrap();
        fill(f.path(), MAX_ENTRIES);
        assert_eq!(f.write_whole("new.bin", b"x"), Err(HostError::TooLarge));
        assert!(!f.path().join("new.bin").exists());
        f.write_whole("f5", b"xyz").unwrap();
        assert_eq!(std::fs::read(f.path().join("f5")).unwrap(), b"xyz");
    }

    #[test]
    fn picked_files_are_read_in_parts_and_four_at_most() {
        let mut p = PickedFiles::default();
        for k in 0..5 {
            p.queue(&format!("f{k}"), vec![k as u8; 3 << 19]);
        }
        let mut ids = Vec::new();
        for _ in 0..4 {
            let Ok(Reply::Picked { pick, .. }) = p.pick() else {
                panic!("a pick")
            };
            ids.push(pick);
        }
        assert!(p.pick().is_err());
        let Ok(Reply::Bytes(b)) = p.read(ids[0], 0, u32::MAX) else {
            panic!("bytes")
        };
        assert_eq!(b.len(), MAX_FILE_PART_BYTES);
        let Ok(Reply::Bytes(b)) = p.read(ids[0], MAX_FILE_PART_BYTES as u64, 100) else {
            panic!("bytes")
        };
        assert_eq!(b.len(), 100);
        p.close(ids[0]);
        assert!(p.read(ids[0], 0, 1).is_err());
        assert!(matches!(p.pick(), Ok(Reply::Picked { .. })));
        // The queue is used up, and a full table is told first.
        assert!(p.pick().is_err());
        p.close(ids[1]);
        assert!(matches!(p.pick(), Ok(Reply::Cancelled)));
    }
}
