// SPDX-License-Identifier: GPL-3.0-or-later

//! S-57 ENC base cells (`*.000`) as charts.
//!
//! An ENC takes part in the catalog and the quilt like a KAP, but draws
//! nothing into raster tiles: it is drawn from S-52 draw lists (see
//! `dhruva-s52`). The cell is read through its prepared copy (`.dpc`) in a
//! cache folder and held in memory.
//!
//! Coverage is the outer rings of the cell's `M_COVR` (`CATCOV=1`) areas;
//! holes in them are not handled yet. A cell with no such area covers its
//! bounds rectangle.

use crate::error::{ChartError, catch_panic};
use crate::source::{ChartInfo, ChartKind, ChartSource, bounds_ring};
use dhruva_core::{ColourMode, LatLon, TileId};
use dhruva_s57::{PreparedCell, S57Error, open_prepared};
use std::path::Path;

/// Scale used for a cell that gives none (as a KAP without `SC`).
const NO_SCALE: u32 = 100_000_000;

pub struct EncChart {
    info: ChartInfo,
    prepared: PreparedCell,
}

impl From<S57Error> for ChartError {
    fn from(e: S57Error) -> Self {
        match e {
            S57Error::Io(e) => ChartError::Io(e),
            S57Error::Corrupt(m) => ChartError::Corrupt(m),
            S57Error::Unsupported(m) => ChartError::Unsupported(m),
        }
    }
}

impl EncChart {
    /// Open the base cell at `path`, through its prepared copy in
    /// `cache_dir` (made there if missing or stale; a folder that cannot be
    /// written only costs the next open some time).
    pub fn open(path: &Path, cache_dir: &Path) -> Result<EncChart, ChartError> {
        let prepared = catch_panic(|| Ok(open_prepared(path, cache_dir)?))?;
        let cell = &prepared.cell;
        let name = if cell.name.is_empty() {
            path.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            cell.name.clone()
        };
        Ok(EncChart {
            info: ChartInfo {
                path: path.to_path_buf(),
                name,
                kind: ChartKind::Enc,
                bounds: cell.bounds,
                scale: if cell.compilation_scale == 0 {
                    NO_SCALE
                } else {
                    cell.compilation_scale
                },
            },
            prepared,
        })
    }

    /// The cell and its feature index.
    pub fn prepared(&self) -> &PreparedCell {
        &self.prepared
    }
}

impl ChartSource for EncChart {
    fn info(&self) -> &ChartInfo {
        &self.info
    }

    fn coverage(&self) -> Vec<Vec<LatLon>> {
        let rings: Vec<Vec<LatLon>> = self
            .prepared
            .cell
            .coverage
            .iter()
            .filter(|r| r.len() >= 3)
            .cloned()
            .collect();
        if rings.is_empty() {
            vec![bounds_ring(&self.info.bounds)]
        } else {
            rings
        }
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
