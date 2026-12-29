// SPDX-License-Identifier: GPL-3.0-or-later

//! OpenCPN GSHHG base map: land polygons in OpenCPN's own binary files
//! `poly-c-1.dat` (crude), `poly-l-1.dat` (low), `poly-i-1.dat`
//! (intermediate), `poly-h-1.dat` (high) and `poly-f-1.dat` (full), all in one
//! directory (OpenCPN's `data/gshhs/`).
//!
//! The format and reading follow OpenCPN's `gshhs.cpp` / `gshhs.h`:
//! `GshhsPolyReader::readPolygonFileHeader` (48-byte header), `GshhsPolyCell::
//! ReadPolygonFile` (cell lookup in the offset table) and `GshhsPolyCell::
//! ReadPoly` (one list of contours), `GshhsReader::getFileName_Land` (file
//! names) and `GshhsReader::selectBestQuality` (level per scale). Drawing is
//! not OpenCPN's: its `drawMapPlain` paints each cell's lists in turn with
//! land/sea colours; here nested contours are filled even-odd in one path
//! per tile and sea is never painted.
//!
//! Layout (little-endian): 12 `int32` header (`version`, `pasx`, `pasy`,
//! `xmin`, `ymin`, `xmax`, `ymax`, 5 spares), then an `int32` table of
//! 360 x 180 byte offsets at `lon_cell * 180 + (lat_cell + 90)`, then per
//! 1 degree cell four lists (land, lake, island in lake, pond on island). A
//! list is `int32` contour count and, per contour, `int32` hole flag (OpenCPN
//! ignores it), `int32` vertex count and that many `f64` (lon, lat) pairs in
//! micro-degrees. Longitude is stored 0..360 east.
//!
//! Nothing is loaded whole (the full file is 171 MB). Only a cell's 4-byte
//! offset and then its data are read, when a tile needs it, through a
//! bounded LRU of decoded cells.

use crate::coast::Coast;
use crate::error::ChartError;
use crate::palette;
use crate::source::{ChartInfo, ChartKind, ChartSource};
use dhruva_core::{
    Bounds, ColourMode, LatLon, TileId, lonlat_to_world_px, tile_bounds, zoom_for_scale,
};
use lru::LruCache;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tiny_skia::{FillRule, Paint, PathBuilder, Transform};

/// File letter and OpenCPN's chart-scale limit per level, coarsest first
/// (`getNameExtension`, `selectBestQuality`). Level `i` is used when the view
/// scale is below its limit; crude is used for anything coarser than `low`.
const LEVELS: [(char, u32); 5] = [
    ('c', u32::MAX),
    ('l', 20_000_000),
    ('i', 8_000_000),
    ('h', 2_000_000),
    ('f', 500_000),
];

const HEADER_BYTES: u64 = 48;
const LON_CELLS: u64 = 360;
const LAT_CELLS: u64 = 180;
const TABLE_BYTES: u64 = LON_CELLS * LAT_CELLS * 4;
/// Micro-degrees to degrees (`GSHHS_SCL`).
const SCL: f64 = 1.0e-6;
/// Lists per cell actually stored in the files (OpenCPN reads a fifth, which
/// runs into the next cell's data; see the notes in the task report).
const LISTS_PER_CELL: usize = 4;
const MAX_RENDER_ZOOM: u8 = 22;
/// Largest decoded cell accepted (the real maximum is about 190 KB).
const MAX_CELL_BYTES: u64 = 8 << 20;
/// Memory budget for decoded cells kept per level.
const CACHE_BYTES: usize = 64 << 20;
const MAX_LAT: f64 = 90.0;
const CELL_MARGIN: f64 = 1e-9;

fn corrupt(file: &Path, msg: &str) -> ChartError {
    ChartError::Corrupt(format!(
        "{}: {msg}",
        file.file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    ))
}

/// One decoded cell: every contour of all four lists (nesting alternates land
/// and sea, so even-odd filling needs no list identity), lon/lat degrees,
/// lon in 0..360.
struct Cell {
    contours: Vec<Vec<[f64; 2]>>,
    /// Approximate memory held, for the cache budget.
    bytes: usize,
}

/// Decoded cells, bounded by total bytes rather than count.
struct Cache {
    lru: LruCache<u32, Arc<Cell>>,
    bytes: usize,
}

/// An open file: the handle, its length, and decoded cells.
struct Loaded {
    file: Mutex<BufReader<File>>,
    len: u64,
    cache: Mutex<Cache>,
}

enum State {
    Unloaded,
    Ready(Arc<Loaded>),
    /// Header check failed; remembered so the file is not re-opened per tile.
    Failed(String),
}

struct Level {
    path: PathBuf,
    state: Mutex<State>,
}

pub struct GshhsBasemap {
    info: ChartInfo,
    /// Parallel to [`LEVELS`].
    levels: [Option<Level>; 5],
}

fn le_i32(b: &[u8]) -> i32 {
    i32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Read failures inside a file: running off the end means a damaged file.
fn io_err(file: &Path, e: std::io::Error) -> ChartError {
    if e.kind() == std::io::ErrorKind::UnexpectedEof {
        corrupt(file, "file is truncated")
    } else {
        ChartError::Io(e)
    }
}

impl Level {
    fn loaded(&self) -> Result<Arc<Loaded>, ChartError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match &*st {
            State::Ready(l) => return Ok(Arc::clone(l)),
            State::Failed(m) => return Err(ChartError::Corrupt(m.clone())),
            State::Unloaded => {}
        }
        match self.open() {
            Ok(l) => {
                let l = Arc::new(l);
                *st = State::Ready(Arc::clone(&l));
                Ok(l)
            }
            // A damaged file stays damaged; an I/O failure may be passing.
            Err(ChartError::Corrupt(m)) => {
                *st = State::Failed(m.clone());
                Err(ChartError::Corrupt(m))
            }
            Err(e) => Err(e),
        }
    }

    /// `readPolygonFileHeader`, plus checks that the file can hold the table.
    fn open(&self) -> Result<Loaded, ChartError> {
        let mut f = File::open(&self.path)?;
        let len = f.metadata()?.len();
        let mut h = [0u8; HEADER_BYTES as usize];
        f.read_exact(&mut h).map_err(|e| io_err(&self.path, e))?;
        let v: Vec<i32> = h.as_chunks::<4>().0.iter().map(|c| le_i32(c)).collect();
        // pasx, pasy, xmin, ymin, xmax, ymax: the whole world in 1 degree
        // cells, which is what OpenCPN's fixed 360 x 180 tables assume.
        if v[1] != 1 || v[2] != 1 || v[3] != 0 || v[4] != -90 || v[5] != 360 || v[6] != 90 {
            return Err(corrupt(&self.path, "not a 1 degree world cell file"));
        }
        if len < HEADER_BYTES + TABLE_BYTES {
            return Err(corrupt(&self.path, "file is shorter than its cell table"));
        }
        Ok(Loaded {
            file: Mutex::new(BufReader::with_capacity(64 << 10, f)),
            len,
            cache: Mutex::new(Cache {
                lru: LruCache::unbounded(),
                bytes: 0,
            }),
        })
    }
}

/// Bounds-checked reader over one cell's bytes in the file.
struct Cursor<'a> {
    r: &'a mut BufReader<File>,
    /// Bytes left in the file after the current position.
    left: u64,
    /// Decoded bytes accepted so far for this cell.
    decoded: u64,
    path: &'a Path,
}

impl Cursor<'_> {
    fn take(&mut self, buf: &mut [u8]) -> Result<(), ChartError> {
        if buf.len() as u64 > self.left {
            return Err(corrupt(
                self.path,
                "cell data runs past the end of the file",
            ));
        }
        self.left -= buf.len() as u64;
        self.r.read_exact(buf).map_err(|e| io_err(self.path, e))
    }
    fn i32(&mut self) -> Result<i32, ChartError> {
        let mut b = [0u8; 4];
        self.take(&mut b)?;
        Ok(i32::from_le_bytes(b))
    }
    /// A non-negative count whose items of `item_bytes` still fit in the file.
    fn count(&mut self, item_bytes: u64) -> Result<usize, ChartError> {
        let n = self.i32()?;
        match u64::try_from(n) {
            Ok(n) if n.saturating_mul(item_bytes) <= self.left => {
                // Checked before anything is allocated for the items.
                self.decoded += n * item_bytes.max(24);
                if self.decoded > MAX_CELL_BYTES {
                    return Err(corrupt(self.path, "cell too large"));
                }
                Ok(n as usize)
            }
            _ => Err(corrupt(self.path, "bad contour or vertex count")),
        }
    }
}

impl Loaded {
    fn cell(&self, idx: u32, path: &Path) -> Result<Arc<Cell>, ChartError> {
        if let Some(c) = self
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .lru
            .get(&idx)
        {
            return Ok(Arc::clone(c));
        }
        let cell = Arc::new(self.read_cell(idx, path)?);
        let mut c = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = c.lru.put(idx, Arc::clone(&cell)) {
            c.bytes -= old.bytes;
        }
        c.bytes += cell.bytes;
        // Evict least recently used cells, but never the one just added.
        while c.bytes > CACHE_BYTES && c.lru.len() > 1 {
            if let Some((_, old)) = c.lru.pop_lru() {
                c.bytes -= old.bytes;
            }
        }
        drop(c);
        Ok(cell)
    }

    /// `ReadPolygonFile` + `ReadPoly` for one cell.
    fn read_cell(&self, idx: u32, path: &Path) -> Result<Cell, ChartError> {
        let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
        f.seek(SeekFrom::Start(HEADER_BYTES + u64::from(idx) * 4))?;
        let mut b = [0u8; 4];
        f.read_exact(&mut b).map_err(|e| io_err(path, e))?;
        let off = u64::try_from(le_i32(&b)).unwrap_or(u64::MAX);
        // 4 empty lists is the least a cell can hold.
        let table_end = HEADER_BYTES + TABLE_BYTES;
        if off < table_end || off.saturating_add(4 * LISTS_PER_CELL as u64) > self.len {
            return Err(corrupt(path, "cell offset is outside the data area"));
        }
        f.seek(SeekFrom::Start(off))?;
        let mut cur = Cursor {
            r: &mut f,
            left: self.len - off,
            decoded: 0,
            path,
        };
        let mut contours = Vec::new();
        for _ in 0..LISTS_PER_CELL {
            // Each contour is at least its two int32 header words.
            let nc = cur.count(8)?;
            for _ in 0..nc {
                let _hole = cur.i32()?; // OpenCPN discards it.
                let nv = cur.count(16)?;
                let mut raw = vec![0u8; nv * 16];
                cur.take(&mut raw)?;
                let mut pts = Vec::with_capacity(nv);
                for p in raw.as_chunks::<16>().0 {
                    let x = f64::from_le_bytes(p[..8].try_into().expect("8 bytes")) * SCL;
                    let y = f64::from_le_bytes(p[8..].try_into().expect("8 bytes")) * SCL;
                    if !(0.0..=360.0).contains(&x) || !(-MAX_LAT..=MAX_LAT).contains(&y) {
                        // Also catches NaN and infinities.
                        return Err(corrupt(path, "coordinate out of range"));
                    }
                    pts.push([x, y]);
                }
                contours.push(pts);
            }
        }
        Ok(Cell {
            contours,
            bytes: cur.decoded as usize,
        })
    }
}

impl GshhsBasemap {
    /// Open a directory holding any of the five `poly-?-1.dat` files. At
    /// least one file is required. Each file's header is read here (cells
    /// are read when a tile needs them): a file that is present but cannot
    /// be read or is not a GSHHG file fails the open, so the folder is
    /// reported and skipped, never kept as a base map that draws nothing at
    /// that file's zooms (issue #108: a file Android shows but does not let
    /// the app read).
    pub fn open(dir: &Path) -> Result<GshhsBasemap, ChartError> {
        let mut levels: [Option<Level>; 5] = [None, None, None, None, None];
        for (slot, (letter, _)) in levels.iter_mut().zip(LEVELS) {
            let path = dir.join(format!("poly-{letter}-1.dat"));
            if path.is_file() {
                *slot = Some(Level {
                    path,
                    state: Mutex::new(State::Unloaded),
                });
            }
        }
        if levels.iter().all(Option::is_none) {
            return Err(ChartError::Unsupported(format!(
                "no poly-?-1.dat files in {}",
                dir.display()
            )));
        }
        for level in levels.iter().flatten() {
            level.loaded()?;
        }
        Ok(GshhsBasemap {
            info: ChartInfo {
                path: dir.to_path_buf(),
                name: "Base map (GSHHG)".into(),
                kind: ChartKind::Basemap,
                bounds: Bounds {
                    south: -MAX_LAT,
                    west: -180.0,
                    north: MAX_LAT,
                    east: 180.0,
                },
                scale: u32::MAX,
            },
            levels,
        })
    }

    /// OpenCPN's `selectBestQuality` for the tile's scale (limits turned into
    /// zoom levels), then the nearest coarser file present, then the nearest
    /// finer one.
    fn level_for(&self, z: u8) -> &Level {
        let ideal = (1..LEVELS.len())
            .rev()
            .find(|&i| z >= zoom_for_scale(LEVELS[i].1))
            .unwrap_or(0);
        let pick = (0..=ideal)
            .rev()
            .chain(ideal + 1..LEVELS.len())
            .find_map(|i| self.levels[i].as_ref());
        // `open` guarantees at least one level.
        pick.unwrap_or_else(|| self.levels.iter().flatten().next().expect("one level"))
    }
}

impl ChartSource for GshhsBasemap {
    fn info(&self) -> &ChartInfo {
        &self.info
    }

    fn land_in(&self, bounds: &Bounds) -> Vec<Vec<Vec<LatLon>>> {
        // The finest level present.
        let Some(level) = self.levels.iter().rev().flatten().next() else {
            return Vec::new();
        };
        let Ok(loaded) = level.loaded() else {
            return Vec::new();
        };
        let lon0 = (bounds.west - CELL_MARGIN).floor() as i32;
        let lon1 = ((bounds.east + CELL_MARGIN).ceil() as i32).max(lon0 + 1);
        let lat0 = ((bounds.south - CELL_MARGIN).floor() as i32).max(-90);
        let lat1 = ((bounds.north + CELL_MARGIN).ceil() as i32).min(90);
        let mut out = Vec::new();
        for clon in lon0..lon1 {
            // Cells are stored 0..360; the rings are shifted to this side of
            // the antimeridian.
            let clonx = clon.rem_euclid(360);
            let dx = f64::from(clon - clonx);
            for clat in lat0..lat1 {
                let idx = clonx as u32 * LAT_CELLS as u32 + (clat + 90) as u32;
                // A cell that cannot be read is left out, as the drawing does.
                let Ok(cell) = loaded.cell(idx, &level.path) else {
                    continue;
                };
                // All the contours of a cell read even-odd (land, lakes,
                // islands in lakes and ponds nest).
                let rings: Vec<Vec<LatLon>> = cell
                    .contours
                    .iter()
                    .map(|c| {
                        c.iter()
                            .map(|p| LatLon {
                                lat: p[1],
                                lon: p[0] + dx,
                            })
                            .collect()
                    })
                    .collect();
                if !rings.is_empty() {
                    out.push(rings);
                }
            }
        }
        out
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
        if tile.x >= n || tile.y >= n {
            return Ok(());
        }
        let level = self.level_for(tile.z);
        let loaded = level.loaded()?;
        let tb = tile_bounds(tile);
        // Cells the tile touches (`drawGshhsPolyMapPlain`): whole degrees,
        // latitude clipped to the grid.
        let lon0 = (tb.west - CELL_MARGIN).floor() as i32;
        let lon1 = ((tb.east + CELL_MARGIN).ceil() as i32).max(lon0 + 1);
        let lat0 = ((tb.south - CELL_MARGIN).floor() as i32).max(-90);
        let lat1 = ((tb.north + CELL_MARGIN).ceil() as i32).min(90);
        let (ox, oy) = (f64::from(tile.x) * 256.0, f64::from(tile.y) * 256.0);

        // One path for the whole tile, filled even-odd: contours cut at cell
        // edges then leave no anti-aliasing seams where cells meet, and
        // lakes, islands in lakes and ponds nest correctly.
        let mut pb = PathBuilder::new();
        let mut coast = Coast::default();
        for clon in lon0..lon1 {
            // Cells are stored 0..360; `dx` shifts back to the tile's side of
            // the antimeridian (OpenCPN's `dx = clon - clonx`).
            let clonx = clon.rem_euclid(360);
            let dx = f64::from(clon - clonx);
            for clat in lat0..lat1 {
                let idx = clonx as u32 * LAT_CELLS as u32 + (clat + 90) as u32;
                let cell = loaded.cell(idx, &level.path)?;
                for contour in &cell.contours {
                    coast.ring(contour, |p| {
                        let (px, py) = lonlat_to_world_px(
                            LatLon {
                                lat: p[1],
                                lon: p[0] + dx,
                            },
                            tile.z,
                        );
                        ((px - ox) as f32, (py - oy) as f32)
                    });
                    let mut last: Option<(f32, f32)> = None;
                    for p in contour {
                        let (px, py) = lonlat_to_world_px(
                            LatLon {
                                lat: p[1],
                                lon: p[0] + dx,
                            },
                            tile.z,
                        );
                        let q = ((px - ox) as f32, (py - oy) as f32);
                        // Drop points that land on the same spot.
                        if last
                            .is_some_and(|l| (l.0 - q.0).abs() < 0.25 && (l.1 - q.1).abs() < 0.25)
                        {
                            continue;
                        }
                        if last.is_none() {
                            pb.move_to(q.0, q.1);
                        } else {
                            pb.line_to(q.0, q.1);
                        }
                        last = Some(q);
                    }
                    if last.is_some() {
                        pb.close();
                    }
                }
            }
        }
        if let Some(path) = pb.finish() {
            let c = palette::land(mode);
            let mut paint = Paint::default();
            paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
            paint.anti_alias = true;
            canvas.fill_path(
                &path,
                &paint,
                FillRule::EvenOdd,
                Transform::identity(),
                None,
            );
        }
        coast.paint(canvas, mode, tile.z);
        Ok(())
    }
}
