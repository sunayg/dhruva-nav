// SPDX-License-Identifier: GPL-3.0-or-later

//! MBTiles raster tile packs (SQLite). Rows are stored TMS (y up), so the
//! XYZ row `y` at zoom `z` is stored as `2^z - 1 - y`. Tiles above the
//! pack's highest zoom are drawn by magnifying the parent tile.

use crate::error::ChartError;
use crate::handles::{HandlePool, MBTILES_DBS, lock, next_chart_id};
use crate::source::{ChartInfo, ChartKind, ChartSource};
use dhruva_core::{Bounds, ColourMode, TileId, tile_bounds};
use image::{ImageReader, Limits};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// Scale denominator at zoom 0 (see `dhruva_core::zoom_for_scale`).
const Z0_SCALE: u32 = 559_082_264;
/// Same limit as the BSB reader: beyond it keeps all shifts in range.
const MAX_RENDER_ZOOM: u8 = 30;
/// Largest tile edge accepted when decoding.
const MAX_TILE_EDGE: u32 = 4096;
const MAX_LAT: f64 = 85.051_128_779_8;

/// Open databases shared by all MBTiles charts (`Connection` is `Send` but
/// not `Sync`, so each sits behind a mutex).
static DBS: LazyLock<HandlePool<Connection>> = LazyLock::new(|| HandlePool::new(MBTILES_DBS));

pub struct MbTilesChart {
    info: ChartInfo,
    max_zoom: u8,
    /// Key into the shared database handles.
    id: u64,
    path: PathBuf,
}

impl Drop for MbTilesChart {
    fn drop(&mut self) {
        DBS.remove(self.id);
    }
}

fn connect(path: &Path) -> Result<Connection, ChartError> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(sql_err)
}

fn sql_err(e: rusqlite::Error) -> ChartError {
    ChartError::Corrupt(format!("MBTiles database: {e}"))
}

fn world() -> Bounds {
    Bounds {
        south: -MAX_LAT,
        west: -180.0,
        north: MAX_LAT,
        east: 180.0,
    }
}

/// Metadata `bounds` is "west,south,east,north"; anything else is the world.
fn parse_bounds(s: &str) -> Bounds {
    let v: Vec<f64> = s
        .split(',')
        .filter_map(|p| p.trim().parse::<f64>().ok())
        .filter(|f| f.is_finite())
        .collect();
    if v.len() != 4 {
        return world();
    }
    let (w, s, e, n) = (v[0], v[1], v[2], v[3]);
    if s > n {
        return world();
    }
    Bounds {
        south: s.clamp(-MAX_LAT, MAX_LAT),
        west: w.clamp(-180.0, 180.0),
        north: n.clamp(-MAX_LAT, MAX_LAT),
        east: e.clamp(-180.0, 180.0),
    }
}

impl MbTilesChart {
    pub fn open(path: &Path) -> Result<MbTilesChart, ChartError> {
        // Report a missing/unreadable file as I/O, not as corruption.
        std::fs::File::open(path)?;
        // Closed again at the end: reads go through the shared handles.
        let db = connect(path)?;

        // First real read: fails with "not a database" on junk files.
        let mut meta = std::collections::HashMap::new();
        {
            let mut st = db
                .prepare("SELECT name, value FROM metadata")
                .map_err(sql_err)?;
            let rows = st
                .query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                })
                .map_err(sql_err)?;
            for row in rows {
                if let (k, Some(v)) = row.map_err(sql_err)? {
                    meta.insert(k, v);
                }
            }
        }
        // Must have a readable tiles table; zoom range of what is really there.
        let data_max: Option<i64> = db
            .query_row("SELECT max(zoom_level) FROM tiles", [], |r| r.get(0))
            .map_err(sql_err)?;
        db.prepare("SELECT tile_data FROM tiles WHERE zoom_level = ?1 AND tile_column = ?2 AND tile_row = ?3")
            .map_err(sql_err)?;

        // As OpenCPN does: trust metadata only where the tiles agree, so use the
        // more conservative of the two.
        let meta_max = meta
            .get("maxzoom")
            .and_then(|s| s.trim().parse::<i64>().ok());
        let max_zoom = match (meta_max, data_max) {
            (Some(m), Some(d)) => m.min(d),
            (Some(m), None) => m,
            (None, Some(d)) => d,
            (None, None) => 0,
        }
        .clamp(0, i64::from(MAX_RENDER_ZOOM)) as u8;

        let bounds = meta.get("bounds").map_or_else(world, |s| parse_bounds(s));
        let name = meta
            .get("name")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
        Ok(MbTilesChart {
            info: ChartInfo {
                path: path.to_path_buf(),
                name,
                kind: ChartKind::MbTiles,
                bounds,
                scale: Z0_SCALE >> max_zoom,
            },
            max_zoom,
            id: next_chart_id(),
            path: path.to_path_buf(),
        })
    }

    /// Raw image bytes of the XYZ tile `(z, x, y)`, if the pack has it.
    fn tile_blob(&self, z: u8, x: u32, y: u32) -> Result<Option<Vec<u8>>, ChartError> {
        let row = (1u64 << z) - 1 - u64::from(y);
        let db = DBS.get(self.id, || connect(&self.path))?;
        let db = lock(&db);
        let mut st = db
            .prepare_cached(
                "SELECT tile_data FROM tiles WHERE zoom_level = ?1 AND tile_column = ?2 AND tile_row = ?3",
            )
            .map_err(sql_err)?;
        st.query_row(rusqlite::params![z, x, row as i64], |r| {
            r.get::<_, Option<Vec<u8>>>(0)
        })
        .optional()
        .map(Option::flatten)
        .map_err(sql_err)
    }
}

fn decode(bytes: &[u8]) -> Result<image::RgbaImage, ChartError> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| ChartError::Corrupt(format!("tile: {e}")))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_TILE_EDGE);
    limits.max_image_height = Some(MAX_TILE_EDGE);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    reader
        .decode()
        .map(|i| i.to_rgba8())
        .map_err(|e| ChartError::Corrupt(format!("tile image: {e}")))
}

fn mul255(a: u32, b: u32) -> u32 {
    (a * b + 127) / 255
}

impl ChartSource for MbTilesChart {
    fn info(&self) -> &ChartInfo {
        &self.info
    }

    fn render_into(
        &self,
        tile: TileId,
        mode: ColourMode,
        canvas: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        if canvas.width() != 256 || canvas.height() != 256 {
            return Err(ChartError::Unsupported("canvas must be 256x256".into()));
        }
        if tile.z > MAX_RENDER_ZOOM {
            return Ok(());
        }
        let n = 1u32 << tile.z;
        if tile.x >= n || tile.y >= n || !self.info.bounds.intersects(&tile_bounds(tile)) {
            return Ok(());
        }
        // Overzoom: draw from the parent at the pack's highest zoom.
        let d = u32::from(tile.z.saturating_sub(self.max_zoom));
        let (sz, sx, sy) = (tile.z - d as u8, tile.x >> d, tile.y >> d);
        let Some(blob) = self.tile_blob(sz, sx, sy)? else {
            return Ok(());
        };
        let img = decode(&blob)?;
        let (w, h) = (img.width(), img.height());
        if w == 0 || h == 0 {
            return Ok(());
        }
        // The child covers a (w/2^d x h/2^d) window of the parent.
        let span = f64::from(1u32 << d);
        let (rw, rh) = (f64::from(w) / span, f64::from(h) / span);
        let sub = f64::from(tile.x & ((1 << d) - 1));
        let suby = f64::from(tile.y & ((1 << d) - 1));
        let (ox, oy) = (sub * rw, suby * rh);
        let src = img.as_raw();
        let night = mode == ColourMode::Night;
        let data = canvas.data_mut();
        for py in 0..256usize {
            let iy = ((oy + (py as f64 + 0.5) * rh / 256.0) as u32).min(h - 1);
            for pxl in 0..256usize {
                let ix = ((ox + (pxl as f64 + 0.5) * rw / 256.0) as u32).min(w - 1);
                let s = ((iy * w + ix) * 4) as usize;
                let (mut r, mut g, mut b, a) = (
                    u32::from(src[s]),
                    u32::from(src[s + 1]),
                    u32::from(src[s + 2]),
                    u32::from(src[s + 3]),
                );
                if a == 0 {
                    continue;
                }
                if night {
                    (r, g, b) = ((r + 2) / 4, (g + 2) / 4, (b + 2) / 4);
                }
                let o = (py * 256 + pxl) * 4;
                let px = &mut data[o..o + 4];
                if a == 255 {
                    px.copy_from_slice(&[r as u8, g as u8, b as u8, 255]);
                } else {
                    // Premultiplied source-over.
                    let inv = 255 - a;
                    px[0] = (mul255(r, a) + mul255(u32::from(px[0]), inv)) as u8;
                    px[1] = (mul255(g, a) + mul255(u32::from(px[1]), inv)) as u8;
                    px[2] = (mul255(b, a) + mul255(u32::from(px[2]), inv)) as u8;
                    px[3] = (a + mul255(u32::from(px[3]), inv)) as u8;
                }
            }
        }
        Ok(())
    }
}
