// SPDX-License-Identifier: GPL-3.0-or-later

//! A CM93 set as a chart source.
//!
//! A [`Cm93Set`] is one chart folder. It draws nothing itself: the engine
//! asks it for the cells of a tile ([`Cm93Set::cells_for`]) and draws them
//! through the S-52 pipeline, under every other chart.
//!
//! For a tile, the set starts at the level the zoom calls for and loads the
//! cells meeting the tile. If those cells do not cover the whole tile, it
//! goes on to the next coarser level, down to `Z`, so the finer cells sit
//! over the coarser ones. At most 64 cell files are read per tile.
//!
//! Cells are read through the shared [`PreparedCache`], keyed by (path,
//! offset version). A cell that cannot be read is reported once and never
//! read again. No lock is held while a cell is read.

use crate::enc::PreparedCache;
use crate::error::ChartError;
use crate::render::tile_fully_covered;
use crate::source::{ChartInfo, ChartKind, ChartSource};
use dhruva_cm93::{
    Cm93Error, Dictionary, Level, ReadContext, cell_rel_path, cells_meeting, level_for_zoom,
    read_cell, read_cell_file, shifted_ring,
};
use dhruva_core::{Bounds, ColourMode, LatLon, TileId, tile_bounds};
use dhruva_s57::{CM93_RANK, CellArea, PreparedCell};
use lru::LruCache;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Cell files read for one tile.
const MAX_FILES_PER_TILE: usize = 64;
/// Bad cells remembered by name.
const MAX_BAD_CELLS: usize = 1024;
/// File-exists answers remembered.
const MAX_NAME_ANSWERS: usize = 4096;
/// Data-area outlines remembered.
const MAX_AREAS: usize = 4096;
/// Southern and northern edge of the CM93 coverage band.
const BAND_SOUTH: f64 = -80.0;
const BAND_NORTH: f64 = 79.99999;

/// The cells for one tile.
pub struct Cm93Tile {
    /// Cells to draw, coarse to fine; within a level the base cell first,
    /// then its subcells in letter order.
    pub cells: Vec<(PathBuf, Arc<PreparedCell>)>,
    /// Cells that failed to load in this call, with the reason. Each bad
    /// cell appears once, in the first call that met it.
    pub newly_bad: Vec<(PathBuf, String)>,
    /// The tile needed more than 64 cell files; the coarsest were left out.
    pub capped: bool,
}

/// The cells for one tile from the finest level (see
/// [`Cm93Set::finest_cells_for`]).
pub struct FinestCells {
    /// Each cell with its level (0 the coarsest), coarse to fine.
    pub cells: Vec<(u8, PathBuf, Arc<PreparedCell>)>,
    /// Cells that failed to load in this call, with the reason.
    pub newly_bad: Vec<(PathBuf, String)>,
    /// Every cell of the tile that could not be read, now or before.
    pub bad: Vec<PathBuf>,
    /// The tile needed more than 64 cell files; the coarsest were left out.
    pub capped: bool,
}

type Offsets = Arc<HashMap<String, (f64, f64)>>;
type Names = LruCache<PathBuf, Option<PathBuf>>;

pub struct Cm93Set {
    info: ChartInfo,
    set_id: String,
    dict: Dictionary,
    cache: Arc<PreparedCache>,
    /// (block folder, level) to the folder as spelled on disk.
    folders: HashMap<(String, Level), PathBuf>,
    /// Offset version and the offsets of that version, changed together.
    offsets: Mutex<(u64, Offsets)>,
    /// Where each cell file is (`None`: no such file, or a bad one), by the
    /// path the cell has in a standard set.
    names: Mutex<Names>,
    bad: Mutex<HashSet<PathBuf>>,
    areas: Mutex<LruCache<String, CellArea>>,
    loads: AtomicU64,
    cap_logged: AtomicBool,
}

/// 0 for the coarsest level (`Z`) to 7 for the finest (`G`).
fn level_no(l: Level) -> u8 {
    Level::ALL
        .iter()
        .position(|x| *x == l)
        .map_or(0, |i| i as u8)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn lru_size(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap_or(NonZeroUsize::MIN)
}

fn chart_error(e: Cm93Error) -> ChartError {
    match e {
        Cm93Error::Io(e) => ChartError::Io(e),
        other => ChartError::Corrupt(other.to_string()),
    }
}

impl Cm93Set {
    /// Open the set in `root`, with its dictionaries in `dict_dir`. Only the
    /// dictionaries are read, and the root's block and level folders
    /// listed; no cell is read.
    pub fn open(
        root: &Path,
        dict_dir: &Path,
        cache: &Arc<PreparedCache>,
    ) -> Result<Cm93Set, ChartError> {
        let dict = Dictionary::load(dict_dir)
            .map_err(|_| ChartError::Corrupt("CM93 set without its dictionary files".into()))?;
        let mut folders = HashMap::new();
        for block in std::fs::read_dir(root)?.flatten() {
            let name = block.file_name().to_string_lossy().into_owned();
            if name.len() != 8 || !name.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            // An unreadable level folder is treated as having no cells.
            let Ok(levels) = std::fs::read_dir(block.path()) else {
                continue;
            };
            for l in levels.flatten() {
                let ln = l.file_name().to_string_lossy().into_owned();
                let mut chars = ln.chars();
                if let (Some(c), None) = (chars.next(), chars.next())
                    && let Some(level) = Level::from_letter(c)
                    && l.path().is_dir()
                {
                    folders.insert((name.clone(), level), l.path());
                }
            }
        }
        let normal = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let folder_name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        Ok(Cm93Set {
            info: ChartInfo {
                path: root.to_path_buf(),
                name: format!("CM93: {folder_name}"),
                kind: ChartKind::Cm93,
                bounds: Bounds {
                    south: BAND_SOUTH,
                    west: -180.0,
                    north: 80.0,
                    east: 180.0,
                },
                scale: CM93_RANK,
            },
            set_id: normal.to_string_lossy().into_owned(),
            dict,
            cache: cache.clone(),
            folders,
            offsets: Mutex::new((0, Arc::new(HashMap::new()))),
            names: Mutex::new(LruCache::new(lru_size(MAX_NAME_ANSWERS))),
            bad: Mutex::new(HashSet::new()),
            areas: Mutex::new(LruCache::new(lru_size(MAX_AREAS))),
            loads: AtomicU64::new(0),
            cap_logged: AtomicBool::new(false),
        })
    }

    pub fn root(&self) -> &Path {
        &self.info.path
    }

    /// The set's id: its root as the file system names it (links
    /// resolved). Area keys start with it and `|`.
    pub fn set_id(&self) -> &str {
        &self.set_id
    }

    /// Cells that could not be read so far (at most 1,024 are kept).
    pub fn bad_cells(&self) -> usize {
        lock(&self.bad).len()
    }

    /// Replace the offsets (area key to east, north metres) and bump the
    /// version: cells are reloaded under the new version.
    pub fn set_offsets(&self, offsets: HashMap<String, (f64, f64)>) {
        let mut g = lock(&self.offsets);
        g.0 += 1;
        g.1 = Arc::new(offsets);
    }

    /// How many areas have an offset now.
    pub fn offset_count(&self) -> usize {
        lock(&self.offsets).1.len()
    }

    pub fn offset_version(&self) -> u64 {
        lock(&self.offsets).0
    }

    /// Cell files read from disk so far (not counting memory hits).
    #[doc(hidden)]
    pub fn loads(&self) -> u64 {
        self.loads.load(Ordering::Relaxed)
    }

    /// The outline of data area `key` moved by (`east_m`, `north_m`), if a
    /// cell holding the area has been loaded.
    pub fn area_outline(&self, key: &str, east_m: f64, north_m: f64) -> Option<Vec<LatLon>> {
        let area = lock(&self.areas).get(key).cloned()?;
        Some(shifted_ring(&area, east_m, north_m))
    }

    /// Where the cell file is, in any of the spellings sets come in: upper
    /// or lower case, plain or `.xz`. Answers are remembered.
    fn find_file(&self, level: Level, index: u32, sub: char) -> Option<(PathBuf, PathBuf)> {
        let rel = cell_rel_path(index, level, sub);
        if let Some(a) = lock(&self.names).get(&rel) {
            return a.clone().map(|p| (rel.clone(), p));
        }
        let mut parts = rel.components().map(|c| c.as_os_str().to_string_lossy());
        let block = parts.next()?.into_owned();
        let _level = parts.next();
        let name = parts.next()?.into_owned();
        let found = self.folders.get(&(block, level)).and_then(|dir| {
            let lower = name.to_ascii_lowercase();
            [
                name.clone(),
                lower.clone(),
                format!("{name}.xz"),
                format!("{lower}.xz"),
            ]
            .iter()
            .map(|n| dir.join(n))
            .find(|p| p.is_file())
        });
        lock(&self.names).put(rel.clone(), found.clone());
        found.map(|p| (rel, p))
    }

    fn load(
        &self,
        path: &Path,
        level: Level,
        index: u32,
        sub: char,
        version: u64,
        offsets: &HashMap<String, (f64, f64)>,
    ) -> Result<Arc<PreparedCell>, ChartError> {
        self.cache.get_or_load(path, version, || {
            self.loads.fetch_add(1, Ordering::Relaxed);
            let bytes = read_cell_file(path).map_err(chart_error)?;
            let off = |k: &str| offsets.get(k).copied().unwrap_or((0.0, 0.0));
            let ctx = ReadContext {
                dict: &self.dict,
                level,
                cell_index: index,
                subcell: sub,
                set_id: &self.set_id,
                offsets: &off,
            };
            let cell = read_cell(&bytes, &ctx).map_err(chart_error)?;
            Ok(PreparedCell::new(cell.cell))
        })
    }

    /// Record a cell that failed to load. True if the caller should report
    /// it: not if it was already marked bad (another thread failed on it
    /// first).
    fn mark_bad(&self, path: &Path, rel: PathBuf) -> bool {
        let mut bad = lock(&self.bad);
        if bad.contains(path) {
            return false;
        }
        if bad.len() < MAX_BAD_CELLS {
            bad.insert(path.to_path_buf());
        } else {
            // With the bad set full, the file-name answers keep it from
            // being read again.
            lock(&self.names).put(rel, None);
        }
        true
    }

    fn note_areas(&self, cell: &PreparedCell) {
        let mut a = lock(&self.areas);
        for area in &cell.cell.areas {
            // `get` refreshes recency; a new area is added.
            if a.get(&area.key).is_none() {
                a.put(area.key.clone(), area.clone());
            }
        }
    }

    /// The cells to draw for `tile`, coarse to fine. `detail` is the user's
    /// chart detail setting (-5..=5).
    pub fn cells_for(&self, tile: TileId, detail: i8) -> Cm93Tile {
        self.cells_from(tile, level_for_zoom(tile.z, detail)).0
    }

    /// The cells of `tile` from the finest level, whatever the zoom: for a
    /// check that wants the best the set has, not what is drawn. Coarse to
    /// fine as in [`Cm93Set::cells_for`]. Each cell comes with its level, 0
    /// for the coarsest (`Z`) to 7 for the finest (`G`): the file's name is
    /// no guide (it may be lower case or packed as `.xz`).
    ///
    /// A cell that failed here for the first time is in `newly_bad`, as for
    /// [`Cm93Set::cells_for`]: only the first reader is told, so the caller
    /// must pass it on.
    pub fn finest_cells_for(&self, tile: TileId) -> FinestCells {
        let (t, ids, bad) = self.cells_from(tile, Level::G);
        FinestCells {
            cells: t
                .cells
                .into_iter()
                .zip(ids)
                .map(|((p, c), l)| (l, p, c))
                .collect(),
            newly_bad: t.newly_bad,
            bad,
            capped: t.capped,
        }
    }

    fn cells_from(&self, tile: TileId, first: Level) -> (Cm93Tile, Vec<u8>, Vec<PathBuf>) {
        // Version and offsets are read together: a cell loaded under this
        // version is cached under this version, even if a save comes midway.
        let (version, offsets) = {
            let g = lock(&self.offsets);
            (g.0, g.1.clone())
        };
        let bounds = tile_bounds(tile);
        let mut levels: Vec<Vec<(PathBuf, Arc<PreparedCell>)>> = Vec::new();
        // The level of each entry of `levels`, 0 for `Z` to 7 for `G`.
        let mut level_ids: Vec<u8> = Vec::new();
        let mut newly_bad = Vec::new();
        let mut bad = Vec::new();
        let mut files = 0usize;
        let mut capped = false;
        let mut level = Some(first);
        'levels: while let Some(l) = level {
            let mut here = Vec::new();
            for index in cells_meeting(&bounds, l) {
                for sub in std::iter::once('0').chain('A'..='Z') {
                    let Some((rel, path)) = self.find_file(l, index, sub) else {
                        if sub == '0' {
                            continue;
                        }
                        break;
                    };
                    if lock(&self.bad).contains(&path) {
                        bad.push(path);
                        continue;
                    }
                    if files >= MAX_FILES_PER_TILE {
                        capped = true;
                        levels.push(std::mem::take(&mut here));
                        level_ids.push(level_no(l));
                        break 'levels;
                    }
                    files += 1;
                    match self.load(&path, l, index, sub, version, &offsets) {
                        Ok(c) => {
                            self.note_areas(&c);
                            here.push((path, c));
                        }
                        Err(e) => {
                            bad.push(path.clone());
                            // Reported once, even if two threads fail on it.
                            if self.mark_bad(&path, rel) {
                                newly_bad.push((path, e.to_string()));
                            }
                        }
                    }
                }
            }
            levels.push(here);
            level_ids.push(level_no(l));
            let refs: Vec<&[Vec<LatLon>]> = levels
                .iter()
                .flatten()
                .map(|(_, c)| c.cell.coverage.as_slice())
                .collect();
            if !refs.is_empty() && tile_fully_covered(tile, &refs) {
                break;
            }
            level = l.coarser();
        }
        if capped && !self.cap_logged.swap(true, Ordering::Relaxed) {
            log::warn!(
                "CM93 set {}: a tile needs more than {MAX_FILES_PER_TILE} cell files; the coarsest are left out",
                self.info.path.display()
            );
        }
        let ids: Vec<u8> = levels
            .iter()
            .zip(&level_ids)
            .rev()
            .flat_map(|(cells, id)| std::iter::repeat_n(*id, cells.len()))
            .collect();
        (
            Cm93Tile {
                cells: levels.into_iter().rev().flatten().collect(),
                newly_bad,
                capped,
            },
            ids,
            bad,
        )
    }
}

impl ChartSource for Cm93Set {
    fn info(&self) -> &ChartInfo {
        &self.info
    }

    /// The whole coverage band.
    fn coverage(&self) -> Vec<Vec<LatLon>> {
        let p = |lat, lon| LatLon { lat, lon };
        vec![vec![
            p(BAND_SOUTH, -180.0),
            p(BAND_NORTH, -180.0),
            p(BAND_NORTH, 180.0),
            p(BAND_SOUTH, 180.0),
        ]]
    }

    fn as_cm93(&self) -> Option<&Cm93Set> {
        Some(self)
    }

    /// Nothing: CM93 is drawn from draw lists.
    fn render_into(
        &self,
        _tile: TileId,
        _mode: ColourMode,
        _canvas: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_cell_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        let dict = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict");
        let cache = PreparedCache::new(dir.path().join("prep"), 1 << 20);
        let set = Cm93Set::open(dir.path(), &dict, &cache).unwrap();
        let p = dir.path().join("x/E/00000000.E");
        // Two threads failing on the same cell: only the first reports it.
        assert!(set.mark_bad(&p, PathBuf::from("x")));
        assert!(!set.mark_bad(&p, PathBuf::from("x")));
        assert_eq!(set.bad_cells(), 1);
    }
}
