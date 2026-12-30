// SPDX-License-Identifier: GPL-3.0-or-later

//! `.dhruvaplugin` packages: checks and signatures (spec §8.1–§8.3).
//!
//! A package is a downloaded file and is hostile input. [`open_package`]
//! reads it with bounds that hold even when the zip headers lie: sizes are
//! counted as bytes are read, not taken from the headers. Nothing here
//! extracts to disk, follows a link or panics on bad input.
//!
//! # Package layout
//!
//! - `plugin.toml`: the manifest (see [`Manifest`]); its `[files]` table
//!   lists the sha256 (hex) of every other file except the two below;
//! - `plugin.wasm`: the component, always listed;
//! - `plugin.toml.minisig` and `plugin.toml.pub`: a minisign signature over
//!   the bytes of `plugin.toml` and the author's minisign public key. Both
//!   or neither. They are not listed in `[files]` (they cannot be: the
//!   manifest is what they sign).
//!
//! The public key travels in the package because the spec's trust is on
//! first use (§8.3): the key is whatever signed the first install, then
//! kept for the plugin id. A `.minisig` holds only an 8-byte key id, so the
//! key has to come with it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use base64::Engine as _;
use blake2::{Blake2b512, Digest};
use dhruva_plugin_protocol::Permission;
use ed25519_dalek::{Signature as EdSignature, VerifyingKey};
use semver::Version;
use serde::Deserialize;
use sha2::Sha256;
use zip::ZipArchive;

use super::{HostKind, PluginStore};

/// The `dhruva:plugin` API this build supports (same as the host's).
pub const SUPPORTED_API: Version = Version::new(0, 2, 0);
/// How a plugin's API version sits with this build's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiFit {
    Fits,
    /// Made for an API this build no longer has.
    Older,
    Newer,
}

/// From 1.0, a plugin of an earlier minor runs; while the major is 0 the
/// API still changes, so only the same minor does.
pub fn api_fit(api: &Version) -> ApiFit {
    use std::cmp::Ordering;
    match api.major.cmp(&SUPPORTED_API.major) {
        Ordering::Less => ApiFit::Older,
        Ordering::Greater => ApiFit::Newer,
        Ordering::Equal => match api.minor.cmp(&SUPPORTED_API.minor) {
            Ordering::Greater => ApiFit::Newer,
            Ordering::Less if SUPPORTED_API.major == 0 => ApiFit::Older,
            _ => ApiFit::Fits,
        },
    }
}

/// At most this many zip entries (spec §8.2).
pub const MAX_ENTRIES: usize = 64;
/// At most this many bytes unpacked in total.
pub const MAX_UNPACKED_BYTES: u64 = 256 * 1024 * 1024;
/// `plugin.wasm` at most this long.
pub const MAX_WASM_BYTES: u64 = 12 * 1024 * 1024;
/// `plugin.toml` at most this long.
pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
/// The package file itself: all of it unpacked, plus zip overhead.
pub const MAX_PACKAGE_BYTES: usize = (MAX_UNPACKED_BYTES as usize) + 16 * 1024 * 1024;
const MAX_SIG_BYTES: u64 = 4096;
const MAX_PATH_BYTES: usize = 200;
const MAX_HOSTS: usize = 50;
const MAX_MEMORY_MIB: u64 = 1024;
const MAX_STORAGE_MIB: u64 = 1024;
const DEFAULT_MEMORY_MIB: u64 = 128;
const DEFAULT_STORAGE_MIB: u64 = 64;

const MANIFEST: &str = "plugin.toml";
const WASM: &str = "plugin.wasm";
const MINISIG: &str = "plugin.toml.minisig";
const PUBKEY: &str = "plugin.toml.pub";

/// Names of built-in plugins and of the plugin system itself. Compared
/// without case and with spaces folded. (Spec §8.2.)
const RESERVED_NAMES: &[&str] = &["tides", "charts", "anchor watch", "plugins", "dhruva"];

/// A network host a plugin may reach (spec §8.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostRule {
    /// This name only (lower case).
    Exact(String),
    /// Any name under this one (`*.noaa.gov` is `Wildcard("noaa.gov")`),
    /// not the name itself.
    Wildcard(String),
}

impl HostRule {
    /// Parse `name` or `*.name`. A wildcard on a public suffix (`*.com`,
    /// `*.co.uk`) is refused.
    pub fn parse(s: &str) -> Result<HostRule, PackageError> {
        let bad = |why: &str| PackageError::BadManifest(format!("host {s:?}: {why}"));
        let lower = s.to_ascii_lowercase();
        // A web address instead of a host name: http:// above all, and any
        // other scheme. (Hosts are always reached over https.)
        if lower.contains("://") {
            return Err(PackageError::BadManifest(
                "Plugins may only use https:// addresses.".into(),
            ));
        }
        let (wild, name) = match lower.strip_prefix("*.") {
            Some(rest) => (true, rest),
            None => (false, lower.as_str()),
        };
        if !valid_host_name(name) {
            return Err(bad("not a plain host name"));
        }
        if wild {
            let is_suffix = psl::suffix(name.as_bytes())
                .map(|sfx| sfx.as_bytes().len() == name.len())
                .unwrap_or(true);
            if is_suffix {
                return Err(bad("a wildcard needs a name that is not a public suffix"));
            }
            Ok(HostRule::Wildcard(name.to_string()))
        } else {
            Ok(HostRule::Exact(name.to_string()))
        }
    }

    /// Does this rule allow `host`?
    pub fn matches(&self, host: &str) -> bool {
        let h = host.to_ascii_lowercase();
        match self {
            HostRule::Exact(n) => h == *n,
            HostRule::Wildcard(n) => {
                h.len() > n.len() + 1 && h.ends_with(n.as_str()) && {
                    let cut = h.len() - n.len() - 1;
                    h.as_bytes()[cut] == b'.'
                }
            }
        }
    }
}

/// Letters, digits and hyphens in dot-separated labels; the last label not
/// all digits (so no IPv4 address). A single label (`localhost`, a LAN
/// name) is a valid exact host; a wildcard on one is refused as a public
/// suffix by the caller.
fn valid_host_name(n: &str) -> bool {
    if n.is_empty() || n.len() > 253 {
        return false;
    }
    let mut last = "";
    for l in n.split('.') {
        let b = l.as_bytes();
        if b.is_empty() || b.len() > 63 || b[0] == b'-' || b[b.len() - 1] == b'-' {
            return false;
        }
        if !b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-') {
            return false;
        }
        last = l;
    }
    !last.bytes().all(|c| c.is_ascii_digit())
}

/// What `plugin.toml` says (spec §8.1).
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: Version,
    pub api: Version,
    pub author: String,
    pub licence: String,
    pub source: Option<String>,
    pub description: String,
    /// The name of an icon for the plugin: 1 to 32 of a-z, 0-9 and `-`, a
    /// letter first. Only the app knows which names it can draw.
    pub icon: Option<String>,
    /// Sorted by permission name; each with the plugin's reason.
    pub permissions: Vec<(Permission, String)>,
    /// Host names (HTTPS on port 443 only; there is no plain HTTP).
    pub hosts: Vec<HostRule>,
    pub memory_bytes: u64,
    pub storage_bytes: u64,
    /// sha256 of every file other than the manifest and its signature.
    pub files: BTreeMap<String, [u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PackageError {
    #[error("the package has too many files")]
    TooManyEntries,
    #[error("the package is too big")]
    TooBig,
    #[error("Plugin code is too big: {0} MiB, limit 12 MiB")]
    WasmTooBig(u64),
    #[error("a path in the package is not allowed: {0}")]
    PathEscape(String),
    #[error("the package holds a link: {0}")]
    Link(String),
    #[error("the package holds {0} twice")]
    Duplicate(String),
    #[error("the package holds a file plugin.toml does not list: {0}")]
    Unlisted(String),
    #[error("the package lacks a file plugin.toml lists: {0}")]
    Missing(String),
    #[error("the sha256 of {0} does not match plugin.toml")]
    HashMismatch(String),
    #[error("plugin.toml is not valid: {0}")]
    BadManifest(String),
    /// An id or name kept for the project's own plugins, and the package is
    /// not signed by one of the project keys (the field is for logs and
    /// tests; the text is the same for every case).
    #[error("This name is kept for Dhruva's own plugins.")]
    ReservedId(String),
    #[error("Needs a newer Dhruva (plugin API {0})")]
    ApiTooNew(Version),
    #[error("This plugin was made for an older Dhruva. Get a newer version of it.")]
    ApiTooOld,
    #[error("the signature does not match")]
    BadSignature,
    #[error("plugin.wasm is not a WebAssembly component")]
    NotAPluginWasm,
}

/// A package that passed every check except the signature and the
/// reserved-name rule (both are [`verify`]'s).
#[derive(Debug)]
pub struct Package {
    pub manifest: Manifest,
    /// The exact bytes of `plugin.toml` (what the signature covers).
    pub manifest_bytes: Vec<u8>,
    /// The files kept in memory: only `plugin.wasm`. Every other listed
    /// file was hashed as it streamed and dropped.
    pub files: BTreeMap<String, Vec<u8>>,
    /// `plugin.toml.minisig`, if present.
    pub signature: Option<Vec<u8>>,
    /// `plugin.toml.pub`, if present.
    pub public_key: Option<Vec<u8>>,
}

fn bad(why: impl Into<String>) -> PackageError {
    PackageError::BadManifest(why.into())
}

fn is_regular_mode(mode: u32) -> bool {
    matches!(mode & 0o170000, 0 | 0o100000)
}

/// A path inside the package: plain relative names, `/` separators.
fn check_path(name: &str) -> Result<(), PackageError> {
    let esc = || PackageError::PathEscape(name.chars().take(80).collect());
    if name.is_empty() || name.len() > MAX_PATH_BYTES {
        return Err(esc());
    }
    if name.starts_with('/') || name.contains('\\') || name.contains(':') {
        return Err(esc());
    }
    if name.chars().any(|c| c.is_control()) {
        return Err(esc());
    }
    for part in name.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(esc());
        }
    }
    Ok(())
}

/// Read `limit` bytes at most from a zip entry; more than `limit` is an
/// error, whatever the header said.
fn read_bounded<R: Read>(r: R, limit: u64) -> Result<Vec<u8>, PackageError> {
    let mut out = Vec::new();
    r.take(limit.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| bad(format!("cannot read the package: {e}")))?;
    if out.len() as u64 > limit {
        return Err(PackageError::TooBig);
    }
    Ok(out)
}

/// The first name that the central directory holds twice, for the message
/// only. Walks the directory records with bounds checks.
fn duplicate_name(bytes: &[u8], start: u64) -> String {
    let mut seen = BTreeSet::new();
    let mut pos = usize::try_from(start).unwrap_or(usize::MAX);
    for _ in 0..65_536 {
        let Some(h) = pos.checked_add(46).and_then(|end| bytes.get(pos..end)) else {
            break;
        };
        if h[..4] != [0x50, 0x4b, 0x01, 0x02] {
            break;
        }
        let n = u16::from_le_bytes([h[28], h[29]]) as usize;
        let x = u16::from_le_bytes([h[30], h[31]]) as usize;
        let c = u16::from_le_bytes([h[32], h[33]]) as usize;
        let Some(name) = bytes.get(pos + 46..pos + 46 + n) else {
            break;
        };
        let name = String::from_utf8_lossy(name)
            .chars()
            .take(80)
            .collect::<String>();
        if !seen.insert(name.clone()) {
            return name;
        }
        pos += 46 + n + x + c;
    }
    "(a name used twice)".to_string()
}

/// The most central-directory bytes read.
const MAX_DIRECTORY_BYTES: u64 = 1024 * 1024;

/// Read the end-of-central-directory record ourselves before the zip crate
/// loads the whole directory: no comment, no zip64, at most 64 entries, a
/// directory of at most 1 MiB that ends exactly at the record. Reads only
/// the last 64 KiB and a few bytes at the directory offset, by seeking.
/// Returns the directory's offset and size.
fn check_end_record<R: Read + Seek>(r: &mut R, len: u64) -> Result<(u64, u64), PackageError> {
    const EOCD: u64 = 22;
    let io = |e: std::io::Error| bad(format!("cannot read the package: {e}"));
    let Some(start) = len.checked_sub(EOCD) else {
        return Err(bad("not a valid package file: too short"));
    };
    // The zip crate falls back to an earlier end record when ours does not
    // check out, and a fake zip64 one there would make it load millions of
    // entries. Any other end record or zip64 signature near the end is
    // refused, wherever it sits.
    let tail_from = len.saturating_sub(64 * 1024 + EOCD);
    let mut tail = vec![0u8; (len - tail_from) as usize];
    r.seek(SeekFrom::Start(tail_from)).map_err(io)?;
    r.read_exact(&mut tail).map_err(io)?;
    let rec = &tail[(start - tail_from) as usize..];
    if rec[..4] != [0x50, 0x4b, 0x05, 0x06] {
        return Err(bad(
            "not a valid package file: no end record (a zip comment is not allowed)",
        ));
    }
    let u16_at = |i: usize| u16::from_le_bytes([rec[i], rec[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([rec[i], rec[i + 1], rec[i + 2], rec[i + 3]]);
    let (disk, cd_disk, on_disk, total) = (u16_at(4), u16_at(6), u16_at(8), u16_at(10));
    let (size, offset, comment) = (u32_at(12), u32_at(16), u16_at(20));
    if total as usize > MAX_ENTRIES || on_disk as usize > MAX_ENTRIES {
        return Err(PackageError::TooManyEntries);
    }
    if total == 0 {
        return Err(bad("the package holds no files"));
    }
    if size == u32::MAX || offset == u32::MAX {
        return Err(bad("zip64 packages are not allowed"));
    }
    if disk != 0 || cd_disk != 0 || on_disk != total || comment != 0 {
        return Err(bad("not a valid package file: split or commented zip"));
    }
    if u64::from(size) > MAX_DIRECTORY_BYTES {
        return Err(PackageError::TooBig);
    }
    if u64::from(offset) + u64::from(size) != start {
        return Err(bad(
            "not a valid package file: the directory does not end at the end record",
        ));
    }
    let mut sig = [0u8; 4];
    r.seek(SeekFrom::Start(u64::from(offset))).map_err(io)?;
    if r.read_exact(&mut sig).is_err() || sig != [0x50, 0x4b, 0x01, 0x02] {
        return Err(bad(
            "not a valid package file: no directory at the directory offset",
        ));
    }
    for (i, w) in tail.windows(4).enumerate() {
        let hit = match w {
            [0x50, 0x4b, 0x05, 0x06] => tail_from + i as u64 != start,
            [0x50, 0x4b, 0x06, 0x07] | [0x50, 0x4b, 0x06, 0x06] => true,
            _ => false,
        };
        if hit {
            return Err(bad(
                "not a valid package file: a second end record or a zip64 record",
            ));
        }
    }
    Ok((u64::from(offset), u64::from(size)))
}

/// The central directory, for the duplicate-name message only.
fn read_directory<R: Read + Seek>(r: &mut R, offset: u64, size: u64) -> Vec<u8> {
    let mut buf = vec![0u8; size as usize];
    if r.seek(SeekFrom::Start(offset)).is_ok() && r.read_exact(&mut buf).is_ok() {
        buf
    } else {
        Vec::new()
    }
}

/// Hash `limit` bytes at most from a zip entry without keeping them. Returns
/// the digest and the byte count; more than `limit` is an error.
fn hash_bounded<R: Read>(mut r: R, limit: u64) -> Result<([u8; 32], u64), PackageError> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut n: u64 = 0;
    loop {
        let k = r
            .read(&mut buf)
            .map_err(|e| bad(format!("cannot read the package: {e}")))?;
        if k == 0 {
            break;
        }
        n += k as u64;
        if n > limit {
            return Err(PackageError::TooBig);
        }
        h.update(&buf[..k]);
    }
    Ok((h.finalize().into(), n))
}

/// Check a package held in memory (tests, small files). Same checks as
/// [`open_package_file`].
pub fn open_package(bytes: &[u8]) -> Result<Package, PackageError> {
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err(PackageError::TooBig);
    }
    open_reader(Cursor::new(bytes), bytes.len() as u64)
}

/// Check a package file without reading it whole: the end record is read by
/// seeking, every listed file is hashed as it streams, and only the manifest,
/// the signature files and `plugin.wasm` stay in memory. The signature is
/// not checked here: see [`verify`].
pub fn open_package_file(path: &Path) -> Result<Package, PackageError> {
    let f = File::open(path).map_err(|e| bad(format!("cannot open the package: {e}")))?;
    let len = f
        .metadata()
        .map_err(|e| bad(format!("cannot read the package: {e}")))?
        .len();
    if len > MAX_PACKAGE_BYTES as u64 {
        return Err(PackageError::TooBig);
    }
    open_reader(f, len)
}

fn open_reader<R: Read + Seek>(mut file: R, len: u64) -> Result<Package, PackageError> {
    let (dir_offset, dir_size) = check_end_record(&mut file, len)?;
    let mut zip =
        ZipArchive::new(file).map_err(|e| bad(format!("not a valid package file: {e}")))?;
    if zip.len() > MAX_ENTRIES {
        return Err(PackageError::TooManyEntries);
    }
    // The reader keeps one of two entries with the same name and drops the
    // other; another unzip tool might keep the other one. Refuse the file.
    if zip.has_duplicate_names() {
        let mut inner = zip.into_inner();
        let dir = read_directory(&mut inner, dir_offset, dir_size);
        return Err(PackageError::Duplicate(duplicate_name(&dir, 0)));
    }

    // Pass 1: names, kinds and declared sizes. Nothing is decompressed.
    struct Entry {
        index: usize,
        size: u64,
    }
    let mut entries: BTreeMap<String, Entry> = BTreeMap::new();
    let mut folded: BTreeSet<String> = BTreeSet::new();
    let mut declared: u64 = 0;
    for index in 0..zip.len() {
        let f = zip
            .by_index_raw(index)
            .map_err(|e| bad(format!("cannot read the package: {e}")))?;
        let name = f
            .name()
            .map_err(|_| PackageError::PathEscape("(a name that is not text)".into()))?
            .into_owned();
        check_path(&name)?;
        if f.is_dir() {
            return Err(PackageError::PathEscape(name));
        }
        if f.is_symlink() || f.unix_mode().is_some_and(|m| !is_regular_mode(m)) {
            return Err(PackageError::Link(name));
        }
        if f.encrypted() {
            return Err(bad(format!("{name} is encrypted")));
        }
        if !folded.insert(name.to_ascii_lowercase()) || entries.contains_key(&name) {
            return Err(PackageError::Duplicate(name));
        }
        let size = f.size();
        declared = declared.saturating_add(size);
        if name == WASM && size > MAX_WASM_BYTES {
            return Err(PackageError::WasmTooBig(size.div_ceil(1024 * 1024)));
        }
        if declared > MAX_UNPACKED_BYTES
            || (name == MANIFEST && size > MAX_MANIFEST_BYTES)
            || ((name == MINISIG || name == PUBKEY) && size > MAX_SIG_BYTES)
        {
            return Err(PackageError::TooBig);
        }
        entries.insert(name, Entry { index, size });
    }

    // Everything read below counts against what is left of the budget.
    let budget = std::cell::Cell::new(MAX_UNPACKED_BYTES);
    let read = |zip: &mut ZipArchive<R>, name: &str, cap: u64| -> Result<Vec<u8>, PackageError> {
        let e = &entries[name];
        let limit = e.size.min(cap).min(budget.get());
        let f = zip
            .by_index(e.index)
            .map_err(|er| bad(format!("cannot read {name}: {er}")))?;
        let data = read_bounded(f, limit)?;
        // The header must not have lied in the other direction either.
        if data.len() as u64 != e.size {
            return Err(bad(format!("{name} is shorter than its header says")));
        }
        budget.set(budget.get() - data.len() as u64);
        Ok(data)
    };

    // The manifest first: it decides what else is allowed.
    if !entries.contains_key(MANIFEST) {
        return Err(PackageError::Missing(MANIFEST.into()));
    }
    let manifest_bytes = read(&mut zip, MANIFEST, MAX_MANIFEST_BYTES)?;
    // The API version before the strict read: a plugin of another version
    // may hold things this build does not know, and it is not broken.
    if let Some(api) = read_api(&manifest_bytes) {
        match api_fit(&api) {
            ApiFit::Fits => {}
            ApiFit::Older => return Err(PackageError::ApiTooOld),
            ApiFit::Newer => return Err(PackageError::ApiTooNew(api)),
        }
    }
    let manifest = parse_manifest(&manifest_bytes)?;

    // Reserved ids and names are decided by `verify`: they are allowed only
    // with a project signature, which is checked there.

    // Which files must exist, which may.
    let mut wanted: Vec<&str> = manifest.files.keys().map(|k| k.as_str()).collect();
    if !manifest.files.contains_key(WASM) {
        wanted.push(WASM);
    }
    for n in &wanted {
        if !entries.contains_key(*n) && *n != WASM {
            return Err(PackageError::Missing((*n).to_string()));
        }
    }
    for n in entries.keys() {
        let special = n == MANIFEST || n == MINISIG || n == PUBKEY;
        if !special && !manifest.files.contains_key(n) {
            return Err(PackageError::Unlisted(n.clone()));
        }
    }
    if !entries.contains_key(WASM) {
        return Err(PackageError::Missing(WASM.into()));
    }

    let mut files = BTreeMap::new();
    for (name, want) in &manifest.files {
        if name == WASM {
            let data = read(&mut zip, name, MAX_WASM_BYTES)?;
            let got: [u8; 32] = Sha256::digest(&data).into();
            if &got != want {
                return Err(PackageError::HashMismatch(name.clone()));
            }
            files.insert(name.clone(), data);
            continue;
        }
        // Any other file is hashed as it streams and dropped.
        let e = &entries[name.as_str()];
        let limit = e.size.min(budget.get());
        let f = zip
            .by_index(e.index)
            .map_err(|er| bad(format!("cannot read {name}: {er}")))?;
        let (got, n) = hash_bounded(f, limit)?;
        if n != e.size {
            return Err(bad(format!("{name} is shorter than its header says")));
        }
        budget.set(budget.get() - n);
        if &got != want {
            return Err(PackageError::HashMismatch(name.clone()));
        }
    }

    if !is_component(&files[WASM]) {
        return Err(PackageError::NotAPluginWasm);
    }

    let signature = if entries.contains_key(MINISIG) {
        Some(read(&mut zip, MINISIG, MAX_SIG_BYTES)?)
    } else {
        None
    };
    let public_key = if entries.contains_key(PUBKEY) {
        Some(read(&mut zip, PUBKEY, MAX_SIG_BYTES)?)
    } else {
        None
    };

    Ok(Package {
        manifest,
        manifest_bytes,
        files,
        signature,
        public_key,
    })
}

/// The 8-byte header of a component: `\0asm`, version 13, layer 1. A core
/// module has layer 0. The host does the full validation when it compiles
/// (the engine never links Wasmtime, §6.3); this only turns away files
/// that are plainly something else.
fn is_component(wasm: &[u8]) -> bool {
    wasm.len() >= 8 && wasm[..4] == *b"\0asm" && wasm[4..8] == [0x0d, 0x00, 0x01, 0x00]
}

/// A name as it is compared: without case, spaces folded.
pub(super) fn folded_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn is_reserved_name(name: &str) -> bool {
    RESERVED_NAMES.contains(&folded_name(name).as_str())
}

/// Only `api`, whatever else the file holds. `None` if it cannot be read;
/// the strict read then says why.
fn read_api(bytes: &[u8]) -> Option<Version> {
    #[derive(Deserialize)]
    struct RawApi {
        api: String,
    }
    let raw: RawApi = toml::from_str(std::str::from_utf8(bytes).ok()?).ok()?;
    Version::parse(&raw.api).ok()
}

/// Unknown top-level keys and tables are skipped, so that one added later
/// does not shut out this build. A skipped key grants nothing. It must be
/// safe to ignore; anything else needs a higher `api`.
#[derive(Deserialize)]
struct RawManifest {
    id: String,
    name: String,
    version: String,
    api: String,
    author: String,
    licence: String,
    source: Option<String>,
    #[serde(default)]
    description: String,
    /// Any TOML type: a bad icon never refuses a package.
    icon: Option<toml::Value>,
    #[serde(default)]
    permissions: BTreeMap<String, String>,
    network: Option<RawNetwork>,
    memory_mib: Option<u64>,
    storage_mib: Option<u64>,
    #[serde(default)]
    files: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNetwork {
    #[serde(default)]
    hosts: Vec<String>,
}

/// Unicode format characters (category Cf: zero-width, bidi controls and
/// isolates, soft hyphen, BOM, tags, ...) and the line and paragraph
/// separators. They would let a name look like a reserved one, or reorder
/// the text on the install screen.
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}'
        | '\u{0890}'..='\u{0891}' | '\u{08E2}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{110BD}' | '\u{110CD}'
        | '\u{13430}'..='\u{1343F}' | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

fn plain_text(s: &str, max_chars: usize, multiline: bool) -> bool {
    s.chars().count() <= max_chars
        && !s
            .chars()
            .any(|c| is_invisible(c) || (c.is_control() && !(multiline && c == '\n')))
}

fn valid_id(id: &str) -> bool {
    if id.len() > 128 {
        return false;
    }
    let labels: Vec<&str> = id.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|l| {
            let b = l.as_bytes();
            !b.is_empty()
                && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
                && b.iter().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'_'
                })
        })
}

/// The `icon` value if it has the shape of a name, else nothing.
fn icon_name(v: toml::Value) -> Option<String> {
    let toml::Value::String(s) = v else {
        return None;
    };
    let ok = s.len() <= 32
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
    ok.then_some(s)
}

fn permission_from_name(n: &str) -> Option<Permission> {
    Some(match n {
        "position" => Permission::Position,
        "routes_read" => Permission::RoutesRead,
        "notices" => Permission::Notices,
        "propose" => Permission::Propose,
        "files" => Permission::Files,
        "network" => Permission::Network,
        "fields_read" => Permission::FieldsRead,
        "chart_query" => Permission::ChartQuery,
        _ => return None,
    })
}

fn parse_hex32(s: &str) -> Option<[u8; 32]> {
    let b = s.as_bytes();
    if b.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, pair) in b.chunks(2).enumerate() {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out[i] = (hi * 16 + lo) as u8;
    }
    Some(out)
}

/// Parse a `plugin.toml` the engine kept from an install.
pub fn read_manifest(bytes: &[u8]) -> Result<Manifest, PackageError> {
    parse_manifest(bytes)
}

fn parse_manifest(bytes: &[u8]) -> Result<Manifest, PackageError> {
    let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8 text"))?;
    let raw: RawManifest = toml::from_str(text).map_err(|e| {
        // The message names a line; it never echoes the whole file.
        let m = e.message().chars().take(200).collect::<String>();
        bad(m)
    })?;

    if !valid_id(&raw.id) {
        return Err(bad(
            "id must be reverse-DNS in lower case, like org.example.name",
        ));
    }
    if raw.name.trim().is_empty() || !plain_text(&raw.name, 60, false) {
        return Err(bad("name is empty or too long"));
    }
    if raw.author.trim().is_empty() || !plain_text(&raw.author, 100, false) {
        return Err(bad("author is empty or too long"));
    }
    if !plain_text(&raw.description, 1000, true) {
        return Err(bad("description is too long"));
    }
    let version = Version::parse(&raw.version).map_err(|_| bad("version is not semver"))?;
    let api = Version::parse(&raw.api).map_err(|_| bad("api is not semver"))?;

    if raw.licence.len() > 128 || spdx_eval(&raw.licence).is_none() {
        return Err(bad("licence is not an SPDX expression"));
    }
    let proprietary = raw.licence == "LicenseRef-Proprietary";
    match (&raw.source, proprietary) {
        (None, false) => return Err(bad("source is needed unless the licence is proprietary")),
        (Some(s), _) => {
            let ok = (s.starts_with("https://") || s.starts_with("http://"))
                && s.len() <= 2048
                && !s
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace() || is_invisible(c));
            if !ok {
                return Err(bad("source is not a web address"));
            }
        }
        (None, true) => {}
    }

    let mut permissions = Vec::new();
    for (n, reason) in &raw.permissions {
        let p = permission_from_name(n).ok_or_else(|| bad(format!("unknown permission {n}")))?;
        if reason.trim().is_empty() || !plain_text(reason, 200, false) {
            return Err(bad(format!("permission {n} needs a short reason")));
        }
        permissions.push((p, reason.clone()));
    }

    let host_strs = raw.network.map(|n| n.hosts).unwrap_or_default();
    if host_strs.len() > MAX_HOSTS {
        return Err(bad("too many network hosts"));
    }
    let mut hosts = Vec::new();
    for h in &host_strs {
        let r = HostRule::parse(h)?;
        if !hosts.contains(&r) {
            hosts.push(r);
        }
    }
    let has_net = permissions.iter().any(|(p, _)| *p == Permission::Network);
    if !hosts.is_empty() && !has_net {
        return Err(bad("network hosts need the network permission"));
    }
    if has_net && hosts.is_empty() {
        return Err(bad("the network permission needs network hosts"));
    }

    let mem = raw.memory_mib.unwrap_or(DEFAULT_MEMORY_MIB);
    if mem == 0 || mem > MAX_MEMORY_MIB {
        return Err(bad("memory_mib must be 1 to 1024"));
    }
    let sto = raw.storage_mib.unwrap_or(DEFAULT_STORAGE_MIB);
    if sto > MAX_STORAGE_MIB {
        return Err(bad("storage_mib must be 0 to 1024"));
    }

    let mut files = BTreeMap::new();
    for (name, hex) in &raw.files {
        check_path(name)?;
        if name == MANIFEST || name == MINISIG || name == PUBKEY {
            return Err(bad(format!("{name} cannot be listed in files")));
        }
        let h = parse_hex32(hex)
            .ok_or_else(|| bad(format!("sha256 of {name} is not 64 hex digits")))?;
        files.insert(name.clone(), h);
    }
    if files.len() + 3 > MAX_ENTRIES {
        return Err(PackageError::TooManyEntries);
    }

    Ok(Manifest {
        id: raw.id,
        name: raw.name,
        version,
        api,
        author: raw.author,
        licence: raw.licence,
        source: raw.source,
        description: raw.description,
        icon: raw.icon.and_then(icon_name),
        permissions,
        hosts,
        memory_bytes: mem * 1024 * 1024,
        storage_bytes: sto * 1024 * 1024,
        files,
    })
}

/// Who signed a package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signature {
    /// Ed25519 public key of a valid minisign signature over `plugin.toml`.
    Signed {
        key: [u8; 32],
    },
    Unsigned,
}

/// Check the minisign signature over `plugin.toml` (spec §8.3).
///
/// Both signature files absent: `Unsigned`. One without the other, or a
/// signature that does not match: `BadSignature` (never "unsigned").
/// Handles the `Ed` and prehashed `ED` (BLAKE2b-512) algorithms and checks
/// the signature over the trusted comment too.
///
/// A package with a reserved id (`org.dhruva`, `org.dhruva.*`, `org.dhruvanav`
/// or `org.dhruvanav.*`) or the name of a built-in
/// plugin is accepted only when the valid signature is by one of the
/// project keys the app ships ([`ProjectKeys::shipped`]); any other signer,
/// a revoked project key, or no signature is [`PackageError::ReservedId`].
pub fn verify(pkg: &Package) -> Result<Signature, PackageError> {
    verify_with(pkg, ProjectKeys::shipped())
}

/// [`verify`] with a given list of project keys (tests).
pub fn verify_with(pkg: &Package, keys: &ProjectKeys) -> Result<Signature, PackageError> {
    let sig = check_signature(pkg)?;
    let m = &pkg.manifest;
    let reserved_id = is_reserved_id(&m.id);
    if is_reserved(m) {
        let by_project = matches!(sig, Signature::Signed { key } if keys.is_active(&key));
        if !by_project {
            return Err(PackageError::ReservedId(if reserved_id {
                m.id.clone()
            } else {
                m.name.clone()
            }));
        }
    }
    Ok(sig)
}

/// Is this id in a namespace kept for the project: `org.dhruva` or
/// `org.dhruvanav`, or anything under either?
fn is_reserved_id(id: &str) -> bool {
    ["org.dhruva", "org.dhruvanav"].iter().any(|root| {
        id == *root
            || id
                .strip_prefix(root)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// Does this manifest use an id or a name kept for the project?
pub fn is_reserved(m: &Manifest) -> bool {
    is_reserved_id(&m.id) || is_reserved_name(&m.name)
}

/// [`trust`], with one rule more: for a reserved id, any active project
/// key is the same author as any other (the project rotating its key is
/// not "a different author").
pub fn trust_with(
    store: &PluginStore,
    m: &Manifest,
    sig: &Signature,
    keys: &ProjectKeys,
) -> Result<Trust, crate::error::EngineError> {
    let t = trust(store, m, sig)?;
    if t == Trust::DifferentKey
        && is_reserved(m)
        && matches!(sig, Signature::Signed { key } if keys.is_active(key))
    {
        return Ok(Trust::SameKey);
    }
    Ok(t)
}

/// The signing keys of the project (public halves only). A package with a
/// reserved id installs only when a valid signature by an active one of
/// these is on it.
///
/// The app ships the keys in `assets/plugin-keys/` (see the README there):
/// `*.pub` files are active keys, `*.pub.revoked` files are revoked ones.
#[derive(Debug, Clone, Default)]
pub struct ProjectKeys {
    /// Ed25519 public key, and whether it is revoked.
    keys: Vec<([u8; 32], bool)>,
    /// Shipped files that are not a minisign public key (skipped).
    unreadable: usize,
}

impl ProjectKeys {
    /// No keys: nothing reserved can be installed.
    pub fn none() -> Self {
        Self::default()
    }

    /// Add a key (tests only).
    #[cfg(feature = "test-hooks")]
    pub fn with_key(mut self, key: [u8; 32], revoked: bool) -> Self {
        self.keys.push((key, revoked));
        self
    }

    /// The keys built into this app.
    pub fn shipped() -> &'static ProjectKeys {
        static SHIPPED: std::sync::OnceLock<ProjectKeys> = std::sync::OnceLock::new();
        SHIPPED.get_or_init(|| {
            let mut k = ProjectKeys::none();
            for (text, revoked) in SHIPPED_PROJECT_KEYS {
                match parse_public_key(text.as_bytes()) {
                    Some((_, key)) => k.keys.push((key, *revoked)),
                    None => k.unreadable += 1,
                }
            }
            k
        })
    }

    /// Shipped key files that could not be read. Always 0 in a good build
    /// (a test checks it).
    pub fn unreadable(&self) -> usize {
        self.unreadable
    }

    /// Is this key one the project has withdrawn?
    pub fn is_revoked(&self, key: &[u8; 32]) -> bool {
        self.keys.iter().any(|(k, revoked)| k == key && *revoked)
    }

    /// Is this key a project key that is not revoked? A key listed both
    /// ways counts as revoked.
    pub fn is_active(&self, key: &[u8; 32]) -> bool {
        let mut found = false;
        for (k, revoked) in &self.keys {
            if k == key {
                if *revoked {
                    return false;
                }
                found = true;
            }
        }
        found
    }
}

// `SHIPPED_PROJECT_KEYS: &[(&str, bool)]`, written by build.rs from
// `assets/plugin-keys/`.
include!(concat!(env!("OUT_DIR"), "/project_keys.rs"));

/// Read a minisign public key file: the key id and the Ed25519 key.
fn parse_public_key(file: &[u8]) -> Option<([u8; 8], [u8; 32])> {
    let text = std::str::from_utf8(file).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut lines = text.lines().map(|l| l.trim_end_matches('\r'));
    let mut first = lines.next()?;
    if first.starts_with("untrusted comment:") {
        first = lines.next()?;
    }
    let pk = b64.decode(first.trim()).ok()?;
    if pk.len() != 42 || &pk[..2] != b"Ed" {
        return None;
    }
    Some((pk[2..10].try_into().ok()?, pk[10..42].try_into().ok()?))
}

fn check_signature(pkg: &Package) -> Result<Signature, PackageError> {
    let (sig, pubf) = match (&pkg.signature, &pkg.public_key) {
        (None, None) => return Ok(Signature::Unsigned),
        (Some(s), Some(p)) => (s, p),
        _ => return Err(PackageError::BadSignature),
    };
    let b64 = base64::engine::general_purpose::STANDARD;
    let sig_text = std::str::from_utf8(sig).map_err(|_| PackageError::BadSignature)?;

    // Public key file: [untrusted comment line], then base64 of
    // "Ed" + 8-byte key id + 32-byte key.
    let (key_id, key_bytes) = parse_public_key(pubf).ok_or(PackageError::BadSignature)?;
    let key_id = &key_id[..];
    let vk = VerifyingKey::from_bytes(&key_bytes).map_err(|_| PackageError::BadSignature)?;

    // Signature file: comment, base64(alg + key id + 64-byte signature),
    // "trusted comment: ...", base64(64-byte global signature).
    let lines: Vec<&str> = sig_text.lines().map(|l| l.trim_end_matches('\r')).collect();
    if lines.len() < 4 || !lines[0].starts_with("untrusted comment:") {
        return Err(PackageError::BadSignature);
    }
    let trusted = lines[2]
        .strip_prefix("trusted comment: ")
        .ok_or(PackageError::BadSignature)?;
    let body = b64
        .decode(lines[1].trim())
        .map_err(|_| PackageError::BadSignature)?;
    if body.len() != 74 || &body[2..10] != key_id {
        return Err(PackageError::BadSignature);
    }
    let sig_arr: [u8; 64] = body[10..74]
        .try_into()
        .map_err(|_| PackageError::BadSignature)?;
    let prehashed = match &body[..2] {
        b"ED" => true,
        b"Ed" => false,
        _ => return Err(PackageError::BadSignature),
    };
    let gbody = b64
        .decode(lines[3].trim())
        .map_err(|_| PackageError::BadSignature)?;
    let gsig: [u8; 64] = gbody.try_into().map_err(|_| PackageError::BadSignature)?;

    let ok = if prehashed {
        let h = Blake2b512::digest(&pkg.manifest_bytes);
        vk.verify_strict(&h, &EdSignature::from_bytes(&sig_arr))
    } else {
        vk.verify_strict(&pkg.manifest_bytes, &EdSignature::from_bytes(&sig_arr))
    };
    ok.map_err(|_| PackageError::BadSignature)?;
    let mut g = sig_arr.to_vec();
    g.extend_from_slice(trusted.as_bytes());
    vk.verify_strict(&g, &EdSignature::from_bytes(&gsig))
        .map_err(|_| PackageError::BadSignature)?;

    Ok(Signature::Signed { key: key_bytes })
}

/// How an install relates to what the engine knows about the plugin id
/// (spec §8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// Never seen this id.
    New,
    /// Signed by the key we trust for this id.
    SameKey,
    /// An update of an unsigned plugin, unsigned too: the plain warning.
    UnsignedUpdate,
    /// A different key than the trusted one, no signature where there was
    /// one, or a signature where there was none: the warning that says the
    /// author changed.
    DifferentKey,
    /// The version is not higher than the installed one: refused.
    Downgrade,
}

/// Decide how this install relates to what the engine knows. A store that
/// cannot be read, a damaged row, a trusted key of the wrong length or an
/// installed version that is not semver is an `Err`: the caller refuses the
/// install. It is never read as [`Trust::New`].
pub fn trust(
    store: &PluginStore,
    m: &Manifest,
    sig: &Signature,
) -> Result<Trust, crate::error::EngineError> {
    use crate::error::EngineError;
    let installed = store.get(&m.id)?;
    if let Some(p) = &installed {
        let have = Version::parse(&p.version).map_err(|_| {
            EngineError::Store(format!("installed version of {} is not semver", m.id))
        })?;
        if m.version <= have {
            return Ok(Trust::Downgrade);
        }
    }
    let known = match store.trusted_key_checked(&m.id)? {
        Some(k) => Some(k),
        None => installed.as_ref().and_then(|p| p.key),
    };
    Ok(match (known, installed.is_some(), sig) {
        (Some(k), _, Signature::Signed { key }) if k == *key => Trust::SameKey,
        (Some(_), _, _) => Trust::DifferentKey,
        (None, false, _) => Trust::New,
        (None, true, Signature::Unsigned) => Trust::UnsignedUpdate,
        (None, true, Signature::Signed { .. }) => Trust::DifferentKey,
    })
}

/// The host a plugin of this licence runs in: GPL-compatible ones share a
/// host with GPL plugins, the rest get the second host (spec §11.6).
pub fn host_kind(spdx: &str) -> HostKind {
    if is_gpl_compatible(spdx) {
        HostKind::Gpl
    } else {
        HostKind::Other
    }
}

/// Licences that may be linked with a GPL-3.0-or-later program, in lower
/// case. A trailing `+` on a name is written out.
const GPL_COMPATIBLE: &[&str] = &[
    "gpl-3.0-or-later",
    "gpl-3.0-only",
    "gpl-3.0",
    "gpl-3.0+",
    "gpl-2.0-or-later",
    "gpl-2.0+",
    "lgpl-2.1-or-later",
    "lgpl-2.1-only",
    "lgpl-2.1",
    "lgpl-2.1+",
    "lgpl-3.0-or-later",
    "lgpl-3.0-only",
    "lgpl-3.0",
    "lgpl-3.0+",
    "agpl-3.0-or-later",
    "agpl-3.0-only",
    "agpl-3.0",
    "agpl-3.0+",
    "mit",
    "bsd-2-clause",
    "bsd-3-clause",
    "apache-2.0",
    "isc",
    "zlib",
    "mpl-2.0",
    "unlicense",
    "0bsd",
];

/// Can a GPL-3.0-or-later program use code under this SPDX expression?
/// `A OR B` needs one side, `A AND B` both; `WITH exception` counts as its
/// base licence only for the exceptions in `GPL_SAFE_EXCEPTIONS`. `LicenseRef-*`, unknown names and anything that does not
/// parse give `false`.
pub fn is_gpl_compatible(spdx: &str) -> bool {
    spdx_eval(spdx).unwrap_or(false)
}

/// SPDX exceptions that only add permissions, in lower case.
const GPL_SAFE_EXCEPTIONS: &[&str] = &[
    "classpath-exception-2.0",
    "llvm-exception",
    "gcc-exception-3.1",
    "autoconf-exception-3.0",
    "bison-exception-2.2",
    "font-exception-2.0",
    "openjdk-assembly-exception-1.0",
    "universal-foss-exception-1.0",
];

const MAX_SPDX_BYTES: usize = 256;
const MAX_SPDX_DEPTH: usize = 16;

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Open,
    Close,
    Word(String),
}

fn spdx_tokens(s: &str) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut Vec<Tok>| {
        if !word.is_empty() {
            out.push(Tok::Word(std::mem::take(word)));
        }
    };
    for c in s.chars() {
        match c {
            '(' => {
                flush(&mut word, &mut out);
                out.push(Tok::Open);
            }
            ')' => {
                flush(&mut word, &mut out);
                out.push(Tok::Close);
            }
            c if c.is_ascii_whitespace() => flush(&mut word, &mut out),
            c if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | ':') => word.push(c),
            _ => return None,
        }
    }
    flush(&mut word, &mut out);
    Some(out)
}

struct SpdxParser {
    toks: Vec<Tok>,
    pos: usize,
}

impl SpdxParser {
    fn peek_op(&self, op: &str) -> bool {
        matches!(self.toks.get(self.pos), Some(Tok::Word(w)) if w == op)
    }

    fn or(&mut self, depth: usize) -> Option<bool> {
        let mut v = self.and(depth)?;
        while self.peek_op("OR") {
            self.pos += 1;
            let r = self.and(depth)?;
            v = v || r;
        }
        Some(v)
    }

    fn and(&mut self, depth: usize) -> Option<bool> {
        let mut v = self.with(depth)?;
        while self.peek_op("AND") {
            self.pos += 1;
            let r = self.with(depth)?;
            v = v && r;
        }
        Some(v)
    }

    fn with(&mut self, depth: usize) -> Option<bool> {
        let v = self.atom(depth)?;
        if self.peek_op("WITH") {
            self.pos += 1;
            match self.toks.get(self.pos) {
                Some(Tok::Word(w)) if !is_op(w) => {
                    // Only exceptions that add permissions keep a licence
                    // GPL-compatible; any other (Commons-Clause, unknown)
                    // does not.
                    let ok = GPL_SAFE_EXCEPTIONS.contains(&w.to_ascii_lowercase().as_str());
                    self.pos += 1;
                    return Some(v && ok);
                }
                _ => return None,
            }
        }
        Some(v)
    }

    fn atom(&mut self, depth: usize) -> Option<bool> {
        match self.toks.get(self.pos)?.clone() {
            Tok::Open => {
                if depth >= MAX_SPDX_DEPTH {
                    return None;
                }
                self.pos += 1;
                let v = self.or(depth + 1)?;
                if self.toks.get(self.pos) != Some(&Tok::Close) {
                    return None;
                }
                self.pos += 1;
                Some(v)
            }
            Tok::Close => None,
            Tok::Word(w) => {
                if is_op(&w) {
                    return None;
                }
                self.pos += 1;
                Some(GPL_COMPATIBLE.contains(&w.to_ascii_lowercase().as_str()))
            }
        }
    }
}

fn is_op(w: &str) -> bool {
    matches!(w, "AND" | "OR" | "WITH")
}

/// `None`: not a well-formed SPDX expression. `Some(true)`: it can be
/// satisfied with GPL-compatible licences only.
fn spdx_eval(s: &str) -> Option<bool> {
    if s.is_empty() || s.len() > MAX_SPDX_BYTES {
        return None;
    }
    let toks = spdx_tokens(s)?;
    let mut p = SpdxParser { toks, pos: 0 };
    let v = p.or(0)?;
    (p.pos == p.toks.len()).then_some(v)
}
