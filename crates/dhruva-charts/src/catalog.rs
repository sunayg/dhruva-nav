// SPDX-License-Identifier: GPL-3.0-or-later

//! Finds charts in the user's folders and picks the ones a tile needs.
//!
//! Stacking follows the idea in OpenCPN's quilt (`gui/src/quilt.cpp`): charts
//! are drawn coarse to fine so finer charts end up on top. Which charts a
//! zoom draws is decided in [`crate::quilt`].

use crate::basemap_gshhs::GshhsBasemap;
use crate::basemap_shp::ShapeBasemap;
use crate::bsb::BsbChart;
use crate::chart_list::{
    FileStamp, Fingerprint, FolderPrint, LIST_MAX_ENTRIES, ListFile, ListedChart, LostChart,
    MAX_ERRORS, OpenFailures, Opener, Record, file_stamps, is_cell,
};
use crate::cm93::Cm93Set;
use crate::enc::{EncChart, PREPARED_CACHE_BYTES, PreparedCache};
use crate::error::{ChartError, catch_panic};
use crate::mbtiles::MbTilesChart;
use crate::quilt::{Quilt, QuiltSettings};
use crate::source::{ChartInfo, ChartKind, ChartSource};
use dhruva_cm93::Dictionary;
use dhruva_core::{TileId, tile_bounds};
use dhruva_s57::UpdateIssueKind;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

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
    /// Charts from the saved list that failed to open when drawn.
    failures: Arc<OpenFailures>,
    /// Charts with depths that the scan could not read.
    lost: Vec<LostChart>,
    /// Chart folders known to hold no depths.
    no_depths: Vec<PathBuf>,
}

/// A catalog made from the saved chart list (see
/// [`Catalog::from_saved_list`]), with the errors of the scan that saved
/// it.
pub struct SavedCatalog {
    pub catalog: Catalog,
    pub errors: Vec<(PathBuf, String)>,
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
    /// The saved chart list: read so that charts whose files have not
    /// changed are not opened again, and written after the scan. `None`:
    /// no list, every chart is opened.
    pub list_file: Option<PathBuf>,
    /// Most charts the list holds; a scan with more saves none.
    pub list_max_entries: usize,
    /// Ignore the saved list and open every chart again, then save a new
    /// list: the forced rebuild, for files changed without a new size or
    /// time.
    pub rebuild_list: bool,
    /// Take a folder whose fingerprint is as the saved list says (the
    /// name of each entry, the size and time of each file: nothing has
    /// been added, removed or changed) from the list, without looking at
    /// its files: the scan at start (issue #107). Off: every folder is
    /// read, as "Rescan charts" does. Needs `list_file`.
    pub skip_unchanged_folders: bool,
    /// Chart folders that are not scanned because they are out (a memory
    /// card): their charts count as unread. Needs `list_file`.
    pub folders_out: Vec<PathBuf>,
    /// Chart folders that may well be empty (the app's own). Any other
    /// empty folder counts as not there: most often a card that is not in.
    pub may_be_empty: Vec<PathBuf>,
    /// Chart folders that count as not there when the scan finds no chart
    /// under them: the platform may let a folder be listed and hide its
    /// files. Needs `list_file`.
    pub need_charts: Vec<PathBuf>,
    /// The chart readers' version (the app's). Folder fingerprints saved
    /// by another version are not used: a new reader may open what an
    /// old one could not. Test hook; [`ScanOptions::new`] sets it.
    #[doc(hidden)]
    pub reader_version: String,
}

impl ScanOptions {
    /// Cells prepared in `prepared_dir`, with the default memory budget
    /// ([`PREPARED_CACHE_BYTES`]).
    pub fn new(prepared_dir: PathBuf) -> ScanOptions {
        ScanOptions {
            prepared_dir,
            cell_cache_bytes: PREPARED_CACHE_BYTES,
            list_file: None,
            list_max_entries: LIST_MAX_ENTRIES,
            rebuild_list: false,
            skip_unchanged_folders: false,
            folders_out: Vec::new(),
            may_be_empty: Vec::new(),
            need_charts: Vec::new(),
            reader_version: env!("CARGO_PKG_VERSION").to_string(),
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
    /// Charts the scan opened (or tried to): those not in the saved list
    /// or whose files changed since, and every CM93 set and base map.
    pub opened: usize,
    /// The scan found exactly what the saved list held for the same
    /// folders: a catalog from that list shows the same charts.
    pub same_as_list: bool,
    /// Folders whose files were looked at.
    pub folders_read: usize,
    /// Folders found unchanged and taken from the saved list (see
    /// [`ScanOptions::skip_unchanged_folders`]).
    pub folders_skipped: usize,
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
    ///
    /// With `opts.list_file`, a chart file whose size and time (and, for an
    /// ENC cell, those of its update files) are as the saved list says is
    /// not opened: it comes from the list and opens when first drawn. The
    /// list is then saved for the next scan; a list that cannot be read is
    /// as no list, and one that cannot be written only costs the next
    /// start its speed.
    pub fn scan_with_options(dirs: &[PathBuf], opts: &ScanOptions) -> ScanReport {
        let cache = PreparedCache::new(opts.prepared_dir.clone(), opts.cell_cache_bytes);
        match &opts.list_file {
            Some(list) => Self::scan_with_list(dirs, cache, list, opts),
            None => Self::scan_with_cache(dirs, cache),
        }
    }

    fn scan_with_cache(dirs: &[PathBuf], cache: Arc<PreparedCache>) -> ScanReport {
        let opened = Arc::new(AtomicUsize::new(0));
        let count = opened.clone();
        let mut report = Self::scan_with(dirs, &move |p: &Path| {
            let r = Catalog::open_file(p, &cache)?;
            count.fetch_add(1, Ordering::Relaxed);
            Some(r)
        });
        report.opened = opened.load(Ordering::Relaxed);
        report
    }

    /// The scan of [`Catalog::scan_with_options`] with the list in `list`.
    fn scan_with_list(
        dirs: &[PathBuf],
        cache: Arc<PreparedCache>,
        list: &Path,
        opts: &ScanOptions,
    ) -> ScanReport {
        let max_entries = opts.list_max_entries;
        let before = ListFile::read(list);
        // Where each chart lay when last read: kept for a rebuild too.
        let places = before
            .as_ref()
            .map(|l| places_of(&l.records, &l.lost))
            .unwrap_or_default();
        let (mut gone, mut raster_only) = gone_folders(dirs, opts, before.as_ref());
        // What to say of each of these if the scan finds no chart there.
        let if_unseen: Vec<(&PathBuf, Option<LostChart>)> = opts
            .need_charts
            .iter()
            .map(|d| (d, gone_folder(d, before.as_ref())))
            .collect();
        // May-be-empty folders that had depths, or charts not read, and were
        // not known since to hold none: an empty one may be a card that is
        // out, so it is not taken to hold no depths.
        let held_depths: HashSet<PathBuf> = opts
            .may_be_empty
            .iter()
            .filter(|d| before.as_ref().is_some_and(|l| held_depths(d, l)))
            .cloned()
            .collect();
        let saved = before.filter(|_| !opts.rebuild_list);
        let saved_lost = saved.as_ref().map(|l| l.lost.clone()).unwrap_or_default();
        let saved_raster_only = saved.as_ref().map(|l| l.raster_only.clone());
        // The saved list's parts; its records shared by all that use them.
        let (saved_dirs, saved_errors, saved_folders, saved_records) = match saved {
            Some(l) => (
                Some(l.dirs),
                l.errors,
                // Fingerprints of another app version: every folder is
                // read once (its readers may have changed).
                if l.reader == opts.reader_version {
                    l.folders
                } else {
                    Vec::new()
                },
                Some(l.records.into_iter().map(Arc::new).collect::<Vec<_>>()),
            ),
            None => (None, Vec::new(), Vec::new(), None),
        };
        let records: Arc<HashMap<PathBuf, Arc<Record>>> = Arc::new(
            saved_records
                .iter()
                .flatten()
                .filter(|r| r.opener == Opener::File)
                .map(|r| (r.path.clone(), r.clone()))
                .collect(),
        );
        let failures = Arc::new(OpenFailures::default());
        let mut folders = Folders {
            saved: if opts.skip_unchanged_folders {
                saved_by_folder(&saved_folders, saved_records.as_deref().unwrap_or_default())
            } else {
                HashMap::new()
            },
            cache: cache.clone(),
            failures: failures.clone(),
            found: Vec::new(),
            kept_errors: 0,
        };
        type Seen = HashMap<PathBuf, Vec<(String, FileStamp)>>;
        let seen: Arc<Mutex<Seen>> = Arc::default();
        let opened = Arc::new(AtomicUsize::new(0));
        let open = {
            let (seen, opened, failures) = (seen.clone(), opened.clone(), failures.clone());
            move |p: &Path| -> Option<Result<Arc<dyn ChartSource>, ChartError>> {
                let stamps = if is_chart_file(p) {
                    fs::metadata(p).ok().and_then(|m| file_stamps(p, &m))
                } else {
                    None
                };
                if let Some(st) = &stamps
                    && let Some(rec) = records.get(p)
                    && rec.same_files(st)
                {
                    let c = ListedChart::new(rec.clone(), cache.clone(), failures.clone());
                    return Some(Ok(Arc::new(c) as Arc<dyn ChartSource>));
                }
                let r = Catalog::open_file(p, &cache)?;
                opened.fetch_add(1, Ordering::Relaxed);
                if let (Ok(_), Some(st)) = (&r, stamps) {
                    seen.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(p.to_path_buf(), st);
                }
                Some(r)
            }
        };
        let was_chart = |p: &Path| places.contains_key(p);
        let mut report = Self::scan_walk(dirs, &open, Some(&mut folders), &was_chart);
        report.catalog.failures = failures;
        report.opened = opened.load(Ordering::Relaxed);

        let seen = std::mem::take(&mut *seen.lock().unwrap_or_else(|e| e.into_inner()));
        let new_records: Vec<Record> = report
            .catalog
            .entries
            .iter()
            .filter(|e| !e.builtin)
            .map(|e| match e.source.listed() {
                Some(r) => (**r).clone(),
                None => {
                    let path = &e.source.info().path;
                    let opener = match e.source.info().kind {
                        ChartKind::Basemap if e.shapefile_basemap => Opener::ShapeBasemap,
                        ChartKind::Basemap => Opener::GshhsBasemap,
                        _ => Opener::File,
                    };
                    let stamps = seen.get(path).cloned().unwrap_or_default();
                    let issues = issue_errors(path, e.source.as_ref());
                    Record::of(e.source.as_ref(), opener, stamps, &issues)
                }
            })
            .collect();
        for (i, l) in report.catalog.lost.iter_mut().enumerate() {
            // The one past the most kept stands for all that were cut.
            if i < MAX_LOST {
                l.bounds = places.get(&l.path).copied();
            }
        }
        // A folder that may be empty, was read and held no depth chart: none
        // is missing when it is out later.
        for d in dirs.iter().filter(|d| opts.may_be_empty.contains(d)) {
            if !raster_only.contains(d)
                && !held_depths.contains(d)
                && fs::read_dir(d).is_ok()
                && !report.unreadable.iter().any(|u| u.starts_with(d))
                && !report.catalog.lost.iter().any(|l| l.path.starts_with(d))
                && !new_records.iter().any(|r| {
                    r.path.starts_with(d) && matches!(r.kind, ChartKind::Enc | ChartKind::Cm93)
                })
            {
                raster_only.push(d.clone());
            }
        }
        for (d, unseen) in if_unseen {
            let seen = report.catalog.entries.iter().any(|e| {
                let info = e.source.info();
                !e.builtin && info.kind != ChartKind::Basemap && info.path.starts_with(d)
            });
            if seen || raster_only.contains(d) || gone.iter().any(|l| l.path == *d) {
                continue;
            }
            match unseen {
                Some(lost) => gone.push(lost),
                None => raster_only.push(d.clone()),
            }
        }
        report.catalog.lost.extend(gone);
        report.catalog.no_depths = raster_only.clone();
        let errors = ListFile::errors_of(&report.errors);
        report.same_as_list = saved_dirs.as_deref() == Some(dirs)
            && saved_errors == errors
            && saved_lost == report.catalog.lost
            && saved_raster_only.as_ref() == Some(&raster_only)
            && saved_records.as_ref().is_some_and(|l| {
                l.len() == new_records.len()
                    && l.iter().zip(&new_records).all(|(a, b)| a.same_chart(b))
            });
        let mut prints = folders.found;
        if prints.len() > max_entries {
            // Too many to keep: every folder is read at the next start.
            prints.clear();
        }
        if new_records.len() > max_entries {
            // Too many to list: the next start scans as with no list.
            let _ = fs::remove_file(list);
        } else if !report.same_as_list || prints != saved_folders {
            let file = ListFile {
                dirs: dirs.to_vec(),
                records: new_records,
                errors,
                folders: prints,
                reader: opts.reader_version.clone(),
                lost: report.catalog.lost.clone(),
                raster_only,
            };
            if let Err(e) = file.write(list) {
                eprintln!("dhruva: chart list not saved ({}): {e}", list.display());
            }
        }
        report
    }

    /// The catalog of the chart list saved by the last scan of `dirs`
    /// (with `opts.list_file`), without opening any chart: each opens
    /// when it is first drawn. `None` when there is no usable list for
    /// these folders (none, damaged, or made for other folders).
    pub fn from_saved_list(dirs: &[PathBuf], opts: &ScanOptions) -> Option<SavedCatalog> {
        let list = ListFile::read(opts.list_file.as_deref()?)?;
        if list.dirs != dirs {
            return None;
        }
        let cache = PreparedCache::new(opts.prepared_dir.clone(), opts.cell_cache_bytes);
        let failures = Arc::new(OpenFailures::default());
        let entries = list
            .records
            .into_iter()
            .map(|r| {
                let shapefile_basemap = r.opener == Opener::ShapeBasemap;
                let c = ListedChart::new(Arc::new(r), cache.clone(), failures.clone());
                Entry {
                    source: Arc::new(c),
                    shapefile_basemap,
                    builtin: false,
                }
            })
            .collect();
        Some(SavedCatalog {
            catalog: Catalog {
                entries,
                failures,
                lost: list.lost,
                no_depths: list.raster_only,
            },
            errors: list.errors,
        })
    }

    /// The charts with depths that could not be read: those the scan could
    /// not open (ENC cells, CM93 sets, sub-folders), chart folders that
    /// are not there, and each cell with a
    /// damaged update file, which is read but out of date, or one its
    /// producer cancelled. A raster chart gives no depth and is not among
    /// them.
    pub fn unread(&self) -> Vec<LostChart> {
        let stale = self.entries.iter().filter_map(|e| {
            let info = e.source.info();
            let not_to_rely_on = info.kind == ChartKind::Enc
                && issue_errors(&info.path, e.source.as_ref())
                    .iter()
                    .any(|(_, e)| matches!(e, ChartError::Corrupt(_) | ChartError::Cancelled(_)));
            not_to_rely_on.then(|| LostChart {
                path: info.path.clone(),
                bounds: Some(info.bounds),
            })
        });
        self.lost.iter().cloned().chain(stale).collect()
    }

    /// Whether the chart folder `d` is known to hold no depth chart: the
    /// last scan found it so, or all it read there were charts without
    /// depths.
    pub fn holds_no_depths(&self, d: &Path) -> bool {
        if self.no_depths.iter().any(|x| x == d) {
            return true;
        }
        let mut kinds = self
            .entries
            .iter()
            .filter(|e| !e.builtin)
            .map(|e| e.source.info())
            .filter(|i| i.path.starts_with(d))
            .map(|i| i.kind)
            .peekable();
        kinds.peek().is_some()
            && kinds.all(|k| !matches!(k, ChartKind::Enc | ChartKind::Cm93))
            && !self.unread().iter().any(|c| c.path.starts_with(d))
    }

    /// Whether a chart from the saved list has failed to open since the
    /// last [`Catalog::take_open_failures`]. Cheap.
    pub fn has_open_failures(&self) -> bool {
        self.failures.any()
    }

    /// Charts from the saved list that failed to open when drawn, each
    /// once, with why (the message names the file). They draw nothing.
    pub fn take_open_failures(&self) -> Vec<(PathBuf, String)> {
        self.failures.take()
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
        Self::scan_walk(dirs, open, None, &|_| false)
    }

    /// The walk of every scan; `folders` to fingerprint folders and skip
    /// unchanged ones.
    fn scan_walk(
        dirs: &[PathBuf],
        open: &FileOpener,
        mut folders: Option<&mut Folders>,
        was_chart: &dyn Fn(&Path) -> bool,
    ) -> ScanReport {
        let mut cat = Catalog::default();
        let mut errors = Vec::new();
        let mut seen = HashSet::new();
        let mut complete = true;
        let mut unreadable = Vec::new();
        let (mut read, mut skipped) = (0, 0);
        let mut lost = Vec::new();
        for d in dirs {
            let mut w = Walk {
                top: d,
                open,
                errors: &mut errors,
                seen: &mut seen,
                complete: &mut complete,
                unreadable: &mut unreadable,
                folders: folders.as_deref_mut(),
                read: &mut read,
                skipped: &mut skipped,
                lost: &mut lost,
            };
            walk(d, 0, &mut cat, &mut w);
        }
        // A cell's error stands for the cell, whether it was read now or
        // taken from the list. A file that never was a chart is no cell.
        lost.extend(
            errors
                .iter()
                .filter(|(p, _)| is_cell(p) && (was_chart(p) || !not_s57(p)))
                .map(|(p, _)| p.clone()),
        );
        cat.lost = lost_charts(lost);
        // Stable order whatever the file system returned.
        cat.entries
            .sort_by(|a, b| a.source.info().path.cmp(&b.source.info().path));
        ScanReport {
            catalog: cat,
            errors,
            complete,
            unreadable,
            opened: 0,
            same_as_list: false,
            folders_read: read,
            folders_skipped: skipped,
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

    /// Every chart source, in the order they were added: for readers of the
    /// chart data that are not drawing (`chart-query`).
    pub fn sources(&self) -> Vec<Arc<dyn ChartSource>> {
        self.entries.iter().map(|e| e.source.clone()).collect()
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
    /// when the user has added none. A base map the quilt hides (one that
    /// failed to open) counts as absent, so the built-in one draws instead
    /// of plain sea (issue #108).
    pub fn charts_for(&self, tile: TileId, quilt: &Quilt) -> Vec<Arc<dyn ChartSource>> {
        if tile.z > 22 || u64::from(tile.x) >= 1u64 << tile.z || u64::from(tile.y) >= 1u64 << tile.z
        {
            return Vec::new();
        }
        let tb = tile_bounds(tile);
        let hidden = &quilt.settings().hidden;
        let entries: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| {
                e.builtin
                    || e.source.info().kind != ChartKind::Basemap
                    || !hidden.contains(&e.source.info().path)
            })
            .collect();
        let have_shp = entries.iter().any(|e| e.shapefile_basemap);
        let have_user_base = entries
            .iter()
            .any(|e| !e.builtin && e.source.info().kind == ChartKind::Basemap);
        let candidates: Vec<Arc<dyn ChartSource>> = entries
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
    seen: &'a mut HashSet<DirId>,
    complete: &'a mut bool,
    unreadable: &'a mut Vec<PathBuf>,
    /// With a chart list: fingerprint each folder, and skip unchanged ones.
    folders: Option<&'a mut Folders>,
    /// Folders read, and skipped as unchanged.
    read: &'a mut usize,
    skipped: &'a mut usize,
    /// CM93 sets and sub-folders that could not be read.
    lost: &'a mut Vec<PathBuf>,
}

/// What makes a folder the same folder however it is reached.
#[derive(Hash, PartialEq, Eq)]
enum DirId {
    /// Device and inode: one `stat`.
    Inode(u64, u64),
    /// The canonical path, where there is no inode.
    Path(PathBuf),
}

/// The [`DirId`] of `dir`, links followed.
fn dir_id(dir: &Path) -> std::io::Result<DirId> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = fs::metadata(dir)?;
        if m.ino() != 0 {
            return Ok(DirId::Inode(m.dev(), m.ino()));
        }
    }
    fs::canonicalize(dir).map(DirId::Path)
}

/// A folder of the saved list that a scan at start may skip.
struct SavedFolder {
    print: u128,
    errors: Vec<(PathBuf, String)>,
    /// The charts directly in it (files, or the folder as a base map).
    charts: Vec<Arc<Record>>,
}

/// The folders of a scan with a chart list (issue #107).
struct Folders {
    /// Saved folders by path; empty when none may be skipped.
    saved: HashMap<PathBuf, SavedFolder>,
    cache: Arc<PreparedCache>,
    failures: Arc<OpenFailures>,
    /// This scan's folders, to save.
    found: Vec<FolderPrint>,
    /// Errors kept in `found`.
    kept_errors: usize,
}

impl Folders {
    /// Keep `path`'s fingerprint for the next start, unless its errors do
    /// not all fit in the list: then it is read again, so every bad file
    /// is still named.
    fn keep(&mut self, path: &Path, print: u128, errors: Vec<(PathBuf, String)>) {
        if self.kept_errors + errors.len() > MAX_ERRORS {
            return;
        }
        self.kept_errors += errors.len();
        self.found.push(FolderPrint {
            path: path.to_path_buf(),
            print,
            errors,
        });
    }
}

/// The saved folders by path, each with the charts directly in it. A CM93
/// set is in none: it is always opened again (its dictionaries may lie
/// above it, outside any folder's fingerprint).
fn saved_by_folder(
    folders: &[FolderPrint],
    records: &[Arc<Record>],
) -> HashMap<PathBuf, SavedFolder> {
    let mut by: HashMap<PathBuf, SavedFolder> = folders
        .iter()
        .map(|f| {
            let saved = SavedFolder {
                print: f.print,
                errors: f.errors.clone(),
                charts: Vec::new(),
            };
            (f.path.clone(), saved)
        })
        .collect();
    for r in records {
        let folder = match r.opener {
            Opener::File if r.kind == ChartKind::Cm93 => continue,
            Opener::File => r.path.parent(),
            Opener::ShapeBasemap | Opener::GshhsBasemap => Some(r.path.as_path()),
        };
        if let Some(f) = folder.and_then(|f| by.get_mut(f)) {
            f.charts.push(r.clone());
        }
    }
    by
}

/// Whether `path` is a `.000` file that is no chart at all: it does not
/// start as an ISO 8211 file does, and its name is no ENC cell's. False
/// when in doubt: it cannot be read, or is empty or all zeros, as a broken
/// copy of a chart may be. An encrypted (S-63) cell or a broken download
/// keeps its cell name.
pub fn not_s57(path: &Path) -> bool {
    use std::io::Read;
    // Only a plain file is opened: a pipe would block.
    if !is_cell(path) || is_enc_cell_name(path) || !fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut head = Vec::with_capacity(24);
    let read = fs::File::open(path).and_then(|f| f.take(24).read_to_end(&mut head));
    if read.is_err() || head.iter().all(|b| *b == 0) {
        return false;
    }
    let digits = |b: &[u8]| b.iter().all(u8::is_ascii_digit);
    // The leader: the record length, `L` for the first record, and where its
    // fields start. Of a file cut inside it, the length alone.
    match head.get(..17) {
        Some(h) if head.len() == 24 => !(digits(&h[..5]) && h[6] == b'L' && digits(&h[12..])),
        _ => !digits(&head[..head.len().min(5)]),
    }
}

/// Whether the file name of `path` is an ENC cell's: two letters or digits
/// of the producer, the purpose 1 to 6, five letters or digits.
fn is_enc_cell_name(path: &Path) -> bool {
    path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
        let b = s.as_bytes();
        b.len() == 8 && b.iter().all(u8::is_ascii_alphanumeric) && (b'1'..=b'6').contains(&b[2])
    })
}

/// Most unread charts kept one by one.
const MAX_LOST: usize = MAX_ERRORS;

/// The unread charts at `paths`, their places not yet known. Past
/// [`MAX_LOST`] the last stands for the rest, so it is anywhere.
fn lost_charts(mut paths: Vec<PathBuf>) -> Vec<LostChart> {
    paths.sort();
    paths.dedup();
    paths.truncate(MAX_LOST + 1);
    paths
        .into_iter()
        .map(|path| LostChart { path, bounds: None })
        .collect()
}

/// The chart folders that are not there, as unread charts, and those of
/// them known to have held no depths (raster charts only, or nothing),
/// which miss none.
fn gone_folders(
    dirs: &[PathBuf],
    opts: &ScanOptions,
    before: Option<&ListFile>,
) -> (Vec<LostChart>, Vec<PathBuf>) {
    let (mut lost, mut raster_only) = (Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    for d in dirs.iter().chain(&opts.folders_out) {
        let gone = opts.folders_out.contains(d)
            || match fs::read_dir(d) {
                Ok(mut entries) => entries.next().is_none() && !opts.may_be_empty.contains(d),
                Err(_) => true,
            };
        if !gone || !seen.insert(d) {
            continue;
        }
        match gone_folder(d, before) {
            Some(chart) => lost.push(chart),
            None => raster_only.push(d.clone()),
        }
    }
    (lost, raster_only)
}

/// The one entry that stands for chart folder `d` when it is not there:
/// where its depth charts lay, or anywhere. `None`: it held no depths.
fn gone_folder(d: &Path, before: Option<&ListFile>) -> Option<LostChart> {
    let anywhere = LostChart {
        path: d.to_path_buf(),
        bounds: None,
    };
    let Some(l) = before else {
        return Some(anywhere);
    };
    if l.raster_only.iter().any(|r| r == d) {
        return None;
    }
    let depths = l
        .records
        .iter()
        .filter(|r| r.path.starts_with(d))
        .filter(|r| matches!(r.kind, ChartKind::Enc | ChartKind::Cm93))
        .map(|r| Some(r.bounds))
        .chain(
            l.lost
                .iter()
                .filter(|c| c.path.starts_with(d))
                .map(|c| c.bounds),
        )
        .reduce(|a, b| Some(a?.union(&b?)));
    match depths {
        Some(bounds) => Some(LostChart {
            path: d.to_path_buf(),
            bounds,
        }),
        None if l.records.iter().any(|r| r.path.starts_with(d)) => None,
        None => Some(anywhere),
    }
}

/// Whether the list `l` knows of depths under `d`, or of charts there that
/// it could not read; or left `d` for that reason before.
fn held_depths(d: &Path, l: &ListFile) -> bool {
    let records = || l.records.iter().filter(|r| r.path.starts_with(d));
    records().any(|r| matches!(r.kind, ChartKind::Enc | ChartKind::Cm93))
        || l.lost.iter().any(|c| c.path.starts_with(d))
        || (l.dirs.iter().any(|x| x == d)
            && !l.raster_only.iter().any(|x| x == d)
            && records().next().is_none())
}

/// Where each chart with depths lay when last read, from a saved list.
fn places_of(records: &[Record], lost: &[LostChart]) -> HashMap<PathBuf, dhruva_core::Bounds> {
    let lost = lost
        .iter()
        .filter_map(|l| Some((l.path.clone(), l.bounds?)));
    let records = records
        .iter()
        .filter(|r| matches!(r.kind, ChartKind::Enc | ChartKind::Cm93))
        .map(|r| (r.path.clone(), r.bounds));
    lost.chain(records).collect()
}

/// What a folder entry is.
enum Kind {
    Dir,
    /// A file (or anything else that is not a folder), links followed.
    File(fs::Metadata),
    /// Could not be looked at (a dangling link).
    Other,
}

/// One entry of a folder.
struct Item {
    path: PathBuf,
    name: OsString,
    kind: Kind,
}

impl Item {
    /// One `stat` at most: none for a folder that is not a link.
    fn of(e: &fs::DirEntry) -> Item {
        let path = e.path();
        let kind = match e.file_type() {
            Ok(t) if t.is_dir() => Kind::Dir,
            Ok(t) if !t.is_symlink() => match e.metadata() {
                Ok(m) => Kind::File(m),
                Err(_) => Kind::Other,
            },
            // A link (or unknown): `metadata` follows it.
            _ => match fs::metadata(&path) {
                Ok(m) if m.is_dir() => Kind::Dir,
                Ok(m) => Kind::File(m),
                Err(_) => Kind::Other,
            },
        };
        Item {
            path,
            name: e.file_name(),
            kind,
        }
    }

    /// An entry the walk looks at (by name): `None` to pass it by.
    fn walked_name(&self) -> Option<&str> {
        let name = self.name.to_str()?;
        // macOS resource-fork companions.
        if name.starts_with("._") {
            return None;
        }
        // An import in progress (never shown until it is moved into place)
        // and the record an import leaves in a chart folder.
        if dhruva_core::names::is_work_dir(name) || name == dhruva_core::names::RECORD_NAME {
            return None;
        }
        Some(name)
    }
}

/// The fingerprint of a folder's entries (sorted by path).
fn fingerprint(items: &[Item]) -> u128 {
    let mut f = Fingerprint::new();
    for i in items {
        match &i.kind {
            Kind::Dir => f.add_dir(&i.name),
            Kind::File(m) => f.add_file(&i.name, m),
            Kind::Other => f.add_other(&i.name),
        }
    }
    f.finish()
}

/// `items` (sorted by path) hold a file named `name`.
fn has_file(items: &[Item], name: &str) -> bool {
    items
        .binary_search_by(|i| i.name.as_os_str().cmp(OsStr::new(name)))
        .is_ok_and(|at| matches!(items[at].kind, Kind::File(_)))
}

impl Walk<'_> {
    /// Record that `dir` could not be read (once per folder).
    fn fail(&mut self, dir: &Path, e: std::io::Error) {
        self.errors.push((dir.to_path_buf(), e.into()));
        *self.complete = false;
        // A chart folder itself that is not there is told as missing.
        if dir != self.top {
            self.lost.push(dir.to_path_buf());
        }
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
    match dir_id(dir) {
        Ok(id) => {
            if !w.seen.insert(id) {
                return;
            }
        }
        Err(e) => {
            w.fail(dir, e);
            return;
        }
    }
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => {
            w.fail(dir, e);
            return;
        }
    };
    // Every entry listed: only then can the folder be fingerprinted.
    let mut listed_all = true;
    let mut items: Vec<Item> = Vec::new();
    for ent in rd {
        match ent {
            Ok(e) => items.push(Item::of(&e)),
            Err(e) => {
                listed_all = false;
                w.fail(dir, e);
            }
        }
    }
    items.sort_by(|a, b| a.path.cmp(&b.path));
    // Only a folder with an eight-digit sub-folder can be a CM93 set: the
    // probe reads more, so most folders are spared it.
    let block_dir =
        |i: &Item| matches!(i.kind, Kind::Dir) && i.name.to_str().is_some_and(is_block_name);
    if (!listed_all || items.iter().any(block_dir))
        && looks_like_cm93_root(dir)
        && has_cm93_cell_files(dir)
    {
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
                    w.lost.push(dir.to_path_buf());
                    return;
                }
                // Not really a set: walk on.
                Ok(None) => {}
            }
        } else {
            w.lost.push(dir.to_path_buf());
            w.errors.push((
                dir.to_path_buf(),
                ChartError::Unsupported("CM93 set without its dictionary files".into()),
            ));
        }
    }
    let print = (listed_all && w.folders.is_some()).then(|| fingerprint(&items));

    // Unchanged since the list was saved: its charts and errors are the
    // list's. Its sub-folders have fingerprints of their own.
    let unchanged = match (&mut w.folders, print) {
        (Some(f), Some(print)) => f.saved.get(dir).filter(|s| s.print == print).map(|s| {
            (
                s.charts.clone(),
                s.errors.clone(),
                f.cache.clone(),
                f.failures.clone(),
            )
        }),
        _ => None,
    };
    if let (Some((charts, errors, cache, failures)), Some(print)) = (unchanged, print) {
        *w.skipped += 1;
        for rec in charts {
            let shapefile_basemap = rec.opener == Opener::ShapeBasemap;
            let c = ListedChart::new(rec, cache.clone(), failures.clone());
            cat.entries.push(Entry {
                source: Arc::new(c),
                shapefile_basemap,
                builtin: false,
            });
        }
        w.errors.extend(
            errors
                .iter()
                .map(|(p, m)| (p.clone(), ChartError::Saved(m.clone()))),
        );
        if let Some(f) = w.folders.as_deref_mut() {
            f.keep(dir, print, errors);
        }
        walk_sub_folders(&items, depth, cat, w);
        return;
    }
    *w.read += 1;
    let first_error = w.errors.len();

    let is_shp_dir = SHP_STEMS
        .iter()
        .any(|s| has_file(&items, &format!("basemap_{s}.shp")));
    let is_gshhs_dir = GSHHS_LETTERS
        .iter()
        .any(|l| has_file(&items, &format!("poly-{l}-1.dat")));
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

    // Files first, then sub-folders: the folder's own errors come
    // together, as an unchanged folder gives them.
    for item in &items {
        // A dangling link is simply skipped.
        if !matches!(item.kind, Kind::File(_)) || item.walked_name().is_none() {
            continue;
        }
        let p = &item.path;
        // A reader bug in one file must not stop the scan (or every launch).
        let opened = match catch_panic(|| Ok((w.open)(p))) {
            Ok(None) => continue,
            Ok(Some(r)) => r,
            Err(e) => Err(e),
        };
        match opened {
            Ok(source) => {
                update_issues(p, source.as_ref(), w.errors);
                cat.entries.push(Entry {
                    source,
                    shapefile_basemap: false,
                    builtin: false,
                });
            }
            Err(e) => w.errors.push((p.clone(), e)),
        }
    }
    if let (Some(f), Some(print)) = (w.folders.as_deref_mut(), print) {
        // Only lasting errors may stand for the files at the next start;
        // a folder with one that may pass is read again.
        let errors = &w.errors[first_error..];
        if errors.iter().all(|(_, e)| e.is_lasting()) {
            let own = ListFile::errors_of(errors);
            if own.len() == errors.len() {
                f.keep(dir, print, own);
            }
        }
    }
    walk_sub_folders(&items, depth, cat, w);
}

/// Walk the sub-folders among `items`.
fn walk_sub_folders(items: &[Item], depth: usize, cat: &mut Catalog, w: &mut Walk) {
    for item in items {
        if matches!(item.kind, Kind::Dir) && item.walked_name().is_some() {
            walk(&item.path, depth + 1, cat, w);
        }
    }
}

/// One entry in `errors` per update file of `source` (an ENC cell at
/// `path`) that could not be applied, was ignored or cancels the cell,
/// named by the update file.
fn update_issues(path: &Path, source: &dyn ChartSource, errors: &mut Vec<(PathBuf, ChartError)>) {
    errors.extend(issue_errors(path, source));
}

/// The entries [`update_issues`] makes. A chart from the saved list gives
/// those the list kept (it is not opened for them).
fn issue_errors(path: &Path, source: &dyn ChartSource) -> Vec<(PathBuf, ChartError)> {
    if let Some(rec) = source.listed() {
        return rec.issues();
    }
    let Some(enc) = source.as_vector() else {
        return Vec::new();
    };
    enc.meta()
        .update_issues
        .iter()
        .map(|issue| {
            let text = format!("{}: {}", issue.file, issue.message);
            let error = match issue.kind {
                UpdateIssueKind::Stale => ChartError::Corrupt(text),
                UpdateIssueKind::Ignored => ChartError::UpdateIgnored(text),
                UpdateIssueKind::Cancelled => ChartError::Cancelled(text),
            };
            (path.with_file_name(&issue.file), error)
        })
        .collect()
}

/// A file a scan may open as a chart (by its extension, any case).
fn is_chart_file(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["kap", "mbtiles", "000"]
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))
    })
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
