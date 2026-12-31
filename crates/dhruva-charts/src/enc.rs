// SPDX-License-Identifier: GPL-3.0-or-later

//! S-57 ENC base cells (`*.000`) as charts.
//!
//! An ENC takes part in the catalog and the quilt like a KAP, but draws
//! nothing into raster tiles: it is drawn from S-52 draw lists (see
//! `dhruva-s52`).
//!
//! An [`EncChart`] keeps only the cell's metadata ([`CellMeta`]: name,
//! scale, bounds, coverage, update problems), which a scan reads from the
//! head of its prepared copy (`.dpc`) without decoding the features. The
//! cell itself is read through the `.dpc` when drawn, into a
//! [`PreparedCache`] shared by all cells of a scan and bounded by
//! estimated bytes (ruling R21): large chart sets do not all sit in memory.
//!
//! Coverage is the cell's [`S57Cell::coverage`](dhruva_s57::S57Cell):
//! rings read even-odd, so holes in the `M_COVR` (`CATCOV=1`) areas and
//! `CATCOV=2` areas inside them are not covered. A cell with no `CATCOV=1`
//! area covers its bounds rectangle.

use crate::error::{ChartError, catch_panic};
use crate::source::{CellEdition, ChartInfo, ChartKind, ChartSource, bounds_ring};
use dhruva_core::{ColourMode, LatLon, TileId};
use dhruva_s57::{CellMeta, PreparedCell, S57Error, UpdateIssueKind, open_prepared, prepared_meta};
use lru::LruCache;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Default budget of a [`PreparedCache`]: 256 MiB.
pub const PREPARED_CACHE_BYTES: usize = 256 << 20;

impl From<S57Error> for ChartError {
    fn from(e: S57Error) -> Self {
        match e {
            S57Error::Io(e) => ChartError::Io(e),
            S57Error::Corrupt(m) => ChartError::Corrupt(m),
            S57Error::Unsupported(m) => ChartError::Unsupported(m),
        }
    }
}

/// `e` with the file name of `path` in its message.
fn named(path: &Path, e: ChartError) -> ChartError {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    match e {
        ChartError::Io(e) => ChartError::Io(std::io::Error::new(e.kind(), format!("{name}: {e}"))),
        ChartError::Corrupt(m) => ChartError::Corrupt(format!("{name}: {m}")),
        ChartError::UnsupportedProjection(m) => {
            ChartError::UnsupportedProjection(format!("{name}: {m}"))
        }
        ChartError::Unsupported(m) => ChartError::Unsupported(format!("{name}: {m}")),
        ChartError::UpdateIgnored(m) => ChartError::UpdateIgnored(format!("{name}: {m}")),
        ChartError::Cancelled(m) => ChartError::Cancelled(format!("{name}: {m}")),
        ChartError::Panicked(m) => ChartError::Panicked(format!("{name}: {m}")),
        ChartError::PartlyDamaged(e) => ChartError::PartlyDamaged(Box::new(named(path, *e))),
        // Already as reported, the name included.
        ChartError::Saved(m) => ChartError::Saved(m),
        ChartError::Missing(p) => ChartError::Missing(p),
        ChartError::NoAccess(p) => ChartError::NoAccess(p),
    }
}

struct Held {
    lru: LruCache<(PathBuf, u64), (Arc<PreparedCell>, usize)>,
    bytes: usize,
}

/// Prepared cells in memory, least recently used dropped first, holding at
/// most `budget_bytes` by [`PreparedCell::estimated_bytes`]. Safe to share
/// between threads. A cell larger than the whole budget is loaded for its
/// caller but not kept.
pub struct PreparedCache {
    dir: PathBuf,
    budget: usize,
    held: Mutex<Held>,
    /// A temporary prepared-cell folder, deleted with the cache.
    _tmp: Option<tempfile::TempDir>,
}

impl PreparedCache {
    /// A cache keeping prepared copies (`.dpc`) in `dir`.
    pub fn new(dir: PathBuf, budget_bytes: usize) -> Arc<PreparedCache> {
        Arc::new(PreparedCache {
            dir,
            budget: budget_bytes,
            held: Mutex::new(Held {
                lru: LruCache::unbounded(),
                bytes: 0,
            }),
            _tmp: None,
        })
    }

    /// A cache whose prepared copies go in `tmp`, which lives (and is
    /// deleted) with the cache.
    pub(crate) fn in_temp_dir(tmp: tempfile::TempDir, budget_bytes: usize) -> Arc<PreparedCache> {
        Arc::new(PreparedCache {
            dir: tmp.path().to_path_buf(),
            budget: budget_bytes,
            held: Mutex::new(Held {
                lru: LruCache::unbounded(),
                bytes: 0,
            }),
            _tmp: Some(tmp),
        })
    }

    /// Folder of the prepared copies.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn budget_bytes(&self) -> usize {
        self.budget
    }

    /// Estimated bytes of the cells held now.
    pub fn held_bytes(&self) -> usize {
        self.lock().bytes
    }

    /// Cells held now.
    pub fn held_cells(&self) -> usize {
        self.lock().lru.len()
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The cell at `path`, from memory or loaded (through its `.dpc`). An
    /// error names the file; a reader panic is an error.
    pub fn get(&self, path: &Path) -> Result<Arc<PreparedCell>, ChartError> {
        self.get_or_load(path, 0, || Ok(open_prepared(path, &self.dir)?))
    }

    /// The cell at (`path`, `version`), from memory or built by `load`.
    /// The version is part of the key: a cell rebuilt under a new version
    /// (a CM93 offset change) is a different entry, and old versions age
    /// out by the byte budget like any other. `load` runs without the lock
    /// held; an error names the file and a panic in `load` is an error.
    pub fn get_or_load(
        &self,
        path: &Path,
        version: u64,
        load: impl FnOnce() -> Result<PreparedCell, ChartError>,
    ) -> Result<Arc<PreparedCell>, ChartError> {
        let key = (path.to_path_buf(), version);
        if let Some((cell, _)) = self.lock().lru.get(&key) {
            return Ok(cell.clone());
        }
        // Loaded without the lock held: other cells stay usable meanwhile.
        let cell = catch_panic(load).map_err(|e| named(path, e))?;
        let cell = Arc::new(cell);
        let bytes = cell.estimated_bytes();
        if bytes <= self.budget {
            let mut h = self.lock();
            // Another thread may have loaded it meanwhile.
            if let Some((_, old)) = h.lru.put(key, (cell.clone(), bytes)) {
                h.bytes -= old;
            }
            h.bytes += bytes;
            while h.bytes > self.budget {
                match h.lru.pop_lru() {
                    Some((_, (_, b))) => h.bytes -= b,
                    None => break,
                }
            }
        }
        Ok(cell)
    }
}

pub struct EncChart {
    info: ChartInfo,
    coverage: Vec<Vec<LatLon>>,
    cache: Arc<PreparedCache>,
    meta: CellMeta,
}

impl EncChart {
    /// Open the base cell at `path`, through its prepared copy in
    /// `cache_dir` (made there if missing or stale; a folder that cannot be
    /// written only costs the next load some time), with a cache of its own.
    pub fn open(path: &Path, cache_dir: &Path) -> Result<EncChart, ChartError> {
        Self::open_in(
            path,
            &PreparedCache::new(cache_dir.to_path_buf(), PREPARED_CACHE_BYTES),
        )
    }

    /// Open the base cell at `path` for the shared `cache`. Only the
    /// cell's metadata is read (from the head of its `.dpc` when that is
    /// fresh, else the cell is prepared first): the cell itself is loaded
    /// into `cache` when it is drawn. An error names the file; a reader
    /// panic is an error.
    pub fn open_in(path: &Path, cache: &Arc<PreparedCache>) -> Result<EncChart, ChartError> {
        let meta =
            catch_panic(|| Ok(prepared_meta(path, cache.dir())?)).map_err(|e| named(path, e))?;
        let name = if meta.name.is_empty() {
            path.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            meta.name.clone()
        };
        let mut coverage: Vec<Vec<LatLon>> = meta
            .coverage
            .iter()
            .filter(|r| r.len() >= 3)
            .cloned()
            .collect();
        // A cell too wide for a coverage ring covers nothing: no mask, and
        // it never wins over a raster or a coarser cell by coverage.
        if coverage.is_empty() && !meta.covers_nothing {
            coverage.push(bounds_ring(&meta.bounds));
        }
        Ok(EncChart {
            info: ChartInfo {
                path: path.to_path_buf(),
                name,
                kind: ChartKind::Enc,
                bounds: meta.bounds,
                // 0 (not given) is S57Cell::NO_SCALE, as in the builder.
                scale: meta.scale(),
            },
            coverage,
            cache: cache.clone(),
            meta,
        })
    }

    /// The cell and its feature index, loaded if not in memory. A cell
    /// that can no longer be read (moved, damaged) is an error naming its
    /// file; callers skip it.
    pub fn prepared(&self) -> Result<Arc<PreparedCell>, ChartError> {
        self.cache.get(&self.info.path)
    }

    /// The cell's metadata as the scan read it: edition, update, sources
    /// and the update files that could not be applied.
    pub fn meta(&self) -> &CellMeta {
        &self.meta
    }

    /// The cache this cell is loaded into.
    pub fn cache(&self) -> &Arc<PreparedCache> {
        &self.cache
    }
}

impl ChartSource for EncChart {
    fn info(&self) -> &ChartInfo {
        &self.info
    }

    fn cell_edition(&self) -> Option<CellEdition> {
        let cancelled = self
            .meta
            .update_issues
            .iter()
            .any(|i| i.kind == UpdateIssueKind::Cancelled);
        Some(CellEdition {
            edition: self.meta.edition,
            cancelled,
            update: self.meta.update,
        })
    }

    fn coverage(&self) -> Vec<Vec<LatLon>> {
        self.coverage.clone()
    }

    fn as_vector(&self) -> Option<&EncChart> {
        Some(self)
    }

    /// Nothing: vector charts are drawn from draw lists.
    fn render_into(
        &self,
        _tile: TileId,
        _mode: ColourMode,
        _canvas: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        Ok(())
    }
}
