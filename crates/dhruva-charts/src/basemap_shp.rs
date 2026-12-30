// SPDX-License-Identifier: GPL-3.0-or-later

//! OpenCPN-style shapefile base map: land polygons in WGS84 lon/lat, in up to
//! five files of increasing detail (`basemap_crude_10x10`, `basemap_low`,
//! `basemap_medium`, `basemap_high`, `basemap_full`) in one directory.
//!
//! The finest file is about 1.8 GB, so nothing is loaded whole. On first use
//! of a file the `.shx` is read and each record's bounding box is taken from
//! its 44-byte header in the `.shp`; that index (about 24 bytes a record) is
//! all that stays in memory. Rendering a tile then reads only the records whose
//! box meets the tile, through an LRU of decoded records bounded by bytes. The `.dbf` is
//! not used (OpenCPN only uses its `x`/`y` cell columns to pick records, which
//! the record boxes make unnecessary).

use crate::coast::Coast;
use crate::error::ChartError;
use crate::palette;
use crate::source::{ChartInfo, ChartKind, ChartSource};
use dhruva_core::{
    Bounds, ColourMode, LatLon, TileId, lonlat_to_world_px, tile_bounds, zoom_for_scale,
};
use lru::LruCache;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tiny_skia::{FillRule, Paint, PathBuilder, Transform};

/// File name stem and OpenCPN's `min_scale` (scale denominator) per level,
/// coarsest first. From `ShapeBaseChartSet::LoadBasemaps`. A level is chosen
/// when the view scale is <= its `min_scale` (`SelectBaseMap`); `crude` is the
/// fallback for anything coarser than `low`.
const LEVELS: [(&str, u32); 5] = [
    ("crude_10x10", 300_000_000),
    ("low", 15_000_000),
    ("medium", 1_000_000),
    ("high", 300_000),
    ("full", 10_000),
];

/// Highest zoom drawn: keeps f32 pixel maths exact enough.
const MAX_RENDER_ZOOM: u8 = 22;
/// Largest single record body accepted.
const MAX_RECORD_BYTES: u64 = 64 << 20;
/// Largest `.shx` accepted (records are 8 bytes; this is 16 M records).
const MAX_SHX_BYTES: u64 = 128 << 20;
/// Memory budget for decoded records of all five files together.
const CACHE_BYTES: usize = 64 << 20;
/// Bookkeeping per cached record, counted against the budget.
const RECORD_OVERHEAD: usize = 64;
/// Margin for f32 rounding of stored record boxes, in degrees.
const BBOX_MARGIN: f64 = 1e-4;
const MAX_LAT: f64 = 90.0;

fn corrupt(file: &Path, msg: &str) -> ChartError {
    ChartError::Corrupt(format!(
        "{}: {msg}",
        file.file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    ))
}

/// One record: where it is and its lon/lat box (west, south, east, north).
struct Entry {
    /// Offset of the record header in the `.shp`, in 16-bit words.
    offset_words: u32,
    /// Content length in 16-bit words (from the `.shx`).
    len_words: u32,
    bbox: [f32; 4],
}

/// Decoded polygon record: all points, and the start index of each ring.
struct Record {
    pts: Vec<[f64; 2]>,
    parts: Vec<usize>,
}

impl Record {
    /// Approximate memory held, for the cache budget.
    fn bytes(&self) -> usize {
        self.pts.len() * 16 + self.parts.len() * 8 + RECORD_OVERHEAD
    }
}

/// Decoded records keyed by (level, record), bounded by total bytes rather
/// than count: one real record can be megabytes.
struct Cache {
    lru: LruCache<(u8, u32), Arc<Record>>,
    bytes: usize,
    budget: usize,
}

struct Loaded {
    index: Vec<Entry>,
    file: Mutex<File>,
}

struct Level {
    shp: PathBuf,
    shx: PathBuf,
    shp_len: u64,
    loaded: Mutex<Option<Arc<Loaded>>>,
}

pub struct ShapeBasemap {
    info: ChartInfo,
    /// Parallel to [`LEVELS`].
    levels: [Option<Level>; 5],
    cache: Mutex<Cache>,
}

fn be_i32(b: &[u8]) -> i32 {
    i32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
fn le_i32(b: &[u8]) -> i32 {
    i32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
fn le_f64(b: &[u8]) -> f64 {
    f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

/// Polygon, PolygonZ, PolygonM: all start with the same x/y layout.
fn is_polygon_type(t: i32) -> bool {
    matches!(t, 5 | 15 | 25)
}

/// Check a 100-byte shapefile/index header; returns the declared file length
/// in bytes.
fn check_header(h: &[u8], file: &Path, want_polygon: bool) -> Result<u64, ChartError> {
    if h.len() < 100 || be_i32(h) != 9994 || le_i32(&h[28..]) != 1000 {
        return Err(corrupt(file, "not a shapefile"));
    }
    if want_polygon && !is_polygon_type(le_i32(&h[32..])) {
        return Err(ChartError::Unsupported(format!(
            "{}: not a polygon shapefile",
            file.display()
        )));
    }
    Ok(u64::try_from(be_i32(&h[24..])).unwrap_or(0) * 2)
}

fn read_exact_at(f: &mut File, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
    f.seek(SeekFrom::Start(off))?;
    f.read_exact(buf)
}

impl Level {
    fn open(shp: PathBuf, shx: PathBuf) -> Result<Level, ChartError> {
        let mut f = File::open(&shp)?;
        let shp_len = f.metadata()?.len();
        let mut h = [0u8; 100];
        f.read_exact(&mut h)
            .map_err(|_| corrupt(&shp, "file too short"))?;
        let declared = check_header(&h, &shp, true)?;
        if declared < 100 || declared > shp_len {
            return Err(corrupt(&shp, "file is shorter than its header says"));
        }
        let mut x = File::open(&shx)?;
        let mut hx = [0u8; 100];
        x.read_exact(&mut hx)
            .map_err(|_| corrupt(&shx, "file too short"))?;
        check_header(&hx, &shx, false)?;
        Ok(Level {
            shp,
            shx,
            shp_len,
            loaded: Mutex::new(None),
        })
    }

    /// The index, built on first use. Failures are not remembered.
    fn loaded(&self) -> Result<Arc<Loaded>, ChartError> {
        let mut slot = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(l) = slot.as_ref() {
            return Ok(Arc::clone(l));
        }
        let l = Arc::new(self.build()?);
        *slot = Some(Arc::clone(&l));
        Ok(l)
    }

    fn build(&self) -> Result<Loaded, ChartError> {
        let shx_len = std::fs::metadata(&self.shx)?.len();
        if shx_len > MAX_SHX_BYTES {
            return Err(corrupt(&self.shx, "index too large"));
        }
        let mut shx = Vec::with_capacity(shx_len as usize);
        File::open(&self.shx)?.read_to_end(&mut shx)?;
        if shx.len() < 100 {
            return Err(corrupt(&self.shx, "file too short"));
        }
        let mut file = File::open(&self.shp)?;
        let mut index = Vec::with_capacity((shx.len() - 100) / 8);
        let mut head = [0u8; 44];
        for rec in shx[100..].as_chunks::<8>().0 {
            let (off, len) = (be_i32(rec), be_i32(&rec[4..]));
            let (Ok(off), Ok(len)) = (u32::try_from(off), u32::try_from(len)) else {
                return Err(corrupt(&self.shx, "negative offset or length"));
            };
            let end = (u64::from(off) + 4 + u64::from(len)) * 2;
            if end > self.shp_len || u64::from(len) * 2 > MAX_RECORD_BYTES {
                return Err(corrupt(&self.shp, "record lies outside the file"));
            }
            if len < 22 {
                // Too short to hold a polygon: only a null shape (4 bytes) is fine.
                if len == 2 {
                    continue;
                }
                return Err(corrupt(&self.shp, "record too short"));
            }
            read_exact_at(&mut file, u64::from(off) * 2, &mut head)?;
            if be_i32(&head[4..]) != len as i32 {
                return Err(corrupt(&self.shp, "record length differs from index"));
            }
            let ty = le_i32(&head[8..]);
            if ty == 0 {
                continue;
            }
            if !is_polygon_type(ty) {
                return Err(corrupt(&self.shp, "record is not a polygon"));
            }
            let b = [
                le_f64(&head[12..]),
                le_f64(&head[20..]),
                le_f64(&head[28..]),
                le_f64(&head[36..]),
            ];
            // west, south, east, north in the file are xmin, ymin, xmax, ymax.
            if b.iter().any(|v| !v.is_finite()) || b[0] > b[2] || b[1] > b[3] {
                return Err(corrupt(&self.shp, "bad record bounding box"));
            }
            index.push(Entry {
                offset_words: off,
                len_words: len,
                bbox: [b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32],
            });
        }
        Ok(Loaded {
            index,
            file: Mutex::new(file),
        })
    }
}

impl Loaded {
    /// Record `i` of level `level`, through the shared cache.
    fn record(
        &self,
        cache: &Mutex<Cache>,
        level: u8,
        i: usize,
        shp: &Path,
    ) -> Result<Arc<Record>, ChartError> {
        let key = (level, i as u32);
        if let Some(r) = cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .lru
            .get(&key)
        {
            return Ok(Arc::clone(r));
        }
        let e = &self.index[i];
        // Record header (8) plus content.
        let mut buf = vec![0u8; 8 + e.len_words as usize * 2];
        {
            let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
            read_exact_at(&mut f, u64::from(e.offset_words) * 2, &mut buf)?;
        }
        let rec = Arc::new(decode(&buf[8..], shp)?);
        let mut evicted = Vec::new();
        {
            let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(old) = c.lru.put(key, Arc::clone(&rec)) {
                c.bytes -= old.bytes();
            }
            c.bytes += rec.bytes();
            // Evict least recently used records, never the one just added.
            while c.bytes > c.budget && c.lru.len() > 1 {
                match c.lru.pop_lru() {
                    Some((_, old)) => {
                        c.bytes -= old.bytes();
                        evicted.push(old);
                    }
                    None => break,
                }
            }
        }
        drop(evicted); // freed outside the lock
        Ok(rec)
    }
}

/// Decode the x/y part of a Polygon, PolygonM or PolygonZ record body.
fn decode(c: &[u8], shp: &Path) -> Result<Record, ChartError> {
    let bad = |m: &str| corrupt(shp, m);
    if c.len() < 44 || !is_polygon_type(le_i32(c)) {
        return Err(bad("record is not a polygon"));
    }
    let (np, npt) = (le_i32(&c[36..]), le_i32(&c[40..]));
    let (Ok(np), Ok(npt)) = (usize::try_from(np), usize::try_from(npt)) else {
        return Err(bad("negative part or point count"));
    };
    // Compare in u64 so hostile counts cannot overflow.
    let need = 44 + np as u64 * 4 + npt as u64 * 16;
    if need > c.len() as u64 {
        return Err(bad("record shorter than its counts say"));
    }
    let mut parts = Vec::with_capacity(np);
    for i in 0..np {
        let p = le_i32(&c[44 + i * 4..]);
        let p = usize::try_from(p).map_err(|_| bad("negative part index"))?;
        if p > npt || parts.last().is_some_and(|&l| p < l) {
            return Err(bad("bad part index"));
        }
        parts.push(p);
    }
    let base = 44 + np * 4;
    let mut pts = Vec::with_capacity(npt);
    for i in 0..npt {
        let (x, y) = (le_f64(&c[base + i * 16..]), le_f64(&c[base + i * 16 + 8..]));
        if !x.is_finite() || !y.is_finite() {
            return Err(bad("non-finite coordinate"));
        }
        pts.push([x, y]);
    }
    Ok(Record { pts, parts })
}

impl ShapeBasemap {
    /// Open a directory holding any of the five `basemap_*.shp` files. Only the
    /// headers are read here. At least one file is required.
    pub fn open(dir: &Path) -> Result<ShapeBasemap, ChartError> {
        Self::open_with_cache_budget(dir, CACHE_BYTES)
    }

    /// [`ShapeBasemap::open`] with a different record cache budget. Test hook.
    #[doc(hidden)]
    pub fn open_with_cache_budget(
        dir: &Path,
        cache_bytes: usize,
    ) -> Result<ShapeBasemap, ChartError> {
        let mut levels: [Option<Level>; 5] = [None, None, None, None, None];
        for (slot, (stem, _)) in levels.iter_mut().zip(LEVELS) {
            let shp = dir.join(format!("basemap_{stem}.shp"));
            if shp.is_file() {
                let shx = dir.join(format!("basemap_{stem}.shx"));
                *slot = Some(Level::open(shp, shx)?);
            }
        }
        if levels.iter().all(Option::is_none) {
            return Err(ChartError::Unsupported(format!(
                "no basemap_*.shp files in {}",
                dir.display()
            )));
        }
        Ok(ShapeBasemap {
            info: ChartInfo {
                path: dir.to_path_buf(),
                name: "Base map".into(),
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
            cache: Mutex::new(Cache {
                lru: LruCache::unbounded(),
                bytes: 0,
                budget: cache_bytes,
            }),
        })
    }

    /// Approximate bytes of decoded records held in memory. Test hook.
    #[doc(hidden)]
    pub fn cached_record_bytes(&self) -> usize {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).bytes
    }

    /// The file for zoom `z`: OpenCPN's pick for the tile's scale, or else the
    /// next coarser file present, or failing that the next finer one.
    fn level_for(&self, z: u8) -> (u8, &Level) {
        // Finest level whose min_scale zoom has been reached; crude otherwise.
        let ideal = (1..LEVELS.len())
            .rev()
            .find(|&i| z >= zoom_for_scale(LEVELS[i].1))
            .unwrap_or(0);
        let pick = (0..=ideal)
            .rev()
            .chain(ideal + 1..LEVELS.len())
            .find_map(|i| self.levels[i].as_ref().map(|l| (i as u8, l)));
        // `open` guarantees at least one level.
        pick.unwrap_or_else(|| {
            self.levels
                .iter()
                .enumerate()
                .find_map(|(i, l)| l.as_ref().map(|l| (i as u8, l)))
                .expect("one level")
        })
    }
}

impl ChartSource for ShapeBasemap {
    fn info(&self) -> &ChartInfo {
        &self.info
    }

    fn land_in(&self, bounds: &Bounds) -> Vec<Vec<Vec<LatLon>>> {
        // The finest level the map has: the coarse ones have a wider coast,
        // but a check wants the truest one it can get.
        let Some((level_no, level)) = self
            .levels
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, l)| l.as_ref().map(|l| (i as u8, l)))
        else {
            return Vec::new();
        };
        let Ok(loaded) = level.loaded() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, en) in loaded.index.iter().enumerate() {
            let [bw, bs, be, bn] = en.bbox.map(f64::from);
            // A margin for the box being stored as f32.
            if bw > bounds.east + BBOX_MARGIN
                || be < bounds.west - BBOX_MARGIN
                || bs > bounds.north + BBOX_MARGIN
                || bn < bounds.south - BBOX_MARGIN
            {
                continue;
            }
            // A record that cannot be read is left out, as the drawing does.
            let Ok(rec) = loaded.record(&self.cache, level_no, i, &level.shp) else {
                continue;
            };
            let rings: Vec<Vec<LatLon>> = rec
                .parts
                .iter()
                .enumerate()
                .map(|(k, &start)| {
                    let end = rec.parts.get(k + 1).copied().unwrap_or(rec.pts.len());
                    rec.pts[start..end]
                        .iter()
                        .map(|p| LatLon {
                            lat: p[1],
                            lon: p[0],
                        })
                        .collect()
                })
                .collect();
            if !rings.is_empty() {
                out.push(rings);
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
        let (level_no, level) = self.level_for(tile.z);
        let loaded = level.loaded()?;
        let tb = tile_bounds(tile);
        let (w, s, e, nn) = (
            tb.west - BBOX_MARGIN,
            tb.south - BBOX_MARGIN,
            tb.east + BBOX_MARGIN,
            tb.north + BBOX_MARGIN,
        );
        let (ox, oy) = (f64::from(tile.x) * 256.0, f64::from(tile.y) * 256.0);

        // One path for the whole tile, filled even-odd: polygons cut at cell
        // edges then leave no anti-aliasing seams where they meet.
        let mut pb = PathBuilder::new();
        let mut coast = Coast::default();
        for (i, en) in loaded.index.iter().enumerate() {
            let [bw, bs, be, bn] = en.bbox.map(f64::from);
            if bw > e || be < w || bs > nn || bn < s {
                continue;
            }
            let rec = loaded.record(&self.cache, level_no, i, &level.shp)?;
            for (k, &start) in rec.parts.iter().enumerate() {
                let end = rec.parts.get(k + 1).copied().unwrap_or(rec.pts.len());
                coast.ring(&rec.pts[start..end], |p| {
                    let (px, py) = lonlat_to_world_px(
                        LatLon {
                            lat: p[1],
                            lon: p[0],
                        },
                        tile.z,
                    );
                    ((px - ox) as f32, (py - oy) as f32)
                });
                let mut last: Option<(f32, f32)> = None;
                let mut count = 0;
                for p in &rec.pts[start..end] {
                    let (px, py) = lonlat_to_world_px(
                        LatLon {
                            lat: p[1],
                            lon: p[0],
                        },
                        tile.z,
                    );
                    let q = ((px - ox) as f32, (py - oy) as f32);
                    // Drop points that land on the same spot (as OpenCPN does).
                    if last.is_some_and(|l| (l.0 - q.0).abs() < 0.25 && (l.1 - q.1).abs() < 0.25) {
                        continue;
                    }
                    if last.is_none() {
                        pb.move_to(q.0, q.1);
                    } else {
                        pb.line_to(q.0, q.1);
                    }
                    last = Some(q);
                    count += 1;
                }
                // A contour of fewer than 3 points has no area; close it flat.
                if count > 0 {
                    pb.close();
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
