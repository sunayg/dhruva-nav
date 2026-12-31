// SPDX-License-Identifier: GPL-3.0-or-later

//! The saved chart list (issue #89): what a scan learnt of each chart
//! (outline, scale, kind, and the size and time of its files), kept in one
//! file in app data so that a start can show the charts without opening
//! them, and a later scan opens only new or changed files.
//!
//! A chart from the list is a [`ListedChart`]: it answers what the quilt
//! asks (bounds, scale, coverage) from the list, and opens the real chart
//! the first time it is drawn. A chart that can no longer be opened (gone,
//! damaged) is reported by name once ([`OpenFailures`]) and draws nothing.
//!
//! The list also keeps a fingerprint of each folder (issue #107): the
//! name of every entry, and the size and modified time of every file in
//! it. The idea is OpenCPN's `ChartDatabase::DetectDirChange`, which hashes
//! the path, size and time of every file below a chart folder into one
//! value per chart folder; here each folder has its own, so one changed
//! file costs one folder. A scan at start that finds a folder's
//! fingerprint unchanged takes the folder's charts and errors from the
//! list without looking at its files again.
//!
//! The file is a magic, a version, a checksum and the list (postcard).
//! A file that is missing, damaged, of another version or too large is not
//! used: the scan then opens every chart, as with no list. A list of an
//! older version is read without its folder fingerprints and ENC stamps
//! (and, before version 3, KAP stamps). It is written beside and renamed into place, so a kill leaves the old list
//! or the new.

use crate::basemap_gshhs::GshhsBasemap;
use crate::basemap_shp::ShapeBasemap;
use crate::catalog::Catalog;
use crate::enc::PreparedCache;
use crate::error::{ChartError, catch_panic};
use crate::source::{CellEdition, ChartInfo, ChartKind, ChartSource};
use dhruva_core::{Bounds, ColourMode, LatLon, TileId};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

const MAGIC: &[u8; 8] = b"DHCLIST\0";
const VERSION: u32 = 4;
/// Older lists are still read, but keep no folder fingerprints and no file
/// stamps for their ENCs: they do not say the cells' editions, so the next
/// scan opens those files again.
const VERSION_3: u32 = 3;
/// Before version 3 the scale of a KAP may be another (a wrong one is now
/// taken from the picture): the KAPs are opened again too.
const VERSION_2: u32 = 2;
/// The version before folder fingerprints.
const VERSION_1: u32 = 1;
/// Most charts a list holds by default; a scan with more saves no list.
pub const LIST_MAX_ENTRIES: usize = 200_000;
/// Most coverage points kept for one chart. A chart with more is listed
/// without its coverage and opened when the quilt first needs it.
const MAX_COVERAGE_POINTS: usize = 20_000;
/// Most chart errors kept in the list, and most kept with folder
/// fingerprints.
pub(crate) const MAX_ERRORS: usize = 2_000;
/// A list file larger than this is not read.
const MAX_FILE_BYTES: u64 = 512 << 20;

/// Size and modified time of one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileStamp {
    size: u64,
    secs: i64,
    nanos: u32,
}

impl FileStamp {
    pub(crate) fn of(meta: &fs::Metadata) -> FileStamp {
        let (secs, nanos) = match meta.modified().ok().map(|t| t.duration_since(UNIX_EPOCH)) {
            Some(Ok(d)) => (d.as_secs() as i64, d.subsec_nanos()),
            Some(Err(e)) => (
                -(e.duration().as_secs() as i64),
                e.duration().subsec_nanos(),
            ),
            None => (0, 0),
        };
        FileStamp {
            size: meta.len(),
            secs,
            nanos,
        }
    }
}

/// How a listed chart is opened again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Opener {
    /// A chart file (by its extension) or a CM93 set folder.
    File,
    ShapeBasemap,
    GshhsBasemap,
}

/// One chart as the list keeps it.
#[doc(hidden)]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub(crate) path: PathBuf,
    name: String,
    pub(crate) kind: ChartKind,
    bounds: Bounds,
    scale: u32,
    /// `None`: too many points to keep; the chart opens when asked.
    coverage: Option<Vec<Vec<LatLon>>>,
    min_draw_zoom: u8,
    overlay: bool,
    coarsest_scale: u32,
    pub(crate) opener: Opener,
    /// The chart file, then each update file beside an ENC cell by name.
    /// Empty for a folder (a CM93 set, a base map), which a scan always
    /// opens again.
    pub(crate) stamps: Vec<(String, FileStamp)>,
    /// Problems with the ENC cell's update files: (file, kind, message).
    issues: Vec<(PathBuf, IssueKind, String)>,
    /// An ENC cell's edition, to pick between copies without opening them.
    edition: Option<CellEdition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum IssueKind {
    Corrupt,
    Ignored,
    Cancelled,
}

impl Record {
    /// The record of an opened chart; `stamps` as the scan read them.
    pub(crate) fn of(
        source: &dyn ChartSource,
        opener: Opener,
        stamps: Vec<(String, FileStamp)>,
        issues: &[(PathBuf, ChartError)],
    ) -> Record {
        let info = source.info();
        let coverage = source.coverage();
        let points: usize = coverage.iter().map(Vec::len).sum();
        Record {
            path: info.path.clone(),
            name: info.name.clone(),
            kind: info.kind,
            bounds: info.bounds,
            scale: info.scale,
            coverage: (points <= MAX_COVERAGE_POINTS).then_some(coverage),
            min_draw_zoom: source.min_draw_zoom(),
            overlay: source.is_overlay_pack(),
            coarsest_scale: source.coarsest_scale(),
            opener,
            stamps,
            issues: issues
                .iter()
                .filter_map(|(p, e)| {
                    let (kind, m) = match e {
                        ChartError::Corrupt(m) => (IssueKind::Corrupt, m),
                        ChartError::UpdateIgnored(m) => (IssueKind::Ignored, m),
                        ChartError::Cancelled(m) => (IssueKind::Cancelled, m),
                        _ => return None,
                    };
                    Some((p.clone(), kind, m.clone()))
                })
                .collect(),
            edition: source.cell_edition(),
        }
    }

    /// The update-file problems, as the scan reported them.
    pub(crate) fn issues(&self) -> Vec<(PathBuf, ChartError)> {
        self.issues
            .iter()
            .map(|(p, k, m)| {
                let e = match k {
                    IssueKind::Corrupt => ChartError::Corrupt(m.clone()),
                    IssueKind::Ignored => ChartError::UpdateIgnored(m.clone()),
                    IssueKind::Cancelled => ChartError::Cancelled(m.clone()),
                };
                (p.clone(), e)
            })
            .collect()
    }

    fn info(&self) -> ChartInfo {
        ChartInfo {
            path: self.path.clone(),
            name: self.name.clone(),
            kind: self.kind,
            bounds: self.bounds,
            scale: self.scale,
        }
    }

    /// The same chart with the same files: path, kind, name, scale,
    /// bounds, edition and stamps.
    pub(crate) fn same_chart(&self, other: &Record) -> bool {
        self.path == other.path
            && self.kind == other.kind
            && self.name == other.name
            && self.scale == other.scale
            && self.bounds == other.bounds
            && self.edition == other.edition
            && self.stamps == other.stamps
    }

    /// Whether the files are as the record says.
    pub(crate) fn same_files(&self, stamps: &[(String, FileStamp)]) -> bool {
        !self.stamps.is_empty() && self.stamps == stamps
    }
}

/// One folder as a scan found it (issue #107).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FolderPrint {
    /// The folder as the scan reached it (below the chart folder it was
    /// given, links not resolved).
    pub(crate) path: PathBuf,
    /// [`Fingerprint`] of its entries.
    pub(crate) print: u128,
    /// The errors of the folder's own files (charts that failed to open,
    /// update files, base maps), as the scan reported them, in order.
    pub(crate) errors: Vec<(PathBuf, String)>,
}

/// A fingerprint of a folder's entries: FNV-1a, 128 bit, over each entry's
/// name, and for a file its size and modified time. Entries must be added
/// in the same order each time (by path).
pub(crate) struct Fingerprint(u128);

impl Fingerprint {
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

    pub(crate) fn new() -> Fingerprint {
        Fingerprint(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d)
    }

    fn bytes(&mut self, b: &[u8]) {
        for x in b {
            self.0 = (self.0 ^ u128::from(*x)).wrapping_mul(Self::PRIME);
        }
    }

    fn name(&mut self, name: &std::ffi::OsStr) {
        let b = name.as_encoded_bytes();
        self.bytes(&(b.len() as u64).to_le_bytes());
        self.bytes(b);
    }

    /// A sub-folder: its name only (it has a fingerprint of its own).
    pub(crate) fn add_dir(&mut self, name: &std::ffi::OsStr) {
        self.name(name);
        self.bytes(&[0]);
    }

    /// A file: name, size and modified time.
    pub(crate) fn add_file(&mut self, name: &std::ffi::OsStr, meta: &fs::Metadata) {
        self.name(name);
        self.bytes(&[1]);
        let st = FileStamp::of(meta);
        self.bytes(&st.size.to_le_bytes());
        self.bytes(&st.secs.to_le_bytes());
        self.bytes(&st.nanos.to_le_bytes());
    }

    /// An entry that could not be looked at (a dangling link).
    pub(crate) fn add_other(&mut self, name: &std::ffi::OsStr) {
        self.name(name);
        self.bytes(&[2]);
    }

    pub(crate) fn finish(self) -> u128 {
        self.0
    }
}

/// What is saved.
#[derive(Serialize, Deserialize)]
pub(crate) struct ListFile {
    /// The chart folders the scan was given, in order.
    pub(crate) dirs: Vec<PathBuf>,
    pub(crate) records: Vec<Record>,
    /// The scan's errors (file, message), at most [`MAX_ERRORS`].
    pub(crate) errors: Vec<(PathBuf, String)>,
    /// Each folder the scan read in full or found unchanged. Empty when
    /// there were too many to keep.
    pub(crate) folders: Vec<FolderPrint>,
    /// The app version whose readers made `folders`.
    pub(crate) reader: String,
}

/// Forget the files of the charts of `kind`, so that a scan opens them
/// again. They still show at once from the list.
fn reopen(records: &mut [Record], kind: ChartKind) {
    for r in records.iter_mut().filter(|r| r.kind == kind) {
        r.stamps.clear();
    }
}

/// A record of versions 1 to 3 (postcard is positional).
#[derive(Serialize, Deserialize)]
struct RecordV3 {
    path: PathBuf,
    name: String,
    kind: ChartKind,
    bounds: Bounds,
    scale: u32,
    coverage: Option<Vec<Vec<LatLon>>>,
    min_draw_zoom: u8,
    overlay: bool,
    coarsest_scale: u32,
    opener: Opener,
    stamps: Vec<(String, FileStamp)>,
    issues: Vec<(PathBuf, IssueKind, String)>,
}

/// The records of an older list, the edition not known.
fn from_v3(records: Vec<RecordV3>) -> Vec<Record> {
    let mut out: Vec<Record> = records
        .into_iter()
        .map(|r| Record {
            path: r.path,
            name: r.name,
            kind: r.kind,
            bounds: r.bounds,
            scale: r.scale,
            coverage: r.coverage,
            min_draw_zoom: r.min_draw_zoom,
            overlay: r.overlay,
            coarsest_scale: r.coarsest_scale,
            opener: r.opener,
            stamps: r.stamps,
            issues: r.issues,
            edition: None,
        })
        .collect();
    reopen(&mut out, ChartKind::Enc);
    out
}

/// A list of version 2 or 3.
#[derive(Serialize, Deserialize)]
struct ListFileV3 {
    dirs: Vec<PathBuf>,
    records: Vec<RecordV3>,
    errors: Vec<(PathBuf, String)>,
    folders: Vec<FolderPrint>,
    reader: String,
}

/// A list of version 1.
#[derive(Serialize, Deserialize)]
struct ListFileV1 {
    dirs: Vec<PathBuf>,
    records: Vec<RecordV3>,
    errors: Vec<(PathBuf, String)>,
}

/// FNV-1a, 64 bit: enough to tell a damaged file.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl ListFile {
    /// The list in `path`, or `None` if it is missing, damaged, too large
    /// or of another version.
    pub(crate) fn read(path: &Path) -> Option<ListFile> {
        let meta = fs::metadata(path).ok()?;
        if meta.len() > MAX_FILE_BYTES {
            return None;
        }
        let bytes = fs::read(path).ok()?;
        let head = MAGIC.len() + 4 + 8;
        if bytes.len() < head || &bytes[..MAGIC.len()] != MAGIC {
            return None;
        }
        let version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
        let sum = u64::from_le_bytes(bytes[12..20].try_into().ok()?);
        let body = &bytes[head..];
        if checksum(body) != sum {
            return None;
        }
        match version {
            VERSION => postcard::from_bytes(body).ok(),
            VERSION_3 | VERSION_2 => {
                let old: ListFileV3 = postcard::from_bytes(body).ok()?;
                let mut records = from_v3(old.records);
                if version == VERSION_2 {
                    reopen(&mut records, ChartKind::Bsb);
                }
                Some(ListFile {
                    dirs: old.dirs,
                    records,
                    errors: old.errors,
                    folders: Vec::new(),
                    reader: old.reader,
                })
            }
            VERSION_1 => {
                let v1: ListFileV1 = postcard::from_bytes(body).ok()?;
                let mut records = from_v3(v1.records);
                reopen(&mut records, ChartKind::Bsb);
                Some(ListFile {
                    dirs: v1.dirs,
                    records,
                    errors: v1.errors,
                    folders: Vec::new(),
                    reader: String::new(),
                })
            }
            _ => None,
        }
    }

    /// Write the list to `path` (beside, then renamed). A failure only
    /// means the next start scans in full.
    pub(crate) fn write(&self, path: &Path) -> std::io::Result<()> {
        let body = postcard::to_stdvec(self).map_err(std::io::Error::other)?;
        write_body(path, VERSION, &body)
    }
}

/// Test hook: rewrite the list in `path` as version 2 or 3 laid it out.
/// False when it is no list of this version.
#[doc(hidden)]
pub fn save_list_as_older(path: &Path, version: u32) -> bool {
    let Some(list) = ListFile::read(path) else {
        return false;
    };
    let old = ListFileV3 {
        dirs: list.dirs,
        records: list
            .records
            .into_iter()
            .map(|r| RecordV3 {
                path: r.path,
                name: r.name,
                kind: r.kind,
                bounds: r.bounds,
                scale: r.scale,
                coverage: r.coverage,
                min_draw_zoom: r.min_draw_zoom,
                overlay: r.overlay,
                coarsest_scale: r.coarsest_scale,
                opener: r.opener,
                stamps: r.stamps,
                issues: r.issues,
            })
            .collect(),
        errors: list.errors,
        folders: list.folders,
        reader: list.reader,
    };
    matches!(version, VERSION_2 | VERSION_3)
        && postcard::to_stdvec(&old).is_ok_and(|body| write_body(path, version, &body).is_ok())
}

/// Write a list file of `version` holding `body`.
fn write_body(path: &Path, version: u32, body: &[u8]) -> std::io::Result<()> {
    let mut bytes = Vec::with_capacity(body.len() + 20);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&version.to_le_bytes());
    bytes.extend_from_slice(&checksum(body).to_le_bytes());
    bytes.extend_from_slice(body);
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

impl ListFile {
    /// The errors to keep, at most [`MAX_ERRORS`].
    pub(crate) fn errors_of(errors: &[(PathBuf, ChartError)]) -> Vec<(PathBuf, String)> {
        errors
            .iter()
            .take(MAX_ERRORS)
            .map(|(p, e)| (p.clone(), e.to_string()))
            .collect()
    }
}

/// Charts of a catalog that could not be opened when drawn, each once.
#[derive(Default)]
pub(crate) struct OpenFailures {
    any: AtomicBool,
    list: Mutex<Vec<(PathBuf, String)>>,
}

impl OpenFailures {
    fn push(&self, path: &Path, why: String) {
        self.list
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((path.to_path_buf(), why));
        self.any.store(true, Ordering::Release);
    }

    pub(crate) fn any(&self) -> bool {
        self.any.load(Ordering::Acquire)
    }

    pub(crate) fn take(&self) -> Vec<(PathBuf, String)> {
        let mut l = self.list.lock().unwrap_or_else(|e| e.into_inner());
        self.any.store(false, Ordering::Release);
        std::mem::take(&mut *l)
    }
}

/// A chart from the list: opened the first time it is drawn.
pub(crate) struct ListedChart {
    record: Arc<Record>,
    info: ChartInfo,
    opened: OnceLock<Result<Arc<dyn ChartSource>, String>>,
    cells: Arc<PreparedCache>,
    failures: Arc<OpenFailures>,
}

impl ListedChart {
    pub(crate) fn new(
        record: Arc<Record>,
        cells: Arc<PreparedCache>,
        failures: Arc<OpenFailures>,
    ) -> ListedChart {
        ListedChart {
            info: record.info(),
            record,
            opened: OnceLock::new(),
            cells,
            failures,
        }
    }

    /// The real chart, opened now if it has not been.
    fn chart(&self) -> Option<&Arc<dyn ChartSource>> {
        self.opened
            .get_or_init(|| {
                let path = &self.record.path;
                let r = catch_panic(|| match self.record.opener {
                    Opener::File => match Catalog::open_file(path, &self.cells) {
                        Some(r) => r,
                        None => Err(ChartError::Unsupported("no longer a chart".into())),
                    },
                    Opener::ShapeBasemap => {
                        ShapeBasemap::open(path).map(|c| Arc::new(c) as Arc<dyn ChartSource>)
                    }
                    Opener::GshhsBasemap => {
                        GshhsBasemap::open(path).map(|c| Arc::new(c) as Arc<dyn ChartSource>)
                    }
                });
                r.map_err(|e| {
                    let msg = e.to_string();
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    let why = if msg.contains(&name) {
                        msg
                    } else {
                        format!("{name}: {msg}")
                    };
                    eprintln!("dhruva: chart skipped: {why}");
                    self.failures.push(path, why.clone());
                    why
                })
            })
            .as_ref()
            .ok()
    }

    /// The real chart if it has been opened.
    fn if_open(&self) -> Option<&Arc<dyn ChartSource>> {
        self.opened.get().and_then(|r| r.as_ref().ok())
    }
}

impl ChartSource for ListedChart {
    fn info(&self) -> &ChartInfo {
        &self.info
    }

    fn cell_edition(&self) -> Option<CellEdition> {
        self.record.edition
    }

    fn min_draw_zoom(&self) -> u8 {
        self.record.min_draw_zoom
    }

    fn tile_count(&self) -> Option<u64> {
        self.chart().and_then(|c| c.tile_count())
    }

    fn decode_cost(&self, z: u8) -> u32 {
        self.chart().map_or(1, |c| c.decode_cost(z))
    }

    fn is_overlay_pack(&self) -> bool {
        self.record.overlay
    }

    fn coarsest_scale(&self) -> u32 {
        self.record.coarsest_scale
    }

    fn scale_at(&self, tile: TileId) -> u32 {
        // Only tile packs differ from tile to tile.
        if self.info.kind != ChartKind::MbTiles {
            return self.info.scale;
        }
        self.chart().map_or(self.info.scale, |c| c.scale_at(tile))
    }

    fn coverage(&self) -> Vec<Vec<LatLon>> {
        if let Some(c) = self.if_open() {
            return c.coverage();
        }
        match &self.record.coverage {
            Some(c) => c.clone(),
            None => self
                .chart()
                .map(|c| c.coverage())
                .unwrap_or_else(|| vec![crate::source::bounds_ring(&self.info.bounds)]),
        }
    }

    fn as_vector(&self) -> Option<&crate::enc::EncChart> {
        if self.info.kind != ChartKind::Enc {
            return None;
        }
        self.chart()?.as_vector()
    }

    fn as_cm93(&self) -> Option<&crate::cm93::Cm93Set> {
        if self.info.kind != ChartKind::Cm93 {
            return None;
        }
        self.chart()?.as_cm93()
    }

    fn open_error(&self) -> Option<String> {
        self.opened.get().and_then(|r| r.as_ref().err().cloned())
    }

    fn listed(&self) -> Option<&Arc<Record>> {
        Some(&self.record)
    }

    fn render_into(
        &self,
        tile: TileId,
        mode: ColourMode,
        canvas: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        match self.chart() {
            Some(c) => c.render_into(tile, mode, canvas),
            None => Err(ChartError::Unsupported(
                self.open_error().unwrap_or_default(),
            )),
        }
    }
}

/// The stamps of the chart file `path` (`meta` its metadata), and for an
/// ENC base cell (`.000`) those of the update files beside it
/// (`<stem>.001` ... by name, any case). `None` if they cannot be read.
pub(crate) fn file_stamps(path: &Path, meta: &fs::Metadata) -> Option<Vec<(String, FileStamp)>> {
    let mut out = vec![(String::new(), FileStamp::of(meta))];
    let is_base = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e == "000");
    if is_base {
        let stem = path.file_stem()?.to_str()?.to_ascii_uppercase();
        let dir = path.parent()?;
        let mut updates = Vec::new();
        for e in fs::read_dir(dir).ok()?.flatten() {
            let name = e.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some((s, ext)) = name.rsplit_once('.') else {
                continue;
            };
            if !s.eq_ignore_ascii_case(&stem)
                || ext.len() != 3
                || !ext.bytes().all(|b| b.is_ascii_digit())
                || ext == "000"
            {
                continue;
            }
            let m = fs::metadata(e.path()).ok()?;
            updates.push((name.to_string(), FileStamp::of(&m)));
        }
        updates.sort_by(|a, b| a.0.cmp(&b.0));
        out.extend(updates);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_version_1_is_read_without_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("charts.list");
        let v1 = ListFileV1 {
            dirs: vec![PathBuf::from("/charts")],
            records: Vec::new(),
            errors: vec![(PathBuf::from("/charts/bad.kap"), "bad".into())],
        };
        write_body(&path, VERSION_1, &postcard::to_stdvec(&v1).unwrap()).unwrap();
        let read = ListFile::read(&path).expect("a version 1 list is read");
        assert_eq!(read.dirs, v1.dirs);
        assert_eq!(read.errors, v1.errors);
        assert!(read.folders.is_empty());
    }

    /// An older list's charts are kept, to show at once. Its ENCs say no
    /// edition and, before version 3, its KAPs may have another scale: they
    /// are kept without stamps (and no folder fingerprints), so the next
    /// scan opens their files again.
    #[test]
    fn an_older_list_keeps_its_charts_to_be_opened_again() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("charts.list");
        let record = |name: &str, kind| RecordV3 {
            path: PathBuf::from(name),
            name: name.into(),
            kind,
            bounds: Bounds {
                south: 0.0,
                west: 0.0,
                north: 1.0,
                east: 1.0,
            },
            scale: 100_000_000,
            coverage: None,
            min_draw_zoom: 0,
            overlay: false,
            coarsest_scale: 100_000_000,
            opener: Opener::File,
            stamps: vec![(String::new(), FileStamp::of(&fs::metadata(".").unwrap()))],
            issues: Vec::new(),
        };
        let old = ListFileV3 {
            dirs: vec![PathBuf::from("/charts")],
            records: vec![
                record("a.kap", ChartKind::Bsb),
                record("b.000", ChartKind::Enc),
            ],
            errors: Vec::new(),
            folders: vec![FolderPrint {
                path: PathBuf::from("/charts"),
                print: 1,
                errors: Vec::new(),
            }],
            reader: "x".into(),
        };
        let body = postcard::to_stdvec(&old).unwrap();
        for (version, kap_kept) in [(VERSION_2, false), (VERSION_3, true)] {
            write_body(&path, version, &body).unwrap();
            let read = ListFile::read(&path).expect("an older list is read");
            let stamped: Vec<(&str, bool)> = read
                .records
                .iter()
                .map(|r| (r.name.as_str(), !r.stamps.is_empty()))
                .collect();
            assert_eq!(stamped, [("a.kap", kap_kept), ("b.000", false)]);
            assert!(read.records.iter().all(|r| r.edition.is_none()));
            assert!(read.folders.is_empty());
        }
    }

    #[test]
    fn a_list_of_an_unknown_version_is_not_read() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("charts.list");
        write_body(&path, VERSION + 1, b"").unwrap();
        assert!(ListFile::read(&path).is_none());
    }
}
