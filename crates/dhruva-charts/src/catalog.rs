// SPDX-License-Identifier: GPL-3.0-or-later

//! Finds charts in the user's folders and picks the ones a tile needs.
//!
//! Stacking follows the idea in OpenCPN's quilt (`gui/src/quilt.cpp`): charts
//! are drawn coarse to fine so finer charts end up on top. Which charts a
//! zoom draws is decided in [`crate::quilt`].

use crate::basemap_gshhs::GshhsBasemap;
use crate::basemap_shp::ShapeBasemap;
use crate::bsb::BsbChart;
use crate::cm93::Cm93Set;
use crate::enc::{EncChart, PREPARED_CACHE_BYTES, PreparedCache};
use crate::error::{ChartError, catch_panic};
use crate::mbtiles::MbTilesChart;
use crate::quilt::{Quilt, QuiltSettings};
use crate::source::{ChartInfo, ChartKind, ChartSource};
use dhruva_cm93::Dictionary;
use dhruva_core::{TileId, tile_bounds};
use dhruva_s57::UpdateIssueKind;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Folders nested deeper than this are not entered (guards symlink loops).
const MAX_DEPTH: usize = 32;

const SHP_STEMS: [&str; 5] = ["crude_10x10", "low", "medium", "high", "full"];
const GSHHS_LETTERS: [&str; 5] = ["c", "l", "i", "h", "f"];

/// Opens one file as a chart; `None` if it is not a chart file.
#[doc(hidden)]
pub type FileOpener = dyn Fn(&Path) -> Option<Result<Arc<dyn ChartSource>, ChartError>>;

struct Entry {
    source: Arc<dyn ChartSource>,
    /// Shapefile base map (preferred over GSHHG when both exist).
    shapefile_basemap: bool,
    /// The base map that ships with the app: used only while the user has
    /// added no base map of their own.
    builtin: bool,
}

/// All charts found by a scan.
#[derive(Default)]
pub struct Catalog {
    entries: Vec<Entry>,
}

/// How [`Catalog::scan_with_options`] handles ENC cells.
#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// Folder for prepared cells (`.dpc`). Only a cache: it is created if
    /// missing, and a cell still opens when it cannot be written.
    pub prepared_dir: PathBuf,
    /// Most bytes of prepared cells held in memory at once, shared by all
    /// cells of the scan (see [`PreparedCache`]).
    pub cell_cache_bytes: usize,
}

impl ScanOptions {
    /// Cells prepared in `prepared_dir`, with the default memory budget
    /// ([`PREPARED_CACHE_BYTES`]).
    pub fn new(prepared_dir: PathBuf) -> ScanOptions {
        ScanOptions {
            prepared_dir,
            cell_cache_bytes: PREPARED_CACHE_BYTES,
        }
    }
}

/// Result of [`Catalog::scan`]: the catalog plus every file that failed to
/// open.
///
/// An ENC cell whose update files could not all be applied is in the
/// catalog (with the updates that did apply) and has one entry in `errors`
/// per problem: the path is the update file beside the base, the error
/// `ChartError::Corrupt("<file>: <message>")`.
pub struct ScanReport {
    pub catalog: Catalog,
    pub errors: Vec<(PathBuf, ChartError)>,
    /// Every chart folder was read: none was missing or unreadable. Only a
    /// complete scan can tell which prepared cells are no longer needed.
    pub complete: bool,
    /// Folders that were missing or could not be read, each listed once,
    /// as the path the scan was given. A bad file in a folder that could
    /// be read is not here.
    pub unreadable: Vec<PathBuf>,
}

fn has_file(dir: &Path, name: &str) -> bool {
    dir.join(name).is_file()
}

impl Catalog {
    /// Scan `dirs` recursively. A file that fails to open is reported in
    /// `errors` and scanning goes on.
    ///
    /// ENC cells are prepared in a new temporary folder (unique to this
    /// call, under the system temp folder), kept by the cells' shared
    /// [`PreparedCache`] and deleted when the last chart of the scan is
    /// dropped. Use [`Catalog::scan_with_options`] to keep prepared cells
    /// between runs.
    pub fn scan(dirs: &[PathBuf]) -> ScanReport {
        let cache = match tempfile::Builder::new()
            .prefix("dhruva-prepared-")
            .tempdir()
        {
            Ok(tmp) => PreparedCache::in_temp_dir(tmp, PREPARED_CACHE_BYTES),
            // No temp folder: cells are still read, only not kept on disk
            // (each load reads the cell again). A folder under a device
            // file can never be made, so nothing is left behind.
            Err(_) => PreparedCache::new(
                PathBuf::from("/dev/null/dhruva-prepared"),
                PREPARED_CACHE_BYTES,
            ),
        };
        Self::scan_with_cache(dirs, cache)
    }

    /// [`Catalog::scan`] with ENC cells prepared in `opts.prepared_dir` and
    /// at most `opts.cell_cache_bytes` of them held in memory.
    pub fn scan_with_options(dirs: &[PathBuf], opts: &ScanOptions) -> ScanReport {
        let cache = PreparedCache::new(opts.prepared_dir.clone(), opts.cell_cache_bytes);
        Self::scan_with_cache(dirs, cache)
    }

    fn scan_with_cache(dirs: &[PathBuf], cache: Arc<PreparedCache>) -> ScanReport {
        Self::scan_with(dirs, &move |p: &Path| Catalog::open_file(p, &cache))
    }

    /// Open one file as a chart by its extension, or a folder as a CM93
    /// set; `None` if it is not a chart. A folder is a set only when a
    /// dictionary is found in it or above it. Only S-57 base cells (`.000`) are opened; update files
    /// (`.001` ...) are not charts. ENC cells are loaded into `cells`.
    #[doc(hidden)]
    pub fn open_file(
        p: &Path,
        cells: &Arc<PreparedCache>,
    ) -> Option<Result<Arc<dyn ChartSource>, ChartError>> {
        if p.is_dir() {
            // The walk has already found a dictionary at or below its top
            // folder; this finds the same one (nearest first).
            // `find` needs an absolute path without `..`. Keep links as they
            // are (a set linked in from elsewhere keeps its place under the
            // chart folder); only `..` forces a canonical path.
            let abs = if p.components().any(|c| c == std::path::Component::ParentDir) {
                fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
            } else {
                std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
            };
            let dict_dir = Dictionary::find(&abs, Path::new("/"))?;
            return Some(
                Cm93Set::open(p, &dict_dir, cells).map(|c| Arc::new(c) as Arc<dyn ChartSource>),
            );
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        Some(match ext.as_deref() {
            Some("kap") => BsbChart::open(p).map(|c| Arc::new(c) as Arc<dyn ChartSource>),
            Some("mbtiles") => MbTilesChart::open(p).map(|c| Arc::new(c) as Arc<dyn ChartSource>),
            Some("000") => EncChart::open_in(p, cells).map(|c| Arc::new(c) as Arc<dyn ChartSource>),
            _ => return None,
        })
    }

    /// [`Catalog::scan`] with another way to open files. Test hook.
    #[doc(hidden)]
    pub fn scan_with(dirs: &[PathBuf], open: &FileOpener) -> ScanReport {
        let mut cat = Catalog::default();
        let mut errors = Vec::new();
        let mut seen = HashSet::new();
        let mut complete = true;
        let mut unreadable = Vec::new();
        for d in dirs {
            let mut w = Walk {
                top: d,
                open,
                errors: &mut errors,
                seen: &mut seen,
                complete: &mut complete,
                unreadable: &mut unreadable,
            };
            walk(d, 0, &mut cat, &mut w);
        }
        // Stable order whatever the file system returned.
        cat.entries
            .sort_by(|a, b| a.source.info().path.cmp(&b.source.info().path));
        ScanReport {
            catalog: cat,
            errors,
            complete,
            unreadable,
        }
    }

    /// Add the base map that ships with the app. It is drawn only while no
    /// other base map is in the catalog, so one the user adds takes over.
    pub fn add_builtin(&mut self, source: Arc<dyn ChartSource>) {
        self.entries.push(Entry {
            source,
            shapefile_basemap: false,
            builtin: true,
        });
    }

    /// Add a chart that was opened elsewhere.
    pub fn add(&mut self, source: Arc<dyn ChartSource>) {
        self.entries.push(Entry {
            source,
            shapefile_basemap: false,
            builtin: false,
        });
    }

    pub fn charts(&self) -> Vec<&ChartInfo> {
        self.entries.iter().map(|e| e.source.info()).collect()
    }

    /// Paths of the overlay packs (`type=overlay` tile packs) and of every
    /// other chart, as two sets.
    pub fn split_overlay_paths(&self) -> (HashSet<PathBuf>, HashSet<PathBuf>) {
        let (over, rest): (Vec<_>, Vec<_>) = self
            .entries
            .iter()
            .map(|e| &e.source)
            .partition(|s| s.is_overlay_pack());
        let paths =
            |v: Vec<&Arc<dyn ChartSource>>| v.iter().map(|s| s.info().path.clone()).collect();
        (paths(over), paths(rest))
    }

    /// Every CM93 set in the catalog.
    pub fn cm93_sets(&self) -> Vec<Arc<dyn ChartSource>> {
        self.entries
            .iter()
            .filter(|e| e.source.as_cm93().is_some())
            .map(|e| e.source.clone())
            .collect()
    }

    /// The quilt of all charts in the catalog under `settings`.
    pub fn quilt(&self, settings: QuiltSettings) -> Quilt {
        let all: Vec<Arc<dyn ChartSource>> =
            self.entries.iter().map(|e| e.source.clone()).collect();
        Quilt::new(&all, settings)
    }

    /// Charts `tile` draws, coarse (largest `scale`) first: of the charts
    /// that intersect it and can draw at its zoom (see
    /// [`ChartSource::min_draw_zoom`], a hard limit), those `quilt` picks
    /// for that zoom, base maps first. Only shapefile base maps are used
    /// when both kinds of base map exist, and the built-in base map only
    /// when the user has added none.
    pub fn charts_for(&self, tile: TileId, quilt: &Quilt) -> Vec<Arc<dyn ChartSource>> {
        if tile.z > 22 || u64::from(tile.x) >= 1u64 << tile.z || u64::from(tile.y) >= 1u64 << tile.z
        {
            return Vec::new();
        }
        let tb = tile_bounds(tile);
        let have_shp = self.entries.iter().any(|e| e.shapefile_basemap);
        let have_user_base = self
            .entries
            .iter()
            .any(|e| !e.builtin && e.source.info().kind == ChartKind::Basemap);
        let candidates: Vec<Arc<dyn ChartSource>> = self
            .entries
            .iter()
            .filter(|e| !(e.builtin && have_user_base))
            .filter(|e| {
                !(have_shp && e.source.info().kind == ChartKind::Basemap && !e.shapefile_basemap)
            })
            .filter(|e| {
                tile.z >= e.source.min_draw_zoom() && e.source.info().bounds.intersects(&tb)
            })
            .map(|e| e.source.clone())
            .collect();
        quilt.select(&candidates, tile.z)
    }
}

/// State shared by the whole walk.
struct Walk<'a> {
    /// The chart folder this walk started in; dictionaries are looked for
    /// no higher than this.
    top: &'a Path,
    open: &'a FileOpener,
    errors: &'a mut Vec<(PathBuf, ChartError)>,
    seen: &'a mut HashSet<PathBuf>,
    complete: &'a mut bool,
    unreadable: &'a mut Vec<PathBuf>,
}

impl Walk<'_> {
    /// Record that `dir` could not be read (once per folder).
    fn fail(&mut self, dir: &Path, e: std::io::Error) {
        self.errors.push((dir.to_path_buf(), e.into()));
        *self.complete = false;
        if !self.unreadable.iter().any(|p| p == dir) {
            self.unreadable.push(dir.to_path_buf());
        }
    }
}

fn walk(dir: &Path, depth: usize, cat: &mut Catalog, w: &mut Walk) {
    if depth > MAX_DEPTH {
        return;
    }
    // Visit each real directory once (overlapping folders, symlink loops).
    match fs::canonicalize(dir) {
        Ok(c) => {
            if !w.seen.insert(c) {
                return;
            }
        }
        Err(e) => {
            w.fail(dir, e);
            return;
        }
    }
    if looks_like_cm93_root(dir) && has_cm93_cell_files(dir) {
        // Only `top` is canonical; see below.
        let abs_top = fs::canonicalize(w.top).unwrap_or_else(|_| w.top.to_path_buf());
        // `dir` stays lexically under `top`, even when it is a link out.
        let abs_dir = abs_top.join(dir.strip_prefix(w.top).unwrap_or(Path::new("")));
        if Dictionary::find(&abs_dir, &abs_top).is_some() {
            match catch_panic(|| Ok((w.open)(dir))) {
                Ok(Some(Ok(source))) => {
                    cat.entries.push(Entry {
                        source,
                        shapefile_basemap: false,
                        builtin: false,
                    });
                    return;
                }
                Ok(Some(Err(e))) | Err(e) => {
                    w.errors.push((dir.to_path_buf(), e));
                    return;
                }
                // Not really a set: walk on.
                Ok(None) => {}
            }
        } else {
            w.errors.push((
                dir.to_path_buf(),
                ChartError::Unsupported("CM93 set without its dictionary files".into()),
            ));
        }
    }
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => {
            w.fail(dir, e);
            return;
        }
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for ent in rd {
        match ent {
            Ok(e) => paths.push(e.path()),
            Err(e) => w.fail(dir, e),
        }
    }
    paths.sort();

    let is_shp_dir = SHP_STEMS
        .iter()
        .any(|s| has_file(dir, &format!("basemap_{s}.shp")));
    let is_gshhs_dir = GSHHS_LETTERS
        .iter()
        .any(|l| has_file(dir, &format!("poly-{l}-1.dat")));
    if is_shp_dir {
        match catch_panic(|| ShapeBasemap::open(dir)) {
            Ok(b) => cat.entries.push(Entry {
                source: Arc::new(b),
                shapefile_basemap: true,
                builtin: false,
            }),
            Err(e) => w.errors.push((dir.to_path_buf(), e)),
        }
    }
    if is_gshhs_dir {
        match catch_panic(|| GshhsBasemap::open(dir)) {
            Ok(b) => cat.entries.push(Entry {
                source: Arc::new(b),
                shapefile_basemap: false,
                builtin: false,
            }),
            Err(e) => w.errors.push((dir.to_path_buf(), e)),
        }
    }

    for p in paths {
        let name = match p.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_owned(),
            None => continue,
        };
        // macOS resource-fork companions.
        if name.starts_with("._") {
            continue;
        }
        // An import in progress (never shown until it is moved into place)
        // and the record an import leaves in a chart folder.
        if name.starts_with(".importing-") || name == ".dhruva-import" {
            continue;
        }
        // `metadata` follows symlinks; a dangling link is simply skipped.
        let Ok(meta) = fs::metadata(&p) else { continue };
        if meta.is_dir() {
            walk(&p, depth + 1, cat, w);
            continue;
        }
        // A reader bug in one file must not stop the scan (or every launch).
        let opened = match catch_panic(|| Ok((w.open)(&p))) {
            Ok(None) => continue,
            Ok(Some(r)) => r,
            Err(e) => Err(e),
        };
        match opened {
            Ok(source) => {
                update_issues(&p, source.as_ref(), w.errors);
                cat.entries.push(Entry {
                    source,
                    shapefile_basemap: false,
                    builtin: false,
                });
            }
            Err(e) => w.errors.push((p, e)),
        }
    }
}

/// One entry in `errors` per update file of `source` (an ENC cell at
/// `path`) that could not be applied, was ignored or cancels the cell,
/// named by the update file.
fn update_issues(path: &Path, source: &dyn ChartSource, errors: &mut Vec<(PathBuf, ChartError)>) {
    let Some(enc) = source.as_vector() else {
        return;
    };
    for issue in &enc.meta().update_issues {
        let text = format!("{}: {}", issue.file, issue.message);
        let error = match issue.kind {
            UpdateIssueKind::Stale => ChartError::Corrupt(text),
            UpdateIssueKind::Ignored => ChartError::UpdateIgnored(text),
            UpdateIssueKind::Cancelled => ChartError::Cancelled(text),
        };
        errors.push((path.with_file_name(&issue.file), error));
    }
}

/// Most eight-digit folders, and most entries in each, that
/// [`looks_like_cm93_root`] reads.
const ROOT_PROBE_BLOCKS: usize = 16;
const ROOT_PROBE_ENTRIES: usize = 16;

fn is_block_name(name: &str) -> bool {
    name.len() == 8 && name.bytes().all(|b| b.is_ascii_digit())
}

/// `dir` has an eight-digit sub-folder holding a one-letter `Z` or `A`-`G`
/// folder (any case). Cheap: it reads `dir` and a few entries of at most a
/// few of its eight-digit sub-folders.
fn looks_like_cm93_root(dir: &Path) -> bool {
    let Ok(rd) = fs::read_dir(dir) else {
        return false;
    };
    let mut probed = 0;
    for ent in rd.flatten() {
        let name = ent.file_name();
        if !name.to_str().is_some_and(is_block_name) || !ent.path().is_dir() {
            continue;
        }
        probed += 1;
        if let Ok(inner) = fs::read_dir(ent.path()) {
            for l in inner.flatten().take(ROOT_PROBE_ENTRIES) {
                let n = l.file_name();
                let is_level = n.to_str().is_some_and(|n| {
                    matches!(n.as_bytes(), [c] if matches!(c.to_ascii_uppercase(), b'Z' | b'A'..=b'G'))
                });
                if is_level && l.path().is_dir() {
                    return true;
                }
            }
        }
        if probed >= ROOT_PROBE_BLOCKS {
            break;
        }
    }
    false
}

/// A file name like a cell: `^[0-9A-Z][0-9]{7}\.[ZA-G](\.xz)?$`, any case.
fn is_cm93_cell_name(name: &str) -> bool {
    let b = name.as_bytes();
    let tail = match b.len() {
        10 => &b[8..],
        13 if b[10..].eq_ignore_ascii_case(b".xz") => &b[8..10],
        _ => return false,
    };
    b[0].is_ascii_alphanumeric()
        && b[1..8].iter().all(u8::is_ascii_digit)
        && tail[0] == b'.'
        && matches!(tail[1].to_ascii_uppercase(), b'Z' | b'A'..=b'G')
}

/// `dir` holds a file named like a CM93 cell, directly or one or two
/// folders down (`<block>/<level>/<cell>`).
fn has_cm93_cell_files(dir: &Path) -> bool {
    fn scan(dir: &Path, levels_left: usize) -> bool {
        let Ok(rd) = fs::read_dir(dir) else {
            return false;
        };
        for ent in rd.flatten() {
            let path = ent.path();
            let name = ent.file_name();
            let Some(name) = name.to_str() else { continue };
            if path.is_dir() {
                if levels_left > 0 && scan(&path, levels_left - 1) {
                    return true;
                }
            } else if is_cm93_cell_name(name) {
                return true;
            }
        }
        false
    }
    scan(dir, 2)
}
