// SPDX-License-Identifier: GPL-3.0-or-later

//! MBTiles raster tile packs (SQLite). Rows are stored TMS (y up), so the
//! XYZ row `y` at zoom `z` is stored as `2^z - 1 - y`.
//!
//! A tile is drawn from the nearest zoom level the pack holds: a coarser
//! level is magnified (overzoom), a finer one is shrunk with a box filter
//! from up to 2^d x 2^d child tiles, d <= `MAX_ZOOM_GAP` (underzoom). OpenCPN
//! (`gui/src/mbtiles/mbtiles.cpp`) likewise clamps the zoom it draws to the
//! pack's lowest level and lets the GPU shrink those tiles, and stops
//! drawing at about 20x underscale. If the nearest level has no tile here,
//! the next nearest is tried, as OpenCPN's coarse-to-fine layers fill gaps.

use crate::error::ChartError;
use crate::handles::{HandlePool, MBTILES_DBS, lock, next_chart_id};
use crate::source::{ChartInfo, ChartKind, ChartSource, MAX_ZOOM_GAP};
use dhruva_core::{Bounds, ColourMode, TileId, tile_bounds};
use image::{ImageReader, Limits};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, OnceLock};

/// Scale denominator at zoom 0 (see `dhruva_core::zoom_for_scale`).
const Z0_SCALE: u32 = 559_082_264;
/// Same limit as the BSB reader: beyond it keeps all shifts in range.
const MAX_RENDER_ZOOM: u8 = 30;
/// Largest tile edge accepted when decoding.
const MAX_TILE_EDGE: u32 = 4096;
const MAX_LAT: f64 = 85.051_128_779_8;
/// Most image bytes read from the database for one underzoomed tile.
const MAX_UNDERZOOM_BYTES: usize = 64 << 20;
/// Most pixels decoded for one underzoomed tile (256 tiles of 512 x 512).
const MAX_UNDERZOOM_PIXELS: u64 = 256 * 512 * 512;

/// Open databases shared by all MBTiles charts (`Connection` is `Send` but
/// not `Sync`, so each sits behind a mutex).
static DBS: LazyLock<HandlePool<Connection>> = LazyLock::new(|| HandlePool::new(MBTILES_DBS));

pub struct MbTilesChart {
    info: ChartInfo,
    /// Zoom levels that hold tiles, ascending.
    levels: Vec<u8>,
    /// Key into the shared database handles.
    id: u64,
    /// Tile count as OpenCPN takes it, counted on first use.
    tile_count: OnceLock<Option<u64>>,
    path: PathBuf,
    /// Metadata `type` is `overlay` (any case).
    overlay: bool,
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
    use rusqlite::ErrorCode::*;
    let msg = format!("MBTiles database: {e}");
    match e.sqlite_error_code() {
        // May pass: the file is not at fault.
        Some(
            DatabaseBusy | DatabaseLocked | CannotOpen | SystemIoFailure | PermissionDenied
            | OutOfMemory | DiskFull,
        ) => ChartError::Io(std::io::Error::other(msg)),
        _ => ChartError::Corrupt(msg),
    }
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
        let (data_min, data_max): (Option<i64>, Option<i64>) = db
            .query_row(
                "SELECT min(zoom_level), max(zoom_level) FROM tiles",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(sql_err)?;
        db.prepare("SELECT tile_data FROM tiles WHERE zoom_level = ?1 AND tile_column = ?2 AND tile_row = ?3")
            .map_err(sql_err)?;

        // As OpenCPN does: trust metadata only where the tiles agree, so use the
        // more conservative of the two.
        let meta_zoom = |k: &str| meta.get(k).and_then(|s| s.trim().parse::<i64>().ok());
        let (meta_min, meta_max) = (meta_zoom("minzoom"), meta_zoom("maxzoom"));
        let max_zoom = match (meta_max, data_max) {
            (Some(m), Some(d)) => m.min(d),
            (Some(m), None) => m,
            (None, Some(d)) => d,
            (None, None) => 0,
        }
        .clamp(0, i64::from(MAX_RENDER_ZOOM)) as u8;
        let levels = match (data_min, data_max) {
            (Some(dmin), Some(dmax)) => {
                let lo = meta_min.map_or(dmin, |m| m.max(dmin));
                let hi = meta_max.map_or(dmax, |m| m.min(dmax));
                // Metadata that contradicts the tiles: use the tiles.
                let (lo, hi) = if lo > hi { (dmin, dmax) } else { (lo, hi) };
                zoom_levels(&db, lo, hi)?
            }
            _ => Vec::new(),
        };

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
            levels,
            id: next_chart_id(),
            tile_count: OnceLock::new(),
            path: path.to_path_buf(),
            overlay: meta
                .get("type")
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("overlay")),
        })
    }

    /// How much of `tile` level `l` can draw, looking only at which tiles
    /// are there: `None` nothing, else whether it covers all of it.
    fn presence(&self, tile: TileId, l: u8) -> Result<Option<bool>, ChartError> {
        let (x0, y0, k) = if l <= tile.z {
            let d = tile.z - l;
            (i64::from(tile.x >> d), i64::from(tile.y >> d), 1)
        } else {
            let d = l - tile.z;
            (i64::from(tile.x) << d, i64::from(tile.y) << d, 1i64 << d)
        };
        let n = 1i64 << l;
        let db = DBS.get(self.id, || connect(&self.path))?;
        let db = lock(&db);
        let mut st = db
            .prepare_cached(
                "SELECT count(*) FROM tiles WHERE zoom_level = ?1 AND tile_column >= ?2 \
                 AND tile_column <= ?3 AND tile_row >= ?4 AND tile_row <= ?5 \
                 AND tile_data IS NOT NULL",
            )
            .map_err(sql_err)?;
        let found: i64 = st
            .query_row(
                rusqlite::params![l, x0, x0 + k - 1, n - y0 - k, n - 1 - y0],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        Ok((found > 0).then_some(found >= k * k))
    }

    /// The coarsest level that would draw into `tile`, choosing as
    /// `render_into` does: the nearest level with a tile there and, if that
    /// covers only part of it, the coarser one drawn under it.
    fn coarsest_used(&self, tile: TileId) -> Result<Option<u8>, ChartError> {
        let levels = self.candidate_levels(tile.z);
        for (i, &l) in levels.iter().enumerate() {
            let Some(complete) = self.presence(tile, l)? else {
                continue;
            };
            if !complete {
                for &u in levels[i + 1..].iter().filter(|&&u| u < l) {
                    if self.presence(tile, u)?.is_some() {
                        return Ok(Some(u));
                    }
                }
            }
            return Ok(Some(l));
        }
        Ok(None)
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

/// The zoom levels in `lo..=hi` that hold tiles, one indexed lookup per
/// level found (at most 31), not a scan of the whole table.
fn zoom_levels(db: &Connection, lo: i64, hi: i64) -> Result<Vec<u8>, ChartError> {
    let hi = hi.min(i64::from(MAX_RENDER_ZOOM));
    let mut st = db
        .prepare("SELECT min(zoom_level) FROM tiles WHERE zoom_level >= ?1 AND zoom_level <= ?2")
        .map_err(sql_err)?;
    let mut out = Vec::new();
    let mut from = lo.max(0);
    while from <= hi {
        let next: Option<i64> = st.query_row([from, hi], |r| r.get(0)).map_err(sql_err)?;
        let Some(z) = next else { break };
        out.push(z as u8);
        from = z + 1;
    }
    Ok(out)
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

/// One 256 x 256 tile's worth of premultiplied RGBA, before blending.
type Layer = Vec<[u8; 4]>;

/// Why a zoom level could not be drawn into a tile.
enum LevelError {
    /// A tile image is damaged: drawing again gives the same.
    Damaged(ChartError),
    /// Reading the database failed (may work next time).
    Failed(ChartError),
}

impl From<ChartError> for LevelError {
    fn from(e: ChartError) -> Self {
        LevelError::Failed(e)
    }
}

/// First error of each kind met while drawing one tile.
#[derive(Default)]
struct Errs {
    damaged: Option<ChartError>,
    failed: Option<ChartError>,
}

impl Errs {
    fn note(&mut self, e: LevelError) {
        match e {
            LevelError::Damaged(e) => self.damaged(Some(e)),
            LevelError::Failed(e) => {
                self.failed.get_or_insert(e);
            }
        }
    }

    fn damaged(&mut self, e: Option<ChartError>) {
        if let Some(e) = e {
            self.damaged.get_or_insert(e);
        }
    }

    /// A read failure first (worth retrying), then damaged data.
    fn result(self) -> Result<(), ChartError> {
        match (self.failed, self.damaged) {
            (Some(e), _) => Err(e),
            (None, Some(e)) => Err(ChartError::PartlyDamaged(Box::new(e))),
            (None, None) => Ok(()),
        }
    }
}

/// A tile drawn from one zoom level of the pack.
struct Drawn {
    layer: Layer,
    /// Every source tile was found and decoded (always so when magnifying).
    complete: bool,
    /// First child that failed to decode, reported after drawing the rest.
    err: Option<ChartError>,
}

fn empty_layer() -> Layer {
    vec![[0; 4]; 256 * 256]
}

/// Source-over `layer` onto `canvas`; Dusk (x 0.8) and Night (x 0.3) dim the
/// colours. The layer is premultiplied, so only the colour channels scale.
fn blend(layer: &[[u8; 4]], mode: ColourMode, canvas: &mut tiny_skia::Pixmap) {
    // Tenths: Day 10, Dusk 8, Night 3.
    let tenths: u32 = match mode {
        ColourMode::Day => 10,
        ColourMode::Dusk => 8,
        ColourMode::Night => 3,
    };
    for (px, &[r, g, b, a]) in canvas
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(layer)
    {
        if a == 0 {
            continue;
        }
        let (mut r, mut g, mut b, a) = (u32::from(r), u32::from(g), u32::from(b), u32::from(a));
        if tenths != 10 {
            let dim = |c: u32| (c * tenths + 5) / 10;
            (r, g, b) = (dim(r), dim(g), dim(b));
        }
        if a == 255 {
            px.copy_from_slice(&[r as u8, g as u8, b as u8, 255]);
        } else {
            let inv = 255 - a;
            px[0] = (r + mul255(u32::from(px[0]), inv)) as u8;
            px[1] = (g + mul255(u32::from(px[1]), inv)) as u8;
            px[2] = (b + mul255(u32::from(px[2]), inv)) as u8;
            px[3] = (a + mul255(u32::from(px[3]), inv)) as u8;
        }
    }
}

impl MbTilesChart {
    /// Levels to draw `z` from, nearest first; on a tie the coarser one
    /// (one decode instead of many). Finer levels only within `MAX_ZOOM_GAP`.
    fn candidate_levels(&self, z: u8) -> Vec<u8> {
        let mut c: Vec<u8> = self
            .levels
            .iter()
            .copied()
            .filter(|&l| l <= z || l - z <= MAX_ZOOM_GAP)
            .collect();
        c.sort_by_key(|&l| (l.abs_diff(z), l));
        c
    }

    /// Overzoom: magnify the ancestor of `tile` at level `l <= tile.z`.
    /// `Ok(None)` if the pack has no such tile.
    fn overzoom(&self, tile: TileId, l: u8) -> Result<Option<Layer>, LevelError> {
        let d = u32::from(tile.z - l);
        let Some(blob) = self.tile_blob(l, tile.x >> d, tile.y >> d)? else {
            return Ok(None);
        };
        let img = decode(&blob).map_err(LevelError::Damaged)?;
        let (w, h) = (img.width(), img.height());
        let mut layer = empty_layer();
        if w == 0 || h == 0 {
            return Ok(Some(layer));
        }
        // The tile covers a (w/2^d x h/2^d) window of the ancestor.
        let span = f64::from(1u32 << d);
        let (rw, rh) = (f64::from(w) / span, f64::from(h) / span);
        let mask = (1u32 << d) - 1;
        let (ox, oy) = (f64::from(tile.x & mask) * rw, f64::from(tile.y & mask) * rh);
        let src = img.as_raw();
        for py in 0..256usize {
            let iy = ((oy + (py as f64 + 0.5) * rh / 256.0) as u32).min(h - 1);
            for pxl in 0..256usize {
                let ix = ((ox + (pxl as f64 + 0.5) * rw / 256.0) as u32).min(w - 1);
                let s = ((iy * w + ix) * 4) as usize;
                let a = u32::from(src[s + 3]);
                let pm = |c: u8| mul255(u32::from(c), a) as u8;
                layer[py * 256 + pxl] = [pm(src[s]), pm(src[s + 1]), pm(src[s + 2]), a as u8];
            }
        }
        Ok(Some(layer))
    }

    /// Underzoom: shrink the 2^d x 2^d descendants of `tile` at level
    /// `l > tile.z` (d <= `MAX_ZOOM_GAP`) with a box filter, one decoded child
    /// at a time. `Ok(None)` if the pack has none of them. A child that fails
    /// to decode is skipped and its error returned after the others are drawn.
    fn underzoom(&self, tile: TileId, l: u8) -> Result<Option<Drawn>, LevelError> {
        let d = l - tile.z;
        let n = 1i64 << l;
        let (x0, y0) = (i64::from(tile.x) << d, i64::from(tile.y) << d);
        let k = 1i64 << d;
        // XYZ rows y0..y0+k are TMS rows n-y0-k ..= n-1-y0.
        let blobs: Vec<(i64, i64, Vec<u8>)> = {
            let db = DBS.get(self.id, || connect(&self.path))?;
            let db = lock(&db);
            let mut st = db
                .prepare_cached(
                    "SELECT tile_column, tile_row, tile_data FROM tiles WHERE zoom_level = ?1 \
                     AND tile_column >= ?2 AND tile_column <= ?3 AND tile_row >= ?4 AND tile_row <= ?5",
                )
                .map_err(sql_err)?;
            let rows = st
                .query_map(
                    rusqlite::params![l, x0, x0 + k - 1, n - y0 - k, n - 1 - y0],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, Option<Vec<u8>>>(2)?,
                        ))
                    },
                )
                .map_err(sql_err)?;
            let mut out = Vec::new();
            let mut bytes = 0usize;
            for row in rows {
                let (cx, row, data) = row.map_err(sql_err)?;
                let Some(data) = data else { continue };
                bytes += data.len();
                if bytes > MAX_UNDERZOOM_BYTES {
                    break;
                }
                out.push((cx, n - 1 - row, data));
            }
            out
        };
        if blobs.is_empty() {
            return Ok(None);
        }
        let s = 256u32 >> d; // edge of one child in the target tile
        let mut layer = empty_layer();
        let mut first_err = None;
        let mut pixels = 0u64;
        let mut drawn = 0i64;
        for (cx, cy, data) in blobs {
            if pixels >= MAX_UNDERZOOM_PIXELS {
                break;
            }
            let img = match decode(&data) {
                Ok(i) => i,
                Err(e) => {
                    first_err.get_or_insert(e);
                    continue;
                }
            };
            let (w, h) = (img.width(), img.height());
            pixels += u64::from(w) * u64::from(h);
            if w == 0 || h == 0 {
                continue;
            }
            drawn += 1;
            let (ox, oy) = (((cx - x0) as u32) * s, ((cy - y0) as u32) * s);
            let src = img.as_raw();
            for ty in 0..s {
                let (sy0, sy1) = (ty * h / s, ((ty + 1) * h / s).max(ty * h / s + 1).min(h));
                for tx in 0..s {
                    let (sx0, sx1) = (tx * w / s, ((tx + 1) * w / s).max(tx * w / s + 1).min(w));
                    let (mut sr, mut sg, mut sb, mut sa) = (0u64, 0u64, 0u64, 0u64);
                    for sy in sy0..sy1 {
                        for sx in sx0..sx1 {
                            let i = ((sy * w + sx) * 4) as usize;
                            let a = u64::from(src[i + 3]);
                            sr += u64::from(src[i]) * a;
                            sg += u64::from(src[i + 1]) * a;
                            sb += u64::from(src[i + 2]) * a;
                            sa += a;
                        }
                    }
                    let cnt = u64::from((sy1 - sy0) * (sx1 - sx0));
                    let div = 255 * cnt;
                    let avg = |v: u64, dv: u64| ((v + dv / 2) / dv) as u8;
                    layer[((oy + ty) * 256 + ox + tx) as usize] =
                        [avg(sr, div), avg(sg, div), avg(sb, div), avg(sa, cnt)];
                }
            }
        }
        Ok(Some(Drawn {
            layer,
            complete: drawn == k * k,
            err: first_err,
        }))
    }
}

impl ChartSource for MbTilesChart {
    fn decode_cost(&self, z: u8) -> u32 {
        match self.candidate_levels(z).first() {
            Some(&l) if l > z => 1 << (2 * u32::from(l - z)),
            _ => 1,
        }
    }

    fn info(&self) -> &ChartInfo {
        &self.info
    }

    /// As OpenCPN's `m_n_tiles` (`mbtiles.cpp`): tiles of the coarsest
    /// level, plus each next level while the last one held over 1000.
    /// `None` if the database cannot be read.
    fn tile_count(&self) -> Option<u64> {
        *self.tile_count.get_or_init(|| self.count_tiles().ok())
    }

    fn is_overlay_pack(&self) -> bool {
        self.overlay
    }

    /// A level finer than the tile is not rough, whatever its scale: the
    /// pack's own scale stands for it, as when there is nothing here or the
    /// database cannot be read.
    fn scale_at(&self, tile: TileId) -> u32 {
        let n = 1u64 << tile.z.min(MAX_RENDER_ZOOM);
        if tile.z > MAX_RENDER_ZOOM
            || u64::from(tile.x) >= n
            || u64::from(tile.y) >= n
            || !self.info.bounds.intersects(&tile_bounds(tile))
        {
            return self.info.scale;
        }
        match self.coarsest_used(tile) {
            Ok(Some(l)) if l < tile.z => Z0_SCALE >> l,
            _ => self.info.scale,
        }
    }

    fn coarsest_scale(&self) -> u32 {
        self.levels
            .first()
            .map_or(self.info.scale, |&l| Z0_SCALE >> l)
    }

    /// The pack's coarsest level shrunk by at most `MAX_ZOOM_GAP`: exactly
    /// the zooms `render_into` can draw. A pack with no tiles draws nowhere.
    fn min_draw_zoom(&self) -> u8 {
        self.levels
            .first()
            .map_or(u8::MAX, |l| l.saturating_sub(MAX_ZOOM_GAP))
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
        let levels = self.candidate_levels(tile.z);
        // A level that fails is noted and the next one tried, so one bad
        // tile never blanks what the others can draw.
        let mut errs = Errs::default();
        for (i, &l) in levels.iter().enumerate() {
            let top = match self.layer_at(tile, l) {
                Ok(Some(top)) => top,
                Ok(None) => continue,
                Err(e) => {
                    errs.note(e);
                    continue;
                }
            };
            errs.damaged(top.err);
            if !top.complete {
                // A finer level covering only part of the tile: fill the rest
                // from the nearest coarser level, drawn underneath.
                for &u in levels[i + 1..].iter().filter(|&&u| u < l) {
                    match self.layer_at(tile, u) {
                        Ok(Some(under)) => {
                            blend(&under.layer, mode, canvas);
                            errs.damaged(under.err);
                            break;
                        }
                        Ok(None) => {}
                        Err(e) => errs.note(e),
                    }
                }
            }
            blend(&top.layer, mode, canvas);
            break;
        }
        errs.result()
    }
}

impl MbTilesChart {
    fn count_tiles(&self) -> Result<u64, ChartError> {
        let db = DBS.get(self.id, || connect(&self.path))?;
        let db = lock(&db);
        let mut st = db
            .prepare_cached("SELECT count(*) FROM tiles WHERE zoom_level = ?1")
            .map_err(sql_err)?;
        let mut total = 0u64;
        let (Some(&lo), Some(&hi)) = (self.levels.first(), self.levels.last()) else {
            return Ok(0);
        };
        // Every zoom from the coarsest up, as OpenCPN (a missing level stops).
        for l in lo..=hi {
            let n: i64 = st.query_row([l], |r| r.get(0)).map_err(sql_err)?;
            total += n.max(0) as u64;
            if n <= 1000 {
                break;
            }
        }
        Ok(total)
    }

    /// `tile` drawn from level `l`; `None` if the pack has nothing there.
    fn layer_at(&self, tile: TileId, l: u8) -> Result<Option<Drawn>, LevelError> {
        if l <= tile.z {
            Ok(self.overzoom(tile, l)?.map(|layer| Drawn {
                layer,
                complete: true,
                err: None,
            }))
        } else {
            self.underzoom(tile, l)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(code: std::ffi::c_int) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None)
    }

    #[test]
    fn a_locked_or_unreadable_pack_is_an_error_that_may_pass() {
        for code in [
            rusqlite::ffi::SQLITE_BUSY,
            rusqlite::ffi::SQLITE_LOCKED,
            rusqlite::ffi::SQLITE_CANTOPEN,
            rusqlite::ffi::SQLITE_IOERR,
        ] {
            assert!(!sql_err(failure(code)).is_lasting(), "{code}");
        }
        assert!(sql_err(failure(rusqlite::ffi::SQLITE_NOTADB)).is_lasting());
        assert!(sql_err(failure(rusqlite::ffi::SQLITE_CORRUPT)).is_lasting());
    }
}
