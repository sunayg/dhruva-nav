// SPDX-License-Identifier: GPL-3.0-or-later

//! The world base map that ships inside the app: Natural Earth land
//! (public domain) at 1:110m and 1:50m, so a new install with no charts shows
//! the coastlines instead of an empty screen.
//!
//! The shapefile reader works on files, so the embedded bytes are written to
//! a folder the app owns (a missing or damaged file is written again) and the
//! reader opens that folder. The files are small (about 1.1 MB). Where they
//! came from is in `data/naturalearth/README.md`.

use crate::basemap_shp::ShapeBasemap;
use crate::error::ChartError;
use crate::source::{ChartInfo, ChartSource};
use dhruva_core::{Bounds, ColourMode, LatLon, TileId};
use std::fs;
use std::io::Write;
use std::path::Path;

const FILES: [(&str, &[u8]); 4] = [
    (
        "basemap_crude_10x10.shp",
        include_bytes!("../data/naturalearth/basemap_crude_10x10.shp"),
    ),
    (
        "basemap_crude_10x10.shx",
        include_bytes!("../data/naturalearth/basemap_crude_10x10.shx"),
    ),
    (
        "basemap_low.shp",
        include_bytes!("../data/naturalearth/basemap_low.shp"),
    ),
    (
        "basemap_low.shx",
        include_bytes!("../data/naturalearth/basemap_low.shx"),
    ),
];

/// The built-in base map: a [`ShapeBasemap`] over the written files, with
/// its own name.
pub struct BuiltinBasemap {
    inner: ShapeBasemap,
    info: ChartInfo,
}

/// Write the embedded files into `dir` (created if missing; a file that is
/// missing or differs is replaced) and open them as a base map.
pub fn open(dir: &Path) -> Result<BuiltinBasemap, ChartError> {
    fs::create_dir_all(dir)?;
    for (name, bytes) in FILES {
        let path = dir.join(name);
        if fs::read(&path).is_ok_and(|have| have == bytes) {
            continue;
        }
        // Write beside, then rename: a kill mid-write leaves the old file or
        // none, never half of the new one under the real name. The file
        // beside has a name of its own, so two opens at once (the start's
        // base map and a scan) do not take each other's file.
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        f.write_all(bytes)?;
        f.as_file().sync_all()?;
        f.persist(&path).map_err(|e| e.error)?;
    }
    let inner = ShapeBasemap::open(dir)?;
    let mut info = inner.info().clone();
    info.name = "Base map (Natural Earth)".into();
    Ok(BuiltinBasemap { inner, info })
}

impl ChartSource for BuiltinBasemap {
    fn info(&self) -> &ChartInfo {
        &self.info
    }

    fn land_in(&self, bounds: &Bounds) -> Vec<Vec<Vec<LatLon>>> {
        self.inner.land_in(bounds)
    }

    fn render_into(
        &self,
        tile: TileId,
        mode: ColourMode,
        canvas: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        self.inner.render_into(tile, mode, canvas)
    }
}
