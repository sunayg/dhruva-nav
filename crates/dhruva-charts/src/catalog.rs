// SPDX-License-Identifier: GPL-3.0-or-later

//! Finds charts in the user's folders and picks the ones a tile needs.
//!
//! Stacking follows the idea in OpenCPN's quilt (`gui/src/quilt.cpp`): charts
//! are drawn coarse to fine so finer charts end up on top. Which charts a
//! zoom draws is decided in [`crate::quilt`].

use crate::basemap_gshhs::GshhsBasemap;
use crate::basemap_shp::ShapeBasemap;
use crate::bsb::BsbChart;
use crate::enc::EncChart;
use crate::error::{ChartError, catch_panic};
use crate::mbtiles::MbTilesChart;
use crate::quilt::{Quilt, QuiltSettings};
use crate::source::{ChartInfo, ChartKind, ChartSource};
use dhruva_core::{TileId, tile_bounds};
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
}

/// All charts found by a scan.
#[derive(Default)]
pub struct Catalog {
    entries: Vec<Entry>,
}

/// Where [`Catalog::scan_with_options`] keeps prepared ENC cells.
#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// Folder for prepared cells (`.dpc`). Only a cache: it is created if
    /// missing, and a cell still opens when it cannot be written.
    pub prepared_dir: PathBuf,
}

/// Result of [`Catalog::scan`]: the catalog plus every file that failed to open.
pub struct ScanReport {
    pub catalog: Catalog,
    pub errors: Vec<(PathBuf, ChartError)>,
}

fn has_file(dir: &Path, name: &str) -> bool {
    dir.join(name).is_file()
}

impl Catalog {
    /// Scan `dirs` recursively. A file that fails to open is reported in
    /// `errors` and scanning goes on.
    ///
    /// ENC cells are prepared in a new temporary folder (unique to this
    /// call, under the system temp folder), which is deleted when the scan
    /// returns: the opened cells are held in memory and no longer need it.
    /// Use [`Catalog::scan_with_options`] to keep prepared cells between
    /// runs.
    pub fn scan(dirs: &[PathBuf]) -> ScanReport {
        match tempfile::Builder::new()
            .prefix("dhruva-prepared-")
            .tempdir()
        {
            Ok(tmp) => Self::scan_with_options(
                dirs,
                &ScanOptions {
                    prepared_dir: tmp.path().to_path_buf(),
                },
            ),
            // No temp folder: cells are still read, only not cached (see
            // `EncChart::open`). A folder under a device file can never be
            // made, so nothing is left behind.
            Err(_) => Self::scan_with_options(
                dirs,
                &ScanOptions {
                    prepared_dir: PathBuf::from("/dev/null/dhruva-prepared"),
                },
            ),
        }
    }

    /// [`Catalog::scan`] with ENC cells prepared in `opts.prepared_dir`.
    pub fn scan_with_options(dirs: &[PathBuf], opts: &ScanOptions) -> ScanReport {
        let dir = opts.prepared_dir.clone();
        Self::scan_with(dirs, &move |p: &Path| Catalog::open_file(p, &dir))
    }

    /// Open one file as a chart by its extension; `None` if it is not a
    /// chart file. Only S-57 base cells (`.000`) are opened; update files
    /// (`.001` ...) are not charts. ENC cells are prepared in `prepared_dir`.
    #[doc(hidden)]
    pub fn open_file(
        p: &Path,
        prepared_dir: &Path,
    ) -> Option<Result<Arc<dyn ChartSource>, ChartError>> {
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        Some(match ext.as_deref() {
            Some("kap") => BsbChart::open(p).map(|c| Arc::new(c) as Arc<dyn ChartSource>),
            Some("mbtiles") => MbTilesChart::open(p).map(|c| Arc::new(c) as Arc<dyn ChartSource>),
            Some("000") => {
                EncChart::open(p, prepared_dir).map(|c| Arc::new(c) as Arc<dyn ChartSource>)
            }
            _ => return None,
        })
    }

    /// [`Catalog::scan`] with another way to open files. Test hook.
    #[doc(hidden)]
    pub fn scan_with(dirs: &[PathBuf], open: &FileOpener) -> ScanReport {
        let mut cat = Catalog::default();
        let mut errors = Vec::new();
        let mut seen = HashSet::new();
        for d in dirs {
            walk(d, 0, open, &mut cat, &mut errors, &mut seen);
        }
        // Stable order whatever the file system returned.
        cat.entries
            .sort_by(|a, b| a.source.info().path.cmp(&b.source.info().path));
        ScanReport {
            catalog: cat,
            errors,
        }
    }

    /// Add a chart that was opened elsewhere.
    pub fn add(&mut self, source: Arc<dyn ChartSource>) {
        self.entries.push(Entry {
            source,
            shapefile_basemap: false,
        });
    }

    pub fn charts(&self) -> Vec<&ChartInfo> {
        self.entries.iter().map(|e| e.source.info()).collect()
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
    /// when both kinds of base map exist.
    pub fn charts_for(&self, tile: TileId, quilt: &Quilt) -> Vec<Arc<dyn ChartSource>> {
        if tile.z > 22 || u64::from(tile.x) >= 1u64 << tile.z || u64::from(tile.y) >= 1u64 << tile.z
        {
            return Vec::new();
        }
        let tb = tile_bounds(tile);
        let have_shp = self.entries.iter().any(|e| e.shapefile_basemap);
        let candidates: Vec<Arc<dyn ChartSource>> = self
            .entries
            .iter()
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

fn walk(
    dir: &Path,
    depth: usize,
    open: &FileOpener,
    cat: &mut Catalog,
    errors: &mut Vec<(PathBuf, ChartError)>,
    seen: &mut HashSet<PathBuf>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    // Visit each real directory once (overlapping folders, symlink loops).
    match fs::canonicalize(dir) {
        Ok(c) => {
            if !seen.insert(c) {
                return;
            }
        }
        Err(e) => {
            errors.push((dir.to_path_buf(), e.into()));
            return;
        }
    }
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => {
            errors.push((dir.to_path_buf(), e.into()));
            return;
        }
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for ent in rd {
        match ent {
            Ok(e) => paths.push(e.path()),
            Err(e) => errors.push((dir.to_path_buf(), e.into())),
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
            }),
            Err(e) => errors.push((dir.to_path_buf(), e)),
        }
    }
    if is_gshhs_dir {
        match catch_panic(|| GshhsBasemap::open(dir)) {
            Ok(b) => cat.entries.push(Entry {
                source: Arc::new(b),
                shapefile_basemap: false,
            }),
            Err(e) => errors.push((dir.to_path_buf(), e)),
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
        // `metadata` follows symlinks; a dangling link is simply skipped.
        let Ok(meta) = fs::metadata(&p) else { continue };
        if meta.is_dir() {
            walk(&p, depth + 1, open, cat, errors, seen);
            continue;
        }
        // A reader bug in one file must not stop the scan (or every launch).
        let opened = match catch_panic(|| Ok(open(&p))) {
            Ok(None) => continue,
            Ok(Some(r)) => r,
            Err(e) => Err(e),
        };
        match opened {
            Ok(source) => cat.entries.push(Entry {
                source,
                shapefile_basemap: false,
            }),
            Err(e) => errors.push((p, e)),
        }
    }
}
