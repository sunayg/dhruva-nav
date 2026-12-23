// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Files in the plugin's data folder, as `std::io` types.
//!
//! The plugin has no file system of its own: `std::fs` finds no folder. The
//! engine keeps the files and the plugin asks for them by name, in parts of
//! at most 1 MiB (the `storage` interface). [`StorageFile`] hides the parts:
//! it is `Read`, `Write` and `Seek`, so a plugin can use `BufReader`,
//! `read_to_end`, `write_all` and the rest of `std::io`.
//!
//! ```ignore
//! use dhruva_plugin_sdk::storage::StorageFile;
//! use std::io::{Read, Write};
//!
//! let mut f = StorageFile::create("forecast/today.bin")?;
//! f.write_all(&bytes)?;
//! let mut f = StorageFile::open("forecast/today.bin")?;
//! let mut back = Vec::new();
//! f.read_to_end(&mut back)?;
//! ```
//!
//! A busy engine (its file queue is full) answers `busy`. That passes, so a
//! call is tried again a few times, after 10, 20, 40, 80 and 160 ms, and then
//! gives up with `ErrorKind::WouldBlock`. The engine also answers each plugin
//! at most 100 calls a second (`rate-limited`): a call that meets that waits
//! 250 ms and tries again, up to 5 times, which is longer than the second the
//! limit is counted over. So a 100 MB file, read in 1 MiB parts, takes about a
//! second for each 100 parts at least. An engine that is out of room (the
//! quota or the disk) gives `ErrorKind::StorageFull`; a file that is not
//! there gives `ErrorKind::NotFound`.

use crate::dhruva::plugin::storage as raw;
use crate::dhruva::plugin::types::HostError;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::time::Duration;

/// The most bytes the engine moves in one call.
pub const MAX_PART_BYTES: usize = 1 << 20;

/// How many times a `busy` call is tried again, and the first wait.
const BUSY_RETRIES: u32 = 5;
const FIRST_BACKOFF: Duration = Duration::from_millis(10);
/// The same for `rate-limited`: the engine counts calls over one second.
const RATE_RETRIES: u32 = 5;
const RATE_WAIT: Duration = Duration::from_millis(250);

/// The four calls a [`StorageFile`] is made of. [`Folder`] is the real one
/// (the host's `storage` interface); a test can give its own.
pub trait Parts {
    fn read(&self, name: &str, offset: u64, len: u32) -> Result<Vec<u8>, HostError>;
    fn write(&self, name: &str, offset: u64, data: &[u8]) -> Result<(), HostError>;
    fn set_size(&self, name: &str, size: u64) -> Result<(), HostError>;
    fn size(&self, name: &str) -> Result<Option<u64>, HostError>;
}

/// The plugin's data folder, through the host.
#[derive(Debug, Clone, Copy, Default)]
pub struct Folder;

impl Parts for Folder {
    fn read(&self, name: &str, offset: u64, len: u32) -> Result<Vec<u8>, HostError> {
        raw::read(name, offset, len)
    }
    fn write(&self, name: &str, offset: u64, data: &[u8]) -> Result<(), HostError> {
        raw::write(name, offset, data)
    }
    fn set_size(&self, name: &str, size: u64) -> Result<(), HostError> {
        raw::set_size(name, size)
    }
    fn size(&self, name: &str) -> Result<Option<u64>, HostError> {
        raw::size(name)
    }
}

/// Tries `f` again while the engine says `busy` (a few times, with a short
/// wait that doubles) or `rate-limited` (a few times, 250 ms apart). Anything
/// else comes back at once.
fn retry<T>(mut f: impl FnMut() -> Result<T, HostError>) -> Result<T, HostError> {
    let mut wait = FIRST_BACKOFF;
    let mut left = BUSY_RETRIES;
    let mut rate_left = RATE_RETRIES;
    loop {
        match f() {
            Err(HostError::Busy) if left > 0 => {
                left -= 1;
                std::thread::sleep(wait);
                wait *= 2;
            }
            Err(HostError::RateLimited) if rate_left > 0 => {
                rate_left -= 1;
                std::thread::sleep(RATE_WAIT);
            }
            other => return other,
        }
    }
}

/// A host error as an `io::Error`.
pub fn io_error(e: HostError) -> io::Error {
    use io::ErrorKind as K;
    match e {
        HostError::NotAllowed => io::Error::new(K::PermissionDenied, "storage is not allowed"),
        HostError::InvalidInput(m) if m.contains("no such file") => io::Error::new(K::NotFound, m),
        HostError::InvalidInput(m) => io::Error::new(K::InvalidInput, m),
        HostError::RateLimited => io::Error::new(K::WouldBlock, "too many calls a second"),
        HostError::TooLarge => io::Error::new(K::StorageFull, "no room"),
        HostError::Busy => io::Error::new(K::WouldBlock, "the engine is busy with files"),
        HostError::Unavailable(m) if m.starts_with("no room") => io::Error::new(K::StorageFull, m),
        HostError::Unavailable(m) => io::Error::other(m),
        HostError::Failed(m) => io::Error::other(m),
    }
}

/// One file of the data folder. Reads and writes go to the engine in parts of
/// at most 1 MiB; the file is not held open anywhere, so there is nothing to
/// close.
pub struct StorageFile<P: Parts = Folder> {
    parts: P,
    name: String,
    pos: u64,
    /// The size as last seen. A write past it asks again before it extends.
    end: u64,
}

impl StorageFile<Folder> {
    /// A file that is there, positioned at its start.
    pub fn open(name: &str) -> io::Result<Self> {
        Self::open_in(Folder, name)
    }

    /// A new, empty file, or an old one cut to nothing.
    pub fn create(name: &str) -> io::Result<Self> {
        Self::create_in(Folder, name)
    }
}

impl<P: Parts> StorageFile<P> {
    /// [`StorageFile::open`] on a given folder.
    pub fn open_in(parts: P, name: &str) -> io::Result<Self> {
        let size = retry(|| parts.size(name))
            .map_err(io_error)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))?;
        Ok(StorageFile {
            parts,
            name: name.to_string(),
            pos: 0,
            end: size,
        })
    }

    /// [`StorageFile::create`] on a given folder.
    pub fn create_in(parts: P, name: &str) -> io::Result<Self> {
        match retry(|| parts.size(name)).map_err(io_error)? {
            Some(0) => {}
            Some(_) => retry(|| parts.set_size(name, 0)).map_err(io_error)?,
            None => retry(|| parts.write(name, 0, &[])).map_err(io_error)?,
        }
        Ok(StorageFile {
            parts,
            name: name.to_string(),
            pos: 0,
            end: 0,
        })
    }

    /// The name of the file.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The size now, from the engine.
    pub fn len(&self) -> io::Result<u64> {
        Ok(retry(|| self.parts.size(&self.name))
            .map_err(io_error)?
            .unwrap_or(0))
    }

    pub fn is_empty(&self) -> io::Result<bool> {
        Ok(self.len()? == 0)
    }

    /// Cuts the file, or extends it with zeros. The position stays.
    pub fn set_len(&mut self, size: u64) -> io::Result<()> {
        retry(|| self.parts.set_size(&self.name, size)).map_err(io_error)?;
        self.end = size;
        Ok(())
    }
}

impl<P: Parts> Read for StorageFile<P> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let want = buf.len().min(MAX_PART_BYTES) as u32;
        let got = retry(|| self.parts.read(&self.name, self.pos, want)).map_err(io_error)?;
        let n = got.len().min(buf.len());
        buf[..n].copy_from_slice(&got[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl<P: Parts> Write for StorageFile<P> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.pos > self.end {
            // The engine refuses a write past the end: extend first, with
            // zeros, as a file on a disk would.
            self.end = retry(|| self.parts.size(&self.name))
                .map_err(io_error)?
                .unwrap_or(0);
            if self.pos > self.end {
                retry(|| self.parts.set_size(&self.name, self.pos)).map_err(io_error)?;
                self.end = self.pos;
            }
        }
        let n = buf.len().min(MAX_PART_BYTES);
        retry(|| self.parts.write(&self.name, self.pos, &buf[..n])).map_err(io_error)?;
        self.pos += n as u64;
        self.end = self.end.max(self.pos);
        Ok(n)
    }

    /// Nothing is held back: every `write` has reached the engine.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<P: Parts> Seek for StorageFile<P> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let (base, delta) = match to {
            SeekFrom::Start(n) => {
                self.pos = n;
                return Ok(n);
            }
            SeekFrom::Current(d) => (self.pos, d),
            SeekFrom::End(d) => (self.len()?, d),
        };
        match base.checked_add_signed(delta) {
            Some(p) => {
                self.pos = p;
                Ok(p)
            }
            None => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a seek to before the start of the file",
            )),
        }
    }
}

/// The whole of a file, read in parts.
pub fn read_file(name: &str) -> io::Result<Vec<u8>> {
    let mut f = StorageFile::open(name)?;
    let mut out = Vec::new();
    f.read_to_end(&mut out)?;
    Ok(out)
}

/// A file made new (or replaced) with `data`, written in parts.
pub fn write_file(name: &str, data: &[u8]) -> io::Result<()> {
    let mut f = StorageFile::create(name)?;
    f.write_all(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    /// An in-memory folder that, like the engine, takes at most 1 MiB a call
    /// and refuses a write past the end; it can say `busy` a few times.
    #[derive(Default)]
    struct Fake {
        files: RefCell<BTreeMap<String, Vec<u8>>>,
        busy: Cell<u32>,
        limited: Cell<u32>,
        calls: Cell<u32>,
        longest: Cell<usize>,
        short_reads: Cell<bool>,
    }

    impl Fake {
        fn gate(&self) -> Result<(), HostError> {
            self.calls.set(self.calls.get() + 1);
            if self.limited.get() > 0 {
                self.limited.set(self.limited.get() - 1);
                return Err(HostError::RateLimited);
            }
            if self.busy.get() > 0 {
                self.busy.set(self.busy.get() - 1);
                return Err(HostError::Busy);
            }
            Ok(())
        }
    }

    impl Parts for &Fake {
        fn read(&self, name: &str, offset: u64, len: u32) -> Result<Vec<u8>, HostError> {
            self.gate()?;
            assert!(len as usize <= MAX_PART_BYTES, "a read over one part");
            let files = self.files.borrow();
            let f = files
                .get(name)
                .ok_or_else(|| HostError::InvalidInput("no such file".into()))?;
            let from = (offset as usize).min(f.len());
            let mut to = (from + len as usize).min(f.len());
            if self.short_reads.get() {
                to = to.min(from + 7);
            }
            self.longest.set(self.longest.get().max(to - from));
            Ok(f[from..to].to_vec())
        }
        fn write(&self, name: &str, offset: u64, data: &[u8]) -> Result<(), HostError> {
            self.gate()?;
            assert!(data.len() <= MAX_PART_BYTES, "a write over one part");
            self.longest.set(self.longest.get().max(data.len()));
            let mut files = self.files.borrow_mut();
            let f = files.entry(name.to_string()).or_default();
            if offset as usize > f.len() {
                return Err(HostError::InvalidInput("past the end".into()));
            }
            let end = offset as usize + data.len();
            if f.len() < end {
                f.resize(end, 0);
            }
            f[offset as usize..end].copy_from_slice(data);
            Ok(())
        }
        fn set_size(&self, name: &str, size: u64) -> Result<(), HostError> {
            self.gate()?;
            let mut files = self.files.borrow_mut();
            let f = files
                .get_mut(name)
                .ok_or_else(|| HostError::InvalidInput("no such file".into()))?;
            f.resize(size as usize, 0);
            Ok(())
        }
        fn size(&self, name: &str) -> Result<Option<u64>, HostError> {
            self.gate()?;
            Ok(self.files.borrow().get(name).map(|f| f.len() as u64))
        }
    }

    fn pattern(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn a_file_of_several_parts_round_trips() {
        let fake = Fake::default();
        let data = pattern(2 * MAX_PART_BYTES + 12_345);
        let mut f = StorageFile::create_in(&fake, "big.bin").unwrap();
        f.write_all(&data).unwrap();
        assert_eq!(fake.longest.get(), MAX_PART_BYTES, "parts of 1 MiB");
        let mut f = StorageFile::open_in(&fake, "big.bin").unwrap();
        let mut back = Vec::new();
        f.read_to_end(&mut back).unwrap();
        assert_eq!(back.len(), data.len());
        assert!(back == data);
        assert_eq!(f.len().unwrap(), data.len() as u64);
    }

    #[test]
    fn a_short_read_is_not_the_end() {
        let fake = Fake::default();
        let data = pattern(100);
        let mut f = StorageFile::create_in(&fake, "a").unwrap();
        f.write_all(&data).unwrap();
        fake.short_reads.set(true);
        let mut f = StorageFile::open_in(&fake, "a").unwrap();
        let mut one = [0u8; 50];
        assert_eq!(f.read(&mut one).unwrap(), 7, "the engine gave 7");
        // read_to_end and read_exact go on until the end.
        let mut rest = Vec::new();
        f.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, data[7..]);
        let mut f = StorageFile::open_in(&fake, "a").unwrap();
        let mut all = [0u8; 100];
        f.read_exact(&mut all).unwrap();
        assert_eq!(all.to_vec(), data);
    }

    #[test]
    fn seek_start_current_end() {
        let fake = Fake::default();
        let data = pattern(1000);
        let mut f = StorageFile::create_in(&fake, "s").unwrap();
        f.write_all(&data).unwrap();
        assert_eq!(f.seek(SeekFrom::Start(10)).unwrap(), 10);
        let mut b = [0u8; 4];
        f.read_exact(&mut b).unwrap();
        assert_eq!(b, data[10..14]);
        assert_eq!(f.seek(SeekFrom::Current(-4)).unwrap(), 10);
        assert_eq!(f.seek(SeekFrom::End(-10)).unwrap(), 990);
        let mut tail = Vec::new();
        f.read_to_end(&mut tail).unwrap();
        assert_eq!(tail, data[990..]);
        assert!(f.seek(SeekFrom::Current(-5000)).is_err());
        // The position is still where it was before the bad seek.
        assert_eq!(f.stream_position().unwrap(), 1000);
        // Reading past the end gives 0 bytes.
        f.seek(SeekFrom::Start(5000)).unwrap();
        assert_eq!(f.read(&mut b).unwrap(), 0);
    }

    #[test]
    fn writing_in_the_middle_keeps_the_rest() {
        let fake = Fake::default();
        let mut f = StorageFile::create_in(&fake, "m").unwrap();
        f.write_all(&[1u8; 20]).unwrap();
        f.seek(SeekFrom::Start(5)).unwrap();
        f.write_all(&[9u8; 3]).unwrap();
        let mut back = Vec::new();
        f.seek(SeekFrom::Start(0)).unwrap();
        f.read_to_end(&mut back).unwrap();
        assert_eq!(back.len(), 20);
        assert_eq!(&back[5..8], &[9, 9, 9]);
        assert_eq!(back[8], 1);
    }

    #[test]
    fn a_write_past_the_end_fills_the_gap_with_zeros() {
        let fake = Fake::default();
        let mut f = StorageFile::create_in(&fake, "g").unwrap();
        f.write_all(&[7u8; 4]).unwrap();
        f.seek(SeekFrom::Start(10)).unwrap();
        f.write_all(&[8u8; 2]).unwrap();
        let mut back = Vec::new();
        f.seek(SeekFrom::Start(0)).unwrap();
        f.read_to_end(&mut back).unwrap();
        assert_eq!(back, [7, 7, 7, 7, 0, 0, 0, 0, 0, 0, 8, 8]);
    }

    #[test]
    fn create_cuts_an_old_file_and_open_wants_one() {
        let fake = Fake::default();
        write_into(&fake, "x", &[5u8; 30]);
        let f = StorageFile::create_in(&fake, "x").unwrap();
        assert_eq!(f.len().unwrap(), 0);
        let e = StorageFile::open_in(&fake, "nope").err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }

    fn write_into(fake: &Fake, name: &str, data: &[u8]) {
        let mut f = StorageFile::create_in(fake, name).unwrap();
        f.write_all(data).unwrap();
    }

    #[test]
    fn set_len_cuts_and_extends() {
        let fake = Fake::default();
        let mut f = StorageFile::create_in(&fake, "l").unwrap();
        f.write_all(&[3u8; 10]).unwrap();
        f.set_len(4).unwrap();
        assert_eq!(f.len().unwrap(), 4);
        f.set_len(6).unwrap();
        let mut back = Vec::new();
        f.seek(SeekFrom::Start(0)).unwrap();
        f.read_to_end(&mut back).unwrap();
        assert_eq!(back, [3, 3, 3, 3, 0, 0]);
    }

    #[test]
    fn busy_is_tried_again_and_then_given_up() {
        let fake = Fake::default();
        write_into(&fake, "b", &[1u8; 8]);
        fake.busy.set(2);
        let mut f = StorageFile::open_in(&fake, "b").unwrap();
        let mut back = Vec::new();
        f.read_to_end(&mut back).unwrap();
        assert_eq!(back, [1u8; 8]);
        assert_eq!(fake.busy.get(), 0, "both busy answers were used up");

        // Always busy: it stops, and says why, and does not spin.
        fake.busy.set(1000);
        fake.calls.set(0);
        let e = StorageFile::open_in(&fake, "b").err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(fake.calls.get(), BUSY_RETRIES + 1);
    }

    #[test]
    fn rate_limited_waits_out_the_second_and_then_gives_up() {
        let fake = Fake::default();
        write_into(&fake, "r", &[2u8; 8]);
        fake.limited.set(1);
        let t = std::time::Instant::now();
        let mut f = StorageFile::open_in(&fake, "r").unwrap();
        assert!(t.elapsed() >= RATE_WAIT, "it waited before it asked again");
        let mut back = Vec::new();
        f.read_to_end(&mut back).unwrap();
        assert_eq!(back, [2u8; 8]);

        fake.limited.set(1000);
        fake.calls.set(0);
        let e = StorageFile::open_in(&fake, "r").err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(fake.calls.get(), RATE_RETRIES + 1);
    }

    #[test]
    fn errors_have_the_kinds_a_plugin_expects() {
        use io::ErrorKind as K;
        let k = |e| io_error(e).kind();
        assert_eq!(k(HostError::Unavailable("no room".into())), K::StorageFull);
        assert_eq!(k(HostError::TooLarge), K::StorageFull);
        assert_eq!(k(HostError::NotAllowed), K::PermissionDenied);
        assert_eq!(
            k(HostError::InvalidInput("bad name".into())),
            K::InvalidInput
        );
        assert_eq!(
            k(HostError::InvalidInput("no such file".into())),
            K::NotFound
        );
        assert_eq!(k(HostError::Busy), K::WouldBlock);
    }
}
