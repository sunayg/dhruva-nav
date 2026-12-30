// SPDX-License-Identifier: GPL-3.0-or-later
//! BSB/KAP raster chart reader. Format handling follows OpenCPN's
//! `gui/src/chartimg.cpp` (GPL): header records, run-length rows, the row
//! offset table at the end of the file, and the `polytrans` polynomials.

use crate::error::ChartError;
use crate::handles::{BSB_FILES, HandlePool, lock, next_chart_id};
use crate::source::{ChartInfo, ChartKind, ChartSource};
use dhruva_core::{
    Bounds, ColourMode, LatLon, M_PER_NM, TileId, lonlat_to_world_px, norm_lon, tile_bounds,
    world_px_to_lonlat,
};
use lru::LruCache;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// Memory budget for decoded rows of all charts together. A row costs its
/// width in bytes (plus [`ROW_OVERHEAD`]).
#[doc(hidden)]
pub const ROW_CACHE_BYTES: usize = 64 << 20;
/// Bookkeeping per cached row, counted against the budget so that very
/// narrow rows cannot pile up without limit.
const ROW_OVERHEAD: usize = 64;
/// Header text larger than this is not a BSB header.
const MAX_HEADER: usize = 4 << 20;
/// Sanity limit on either image dimension (real charts are under 20 000
/// pixels). Keeps a single row at most 128 KiB.
const MAX_DIM: u32 = 1 << 17;
/// Size of one dot of a printed chart, metres (an old scan has 0.0001, a
/// screen-made chart about 0.00026).
const DOT_M: f64 = 0.0002;
/// A header scale more than this many times off the picture's is wrong.
const SCALE_OFF: f64 = 10.0;
/// The scale of a chart that says nothing usable (OpenCPN's for SC=0).
const NO_SCALE: u32 = 100_000_000;

/// The scale of a chart whose header says `header` (0: nothing) and whose
/// picture covers `metres_per_dot`: the header's, unless it is missing or
/// more than [`SCALE_OFF`] times off the picture. A dot size that cannot be
/// right keeps the header.
fn scale_or_picture(header: u32, metres_per_dot: f64) -> u32 {
    if !(metres_per_dot.is_finite() && metres_per_dot > 0.0) {
        return if header == 0 { NO_SCALE } else { header };
    }
    let picture = (metres_per_dot / DOT_M).clamp(1.0, f64::from(NO_SCALE));
    let h = f64::from(header);
    if header == 0 || h > picture * SCALE_OFF || h * SCALE_OFF < picture {
        picture.round() as u32
    } else {
        header
    }
}

/// Ground metres of one dot (the larger of one east and one south) at
/// `at`, from how the geo-reference moves there. NaN when it cannot be
/// worked out.
fn metres_per_dot(georef: &Georef, wrap: bool, at: LatLon) -> f64 {
    const STEP_DEG: f64 = 1e-4;
    const M_PER_DEG: f64 = 60.0 * M_PER_NM;
    // Stepping towards the middle of the world never crosses 180 degrees.
    let dlon = if at.lon > 0.0 { -STEP_DEG } else { STEP_DEG };
    let (x0, y0) = georef.forward(at, wrap);
    let (xe, ye) = georef.forward(
        LatLon {
            lon: at.lon + dlon,
            ..at
        },
        wrap,
    );
    let (xn, yn) = georef.forward(
        LatLon {
            lat: at.lat + STEP_DEG,
            ..at
        },
        wrap,
    );
    let east_m = dlon * M_PER_DEG * at.lat.to_radians().cos();
    let north_m = STEP_DEG * M_PER_DEG;
    // Pixels per metre east (a, c) and north (b, d).
    let (a, c) = ((xe - x0) / east_m, (ye - y0) / east_m);
    let (b, d) = ((xn - x0) / north_m, (yn - y0) / north_m);
    let det = a * d - b * c;
    if !det.is_finite() || det == 0.0 {
        return f64::NAN;
    }
    // Metres of one pixel along x, and along y.
    let along_x = d.hypot(c) / det.abs();
    let along_y = b.hypot(a) / det.abs();
    along_x.max(along_y)
}

/// Decoded rows of every chart, least recently used dropped first.
struct RowCache {
    lru: LruCache<(u64, u32), Arc<Vec<u8>>>,
    bytes: usize,
}

fn row_cost(r: &[u8]) -> usize {
    r.len() + ROW_OVERHEAD
}

static ROWS: LazyLock<Mutex<RowCache>> = LazyLock::new(|| {
    Mutex::new(RowCache {
        lru: LruCache::unbounded(),
        bytes: 0,
    })
});

static FILES: LazyLock<HandlePool<File>> = LazyLock::new(|| HandlePool::new(BSB_FILES));

fn corrupt<T>(msg: impl Into<String>) -> Result<T, ChartError> {
    Err(ChartError::Corrupt(msg.into()))
}

/// Colour table: index (as written in the file) to RGB.
#[derive(Clone, Default)]
struct Palette(Vec<Option<[u8; 3]>>);

impl Palette {
    fn set(&mut self, n: usize, rgb: [u8; 3]) {
        if self.0.len() <= n {
            self.0.resize(n + 1, None);
        }
        self.0[n] = Some(rgb);
    }

    fn get(&self, i: u8) -> Option<[u8; 3]> {
        self.0.get(usize::from(i)).copied().flatten()
    }

    fn map(&self, f: impl Fn([u8; 3]) -> [u8; 3]) -> Palette {
        Palette(self.0.iter().map(|c| c.map(&f)).collect())
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

fn dusk_of(c: [u8; 3]) -> [u8; 3] {
    c.map(|v| (f32::from(v) * 0.5).round() as u8)
}

/// Night: luminance x 0.25, red channel only.
fn night_of(c: [u8; 3]) -> [u8; 3] {
    let lum = 0.299 * f32::from(c[0]) + 0.587 * f32::from(c[1]) + 0.114 * f32::from(c[2]);
    [(lum * 0.25).round().clamp(0.0, 255.0) as u8, 0, 0]
}

/// Mapping from geographic position to chart pixel.
enum Georef {
    /// Least-squares affine fit from Web-Mercator world pixels at zoom 0:
    /// `px = tx + a[0]*(wx-cx) + a[1]*(wy-cy)`, likewise `py` with `b`.
    Affine {
        cx: f64,
        cy: f64,
        tx: f64,
        ty: f64,
        a: [f64; 2],
        b: [f64; 2],
    },
    /// Embedded `WPX`/`WPY` polynomials (lon, lat to pixel).
    Poly {
        wpx: [f64; 12],
        wpy: [f64; 12],
        cph: f64,
    },
}

/// OpenCPN `polytrans`: cubic polynomial in (lon, lat).
fn polytrans(c: &[f64; 12], lon: f64, lat: f64) -> f64 {
    c[0] + c[1] * lon
        + c[2] * lat
        + c[3] * lon * lon
        + c[4] * lon * lat
        + c[5] * lat * lat
        + c[6] * lon * lon * lon
        + c[7] * lon * lon * lat
        + c[8] * lon * lat * lat
        + c[9] * lat * lat * lat
}

impl Georef {
    /// Chart pixel for a point. `wrap`: chart crosses 180 degrees, so negative
    /// longitudes are shifted by 360 (Mercator fit only).
    fn forward(&self, p: LatLon, wrap: bool) -> (f64, f64) {
        match self {
            Georef::Affine { .. } => {
                let lon = if wrap && p.lon < 0.0 {
                    p.lon + 360.0
                } else {
                    p.lon
                };
                let (wx, wy) = lonlat_to_world_px(LatLon { lat: p.lat, lon }, 0);
                self.world_to_pixel(wx, wy)
            }
            Georef::Poly { wpx, wpy, cph } => {
                let lonp = if p.lon < 0.0 {
                    p.lon + cph
                } else {
                    p.lon - cph
                };
                (polytrans(wpx, lonp, p.lat), polytrans(wpy, lonp, p.lat))
            }
        }
    }

    /// Affine only: zoom-0 world pixel to chart pixel.
    fn world_to_pixel(&self, wx: f64, wy: f64) -> (f64, f64) {
        match self {
            Georef::Affine {
                cx,
                cy,
                tx,
                ty,
                a,
                b,
            } => {
                let (dx, dy) = (wx - cx, wy - cy);
                (tx + a[0] * dx + a[1] * dy, ty + b[0] * dx + b[1] * dy)
            }
            Georef::Poly { .. } => unreachable!("world_to_pixel on polynomial georef"),
        }
    }
}

struct RefPoint {
    x: f64,
    y: f64,
    lat: f64,
    lon: f64,
}

#[derive(Default)]
struct Header {
    name: Option<String>,
    width: u32,
    height: u32,
    scale: u32,
    projection: String,
    refs: Vec<RefPoint>,
    ply: Vec<(f64, f64)>,
    rgb: Palette,
    day: Palette,
    dsk: Palette,
    ngt: Palette,
    wpx: Option<[f64; 12]>,
    wpy: Option<[f64; 12]>,
    cph: f64,
}

pub struct BsbChart {
    info: ChartInfo,
    width: u32,
    height: u32,
    /// Day, dusk, night.
    palettes: [Palette; 3],
    georef: Georef,
    wrap: bool,
    /// PLY polygon in chart pixel coordinates (empty: whole image).
    ply_px: Vec<(f64, f64)>,
    /// PLY polygon in lat/lon; longitudes run past 180 on a chart that
    /// crosses it (empty: no PLY).
    ply_geo: Vec<LatLon>,
    /// `height + 1` file offsets; the last is the start of the index table.
    offsets: Vec<u32>,
    depth: u8,
    /// Key into the shared row cache and file handles.
    id: u64,
    path: PathBuf,
}

impl Drop for BsbChart {
    fn drop(&mut self) {
        FILES.remove(self.id);
        let mut c = lock(&ROWS);
        let mine: Vec<(u64, u32)> = c
            .lru
            .iter()
            .filter(|((id, _), _)| *id == self.id)
            .map(|(k, _)| *k)
            .collect();
        for k in mine {
            if let Some(r) = c.lru.pop(&k) {
                c.bytes -= row_cost(&r);
            }
        }
    }
}

fn parse_num<T: std::str::FromStr>(s: &str, what: &str) -> Result<T, ChartError> {
    s.trim()
        .parse::<T>()
        .map_err(|_| ChartError::Corrupt(format!("bad {what}: {s:?}")))
}

/// Split header text into logical records. Lines beginning with a space
/// continue the previous record (joined with a comma, as OpenCPN does).
fn header_records(bytes: &[u8]) -> Vec<String> {
    let mut recs: Vec<String> = Vec::new();
    for raw in bytes.split(|&b| b == b'\n' || b == b'\r') {
        if raw.is_empty() {
            continue;
        }
        // ISO-8859-1; NUL bytes become spaces.
        let line: String = raw
            .iter()
            .map(|&b| if b == 0 { ' ' } else { char::from(b) })
            .collect();
        if line.starts_with(' ') {
            if let Some(last) = recs.last_mut() {
                last.push(',');
                last.push_str(line.trim_start());
            }
        } else {
            recs.push(line);
        }
    }
    recs
}

/// `KEY=a,b,KEY2=c` into [(KEY, [a, b]), (KEY2, [c])].
fn key_values(rest: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for tok in rest.split(',') {
        if let Some((k, v)) = tok.split_once('=') {
            out.push((k.trim().to_ascii_uppercase(), vec![v.trim().to_owned()]));
        } else if let Some(last) = out.last_mut() {
            last.1.push(tok.trim().to_owned());
        }
    }
    out
}

fn parse_palette_entry(rest: &str, pal: &mut Palette) -> Result<(), ChartError> {
    let f: Vec<&str> = rest.split(',').collect();
    if f.len() < 4 {
        return corrupt(format!("bad palette entry {rest:?}"));
    }
    let n: usize = parse_num(f[0], "palette index")?;
    if n > 255 {
        return corrupt(format!("palette index {n} too large"));
    }
    let c = |s: &str| -> Result<u8, ChartError> { parse_num::<u8>(s, "palette colour") };
    pal.set(n, [c(f[1])?, c(f[2])?, c(f[3])?]);
    Ok(())
}

fn parse_poly(rest: &str) -> Option<[f64; 12]> {
    // First field is the polynomial type; coefficients follow (up to 12).
    let mut it = rest.split(',');
    it.next()?.trim().parse::<i64>().ok()?;
    let mut c = [0.0; 12];
    let mut n = 0;
    for t in it {
        if n >= 12 {
            break;
        }
        if let Ok(v) = t.trim().parse::<f64>() {
            c[n] = v;
            n += 1;
        }
    }
    (n > 0).then_some(c)
}

fn parse_header(text: &[u8]) -> Result<Header, ChartError> {
    let mut h = Header::default();
    for rec in header_records(text) {
        let Some((tag, rest)) = rec.split_once('/') else {
            continue;
        };
        match tag.trim() {
            "BSB" => {
                for (k, v) in key_values(rest) {
                    match k.as_str() {
                        "RA" if v.len() >= 2 => {
                            h.width = parse_num(&v[0], "width")?;
                            h.height = parse_num(&v[1], "height")?;
                        }
                        "NA" => h.name = Some(v[0].clone()).filter(|s| !s.is_empty()),
                        _ => {}
                    }
                }
            }
            "KNP" => {
                for (k, v) in key_values(rest) {
                    match k.as_str() {
                        "SC" => {
                            let s = v[0].parse::<f64>().unwrap_or(0.0);
                            // 0: nothing usable (see `scale_or_picture`).
                            h.scale = if s >= 1.0 && s < f64::from(u32::MAX) {
                                s as u32
                            } else {
                                0
                            };
                        }
                        "PR" => h.projection = v[0].to_ascii_uppercase(),
                        _ => {}
                    }
                }
            }
            "RGB" => parse_palette_entry(rest, &mut h.rgb)?,
            "DAY" => parse_palette_entry(rest, &mut h.day)?,
            "DSK" => parse_palette_entry(rest, &mut h.dsk)?,
            "NGT" => parse_palette_entry(rest, &mut h.ngt)?,
            "REF" => {
                let f: Vec<&str> = rest.split(',').collect();
                if f.len() < 5 {
                    return corrupt(format!("bad REF record {rec:?}"));
                }
                h.refs.push(RefPoint {
                    x: parse_num(f[1], "REF x")?,
                    y: parse_num(f[2], "REF y")?,
                    lat: parse_num(f[3], "REF lat")?,
                    lon: parse_num(f[4], "REF lon")?,
                });
            }
            "PLY" => {
                let f: Vec<&str> = rest.split(',').collect();
                if f.len() < 3 {
                    return corrupt(format!("bad PLY record {rec:?}"));
                }
                h.ply
                    .push((parse_num(f[1], "PLY lat")?, parse_num(f[2], "PLY lon")?));
            }
            "WPX" => h.wpx = parse_poly(rest),
            "WPY" => h.wpy = parse_poly(rest),
            // PWX/PWY (pixel to lon/lat) are not needed: we only map forward.
            "CPH" => h.cph = rest.trim().parse().unwrap_or(0.0),
            _ => {}
        }
    }
    Ok(h)
}

/// Least-squares affine fit of chart pixels against zoom-0 world pixels.
fn fit_affine(refs: &[RefPoint], wrap: bool) -> Result<Georef, ChartError> {
    let pts: Vec<(f64, f64, f64, f64)> = refs
        .iter()
        .map(|r| {
            let lon = if wrap && r.lon < 0.0 {
                r.lon + 360.0
            } else {
                r.lon
            };
            let (wx, wy) = lonlat_to_world_px(LatLon { lat: r.lat, lon }, 0);
            (wx, wy, r.x, r.y)
        })
        .collect();
    let n = pts.len() as f64;
    let cx = pts.iter().map(|p| p.0).sum::<f64>() / n;
    let cy = pts.iter().map(|p| p.1).sum::<f64>() / n;
    let tx = pts.iter().map(|p| p.2).sum::<f64>() / n;
    let ty = pts.iter().map(|p| p.3).sum::<f64>() / n;
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    let (mut sxu, mut syu, mut sxv, mut syv) = (0.0, 0.0, 0.0, 0.0);
    for &(wx, wy, u, v) in &pts {
        let (dx, dy, du, dv) = (wx - cx, wy - cy, u - tx, v - ty);
        sxx += dx * dx;
        sxy += dx * dy;
        syy += dy * dy;
        sxu += dx * du;
        syu += dy * du;
        sxv += dx * dv;
        syv += dy * dv;
    }
    let (a, b);
    if pts.len() == 2 {
        // Two points cannot fix a rotation: assume an unrotated chart.
        if sxx <= 0.0 || syy <= 0.0 {
            return corrupt("REF points do not span both axes");
        }
        a = [sxu / sxx, 0.0];
        b = [0.0, syv / syy];
    } else {
        let det = sxx * syy - sxy * sxy;
        if det.is_nan() || det <= 1e-9 * sxx * syy || sxx <= 0.0 || syy <= 0.0 {
            return corrupt("REF points are collinear");
        }
        a = [(sxu * syy - syu * sxy) / det, (syu * sxx - sxu * sxy) / det];
        b = [(sxv * syy - syv * sxy) / det, (syv * sxx - sxv * sxy) / det];
    }
    Ok(Georef::Affine {
        cx,
        cy,
        tx,
        ty,
        a,
        b,
    })
}

fn point_in_polygon(poly: &[(f64, f64)], x: f64, y: f64) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Read the header up to and including the depth byte. Returns the header
/// text and the file offset of the first row.
fn read_header(file: &mut File) -> Result<(Vec<u8>, u64), ChartError> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut sub = 0; // already scanned
    loop {
        if let Some(i) = buf[sub..].iter().position(|&b| b == 0x1A) {
            let i = sub + i;
            // Need up to 5 bytes after the 0x1A plus the depth byte.
            while buf.len() < i + 7 {
                let n = file.read(&mut chunk)?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let at = |k: usize| buf.get(i + k).copied();
            let depth_at = match at(1) {
                Some(0x00) => 2,
                Some(0x0D) if at(2) == Some(0x0A) && at(3) == Some(0x1A) && at(4) == Some(0x00) => {
                    5
                }
                _ => return corrupt("bad header terminator"),
            };
            if at(depth_at).is_none() {
                return corrupt("file ends after header");
            }
            return Ok((buf[..i].to_vec(), (i + depth_at + 1) as u64));
        }
        sub = buf.len();
        if buf.len() > MAX_HEADER {
            return corrupt("header terminator not found");
        }
        let n = file.read(&mut chunk)?;
        if n == 0 {
            return corrupt("header terminator not found");
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn io_err(e: std::io::Error) -> ChartError {
    if e.kind() == std::io::ErrorKind::UnexpectedEof {
        ChartError::Corrupt("file ends unexpectedly".into())
    } else {
        ChartError::Io(e)
    }
}

impl BsbChart {
    pub fn open(path: &Path) -> Result<BsbChart, ChartError> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let (header_bytes, data_start) = read_header(&mut file)?;
        let hd = parse_header(&header_bytes)?;

        if hd.width == 0 || hd.height == 0 || hd.width > MAX_DIM || hd.height > MAX_DIM {
            return corrupt(format!("bad image size {}x{}", hd.width, hd.height));
        }
        if hd.ply.len() < 3 && hd.refs.is_empty() {
            return corrupt("no PLY or REF records");
        }

        // Bits per pixel: the byte just before the first row.
        file.seek(SeekFrom::Start(data_start - 1))?;
        let mut d = [0u8; 1];
        file.read_exact(&mut d).map_err(io_err)?;
        let depth = d[0];
        if !(1..=7).contains(&depth) {
            return corrupt(format!("bad colour depth {depth}"));
        }

        // Row offset table: `height` entries, then one more word (the table's
        // own offset). OpenCPN seeks (height+1)*4 back from the end.
        let table_len = (u64::from(hd.height) + 1) * 4;
        if len < data_start + table_len {
            return corrupt("file too short for row index");
        }
        let table_start = len - table_len;
        file.seek(SeekFrom::Start(table_start))?;
        let mut raw = vec![0u8; hd.height as usize * 4];
        file.read_exact(&mut raw).map_err(io_err)?;
        let mut offsets: Vec<u32> = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_be_bytes(*c))
            .collect();
        offsets.push(u32::try_from(table_start).or_else(|_| corrupt("file larger than 4 GiB"))?);
        let mut prev = data_start;
        for &o in &offsets {
            let o = u64::from(o);
            if o < prev || o > table_start {
                return corrupt("row index out of order or out of range");
            }
            prev = o;
        }

        // Georeferencing.
        let pr = hd.projection.as_str();
        let simple_mercator = pr.contains("MERCATOR")
            && !pr.contains("TRANSVERSE")
            && !pr.contains("GAUSS")
            && !pr.split_whitespace().any(|w| w == "TM");
        let mut wrap = false;
        let georef = if simple_mercator {
            if hd.refs.len() < 2 {
                return corrupt("need at least 2 REF points");
            }
            let (lo, hi) = hd.refs.iter().fold((f64::MAX, f64::MIN), |(lo, hi), r| {
                (lo.min(r.lon), hi.max(r.lon))
            });
            wrap = lo < 0.0 && hi > 0.0 && hi - lo > 180.0;
            fit_affine(&hd.refs, wrap)?
        } else if let (Some(wpx), Some(wpy)) = (hd.wpx, hd.wpy) {
            Georef::Poly {
                wpx,
                wpy,
                cph: hd.cph,
            }
        } else {
            return Err(ChartError::UnsupportedProjection(if pr.is_empty() {
                "none".into()
            } else {
                hd.projection.clone()
            }));
        };

        // Coverage polygon, in chart pixels; bounds in lat/lon.
        let geo_pts: Vec<(f64, f64)> = if hd.ply.len() >= 3 {
            hd.ply.clone()
        } else {
            hd.refs.iter().map(|r| (r.lat, r.lon)).collect()
        };
        let ply_px: Vec<(f64, f64)> = if hd.ply.len() >= 3 {
            hd.ply
                .iter()
                .map(|&(lat, lon)| georef.forward(LatLon { lat, lon }, wrap))
                .collect()
        } else {
            Vec::new()
        };
        let ply_geo: Vec<LatLon> = if hd.ply.len() >= 3 {
            hd.ply
                .iter()
                .map(|&(lat, lon)| LatLon {
                    lat,
                    lon: if wrap && lon < 0.0 { lon + 360.0 } else { lon },
                })
                .collect()
        } else {
            Vec::new()
        };
        let bounds = geo_bounds(&geo_pts, wrap);
        let mut east = bounds.east;
        if bounds.west > east {
            east += 360.0;
        }
        let mid = LatLon {
            lat: (bounds.south + bounds.north) / 2.0,
            lon: norm_lon((bounds.west + east) / 2.0),
        };
        let scale = scale_or_picture(hd.scale, metres_per_dot(&georef, wrap, mid));

        // Palettes.
        let base = if !hd.rgb.is_empty() {
            hd.rgb.clone()
        } else {
            hd.day.clone()
        };
        if base.is_empty() {
            return corrupt("no RGB palette");
        }
        let day = if hd.day.is_empty() {
            base.clone()
        } else {
            hd.day.clone()
        };
        let dusk = if hd.dsk.is_empty() {
            base.map(dusk_of)
        } else {
            hd.dsk.clone()
        };
        let night = if hd.ngt.is_empty() {
            base.map(night_of)
        } else {
            hd.ngt.clone()
        };

        let name = hd.name.clone().unwrap_or_else(|| {
            path.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        Ok(BsbChart {
            info: ChartInfo {
                path: path.to_path_buf(),
                name,
                kind: ChartKind::Bsb,
                bounds,
                scale,
            },
            width: hd.width,
            height: hd.height,
            palettes: [day, dusk, night],
            georef,
            wrap,
            ply_px,
            ply_geo,
            offsets,
            depth,
            id: next_chart_id(),
            path: path.to_path_buf(),
        })
    }

    /// Bytes of this chart's decoded rows held in memory. Test hook.
    #[doc(hidden)]
    pub fn cached_row_bytes(&self) -> usize {
        lock(&ROWS)
            .lru
            .iter()
            .filter(|((id, _), _)| *id == self.id)
            .map(|(_, r)| r.len())
            .sum()
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Chart pixel (continuous coordinates, origin at the top-left corner of
    /// the image) for a position, or `None` if it lies outside the image
    /// (with half a pixel of tolerance, so REF points on the border count).
    pub fn latlon_to_pixel(&self, p: LatLon) -> Option<(f64, f64)> {
        let (x, y) = self.georef.forward(p, self.wrap);
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        (x >= -0.5 && x <= w + 0.5 && y >= -0.5 && y <= h + 0.5).then_some((x, y))
    }

    /// Colour of one chart pixel as straight RGBA, `None` outside the image,
    /// for an undefined palette index, or if the row cannot be decoded.
    pub fn pixel_rgba(&self, x: u32, y: u32, mode: ColourMode) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let row = self.row(y).ok()?;
        let c = self.palette(mode).get(row[x as usize])?;
        Some([c[0], c[1], c[2], 255])
    }

    fn palette(&self, mode: ColourMode) -> &Palette {
        match mode {
            ColourMode::Day => &self.palettes[0],
            ColourMode::Dusk => &self.palettes[1],
            ColourMode::Night => &self.palettes[2],
        }
    }

    /// Decoded palette indices of row `y` (cached).
    fn row(&self, y: u32) -> Result<Arc<Vec<u8>>, ChartError> {
        let key = (self.id, y);
        if let Some(r) = lock(&ROWS).lru.get(&key) {
            return Ok(r.clone());
        }
        let start = u64::from(self.offsets[y as usize]);
        let end = u64::from(self.offsets[y as usize + 1]);
        let mut raw = vec![0u8; (end - start) as usize];
        {
            let file = FILES.get(self.id, || Ok(File::open(&self.path)?))?;
            let mut f = lock(&file);
            f.seek(SeekFrom::Start(start))?;
            f.read_exact(&mut raw).map_err(io_err)?;
        }
        let row = Arc::new(decode_row(&raw, self.width as usize, self.depth)?);
        let mut evicted = Vec::new();
        {
            let mut c = lock(&ROWS);
            if let Some(old) = c.lru.put(key, row.clone()) {
                c.bytes -= row_cost(&old);
            }
            c.bytes += row_cost(&row);
            // Never evict the row just added.
            while c.bytes > ROW_CACHE_BYTES && c.lru.len() > 1 {
                match c.lru.pop_lru() {
                    Some((_, old)) => {
                        c.bytes -= row_cost(&old);
                        evicted.push(old);
                    }
                    None => break,
                }
            }
        }
        drop(evicted); // freed outside the lock
        Ok(row)
    }

    /// Chart pixel for a world pixel at zoom `z` (tile maths, 256 px tiles).
    fn world_to_chart(&self, wx: f64, wy: f64, z: u8) -> (f64, f64) {
        match &self.georef {
            Georef::Affine { .. } => {
                let k = f64::from(1u32 << z.min(31)).recip();
                let mut x0 = wx * k;
                if self.wrap && x0 < 128.0 {
                    x0 += 256.0;
                }
                self.georef.world_to_pixel(x0, wy * k)
            }
            Georef::Poly { .. } => self
                .georef
                .forward(world_px_to_lonlat(wx, wy, z), self.wrap),
        }
    }
}

/// Lat/lon box of a polygon; `west > east` when it crosses 180 degrees.
fn geo_bounds(pts: &[(f64, f64)], wrap: bool) -> Bounds {
    let (mut s, mut n) = (f64::MAX, f64::MIN);
    let (mut w, mut e) = (f64::MAX, f64::MIN);
    for &(lat, lon) in pts {
        let lon = if wrap && lon < 0.0 { lon + 360.0 } else { lon };
        s = s.min(lat);
        n = n.max(lat);
        w = w.min(lon);
        e = e.max(lon);
    }
    let norm = |l: f64| if l > 180.0 { l - 360.0 } else { l };
    Bounds {
        south: s,
        west: norm(w),
        north: n,
        east: norm(e),
    }
}

/// Decode one row of run-length data into palette indices.
fn decode_row(raw: &[u8], width: usize, depth: u8) -> Result<Vec<u8>, ChartError> {
    let shift = 7 - depth;
    let value_mask = (((1u16 << depth) - 1) as u8) << shift;
    let count_mask = ((1u16 << shift) - 1) as u8;
    let mut i = 0;
    // Row number: base-128, high bit means more bytes.
    loop {
        let Some(&b) = raw.get(i) else {
            return corrupt("row ends inside row number");
        };
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
    }
    let mut out = vec![0u8; width];
    let mut x = 0usize;
    while x < width {
        let Some(&b) = raw.get(i) else {
            break; // row ends without terminator: leave the rest as index 0
        };
        i += 1;
        if b == 0 {
            break;
        }
        let value = (b & value_mask) >> shift;
        let mut count = u64::from(b & count_mask);
        let mut cur = b;
        while cur & 0x80 != 0 {
            let Some(&n) = raw.get(i) else {
                return corrupt("row ends inside a run length");
            };
            i += 1;
            cur = n;
            count = count * 128 + u64::from(n & 0x7F);
            if count > (1 << 40) {
                return corrupt("run length overflow");
            }
        }
        let run = (count + 1).min((width - x) as u64) as usize;
        out[x..x + run].fill(value);
        x += run;
    }
    Ok(out)
}

impl ChartSource for BsbChart {
    fn info(&self) -> &ChartInfo {
        &self.info
    }

    /// The PLY polygon; without one, the bounds rectangle.
    fn coverage(&self) -> Vec<Vec<LatLon>> {
        if self.ply_geo.is_empty() {
            return vec![crate::source::bounds_ring(&self.info.bounds)];
        }
        vec![self.ply_geo.clone()]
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
        // Beyond this a tile is far smaller than any chart pixel; also keeps
        // the shifts in tile maths well inside range.
        if tile.z > 30 || !self.info.bounds.intersects(&tile_bounds(tile)) {
            return Ok(());
        }
        let palette = self.palette(mode);
        let (ox, oy) = (f64::from(tile.x) * 256.0, f64::from(tile.y) * 256.0);
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        let data = canvas.data_mut();
        let mut cached: Option<(u32, Arc<Vec<u8>>)> = None;
        for py in 0..256usize {
            for px in 0..256usize {
                let (cx, cy) =
                    self.world_to_chart(ox + px as f64 + 0.5, oy + py as f64 + 0.5, tile.z);
                if !(cx >= 0.0 && cx < w && cy >= 0.0 && cy < h) {
                    continue;
                }
                if !self.ply_px.is_empty() && !point_in_polygon(&self.ply_px, cx, cy) {
                    continue;
                }
                let (ix, iy) = (cx as usize, cy as u32);
                let row = match &cached {
                    Some((y, r)) if *y == iy => r.clone(),
                    _ => {
                        let r = self.row(iy)?;
                        cached = Some((iy, r.clone()));
                        r
                    }
                };
                if let Some(c) = palette.get(row[ix]) {
                    let o = (py * 256 + px) * 4;
                    data[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dot_size_that_cannot_be_right_keeps_the_header() {
        for dot in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(scale_or_picture(25_000, dot), 25_000, "{dot}");
            assert_eq!(scale_or_picture(0, dot), 100_000_000, "{dot}");
        }
    }

    #[test]
    fn the_picture_replaces_a_scale_more_than_ten_times_off() {
        // 5 m a dot is 1:25,000.
        assert_eq!(scale_or_picture(250_000, 5.0), 250_000);
        assert_eq!(scale_or_picture(250_001, 5.0), 25_000);
        assert_eq!(scale_or_picture(2_500, 5.0), 2_500);
        assert_eq!(scale_or_picture(2_499, 5.0), 25_000);
        // A wild picture stays a real scale, below the ranks above it.
        assert_eq!(scale_or_picture(0, 1e30), 100_000_000);
        assert_eq!(scale_or_picture(0, 1e-30), 1);
    }
}
