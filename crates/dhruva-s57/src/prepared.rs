// SPDX-License-Identifier: GPL-3.0-or-later

//! Prepared cells: an [`S57Cell`] kept on disk in a compact binary form
//! (`.dpc`), so reopening a cell does not parse the ISO 8211 file again,
//! plus a grid index over its features.
//!
//! A `.dpc` is only a cache: it can always be rebuilt from the source, and a
//! failure to read or write it never fails the open.

use crate::{
    CellSource, Feature, Geometry, S57Cell, S57Error, UpdateIssue, UpdateIssueKind, update_files,
};
use dhruva_core::{Bounds, LatLon};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::UNIX_EPOCH;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Bump when the `.dpc` layout or the meaning of [`S57Cell`] changes.
pub const PREPARED_VERSION: u32 = 9;

const MAGIC: [u8; 8] = *b"DHRUVAPC";
/// Grid cells along each axis.
const GRID: usize = 64;

/// Magic, version and meta length: the fixed head of a `.dpc`.
const PREFIX_LEN: usize = 16;
/// A meta longer than this is taken as a damaged file.
const MAX_META_LEN: u32 = 64 * 1024 * 1024;

// `.dpc` layout: MAGIC, PREPARED_VERSION (u32 LE), meta length (u32 LE),
// postcard CellMeta, postcard S57Cell. The meta comes first so a scan can
// read it without decoding the features.

/// One source file of a prepared cell as it was when the `.dpc` was made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceStamp {
    /// File name, e.g. `US5NY1BE.001`.
    pub file: String,
    /// Size in bytes.
    pub size: u64,
    /// Modification time, nanoseconds since the epoch (0 if unknown).
    pub mtime_ns: u64,
}

/// What a chart list needs to know of a cell, kept at the head of its
/// `.dpc` so it can be read without the features.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellMeta {
    /// The base first, then every file [`update_files`] listed. Empty for
    /// a cell not read from files.
    pub sources: Vec<SourceStamp>,
    pub name: String,
    pub edition: u32,
    pub update: u32,
    pub issue_date: String,
    pub compilation_scale: u32,
    pub bounds: Bounds,
    pub coverage: Vec<Vec<LatLon>>,
    /// As [`S57Cell::covers_nothing`].
    pub covers_nothing: bool,
    pub update_issues: Vec<UpdateIssue>,
    #[serde(default)]
    pub source: CellSource,
}

impl CellMeta {
    fn of(cell: &S57Cell, sources: Vec<SourceStamp>) -> CellMeta {
        CellMeta {
            sources,
            name: cell.name.clone(),
            edition: cell.edition,
            update: cell.update,
            issue_date: cell.issue_date.clone(),
            compilation_scale: cell.compilation_scale,
            bounds: cell.bounds,
            coverage: cell.coverage.clone(),
            covers_nothing: cell.covers_nothing,
            update_issues: cell.update_issues.clone(),
            source: cell.source,
        }
    }

    /// As [`S57Cell::rank_scale`].
    pub fn rank_scale(&self) -> u32 {
        match self.source {
            CellSource::Cm93 => crate::CM93_RANK,
            CellSource::S57 => self.scale(),
        }
    }

    /// The scale to compare this cell by, as [`S57Cell::scale`].
    pub fn scale(&self) -> u32 {
        if self.compilation_scale == 0 {
            S57Cell::NO_SCALE
        } else {
            self.compilation_scale
        }
    }
}

/// A cell with a spatial index over its features.
pub struct PreparedCell {
    pub cell: S57Cell,
    /// The cell's metadata; `sources` is empty unless the cell was read
    /// through [`open_prepared`].
    pub meta: CellMeta,
    index: FeatureGrid,
    /// Every DEPCNT VALDCO, sorted, without repeats (see
    /// [`PreparedCell::depth_contours_m`]).
    contours_m: Vec<f64>,
    /// By feature index, see [`PreparedCell::water_round_m`].
    water_round: Mutex<HashMap<usize, Option<f64>>>,
}

/// Whether `f` is an area that may hold a [`PreparedCell::water_round_m`].
fn may_hold_water_round(f: &Feature) -> bool {
    matches!(f.class.as_str(), "OBSTRN" | "WRECKS" | "UWTROC")
        && matches!(f.geometry, Geometry::Area(_))
}

impl PreparedCell {
    /// Indexes a cell already in memory (one read by [`S57Cell::open`], or
    /// one built by hand in tests).
    pub fn new(cell: S57Cell) -> PreparedCell {
        let meta = CellMeta::of(&cell, Vec::new());
        PreparedCell::with_meta(cell, meta)
    }

    fn with_meta(cell: S57Cell, meta: CellMeta) -> PreparedCell {
        let index = FeatureGrid::new(&cell);
        let contours_m = depth_contours(&cell.features);
        PreparedCell {
            cell,
            meta,
            index,
            contours_m,
            water_round: Mutex::default(),
        }
    }

    /// The depth of the water round the danger area that is feature
    /// `index`: what `find` answers, asked once and then remembered. It
    /// must not depend on any setting.
    pub fn water_round_m(&self, index: usize, find: impl FnOnce() -> Option<f64>) -> Option<f64> {
        let known = || {
            self.water_round
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        if let Some(&found) = known().get(&index) {
            return found;
        }
        // Not locked while searching.
        let found = find();
        known().insert(index, found);
        found
    }

    /// The depth contour values (every DEPCNT's VALDCO) of the cell, in
    /// metres, sorted, without repeats; unreadable values left out. Made
    /// once with the cell, so a drawing of each tile need not search the
    /// features for them.
    pub fn depth_contours_m(&self) -> &[f64] {
        &self.contours_m
    }

    /// The features whose bounds intersect `b`, each once, in file order.
    pub fn features_in(&self, b: &Bounds) -> impl Iterator<Item = &Feature> {
        self.index
            .candidates(b)
            .into_iter()
            .map(|i| &self.cell.features[i as usize])
            .filter(move |f| f.bounds.intersects(b))
    }

    /// Rough heap and inline size of the cell and its index, in bytes: what
    /// a memory cache should count it as. Counts vector capacities, string
    /// lengths and a fixed overhead per attribute entry.
    pub fn estimated_bytes(&self) -> usize {
        use std::mem::size_of;
        /// Per-entry overhead of a `BTreeMap` node, besides keys and values.
        const MAP_ENTRY: usize = 16;
        let rings = |r: &Vec<Vec<LatLon>>| -> usize {
            r.capacity() * size_of::<Vec<LatLon>>()
                + r.iter()
                    .map(|v| v.capacity() * size_of::<LatLon>())
                    .sum::<usize>()
        };
        let c = &self.cell;
        let mut n = size_of::<PreparedCell>()
            + c.name.capacity()
            + rings(&c.coverage)
            + rings(&self.meta.coverage)
            + self.contours_m.capacity() * size_of::<f64>();
        n += c.features.capacity() * size_of::<Feature>();
        for f in &c.features {
            n += f.class.capacity();
            n += f
                .attrs
                .iter()
                .map(|(k, v)| MAP_ENTRY + 2 * size_of::<String>() + k.capacity() + v.capacity())
                .sum::<usize>();
            n += match &f.geometry {
                Geometry::Point(_) => 0,
                Geometry::Soundings(s) => s.capacity() * size_of::<(LatLon, f64)>(),
                Geometry::Line(r) | Geometry::Area(r) => rings(r),
            };
            // What `water_round` may come to hold.
            if c.source == CellSource::Cm93 && may_hold_water_round(f) {
                n += 2 * size_of::<(usize, Option<f64>)>();
            }
        }
        n += self.index.buckets.capacity() * size_of::<Vec<u32>>()
            + self
                .index
                .buckets
                .iter()
                .map(|b| b.capacity() * size_of::<u32>())
                .sum::<usize>();
        n
    }
}

/// Every DEPCNT VALDCO of `features`, sorted, without repeats.
pub fn depth_contours(features: &[Feature]) -> Vec<f64> {
    let mut v: Vec<f64> = features
        .iter()
        .filter(|f| f.class == "DEPCNT")
        .filter_map(|f| f.attrs.get("VALDCO")?.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .collect();
    v.sort_by(f64::total_cmp);
    v.dedup();
    v
}

/// 64 x 64 buckets over the cell bounds, each listing the features whose
/// bounds touch it. A feature spanning several buckets is listed in each.
struct FeatureGrid {
    south: f64,
    west: f64,
    height: f64,
    width: f64,
    /// Longitude wraps past 180 inside the grid.
    wraps: bool,
    buckets: Vec<Vec<u32>>,
}

/// Longitude intervals (start <= end) covering a box, split at 180.
fn lon_ranges(b: &Bounds) -> [(f64, f64); 2] {
    if b.west <= b.east {
        [(b.west, b.east), (1.0, 0.0)] // second is empty
    } else {
        [(b.west, 180.0), (-180.0, b.east)]
    }
}

impl FeatureGrid {
    fn new(cell: &S57Cell) -> FeatureGrid {
        let b = cell.bounds;
        let wraps = b.west > b.east;
        let mut grid = FeatureGrid {
            south: b.south,
            west: b.west,
            height: b.north - b.south,
            width: if wraps {
                b.east + 360.0 - b.west
            } else {
                b.east - b.west
            },
            wraps,
            buckets: vec![Vec::new(); GRID * GRID],
        };
        for (i, f) in cell.features.iter().enumerate() {
            let (rows, cols) = grid.span(&f.bounds);
            for (c0, c1) in cols {
                for r in rows.0..=rows.1 {
                    for c in c0..=c1 {
                        grid.buckets[r * GRID + c].push(i as u32);
                    }
                }
            }
        }
        grid
    }

    fn row(&self, lat: f64) -> usize {
        Self::slot((lat - self.south) / self.height)
    }

    fn col(&self, lon: f64) -> usize {
        let off = if self.wraps {
            (lon - self.west).rem_euclid(360.0)
        } else {
            lon - self.west
        };
        Self::slot(off / self.width)
    }

    /// Bucket number of a fraction of the span, clamped to the grid.
    fn slot(frac: f64) -> usize {
        if frac.is_nan() {
            return 0; // a zero-size span
        }
        ((frac * GRID as f64).floor().max(0.0) as usize).min(GRID - 1)
    }

    /// Row range and column ranges (one or two) that `b` touches. A range
    /// that cannot be placed (it straddles the grid's own seam) becomes the
    /// whole axis: more candidates, never fewer.
    fn span(&self, b: &Bounds) -> ((usize, usize), Vec<(usize, usize)>) {
        let rows = (self.row(b.south), self.row(b.north));
        let cols = lon_ranges(b)
            .into_iter()
            .filter(|&(a, z)| a <= z)
            .map(|(a, z)| {
                let (c0, c1) = (self.col(a), self.col(z));
                if c0 <= c1 { (c0, c1) } else { (0, GRID - 1) }
            })
            .collect();
        (rows, cols)
    }

    /// Indexes of the features in the buckets `b` touches, sorted, no repeats.
    fn candidates(&self, b: &Bounds) -> Vec<u32> {
        let (rows, cols) = self.span(b);
        let mut out = Vec::new();
        for (c0, c1) in cols {
            for r in rows.0..=rows.1 {
                for c in c0..=c1 {
                    out.extend_from_slice(&self.buckets[r * GRID + c]);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// FNV-1a, 64 bit: stable across Rust versions, unlike `DefaultHasher`.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn dpc_path(source: &Path, cache_dir: &Path) -> Result<PathBuf, S57Error> {
    let canonical = std::fs::canonicalize(source)?;
    let hash = fnv1a(canonical.to_string_lossy().as_bytes());
    Ok(cache_dir.join(format!("{hash:016x}.dpc")))
}

/// Size and mtime of a file, as a [`SourceStamp`] records them.
fn source_stamp(source: &Path) -> Result<SourceStamp, S57Error> {
    let meta = std::fs::metadata(source)?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(0));
    let file = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(SourceStamp {
        file,
        size: meta.len(),
        mtime_ns,
    })
}

/// Stamps of the base and of every update file now beside it, base first.
///
/// An update file that cannot be stat'ed (a dangling link, or one deleted
/// since it was listed) does not fail the cell: it gets a stamp no real
/// file has (size `u64::MAX`, mtime 0), and reading the cell reports it as
/// an update that could not be applied.
fn current_stamps(base: &Path) -> Result<Vec<SourceStamp>, S57Error> {
    let mut stamps = vec![source_stamp(base)?];
    for (_, update) in update_files(base) {
        let stamp = source_stamp(&update).unwrap_or_else(|_| SourceStamp {
            file: update
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            size: u64::MAX,
            mtime_ns: 0,
        });
        stamps.push(stamp);
    }
    Ok(stamps)
}

/// The fixed head of a `.dpc` (magic, version, meta length), if it is
/// ours and of this version; the meta length is capped.
fn parse_prefix(head: &[u8; PREFIX_LEN]) -> Option<usize> {
    let version = u32::from_le_bytes(head[8..12].try_into().ok()?);
    let meta_len = u32::from_le_bytes(head[12..16].try_into().ok()?);
    if head[..8] != MAGIC || version != PREPARED_VERSION || meta_len > MAX_META_LEN {
        return None;
    }
    usize::try_from(meta_len).ok()
}

/// A whole postcard value in `bytes`, nothing after it.
fn decode_exact<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Option<T> {
    let (value, rest) = postcard::take_from_bytes::<T>(bytes).ok()?;
    rest.is_empty().then_some(value)
}

/// Whether a `.dpc` with `meta` can stand for the files now stamped
/// `stamps`: made from them, and with no update that failed. A failed
/// update may have been a passing read error, which leaves its file's
/// size and mtime as they were; preparing again is the only way to see
/// it heal. Ignored and cancelling updates were read and stay as they are.
fn is_fresh(meta: &CellMeta, stamps: &[SourceStamp]) -> bool {
    meta.sources == stamps
        && !meta
            .update_issues
            .iter()
            .any(|i| i.kind == UpdateIssueKind::Stale)
}

/// The meta of a `.dpc`, if its prefix is intact and it is fresh for
/// `stamps` ([`is_fresh`]). Reads only the prefix, never the cell. A meta
/// length past the end of the file is a damaged file, found before any
/// buffer is made.
fn read_dpc_meta(path: &Path, stamps: &[SourceStamp]) -> Option<CellMeta> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut head = [0u8; PREFIX_LEN];
    file.read_exact(&mut head).ok()?;
    let meta_len = parse_prefix(&head)?;
    let file_len = file.metadata().ok()?.len();
    if u64::try_from(PREFIX_LEN + meta_len).ok()? > file_len {
        return None;
    }
    let mut bytes = vec![0u8; meta_len];
    file.read_exact(&mut bytes).ok()?;
    let meta: CellMeta = decode_exact(&bytes)?;
    is_fresh(&meta, stamps).then_some(meta)
}

/// The meta and cell of a `.dpc`, if it is intact and fresh for `stamps`
/// ([`is_fresh`]).
fn read_dpc(path: &Path, stamps: &[SourceStamp]) -> Option<(CellMeta, S57Cell)> {
    let bytes = std::fs::read(path).ok()?;
    let head: &[u8; PREFIX_LEN] = bytes.get(..PREFIX_LEN)?.try_into().ok()?;
    let meta_len = parse_prefix(head)?;
    let meta_end = PREFIX_LEN.checked_add(meta_len)?;
    let meta: CellMeta = decode_exact(bytes.get(PREFIX_LEN..meta_end)?)?;
    if !is_fresh(&meta, stamps) {
        return None;
    }
    let cell: S57Cell = decode_exact(&bytes[meta_end..])?;
    Some((meta, cell))
}

/// Write the `.dpc` through a temp file in the same directory and a rename,
/// so a reader never sees half a file.
fn write_dpc(path: &Path, meta: &CellMeta, cell: &S57Cell) -> std::io::Result<()> {
    let to_io = |e: postcard::Error| std::io::Error::other(e);
    let meta_bytes = postcard::to_stdvec(meta).map_err(to_io)?;
    let meta_len = u32::try_from(meta_bytes.len())
        .ok()
        .filter(|&n| n <= MAX_META_LEN)
        .ok_or_else(|| std::io::Error::other("cell metadata too large"))?;
    let mut bytes = Vec::with_capacity(PREFIX_LEN + meta_bytes.len());
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&PREPARED_VERSION.to_le_bytes());
    bytes.extend_from_slice(&meta_len.to_le_bytes());
    bytes.extend(meta_bytes);
    bytes.extend(postcard::to_stdvec(cell).map_err(to_io)?);
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    // Unique per call: threads preparing the same cell must not share a
    // file. The pid in the name tells [`prune_prepared`] whose it is.
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}.{n}.tmp", std::process::id()));
    let result = std::fs::write(&tmp, &bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Read the cell with its updates and write its `.dpc`. `stamps` must be
/// taken before the read: a file changed during it then leaves stamps
/// older than the file, so the next open prepares again.
fn prepare(
    path: &Path,
    dpc: &Path,
    stamps: Vec<SourceStamp>,
) -> Result<(CellMeta, S57Cell), S57Error> {
    let cell = S57Cell::open_updated(path)?;
    let meta = CellMeta::of(&cell, stamps);
    // A cache that cannot be written only costs the next open some time.
    if let Err(e) = write_dpc(dpc, &meta, &cell) {
        eprintln!(
            "dhruva: prepared copy {} not written ({e}); the cell is read again next time",
            dpc.display()
        );
    }
    Ok((meta, cell))
}

/// Open a cell, with its update files applied, through its prepared copy
/// in `cache_dir`.
///
/// The `.dpc` is used when it was made by the same [`PREPARED_VERSION`]
/// from the same files: the base and every update file now beside it, each
/// of the same size and modification time (a new edition, or an update
/// file added, removed or changed, rebuilds it), and no update of the
/// cell's edition failed (a cell with one is read again each time, so a
/// passing read error heals). Otherwise, or if it cannot
/// be decoded, the source is read and the `.dpc` rewritten. If the `.dpc`
/// cannot be written the cell is still returned.
pub fn open_prepared(path: &Path, cache_dir: &Path) -> Result<PreparedCell, S57Error> {
    let dpc = dpc_path(path, cache_dir)?;
    let stamps = current_stamps(path)?;
    let (meta, cell) = match read_dpc(&dpc, &stamps) {
        Some(found) => found,
        None => prepare(path, &dpc, stamps)?,
    };
    Ok(PreparedCell::with_meta(cell, meta))
}

/// The metadata of a cell, from the head of its `.dpc` alone when that is
/// fresh (the same rule as [`open_prepared`]); otherwise the cell is
/// prepared, as `open_prepared` would, and its new metadata returned.
pub fn prepared_meta(path: &Path, cache_dir: &Path) -> Result<CellMeta, S57Error> {
    let dpc = dpc_path(path, cache_dir)?;
    let stamps = current_stamps(path)?;
    match read_dpc_meta(&dpc, &stamps) {
        Some(meta) => Ok(meta),
        None => Ok(prepare(path, &dpc, stamps)?.0),
    }
}

/// Delete from `cache_dir` every `.dpc` that is not the prepared copy of a
/// cell in `keep` (base `.000` paths; one that no longer exists keeps
/// nothing), and every `.tmp` not being written by this process. Other
/// files are left alone. Returns the number of files removed; a file that
/// cannot be removed is skipped.
pub fn prune_prepared(cache_dir: &Path, keep: &[PathBuf]) -> usize {
    // By file name: `cache_dir` may be spelt differently here from when
    // the files were written.
    let live: HashSet<OsString> = keep
        .iter()
        .filter_map(|p| dpc_path(p, cache_dir).ok()?.file_name().map(OsString::from))
        .collect();
    let own_pid = std::process::id().to_string();
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let stale = match path.extension().and_then(|e| e.to_str()) {
            Some("dpc") => !live.contains(&entry.file_name()),
            // `<hash>.<pid>.<n>.tmp`
            Some("tmp") => name.split('.').nth(1) != Some(own_pid.as_str()),
            _ => false,
        };
        if stale && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}
