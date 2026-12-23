// SPDX-License-Identifier: GPL-3.0-or-later
//! Look inside a 7z or zip archive before (or without) unpacking it:
//! read only the header, and check every limit. Nothing here decompresses
//! file data.

use crate::sources::{ArchiveKind, Source};
use dhruva_core::names::{part_ok, rel_ok};
use sevenz_rust2::{Archive, ArchiveReader, EncoderMethod, Error as SevenError, Password};
use std::collections::{HashMap, HashSet};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const MIB: u64 = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Limits {
    pub max_entries: u64,
    pub max_ratio: u32,
    pub max_dict_bytes: u64,
}

impl Limits {
    /// 100,000 entries, the source's ratio, 64 MiB dictionary.
    pub fn for_source(s: &Source) -> Limits {
        Limits {
            max_entries: 100_000,
            max_ratio: s.max_ratio,
            max_dict_bytes: 64 * MIB,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspection {
    /// Every entry in the header, folders included.
    pub entries: u64,
    /// Files that will be written (they match `keep`).
    pub kept_entries: u64,
    /// Declared unpacked bytes of all entries.
    pub unpacked_bytes: u64,
    /// Declared unpacked bytes of the kept files.
    pub kept_bytes: u64,
    /// The one folder that holds everything, dropped from every name.
    pub top_folder: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("The archive has too many files ({0}).")]
    TooManyEntries(u64),
    #[error("The archive would unpack to {unpacked_bytes} bytes, far more than its size.")]
    TooBig { unpacked_bytes: u64 },
    #[error("The archive has an unsafe file name: {0}")]
    BadName(String),
    #[error("The archive has a link or special file, which is not allowed: {0}")]
    Link(String),
    #[error("The archive needs {0} bytes of memory to unpack, which is too much.")]
    DictTooBig(u64),
    #[error("The archive is damaged: {0}")]
    Damaged(String),
    #[error("The archive is cut short.")]
    Truncated,
    #[error("The archive uses something Dhruva cannot unpack: {0}")]
    Codec(String),
    #[error("Could not read the archive: {0}")]
    Io(#[from] std::io::Error),
    #[error("Unpacking was stopped.")]
    Stopped,
    #[error("There is not enough room: {need_bytes} more bytes are needed.")]
    NoRoom { need_bytes: u64 },
}

/// One header entry, whatever the archive kind.
struct Entry {
    name: String,
    size: u64,
    is_dir: bool,
    /// Unix file type bits, when the archive stores them.
    mode: Option<u32>,
    /// Set by a Windows reparse point.
    reparse: bool,
}

/// What a header says: its entries, and the unpacked total its block
/// table declares (7z only; 0 for zip).
struct Header {
    entries: Vec<Entry>,
    blocks_unpacked_bytes: u64,
}

/// Read the header of an archive and check names, links, counts and sizes.
/// `keep` patterns decide `kept_*`; an empty list keeps nothing.
pub fn inspect<R: Read + Seek>(
    kind: ArchiveKind,
    r: R,
    archive_bytes: u64,
    keep: &[String],
    limits: &Limits,
) -> Result<Inspection, ArchiveError> {
    let header = read_header(kind, r, limits)?;
    check_ref(&header, archive_bytes, keep, limits)
}

fn read_header<R: Read + Seek>(
    kind: ArchiveKind,
    r: R,
    limits: &Limits,
) -> Result<Header, ArchiveError> {
    match kind {
        ArchiveKind::SevenZ => read_7z(r, limits),
        ArchiveKind::Zip => read_zip(r, limits),
        ArchiveKind::None => Err(ArchiveError::Damaged("not an archive".to_string())),
    }
}

/// Run a reader call; a panic inside it becomes `Damaged`.
fn guarded<T>(what: &str, f: impl FnOnce() -> Result<T, ArchiveError>) -> Result<T, ArchiveError> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err(ArchiveError::Damaged(format!("{what} header is not valid"))),
    }
}

fn from_io(e: std::io::Error) -> ArchiveError {
    if e.kind() == ErrorKind::UnexpectedEof {
        ArchiveError::Truncated
    } else {
        ArchiveError::Io(e)
    }
}

fn from_7z(e: SevenError) -> ArchiveError {
    match e {
        SevenError::Io(e, _) | SevenError::FileOpen(e, _) => from_io(e),
        SevenError::MaxMemLimited { actaul_kb, .. } => {
            ArchiveError::DictTooBig((actaul_kb as u64).saturating_mul(1024))
        }
        SevenError::EntryLimitExceeded { actual, .. } => {
            ArchiveError::TooManyEntries(actual as u64)
        }
        SevenError::PasswordRequired | SevenError::MaybeBadPassword(_) => {
            ArchiveError::Codec("password protected".to_string())
        }
        SevenError::UnsupportedCompressionMethod(m) => ArchiveError::Codec(m),
        SevenError::Unsupported(m) => ArchiveError::Codec(m.to_string()),
        other => ArchiveError::Damaged(other.to_string()),
    }
}

fn from_zip(e: zip::result::ZipError) -> ArchiveError {
    use zip::result::ZipError as Z;
    match e {
        Z::Io(e) => from_io(e),
        Z::UnsupportedArchive(m) => ArchiveError::Codec(m.to_string()),
        other => ArchiveError::Damaged(other.to_string()),
    }
}

/// Dictionary size in bytes that an LZMA or LZMA2 coder asks for.
fn dict_bytes(method_id: &[u8], props: &[u8]) -> Result<Option<u64>, ArchiveError> {
    match method_id {
        // LZMA2: one byte.
        [0x21] => {
            let p = *props
                .first()
                .ok_or_else(|| ArchiveError::Damaged("missing LZMA2 properties".to_string()))?;
            match p {
                0..=39 => Ok(Some((2 | (p as u64 & 1)) << (p / 2 + 11))),
                40 => Ok(Some(0xFFFF_FFFF)),
                _ => Err(ArchiveError::Damaged("bad LZMA2 properties".to_string())),
            }
        }
        // LZMA: lc/lp/pb byte, then the dictionary size, little endian.
        [0x03, 0x01, 0x01] => {
            if props.len() < 5 {
                return Err(ArchiveError::Damaged("bad LZMA properties".to_string()));
            }
            let d = u32::from_le_bytes([props[1], props[2], props[3], props[4]]);
            Ok(Some(d as u64))
        }
        _ => Ok(None),
    }
}

/// 7z methods that Dhruva unpacks: copy, LZMA, LZMA2, delta and the BCJ
/// branch filters (not BCJ2, which needs four streams).
const ALLOWED_7Z: &[&[u8]] = &[
    EncoderMethod::ID_COPY,
    EncoderMethod::ID_LZMA,
    EncoderMethod::ID_LZMA2,
    EncoderMethod::ID_DELTA,
    EncoderMethod::ID_BCJ_X86,
    EncoderMethod::ID_BCJ_ARM,
    EncoderMethod::ID_BCJ_ARM64,
    EncoderMethod::ID_BCJ_ARM_THUMB,
    EncoderMethod::ID_BCJ_PPC,
    EncoderMethod::ID_BCJ_SPARC,
    EncoderMethod::ID_BCJ_IA64,
    EncoderMethod::ID_BCJ_RISCV,
];

/// Refuse a 7z method that is not in the list, naming it.
fn check_7z_method(id: &[u8]) -> Result<(), ArchiveError> {
    if ALLOWED_7Z.contains(&id) {
        return Ok(());
    }
    let hex: String = id.iter().map(|b| format!("{b:02X}")).collect();
    Err(ArchiveError::Codec(match EncoderMethod::by_id(id) {
        Some(m) => format!("{} (method {hex})", m.name()),
        None => format!("method {hex}"),
    }))
}

fn read_7z<R: Read + Seek>(mut r: R, limits: &Limits) -> Result<Header, ArchiveError> {
    guarded("7z", || {
        let kib = usize::try_from(limits.max_dict_bytes / 1024).unwrap_or(usize::MAX);
        let a =
            Archive::read_with_memory_limit(&mut r, &Password::empty(), kib).map_err(from_7z)?;
        if a.files.len() as u64 > limits.max_entries {
            return Err(ArchiveError::TooManyEntries(a.files.len() as u64));
        }
        let mut blocks_total: u64 = 0;
        for block in &a.blocks {
            blocks_total = blocks_total.saturating_add(block.get_unpack_size());
            for c in &block.coders {
                if c.encoder_method_id() == EncoderMethod::ID_AES256_SHA256 {
                    return Err(ArchiveError::Codec("password protected".to_string()));
                }
                check_7z_method(c.encoder_method_id())?;
                if let Some(d) = dict_bytes(c.encoder_method_id(), c.properties())?
                    && d > limits.max_dict_bytes
                {
                    return Err(ArchiveError::DictTooBig(d));
                }
            }
        }
        let mut out = Vec::with_capacity(a.files.len());
        for (i, f) in a.files.iter().enumerate() {
            if f.is_anti_item {
                continue;
            }
            if a.is_file_encrypted(i) {
                return Err(ArchiveError::Codec("password protected".to_string()));
            }
            let attrs = f.windows_attributes;
            let has_attrs = f.has_windows_attributes;
            out.push(Entry {
                name: f.name.clone(),
                size: if f.is_directory { 0 } else { f.size },
                is_dir: f.is_directory,
                // 0x8000: the high 16 bits are a unix mode.
                mode: (has_attrs && attrs & 0x8000 != 0).then_some(attrs >> 16),
                // 0x400: reparse point (a Windows link).
                reparse: has_attrs && attrs & 0x400 != 0,
            });
        }
        Ok(Header {
            entries: out,
            blocks_unpacked_bytes: blocks_total,
        })
    })
}

fn u16_at(b: &[u8], at: usize) -> u64 {
    u16::from_le_bytes([b[at], b[at + 1]]) as u64
}
fn u32_at(b: &[u8], at: usize) -> u64 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as u64
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// Read the end-of-central-directory record (and the zip64 one if there
/// is one) and refuse a hostile count or directory size *before* the zip
/// crate walks the directory. A directory larger than `max_dict_bytes`
/// is reported as `Damaged`.
fn zip_precheck<R: Read + Seek>(r: &mut R, limits: &Limits) -> Result<(), ArchiveError> {
    const EOCD: usize = 22;
    let len = r.seek(SeekFrom::End(0)).map_err(from_io)?;
    let tail_len = len.min(EOCD as u64 + 65_535);
    let tail_at = len - tail_len;
    let mut tail = vec![0u8; tail_len as usize];
    r.seek(SeekFrom::Start(tail_at)).map_err(from_io)?;
    r.read_exact(&mut tail).map_err(from_io)?;
    let not_zip = || ArchiveError::Damaged("zip end record not found".to_string());
    let pos = (0..=tail.len().checked_sub(EOCD).ok_or_else(not_zip)?)
        .rev()
        .find(|&i| {
            tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]
                && i + EOCD + u16_at(&tail, i + 20) as usize <= tail.len()
        })
        .ok_or_else(not_zip)?;
    let mut count = u16_at(&tail, pos + 10);
    let mut dir_bytes = u32_at(&tail, pos + 12);
    if (count == 0xFFFF || dir_bytes == 0xFFFF_FFFF) && pos >= 20 {
        let loc = pos - 20;
        if tail[loc..loc + 4] == [0x50, 0x4b, 0x06, 0x07] {
            let at = u64_at(&tail, loc + 8);
            let mut rec = [0u8; 56];
            r.seek(SeekFrom::Start(at)).map_err(from_io)?;
            r.read_exact(&mut rec).map_err(from_io)?;
            if rec[..4] != [0x50, 0x4b, 0x06, 0x06] {
                return Err(ArchiveError::Damaged("bad zip64 end record".to_string()));
            }
            count = u64_at(&rec, 32);
            dir_bytes = u64_at(&rec, 40);
        }
    }
    if count > limits.max_entries {
        return Err(ArchiveError::TooManyEntries(count));
    }
    if dir_bytes > limits.max_dict_bytes || dir_bytes > len {
        return Err(ArchiveError::Damaged(
            "the zip file list is too large".to_string(),
        ));
    }
    Ok(())
}

fn read_zip<R: Read + Seek>(mut r: R, limits: &Limits) -> Result<Header, ArchiveError> {
    guarded("zip", || {
        zip_precheck(&mut r, limits)?;
        // The directory is where the end record says: no scan for another.
        let config = zip::read::Config {
            archive_offset: zip::read::ArchiveOffset::Known(0),
        };
        let a = zip::ZipArchive::with_config(config, r).map_err(from_zip)?;
        if a.len() as u64 > limits.max_entries {
            return Err(ArchiveError::TooManyEntries(a.len() as u64));
        }
        // The central directory only: no local header is read.
        let meta = a.metadata();
        let mut out = Vec::with_capacity(meta.len());
        for i in 0..meta.len() {
            let f = meta.entry(i).map_err(from_zip)?;
            if f.encrypted() {
                return Err(ArchiveError::Codec("password protected".to_string()));
            }
            if !matches!(
                f.compression(),
                zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated
            ) {
                return Err(ArchiveError::Codec(format!(
                    "zip method {:?}",
                    f.compression()
                )));
            }
            let name = f.name().map_err(from_zip)?.into_owned();
            out.push(Entry {
                is_dir: f.is_dir(),
                size: if f.is_dir() { 0 } else { f.size() },
                mode: f.unix_mode(),
                reparse: false,
                name,
            });
        }
        Ok(Header {
            entries: out,
            blocks_unpacked_bytes: 0,
        })
    })
}

/// File type bits of a unix mode that are neither a plain file nor a
/// folder (or none at all).
fn special(mode: u32) -> bool {
    !matches!(mode & 0o170000, 0 | 0o100000 | 0o040000)
}

#[cfg(test)]
fn check(
    header: Header,
    archive_bytes: u64,
    keep: &[String],
    limits: &Limits,
) -> Result<Inspection, ArchiveError> {
    check_ref(&header, archive_bytes, keep, limits)
}

fn check_ref(
    header: &Header,
    archive_bytes: u64,
    keep: &[String],
    limits: &Limits,
) -> Result<Inspection, ArchiveError> {
    let blocks_total = header.blocks_unpacked_bytes;
    let mut i = check_entries(&header.entries, archive_bytes, keep, limits, blocks_total)?;
    i.unpacked_bytes = i.unpacked_bytes.max(blocks_total);
    Ok(i)
}

fn check_entries(
    entries: &[Entry],
    archive_bytes: u64,
    keep: &[String],
    limits: &Limits,
    blocks_total: u64,
) -> Result<Inspection, ArchiveError> {
    let count = entries.len() as u64;
    if count > limits.max_entries {
        return Err(ArchiveError::TooManyEntries(count));
    }
    let mut total: u64 = 0;
    let mut overflow = false;
    for e in entries {
        if e.reparse || e.mode.is_some_and(special) {
            return Err(ArchiveError::Link(e.name.clone()));
        }
        // A folder may be written with a trailing "/".
        let n = e.name.strip_suffix('/').unwrap_or(&e.name);
        if n.contains('\\') || !rel_ok(n) {
            return Err(ArchiveError::BadName(e.name.clone()));
        }
        match total.checked_add(e.size) {
            Some(t) => total = t,
            None => overflow = true,
        }
    }
    let limit = (limits.max_ratio as u64).saturating_mul(archive_bytes);
    if overflow {
        return Err(ArchiveError::TooBig {
            unpacked_bytes: u64::MAX,
        });
    }
    // The block table and the entry list should agree; trust the larger.
    let larger = total.max(blocks_total);
    if larger > limit {
        return Err(ArchiveError::TooBig {
            unpacked_bytes: larger,
        });
    }

    let p = plan(entries, keep, &[])?;
    Ok(Inspection {
        entries: count,
        kept_entries: p.items.len() as u64,
        unpacked_bytes: total,
        kept_bytes: p.items.iter().map(|it| entries[it.idx].size).sum(),
        top_folder: p.top,
    })
}

/// One file that will be written.
struct Planned {
    /// Index into the header's entries.
    idx: usize,
    /// Where it goes, below the sink's root.
    out: String,
}

/// What `inspect` and `unpack` both decide: which entries are written,
/// and under which names. Names must already have passed the name rules.
struct Plan {
    top: Option<String>,
    items: Vec<Planned>,
}

fn plan(
    entries: &[Entry],
    keep: &[String],
    rename: &[(String, String)],
) -> Result<Plan, ArchiveError> {
    // (name without a trailing "/", entry)
    let named: Vec<(&str, &Entry)> = entries
        .iter()
        .map(|e| (e.name.strip_suffix('/').unwrap_or(&e.name), e))
        .collect();
    // One top folder: every name starts with the same part, and that part
    // is a folder (the entry itself is one, or something lies below it).
    let top = named
        .first()
        .and_then(|(n, _)| n.split('/').next())
        .filter(|first| {
            named.iter().all(|(n, e)| match n.split_once('/') {
                Some((f, _)) => f == *first,
                None => e.is_dir && n == first,
            })
        });
    let drop = top.map_or(0, |t| t.len() + 1);

    let mut items = Vec::new();
    for (idx, (n, e)) in named.iter().enumerate() {
        if e.is_dir || n.len() < drop {
            continue;
        }
        let rel = &n[drop..];
        if rel.is_empty() || !rel.split('/').all(part_ok) {
            // Nothing left, or one of Dhruva's own names: not written.
            continue;
        }
        if keep_matches(keep, rel) {
            items.push(Planned {
                idx,
                out: renamed(rel, rename)?,
            });
        }
    }

    // Two files for one path, or a file that is a folder of another.
    let mut files: HashSet<&str> = HashSet::new();
    let mut folders: HashSet<&str> = HashSet::new();
    for it in &items {
        if !files.insert(&it.out) {
            return Err(ArchiveError::BadName(it.out.clone()));
        }
        for (i, _) in it.out.match_indices('/') {
            folders.insert(&it.out[..i]);
        }
    }
    if let Some(it) = items.iter().find(|it| folders.contains(it.out.as_str())) {
        return Err(ArchiveError::BadName(it.out.clone()));
    }
    Ok(Plan {
        top: top.map(str::to_string),
        items,
    })
}

/// Apply `rename`: a kept path whose stem (the path without its final
/// extension) is a key is written as `<value><extension>`.
fn renamed(rel: &str, rename: &[(String, String)]) -> Result<String, ArchiveError> {
    let name_at = rel.rfind('/').map_or(0, |i| i + 1);
    let dot = rel[name_at..]
        .rfind('.')
        .filter(|&d| d > 0)
        .map_or(rel.len(), |d| name_at + d);
    let (stem, ext) = rel.split_at(dot);
    match rename.iter().find(|(k, _)| k == stem) {
        Some((_, v)) => {
            let out = format!("{v}{ext}");
            if part_ok(v) && part_ok(&out) {
                Ok(out)
            } else {
                Err(ArchiveError::BadName(out))
            }
        }
        None => Ok(rel.to_string()),
    }
}

/// Does `rel` (a path below the top folder) match one of the `keep`
/// patterns? A pattern without `/` is compared with the file name only;
/// one with `/` with the whole path. `*` and `?` never match `/`; `[0-9]`,
/// `[abc]` and `[!x]` classes are allowed. Case matters.
pub fn keep_matches(keep: &[String], rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    keep.iter().any(|p| {
        let target = if p.contains('/') { rel } else { name };
        glob(
            &p.chars().collect::<Vec<_>>(),
            &target.chars().collect::<Vec<_>>(),
        )
    })
}

/// Match one `[...]` class at the start of `p` (which begins with `[`)
/// against `c`. Returns (matched, length of the class), or None when the
/// class is not closed (then `[` is a plain character).
fn class(p: &[char], c: char) -> Option<(bool, usize)> {
    let mut i = 1;
    let negate = matches!(p.get(i), Some('!' | '^'));
    if negate {
        i += 1;
    }
    let first = i;
    let mut hit = false;
    loop {
        let lo = *p.get(i)?;
        if lo == ']' && i > first {
            // A "/" never matches a class.
            return Some((hit != negate && c != '/', i + 1));
        }
        if p.get(i + 1) == Some(&'-') && p.get(i + 2).is_some_and(|&h| h != ']') {
            let hi = p[i + 2];
            hit |= lo <= c && c <= hi;
            i += 3;
        } else {
            hit |= lo == c;
            i += 1;
        }
    }
}

fn glob(p: &[char], s: &[char]) -> bool {
    let (mut pi, mut si) = (0, 0);
    // Where the last `*` was, and which text position it has eaten up to.
    let mut star: Option<(usize, usize)> = None;
    loop {
        let step = match p.get(pi) {
            Some('*') => {
                star = Some((pi, si));
                pi += 1;
                continue;
            }
            Some('?') if si < s.len() && s[si] != '/' => Some(1),
            Some('[') if si < s.len() => match class(&p[pi..], s[si]) {
                Some((true, n)) => {
                    pi += n;
                    si += 1;
                    continue;
                }
                Some((false, _)) => None,
                None => (s[si] == '[').then_some(1),
            },
            Some(&c) if c != '?' && c != '[' && si < s.len() && s[si] == c => Some(1),
            None if si == s.len() => return true,
            _ => None,
        };
        match step {
            Some(_) => {
                pi += 1;
                si += 1;
            }
            None => match star {
                // Let the star eat one more character (never a "/").
                Some((sp, ss)) if ss < s.len() && s[ss] != '/' => {
                    star = Some((sp, ss + 1));
                    pi = sp + 1;
                    si = ss + 1;
                }
                _ => return false,
            },
        }
    }
}

// ---- Unpacking ----

/// What `unpack` wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unpacked {
    pub files: u64,
    pub bytes: u64,
    /// Files in the archive that were not written.
    pub skipped: u64,
}

/// Where unpacked files go. `rel` is a `/` path below the sink's root.
pub trait FileSink {
    fn create(&mut self, rel: &str) -> io::Result<Box<dyn Write>>;
}

/// Writes files below `root`, making folders as needed. It refuses a path
/// that goes through a symbolic link, and a file that already exists
/// (`InvalidInput`).
pub struct DirSink {
    pub root: PathBuf,
}

fn unsafe_target() -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, "unsafe target path")
}

impl FileSink for DirSink {
    fn create(&mut self, rel: &str) -> io::Result<Box<dyn Write>> {
        if !rel_ok(rel) {
            return Err(unsafe_target());
        }
        let mut path = self.root.clone();
        let mut parts = rel.split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            let last = parts.peek().is_none();
            match std::fs::symlink_metadata(&path) {
                Ok(m) if last || m.file_type().is_symlink() || !m.is_dir() => {
                    // The target exists, or a folder is a link or a file.
                    return Err(unsafe_target());
                }
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    if !last {
                        std::fs::create_dir(&path)?;
                    }
                }
                Err(e) => return Err(e),
            }
        }
        let f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(Box::new(f))
    }
}

const CHUNK: u64 = MIB;
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

fn is_full(e: &io::Error) -> bool {
    e.kind() == ErrorKind::StorageFull || e.raw_os_error() == Some(28)
}

/// A read failure while decoding an entry.
fn read_err(e: io::Error, entry: &str) -> ArchiveError {
    if e.kind() == ErrorKind::UnexpectedEof {
        ArchiveError::Truncated
    } else if e.raw_os_error().is_some() && e.kind() != ErrorKind::InvalidData {
        ArchiveError::Io(e)
    } else {
        // Bad checksum, bad compressed data: the archive is damaged.
        ArchiveError::Damaged(entry.to_string())
    }
}

/// Shared state of one unpack: the sink, the stop flag, progress, counts.
struct Writer<'a> {
    sink: &'a mut dyn FileSink,
    stop: &'a AtomicBool,
    progress: &'a mut dyn FnMut(u64, u64),
    total: u64,
    written: u64,
    files: u64,
    last_report: Instant,
}

impl Writer<'_> {
    fn check_stop(&self) -> Result<(), ArchiveError> {
        if self.stop.load(Ordering::Relaxed) {
            Err(ArchiveError::Stopped)
        } else {
            Ok(())
        }
    }

    fn tick(&mut self) {
        if self.last_report.elapsed() >= PROGRESS_EVERY {
            (self.progress)(self.written, self.total);
            self.last_report = Instant::now();
        }
    }

    fn sink_err(&self, e: io::Error) -> ArchiveError {
        if is_full(&e) {
            ArchiveError::NoRoom {
                need_bytes: self.total.saturating_sub(self.written),
            }
        } else {
            ArchiveError::Io(e)
        }
    }

    /// Copy one entry to the sink. Fails if the entry holds more than
    /// `declared` bytes, or fewer.
    fn write_entry(
        &mut self,
        out: &str,
        entry: &str,
        declared: u64,
        src: &mut dyn Read,
    ) -> Result<(), ArchiveError> {
        self.check_stop()?;
        let mut f = self.sink.create(out).map_err(|e| {
            if e.kind() == ErrorKind::InvalidInput {
                ArchiveError::BadName(out.to_string())
            } else {
                self.sink_err(e)
            }
        })?;
        let mut left = declared;
        let mut buf = vec![0u8; CHUNK.min(declared.saturating_add(1)) as usize];
        loop {
            self.check_stop()?;
            // One byte more than is left: a longer entry shows up.
            let want = (buf.len() as u64).min(left.saturating_add(1)) as usize;
            let n = src.read(&mut buf[..want]).map_err(|e| read_err(e, entry))?;
            if n == 0 {
                break;
            }
            if n as u64 > left {
                return Err(ArchiveError::Damaged(entry.to_string()));
            }
            f.write_all(&buf[..n]).map_err(|e| self.sink_err(e))?;
            left -= n as u64;
            self.written += n as u64;
            self.tick();
        }
        if left > 0 {
            return Err(ArchiveError::Truncated);
        }
        f.flush().map_err(|e| self.sink_err(e))?;
        self.files += 1;
        Ok(())
    }

    /// Read an entry that is not kept and throw it away (a solid 7z block
    /// must be decoded in order).
    fn discard(&mut self, entry: &str, src: &mut dyn Read) -> Result<(), ArchiveError> {
        let mut buf = vec![0u8; CHUNK as usize];
        loop {
            self.check_stop()?;
            if src.read(&mut buf).map_err(|e| read_err(e, entry))? == 0 {
                return Ok(());
            }
        }
    }
}

/// Unpack the kept files of an archive into `sink`. The header is checked
/// exactly as `inspect` does; each kept file is cut off at its declared
/// size, and the crate's checksums must pass. On an error, files already
/// written stay: the caller removes the whole staging folder.
///
/// `progress` gets `(bytes_written, bytes_to_write)` at most every 250 ms
/// and once at the end.
#[allow(clippy::too_many_arguments)]
pub fn unpack<R: Read + Seek>(
    kind: ArchiveKind,
    r: R,
    archive_bytes: u64,
    keep: &[String],
    rename: &[(String, String)],
    limits: &Limits,
    sink: &mut dyn FileSink,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Unpacked, ArchiveError> {
    let run = || {
        unpack_inner(
            kind,
            r,
            archive_bytes,
            keep,
            rename,
            limits,
            sink,
            stop,
            progress,
        )
    };
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(r) => r,
        Err(_) => Err(ArchiveError::Damaged(
            "the archive is not valid".to_string(),
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn unpack_inner<R: Read + Seek>(
    kind: ArchiveKind,
    mut r: R,
    archive_bytes: u64,
    keep: &[String],
    rename: &[(String, String)],
    limits: &Limits,
    sink: &mut dyn FileSink,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Unpacked, ArchiveError> {
    let header = read_header(kind, &mut r, limits)?;
    let inspection = check_ref(&header, archive_bytes, keep, limits)?;
    let p = plan(&header.entries, keep, rename)?;
    let file_count = header.entries.iter().filter(|e| !e.is_dir).count() as u64;
    r.seek(SeekFrom::Start(0)).map_err(from_io)?;
    let mut w = Writer {
        sink,
        stop,
        progress,
        total: inspection.kept_bytes,
        written: 0,
        files: 0,
        last_report: Instant::now(),
    };
    match kind {
        ArchiveKind::SevenZ => unpack_7z(r, &header, &p, limits, &mut w)?,
        ArchiveKind::Zip => unpack_zip(r, &header, &p, &mut w)?,
        ArchiveKind::None => return Err(ArchiveError::Damaged("not an archive".to_string())),
    }
    (w.progress)(w.written, w.total);
    Ok(Unpacked {
        files: w.files,
        bytes: w.written,
        skipped: file_count.saturating_sub(w.files),
    })
}

fn unpack_7z<R: Read + Seek>(
    r: R,
    header: &Header,
    p: &Plan,
    limits: &Limits,
    w: &mut Writer,
) -> Result<(), ArchiveError> {
    let kib = usize::try_from(limits.max_dict_bytes / 1024).unwrap_or(usize::MAX);
    let mut ar =
        ArchiveReader::new_with_memory_limit(r, Password::empty(), kib).map_err(from_7z)?;
    let wanted: HashMap<&str, (&str, u64)> = p
        .items
        .iter()
        .map(|it| {
            let e = &header.entries[it.idx];
            (e.name.as_str(), (it.out.as_str(), e.size))
        })
        .collect();
    let mut failure: Option<ArchiveError> = None;
    let mut current = String::from("the archive");
    let res = ar.for_each_entries(|entry, reader| {
        if entry.is_directory || entry.is_anti_item {
            return Ok(true);
        }
        current.clone_from(&entry.name);
        let done = match wanted.get(entry.name.as_str()) {
            Some(&(out, size)) => w.write_entry(out, &entry.name, size, reader),
            None => w.discard(&entry.name, reader),
        };
        match done {
            Ok(()) => Ok(true),
            Err(e) => {
                failure = Some(e);
                Err(SevenError::Other("unpack failed".into()))
            }
        }
    });
    match res {
        Ok(()) => Ok(()),
        Err(e) => Err(failure.unwrap_or_else(|| match e {
            SevenError::Io(e, _) => read_err(e, &current),
            other => from_7z(other),
        })),
    }
}

fn unpack_zip<R: Read + Seek>(
    r: R,
    header: &Header,
    p: &Plan,
    w: &mut Writer,
) -> Result<(), ArchiveError> {
    let config = zip::read::Config {
        archive_offset: zip::read::ArchiveOffset::Known(0),
    };
    let mut a = zip::ZipArchive::with_config(config, r).map_err(from_zip)?;
    for it in &p.items {
        let e = &header.entries[it.idx];
        let mut f = a.by_index(it.idx).map_err(from_zip)?;
        w.write_entry(&it.out, &e.name, e.size, &mut f)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionary_sizes() {
        // LZMA2 property 24 is 16 MiB, 40 is "4 GiB - 1".
        assert_eq!(dict_bytes(&[0x21], &[24]).unwrap(), Some(16 * MIB));
        assert_eq!(dict_bytes(&[0x21], &[25]).unwrap(), Some(24 * MIB));
        assert_eq!(dict_bytes(&[0x21], &[40]).unwrap(), Some(0xFFFF_FFFF));
        assert!(dict_bytes(&[0x21], &[41]).is_err());
        let mut p = vec![0x5d];
        p.extend_from_slice(&(128 * MIB as u32).to_le_bytes());
        assert_eq!(dict_bytes(&[3, 1, 1], &p).unwrap(), Some(128 * MIB));
        assert_eq!(dict_bytes(&[0x03], &[]).unwrap(), None);
    }

    #[test]
    fn sums_that_overflow_are_too_big() {
        let e = |size| Entry {
            name: "a".into(),
            size,
            is_dir: false,
            mode: None,
            reparse: false,
        };
        let l = Limits {
            max_entries: 10,
            max_ratio: 10,
            max_dict_bytes: 64 * MIB,
        };
        let h = Header {
            entries: vec![e(u64::MAX), e(2)],
            blocks_unpacked_bytes: 0,
        };
        let r = check(h, u64::MAX, &[], &l);
        assert!(matches!(r, Err(ArchiveError::TooBig { .. })));
    }
}
