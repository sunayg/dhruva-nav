// SPDX-License-Identifier: GPL-3.0-or-later
//! Fields as the plugin keeps and publishes them: `grids.bin`, and the step
//! from what the GRIB reader gives to what the field store wants.
//!
//! # `grids.bin`, version 1 (all numbers little-endian)
//!
//! ```text
//! file    = "DWGR" | version u16 (= 1) | count u32 | record * count
//! record  = length u32 (the bytes after this number)
//!         | quantity u8 | flags u8 (bit 0: has a height) | height_m f32
//!         | part u8 (0, or 1 for the eastern part at 180 degrees) | 0 u8
//!         | columns u32 | rows u32 | steps u32
//!         | south f64 | north f64 | west f64 | east f64   (degrees)
//!         | valid time of each step, i64 ms * steps
//!         | values, f32 * steps * (columns * rows * (2 if vector else 1))
//! ```
//!
//! A record is one field exactly as `fields.publish` wants it: rows run from
//! north to south, columns from west to east, a vector's grid is all u values
//! then all v values, and part 0 ends at 180 where part 1 starts at -180. So
//! publishing at start needs no decoding of the GRIB file and no
//! rearranging. `index.json` holds each record's offset and length, so one
//! field is read at a time. Reading never panics: every length is checked
//! against the bytes there before anything is allocated.

use crate::{Field, FieldQuantity};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

pub const MAGIC: [u8; 4] = *b"DWGR";
pub const VERSION: u16 = 1;
/// Bytes before the first record.
pub const HEADER_LEN: usize = 10;
/// The field store takes at most 241 steps a field (hourly for 10 days).
pub const MAX_STEPS: usize = 241;
/// The field store takes at most 4,000,000 points in a grid.
pub const MAX_POINTS: u64 = 4_000_000;

/// The most bytes of values one field may have (48 MB). A bigger field is
/// named and left out when a file is opened, and never read at start: the
/// plugin has 256 MiB, and a field is held whole while it is handed over.
pub const MAX_FIELD_BYTES: u64 = 48_000_000;

fn too_big_text(bytes: u64) -> String {
    format!(
        "is too big to keep ({} MB; the most is {} MB)",
        bytes / 1_000_000,
        MAX_FIELD_BYTES / 1_000_000
    )
}

/// What a field measures: the sailing set. Declared in the order of
/// importance, which is the order fields are published in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    Wind,
    PressureMsl,
    Gust,
    WaveHeight,
    WaveDir,
    WavePeriod,
    Rain,
    Current,
}

impl Quantity {
    /// The number in `grids.bin`. Never changes.
    pub fn code(self) -> u8 {
        match self {
            Quantity::Wind => 1,
            Quantity::Gust => 2,
            Quantity::PressureMsl => 3,
            Quantity::WaveHeight => 4,
            Quantity::WaveDir => 5,
            Quantity::WavePeriod => 6,
            Quantity::Rain => 7,
            Quantity::Current => 8,
        }
    }

    pub fn from_code(code: u8) -> Option<Quantity> {
        Some(match code {
            1 => Quantity::Wind,
            2 => Quantity::Gust,
            3 => Quantity::PressureMsl,
            4 => Quantity::WaveHeight,
            5 => Quantity::WaveDir,
            6 => Quantity::WavePeriod,
            7 => Quantity::Rain,
            8 => Quantity::Current,
            _ => return None,
        })
    }

    /// Wind and current have two values for each point.
    pub fn is_vector(self) -> bool {
        matches!(self, Quantity::Wind | Quantity::Current)
    }

    /// A plain name for people.
    pub fn label(self) -> &'static str {
        match self {
            Quantity::Wind => "Wind",
            Quantity::PressureMsl => "Pressure",
            Quantity::Gust => "Gusts",
            Quantity::WaveHeight => "Wave height",
            Quantity::WaveDir => "Wave direction",
            Quantity::WavePeriod => "Wave period",
            Quantity::Rain => "Rain",
            Quantity::Current => "Current",
        }
    }

    pub fn from_grib(q: FieldQuantity) -> Quantity {
        match q {
            FieldQuantity::Wind => Quantity::Wind,
            FieldQuantity::Gust => Quantity::Gust,
            FieldQuantity::PressureMsl => Quantity::PressureMsl,
            FieldQuantity::WaveHeight => Quantity::WaveHeight,
            FieldQuantity::WaveDirFrom => Quantity::WaveDir,
            FieldQuantity::WavePeriod => Quantity::WavePeriod,
            FieldQuantity::Rain => Quantity::Rain,
            FieldQuantity::Current => Quantity::Current,
        }
    }
}

/// One field (or one half of one at 180°), ready to publish.
#[derive(Debug, Clone, PartialEq)]
pub struct PubField {
    pub quantity: Quantity,
    /// 10 for wind and gusts at 10 m; `None` is the surface.
    pub height_m: Option<f32>,
    /// 0, or 1 for the eastern part of a field across 180°.
    pub part: u8,
    pub south: f64,
    pub north: f64,
    pub west: f64,
    pub east: f64,
    pub columns: u32,
    pub rows: u32,
    /// Strictly ascending, UTC ms.
    pub valid_ms: Vec<i64>,
    /// One grid for each step, one after the other.
    pub values: Vec<f32>,
}

impl PubField {
    pub fn steps(&self) -> usize {
        self.valid_ms.len()
    }

    /// Values in one grid: two for a vector.
    pub fn per_grid(&self) -> usize {
        let comps = if self.quantity.is_vector() { 2 } else { 1 };
        comps * self.columns as usize * self.rows as usize
    }

    /// Whether the field store will take it.
    pub fn validate(&self) -> Result<(), GridsError> {
        self.validate_shape()?;
        if self.values.len() != self.steps() * self.per_grid() {
            return Err(GridsError("has the wrong number of values".to_string()));
        }
        Ok(())
    }

    /// The same, without looking at the values themselves: the sizes the
    /// field says it has must be ones the store takes.
    pub fn validate_shape(&self) -> Result<(), GridsError> {
        let bad = |t: &str| Err(GridsError(t.to_string()));
        if self.part > 1 {
            return bad("the part is not 0 or 1");
        }
        if self.columns < 2 {
            return bad("has only one column");
        }
        if self.rows < 2 {
            return bad("has only one row");
        }
        if self.valid_ms.is_empty() {
            return bad("has no time steps");
        }
        if self.valid_ms.len() > MAX_STEPS {
            return Err(GridsError(format!(
                "has {} time steps; the most is {MAX_STEPS}",
                self.valid_ms.len()
            )));
        }
        if u64::from(self.columns) * u64::from(self.rows) > MAX_POINTS {
            return bad("has too many points in a grid");
        }
        let bytes = 4 * self.per_grid() as u64 * self.steps() as u64;
        if bytes > MAX_FIELD_BYTES {
            return Err(GridsError(too_big_text(bytes)));
        }
        if self.valid_ms.windows(2).any(|w| w[0] >= w[1]) {
            return bad("has times that do not ascend");
        }
        let ok_lat = |v: f64| v.is_finite() && (-90.0..=90.0).contains(&v);
        let ok_lon = |v: f64| v.is_finite() && (-180.0..=180.0).contains(&v);
        if !(ok_lat(self.south) && ok_lat(self.north) && self.south < self.north) {
            return bad("has a bad latitude range");
        }
        if !(ok_lon(self.west) && ok_lon(self.east) && self.west < self.east) {
            return bad("has a bad longitude range");
        }
        if let Some(h) = self.height_m
            && !(h.is_finite() && h >= 0.0)
        {
            return bad("has a bad height");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridsError(pub String);

impl fmt::Display for GridsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GridsError {}

/// The start of a `grids.bin` with `count` records.
pub fn encode_header(count: u32) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    h[..4].copy_from_slice(&MAGIC);
    h[4..6].copy_from_slice(&VERSION.to_le_bytes());
    h[6..10].copy_from_slice(&count.to_le_bytes());
    h
}

/// A reader that checks every length.
struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], GridsError> {
        let end = self.pos.checked_add(n);
        match end.and_then(|e| self.b.get(self.pos..e)) {
            Some(s) => {
                self.pos += n;
                Ok(s)
            }
            None => Err(GridsError("the grids file is cut short".into())),
        }
    }
    fn u8(&mut self) -> Result<u8, GridsError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, GridsError> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().unwrap_or([0; 2]),
        ))
    }
    fn u32(&mut self) -> Result<u32, GridsError> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().unwrap_or([0; 4]),
        ))
    }
    fn f32(&mut self) -> Result<f32, GridsError> {
        Ok(f32::from_le_bytes(
            self.take(4)?.try_into().unwrap_or([0; 4]),
        ))
    }
    fn f64(&mut self) -> Result<f64, GridsError> {
        Ok(f64::from_le_bytes(
            self.take(8)?.try_into().unwrap_or([0; 8]),
        ))
    }
    fn i64(&mut self) -> Result<i64, GridsError> {
        Ok(i64::from_le_bytes(
            self.take(8)?.try_into().unwrap_or([0; 8]),
        ))
    }
}

/// The number of records a `grids.bin` starts with.
pub fn decode_header(bytes: &[u8]) -> Result<u32, GridsError> {
    let mut r = Reader { b: bytes, pos: 0 };
    if r.take(4)? != MAGIC {
        return Err(GridsError("this is not a Weather grids file".into()));
    }
    let v = r.u16()?;
    if v != VERSION {
        return Err(GridsError(format!("grids file version {v} is not known")));
    }
    r.u32()
}

/// A record up to its values: the length (which counts the values too),
/// what the field is, the box and the times. The values follow, as `f32`
/// little-endian, so a big field is written without a second copy.
pub fn record_head(f: &PubField) -> Result<Vec<u8>, GridsError> {
    f.validate()?;
    let body = 1 + 1 + 4 + 1 + 1 + 12 + 32 + 8 * f.valid_ms.len() + 4 * f.values.len();
    let mut out = Vec::with_capacity(4 + body - 4 * f.values.len());
    out.extend_from_slice(&(body as u32).to_le_bytes());
    out.push(f.quantity.code());
    out.push(u8::from(f.height_m.is_some()));
    out.extend_from_slice(&f.height_m.unwrap_or(0.0).to_le_bytes());
    out.push(f.part);
    out.push(0);
    out.extend_from_slice(&f.columns.to_le_bytes());
    out.extend_from_slice(&f.rows.to_le_bytes());
    out.extend_from_slice(&(f.valid_ms.len() as u32).to_le_bytes());
    for v in [f.south, f.north, f.west, f.east] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for t in &f.valid_ms {
        out.extend_from_slice(&t.to_le_bytes());
    }
    Ok(out)
}

/// One record, with its length in front.
pub fn encode_record(f: &PubField) -> Result<Vec<u8>, GridsError> {
    let mut out = record_head(f)?;
    out.reserve(4 * f.values.len());
    for v in &f.values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    Ok(out)
}

/// Bytes of a record before its times: the length and the fixed fields.
pub const RECORD_FIXED: usize = 56;
/// The most bytes one record's head can have (all steps).
pub const MAX_HEAD: usize = RECORD_FIXED + 8 * MAX_STEPS;

/// What a record says about itself, without its values.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordHead {
    pub quantity: Quantity,
    pub height_m: Option<f32>,
    pub part: u8,
    pub south: f64,
    pub north: f64,
    pub west: f64,
    pub east: f64,
    pub columns: u32,
    pub rows: u32,
    pub valid_ms: Vec<i64>,
    /// Where the values start, from the start of the record.
    pub values_at: u64,
}

impl RecordHead {
    pub fn steps(&self) -> usize {
        self.valid_ms.len()
    }

    /// Values in one grid: two for a vector.
    pub fn per_grid(&self) -> usize {
        let comps = if self.quantity.is_vector() { 2 } else { 1 };
        comps * self.columns as usize * self.rows as usize
    }
}

/// The head of a record. `bytes` starts with the record (at least its
/// head, at most all of it); `record_len` is how long the whole record is
/// (from the index). Checks the sizes before anything big is made.
pub fn decode_head(bytes: &[u8], record_len: u64) -> Result<RecordHead, GridsError> {
    let mut r = Reader { b: bytes, pos: 0 };
    let len = u64::from(r.u32()?);
    if len + 4 != record_len {
        return Err(GridsError("a field record has the wrong length".into()));
    }
    let code = r.u8()?;
    let quantity = Quantity::from_code(code)
        .ok_or_else(|| GridsError(format!("a field has a quantity ({code}) not known here")))?;
    let flags = r.u8()?;
    let height = r.f32()?;
    let part = r.u8()?;
    let _reserved = r.u8()?;
    let columns = r.u32()?;
    let rows = r.u32()?;
    let steps = r.u32()? as usize;
    let (south, north, west, east) = (r.f64()?, r.f64()?, r.f64()?, r.f64()?);
    if steps > MAX_STEPS {
        return Err(GridsError(format!(
            "has {steps} time steps; the most is {MAX_STEPS}"
        )));
    }
    let comps: u64 = if quantity.is_vector() { 2 } else { 1 };
    let values = u64::from(columns)
        .checked_mul(u64::from(rows))
        .and_then(|p| p.checked_mul(comps))
        .and_then(|g| g.checked_mul(steps as u64));
    let times_end = (RECORD_FIXED + 8 * steps) as u64;
    let need = values
        .and_then(|v| v.checked_mul(4))
        .and_then(|v| v.checked_add(times_end));
    if need != Some(record_len) {
        return Err(GridsError("a field record is not the size it says".into()));
    }
    if values.is_some_and(|v| v * 4 > MAX_FIELD_BYTES) {
        return Err(GridsError(too_big_text(values.unwrap_or(0) * 4)));
    }
    let valid_ms = (0..steps).map(|_| r.i64()).collect::<Result<Vec<_>, _>>()?;
    let head = RecordHead {
        quantity,
        height_m: (flags & 1 != 0).then_some(height),
        part,
        south,
        north,
        west,
        east,
        columns,
        rows,
        valid_ms,
        values_at: times_end,
    };
    // The same rules as a field being saved, without the values.
    let probe = PubField {
        quantity,
        height_m: head.height_m,
        part,
        south,
        north,
        west,
        east,
        columns,
        rows,
        valid_ms: head.valid_ms.clone(),
        values: Vec::new(),
    };
    probe.validate_shape()?;
    Ok(head)
}

/// One record, exactly: any byte more or less is an error.
pub fn decode_record(bytes: &[u8]) -> Result<PubField, GridsError> {
    let head = decode_head(bytes, bytes.len() as u64)?;
    let vals = bytes
        .get(head.values_at as usize..)
        .ok_or_else(|| GridsError("the grids file is cut short".into()))?;
    let values = vals
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();
    let f = PubField {
        quantity: head.quantity,
        height_m: head.height_m,
        part: head.part,
        south: head.south,
        north: head.north,
        west: head.west,
        east: head.east,
        columns: head.columns,
        rows: head.rows,
        valid_ms: head.valid_ms,
        values,
    };
    f.validate()?;
    Ok(f)
}

/// A whole file in memory (for tests and tools; the plugin reads records
/// one at a time).
pub fn encode_file(fields: &[PubField]) -> Result<Vec<u8>, GridsError> {
    let mut out = encode_header(fields.len() as u32).to_vec();
    for f in fields {
        out.extend_from_slice(&encode_record(f)?);
    }
    Ok(out)
}

pub fn decode_file(bytes: &[u8]) -> Result<Vec<PubField>, GridsError> {
    let count = decode_header(bytes)?;
    let mut pos = HEADER_LEN;
    let mut out = Vec::new();
    for _ in 0..count {
        let head = bytes
            .get(pos..pos + 4)
            .ok_or_else(|| GridsError("the grids file is cut short".into()))?;
        let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let end = pos
            .checked_add(4)
            .and_then(|p| p.checked_add(len))
            .ok_or_else(|| GridsError("a field record is too long".into()))?;
        let rec = bytes
            .get(pos..end)
            .ok_or_else(|| GridsError("the grids file is cut short".into()))?;
        out.push(decode_record(rec)?);
        pos = end;
    }
    if pos != bytes.len() {
        return Err(GridsError(
            "the grids file has extra bytes at the end".into(),
        ));
    }
    Ok(out)
}

/// A field or message the plugin could not put on the chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    pub what: String,
    pub reason: String,
}

/// From the GRIB reader's fields to fields the store takes, one group at a
/// time (the source fields are given up as they are used, so a big file is
/// never held twice). See the notes of the reader for the grids it gives
/// (south to north, west to east, longitudes -180..180, one piece on each
/// side of 180°).
///
/// What changes on the way:
/// * rows run north to south, as `fields.publish` wants;
/// * a field across 180° (the reader gives two pieces) or a world grid
///   becomes columns on an even lattice that reaches 180° (part 0) and
///   starts at -180° (part 1), so spacing is `(east - west) / (columns - 1)`
///   as the store assumes. When 180° is a column of the source (the usual
///   case) the values are copied as they are; when it falls between two
///   columns the values near the seam are blended from their neighbours
///   (wave directions the short way round);
/// * a second grid of a quantity and level that is already shown is named
///   and left out, because the store keeps one field for each identity.
pub fn convert<E>(
    fields: Vec<Field>,
    skipped: &mut Vec<Skipped>,
    mut emit: impl FnMut(PubField) -> Result<(), E>,
) -> Result<(), E> {
    let mut slots: Vec<Option<Field>> = fields.into_iter().map(Some).collect();
    let mut seen: BTreeSet<(Quantity, Option<u32>)> = BTreeSet::new();
    for i in 0..slots.len() {
        let Some(a) = slots[i].take() else {
            continue;
        };
        let what = Quantity::from_grib(a.quantity).label().to_string();
        // The piece that continues this one across 180°, if there is one.
        let partner = (i + 1..slots.len()).find(|&j| {
            slots[j]
                .as_ref()
                .is_some_and(|b| meets(&a, b) || meets(b, &a))
        });
        let b = partner.and_then(|j| slots[j].take());
        let made = match &b {
            Some(b) if meets(&a, b) => pair(&a, b),
            Some(b) => pair(b, &a),
            None => single(&a),
        };
        drop((a, b));
        let parts = match made {
            Ok(p) => p,
            Err(reason) => {
                skipped.push(Skipped { what, reason });
                continue;
            }
        };
        let Some(first) = parts.first() else { continue };
        if !seen.insert((first.quantity, first.height_m.map(f32::to_bits))) {
            skipped.push(Skipped {
                what,
                reason: "is a second grid of one kind; only the first is used".to_string(),
            });
            continue;
        }
        for p in parts {
            match p.validate() {
                Ok(()) => emit(p)?,
                Err(e) => skipped.push(Skipped {
                    what: what.clone(),
                    reason: e.0,
                }),
            }
        }
    }
    Ok(())
}

/// [`convert`] for tests and small inputs: everything at once.
pub fn from_grib(fields: &[Field]) -> (Vec<PubField>, Vec<Skipped>) {
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    let _ = convert::<()>(fields.to_vec(), &mut skipped, |p| {
        out.push(p);
        Ok(())
    });
    (out, skipped)
}

fn lon_step(f: &Field) -> Option<f64> {
    (f.columns > 1).then(|| (f.lon_east - f.lon_west) / f64::from(f.columns - 1))
}

fn same_grid_kind(a: &Field, b: &Field) -> bool {
    a.quantity == b.quantity
        && a.vector == b.vector
        && a.height_m == b.height_m
        && a.rows == b.rows
        && (a.lat_south - b.lat_south).abs() < 1e-6
        && (a.lat_north - b.lat_north).abs() < 1e-6
        && a.valid_ms == b.valid_ms
        && a.grids.len() == b.grids.len()
}

/// Whether `a` ends on the column `b` starts with: both hold 180°, as when
/// each side of it was asked for as a box of its own (NOMADS).
fn shares_column(a: &Field, b: &Field) -> bool {
    (b.lon_west + 360.0 - a.lon_east).abs() <= 1e-4
}

/// `b` continues `a` to the east across 180°, with one step between them or
/// one column in both.
fn meets(a: &Field, b: &Field) -> bool {
    if !same_grid_kind(a, b) || a.columns < 1 || b.columns < 1 {
        return false;
    }
    let step = match (lon_step(a), lon_step(b)) {
        (Some(x), Some(y)) if (x - y).abs() > 1e-3 * x.abs().max(1e-9) => return false,
        (Some(x), _) | (None, Some(x)) => x,
        (None, None) => return false,
    };
    if step <= 0.0 {
        return false;
    }
    let gap = b.lon_west + 360.0 - a.lon_east;
    a.lon_east > b.lon_west && (shares_column(a, b) || (gap - step).abs() <= 1e-4 * step + 1e-6)
}

fn comps(f: &Field) -> usize {
    if f.vector { 2 } else { 1 }
}

/// Whether the grids are the sizes the field says (a damaged reader result
/// must not index out of range here).
fn consistent(f: &Field) -> bool {
    let per = comps(f) * f.rows as usize * f.columns as usize;
    f.grids.len() == f.valid_ms.len() && f.grids.iter().all(|g| g.len() == per)
}

/// `a` to `b` at fraction `t` of the way; wave directions go the short way
/// round; no data stays no data.
fn blend(a: f32, b: f32, t: f64, circular: bool) -> f32 {
    if t <= 1e-9 {
        return a;
    }
    if t >= 1.0 - 1e-9 {
        return b;
    }
    if a.is_nan() || b.is_nan() {
        return f32::NAN;
    }
    if circular {
        let mut d = (f64::from(b) - f64::from(a)).rem_euclid(360.0);
        if d > 180.0 {
            d -= 360.0;
        }
        return (f64::from(a) + d * t).rem_euclid(360.0) as f32;
    }
    (f64::from(a) + (f64::from(b) - f64::from(a)) * t) as f32
}

/// One or two source pieces side by side, as one row of columns. `wrap`:
/// the last column is followed by the first (a world grid).
struct Ring<'a> {
    pieces: Vec<&'a Field>,
    wrap: bool,
    /// The first column of the second piece is the last of the first.
    shared: bool,
}

impl Ring<'_> {
    fn columns(&self) -> usize {
        let all: usize = self.pieces.iter().map(|p| p.columns as usize).sum();
        all - usize::from(self.shared)
    }

    /// The value of component `c` at row `r` (south first) and column `i`
    /// (counted from the west of the first piece; outside the ring it wraps
    /// or stops at the edge).
    fn at(&self, s: usize, c: usize, r: usize, i: isize) -> f32 {
        let total = self.columns() as isize;
        let mut i = if self.wrap {
            i.rem_euclid(total)
        } else {
            i.clamp(0, total - 1)
        } as usize;
        for (k, p) in self.pieces.iter().enumerate() {
            let n = p.columns as usize;
            let skip = usize::from(self.shared && k == 1);
            if i < n - skip {
                let rows = p.rows as usize;
                return p.grids[s][c * rows * n + r * n + i + skip];
            }
            i -= n - skip;
        }
        f32::NAN
    }
}

/// The values of `ring` at the longitudes `xs` (unwrapped, in the units of
/// `x0`, the longitude of its first column, and `step` apart), rows north to
/// south. Where an `x` is a column the value is copied.
fn resample(ring: &Ring, x0: f64, step: f64, xs: &[f64], circular: bool) -> Vec<f32> {
    let first = ring.pieces[0];
    let (rows, n, steps) = (first.rows as usize, comps(first), first.grids.len());
    let mut out = Vec::with_capacity(steps * n * rows * xs.len());
    let clean = |v: f32| if v.is_infinite() { f32::NAN } else { v };
    for s in 0..steps {
        for c in 0..n {
            for out_row in 0..rows {
                let r = rows - 1 - out_row;
                for &x in xs {
                    let t = (x - x0) / step;
                    let mut i0 = t.floor();
                    let mut frac = t - i0;
                    if frac > 1.0 - 1e-6 {
                        i0 += 1.0;
                        frac = 0.0;
                    } else if frac < 1e-6 {
                        frac = 0.0;
                    }
                    let i0 = i0 as isize;
                    let a = ring.at(s, c, r, i0);
                    let v = if frac == 0.0 {
                        a
                    } else {
                        blend(a, ring.at(s, c, r, i0 + 1), frac, circular)
                    };
                    out.push(clean(v));
                }
            }
        }
    }
    out
}

fn shaped(f: &Field, part: u8, west: f64, east: f64, columns: usize, values: Vec<f32>) -> PubField {
    PubField {
        quantity: Quantity::from_grib(f.quantity),
        height_m: f.height_m,
        part,
        south: f.lat_south,
        north: f.lat_north,
        west,
        east,
        columns: columns as u32,
        rows: f.rows,
        valid_ms: f.valid_ms.clone(),
        values,
    }
}

/// The bytes the values of a source field take once kept.
fn source_bytes(f: &Field) -> u64 {
    4 * comps(f) as u64 * u64::from(f.rows) * u64::from(f.columns) * f.grids.len() as u64
}

fn single(f: &Field) -> Result<Vec<PubField>, String> {
    if !consistent(f) {
        return Err("has grids that do not match its size".into());
    }
    if source_bytes(f) > MAX_FIELD_BYTES {
        return Err(too_big_text(source_bytes(f)));
    }
    if f.columns < 2 {
        return Err("has only one column".into());
    }
    if f.rows < 2 {
        return Err("has only one row".into());
    }
    let n = f.columns as usize;
    let step = lon_step(f).unwrap_or(0.0);
    let tol = 0.01 * step + 1e-6;
    let global = step > 0.0 && (f.lon_east - f.lon_west) + step >= 360.0 - tol;
    let circular = f.quantity == FieldQuantity::WaveDirFrom;
    if global {
        // One closed part from -180 to 180: the column at 180 is the one
        // at -180 again.
        let count = (360.0 / step).round() as usize;
        let xs: Vec<f64> = (0..=count).map(|j| -180.0 + j as f64 * step).collect();
        let ring = Ring {
            pieces: vec![f],
            wrap: true,
            shared: false,
        };
        let v = resample(&ring, f.lon_west, step, &xs, circular);
        return Ok(vec![shaped(f, 0, -180.0, 180.0, xs.len(), v)]);
    }
    // Rows flipped, columns as they are.
    let ring = Ring {
        pieces: vec![f],
        wrap: false,
        shared: false,
    };
    let xs: Vec<f64> = (0..n).map(|j| f.lon_west + j as f64 * step).collect();
    let v = resample(&ring, f.lon_west, step.max(1e-9), &xs, circular);
    Ok(vec![shaped(f, 0, f.lon_west, f.lon_east, n, v)])
}

fn pair(a: &Field, b: &Field) -> Result<Vec<PubField>, String> {
    if !consistent(a) || !consistent(b) {
        return Err("has grids that do not match its size".into());
    }
    if source_bytes(a) + source_bytes(b) > MAX_FIELD_BYTES {
        return Err(too_big_text(source_bytes(a) + source_bytes(b)));
    }
    if a.rows < 2 {
        return Err("has only one row".into());
    }
    let step = lon_step(a)
        .or_else(|| lon_step(b))
        .ok_or_else(|| "has only one column".to_string())?;
    let circular = a.quantity == FieldQuantity::WaveDirFrom;
    let ring = Ring {
        pieces: vec![a, b],
        wrap: false,
        shared: shares_column(a, b),
    };
    // Columns on the lattice that has a column at 180: going west from 180
    // for part 0, east from 180 (that is -180) for part 1.
    let limit = ring.columns() + 2;
    let mut west: Vec<f64> = (0..limit)
        .map(|j| 180.0 - j as f64 * step)
        .take_while(|x| *x >= a.lon_west - 1e-6)
        .collect();
    west.reverse();
    let east: Vec<f64> = (0..limit)
        .map(|j| 180.0 + j as f64 * step)
        .take_while(|x| *x <= b.lon_east + 360.0 + 1e-6)
        .collect();
    let mut parts = Vec::new();
    if west.len() >= 2 {
        let v = resample(&ring, a.lon_west, step, &west, circular);
        parts.push(shaped(a, 0, west[0], 180.0, west.len(), v));
    }
    if east.len() >= 2 {
        let v = resample(&ring, a.lon_west, step, &east, circular);
        let last = east[east.len() - 1] - 360.0;
        // When the west part is missing, this one stands alone as part 0.
        let part = if parts.is_empty() { 0 } else { 1 };
        parts.push(shaped(b, part, -180.0, last, east.len(), v));
    }
    if parts.is_empty() {
        return Err("has too few columns on either side of 180°".to_string());
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scalar(q: Quantity) -> PubField {
        PubField {
            quantity: q,
            height_m: None,
            part: 0,
            south: 40.0,
            north: 41.0,
            west: -10.0,
            east: -9.0,
            columns: 2,
            rows: 2,
            valid_ms: vec![1_000, 2_000],
            values: vec![1.0, 2.0, 3.0, f32::NAN, 5.0, 6.0, 7.0, 8.0],
        }
    }

    fn wind() -> PubField {
        PubField {
            quantity: Quantity::Wind,
            height_m: Some(10.0),
            part: 1,
            values: (0..16).map(|i| i as f32).collect(),
            ..scalar(Quantity::Wind)
        }
    }

    #[test]
    fn quantity_codes_round_trip_and_never_change() {
        let all = [
            (Quantity::Wind, 1),
            (Quantity::Gust, 2),
            (Quantity::PressureMsl, 3),
            (Quantity::WaveHeight, 4),
            (Quantity::WaveDir, 5),
            (Quantity::WavePeriod, 6),
            (Quantity::Rain, 7),
            (Quantity::Current, 8),
        ];
        for (q, code) in all {
            assert_eq!(q.code(), code, "{q:?}");
            assert_eq!(Quantity::from_code(code), Some(q));
        }
        assert_eq!(Quantity::from_code(0), None);
        assert_eq!(Quantity::from_code(9), None);
    }

    #[test]
    fn grids_bin_round_trips_scalar_and_vector() {
        let fields = vec![scalar(Quantity::PressureMsl), wind()];
        let bytes = encode_file(&fields).unwrap();
        assert_eq!(&bytes[..4], b"DWGR");
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 1);
        let back = decode_file(&bytes).unwrap();
        assert_eq!(back.len(), 2);
        // NaN is not equal to itself: compare by bits.
        for (a, b) in fields.iter().zip(&back) {
            assert_eq!(a.quantity, b.quantity);
            assert_eq!(a.height_m, b.height_m);
            assert_eq!(a.part, b.part);
            assert_eq!(a.valid_ms, b.valid_ms);
            assert_eq!(
                (a.south, a.north, a.west, a.east),
                (b.south, b.north, b.west, b.east)
            );
            let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&a.values), bits(&b.values));
        }
    }

    #[test]
    fn a_record_is_read_by_itself() {
        let rec = encode_record(&wind()).unwrap();
        let f = decode_record(&rec).unwrap();
        assert_eq!(f.part, 1);
        assert_eq!(f.per_grid(), 8);
        // Not a byte more or less.
        assert!(decode_record(&rec[..rec.len() - 1]).is_err());
        let mut longer = rec.clone();
        longer.push(0);
        assert!(decode_record(&longer).is_err());
    }

    #[test]
    fn reading_never_panics_on_truncated_or_damaged_bytes() {
        let bytes = encode_file(&[scalar(Quantity::Rain), wind()]).unwrap();
        // Every prefix: an error, never a panic, and never a field.
        for n in 0..bytes.len() {
            assert!(decode_file(&bytes[..n]).is_err(), "prefix {n}");
        }
        // Every byte flipped, then ten thousand random damages.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for i in 0..bytes.len() {
            let mut b = bytes.clone();
            b[i] ^= 0xff;
            let _ = decode_file(&b);
        }
        for _ in 0..10_000 {
            let mut b = bytes.clone();
            for _ in 0..1 + next() % 4 {
                let i = (next() % b.len() as u64) as usize;
                b[i] = next() as u8;
            }
            let _ = decode_file(&b);
        }
        // A tiny record that claims a huge grid: refused before any
        // allocation.
        let mut huge = encode_record(&scalar(Quantity::Rain)).unwrap();
        huge[4 + 8..4 + 12].copy_from_slice(&u32::MAX.to_le_bytes()); // columns
        huge[4 + 12..4 + 16].copy_from_slice(&u32::MAX.to_le_bytes()); // rows
        huge[4 + 16..4 + 20].copy_from_slice(&u32::MAX.to_le_bytes()); // steps
        assert!(decode_record(&huge).is_err());
    }

    #[test]
    fn a_wrong_magic_or_version_is_named() {
        let mut bytes = encode_file(&[scalar(Quantity::Rain)]).unwrap();
        bytes[0] = b'X';
        assert!(decode_file(&bytes).unwrap_err().0.contains("not a Weather"));
        let mut bytes = encode_file(&[scalar(Quantity::Rain)]).unwrap();
        bytes[4] = 9;
        assert!(decode_file(&bytes).unwrap_err().0.contains("version"));
    }

    #[test]
    fn a_field_the_store_would_refuse_is_not_encoded() {
        let mut f = scalar(Quantity::Rain);
        f.columns = 1;
        f.values = vec![0.0; 4];
        assert!(f.validate().is_err());
        let mut f = scalar(Quantity::Rain);
        f.valid_ms = vec![5, 5];
        assert!(f.validate().is_err(), "valid times must ascend");
        let mut f = scalar(Quantity::Rain);
        f.values.pop();
        assert!(encode_record(&f).is_err(), "wrong number of values");
    }

    // ---- from the GRIB reader

    fn gfield(
        q: FieldQuantity,
        (west, east): (f64, f64),
        columns: u32,
        rows: u32,
        grids: Vec<Vec<f32>>,
    ) -> Field {
        Field {
            quantity: q,
            vector: matches!(q, FieldQuantity::Wind | FieldQuantity::Current),
            height_m: None,
            lat_south: 10.0,
            lat_north: 11.0,
            lon_west: west,
            lon_east: east,
            columns,
            rows,
            valid_ms: (0..grids.len() as i64).map(|i| 1_000 + i * 1_000).collect(),
            grids,
        }
    }

    #[test]
    fn rows_are_flipped_to_north_first_and_u_v_separately() {
        // 3 columns, 2 rows. South row first in the reader's grid.
        let u = [1.0, 2.0, 3.0, /* north */ 4.0, 5.0, 6.0];
        let v = [11.0, 12.0, 13.0, /* north */ 14.0, 15.0, 16.0];
        let g: Vec<f32> = u.iter().chain(&v).copied().collect();
        let mut f = gfield(FieldQuantity::Wind, (-10.0, -8.0), 3, 2, vec![g]);
        f.height_m = Some(10.0);
        let (out, skipped) = from_grib(&[f]);
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(out.len(), 1);
        let p = &out[0];
        assert_eq!((p.part, p.columns, p.rows), (0, 3, 2));
        assert_eq!(p.height_m, Some(10.0));
        assert_eq!(
            p.values,
            [
                4.0, 5.0, 6.0, 1.0, 2.0, 3.0, 14.0, 15.0, 16.0, 11.0, 12.0, 13.0
            ]
        );
        // The north-west corner is the first value.
        assert_eq!(p.values[0], 4.0);
        assert_eq!(
            (p.south, p.north, p.west, p.east),
            (10.0, 11.0, -10.0, -8.0)
        );
    }

    #[test]
    fn a_split_across_180_gets_a_seam_column_at_180() {
        // 170..190 in 5 degree steps, five columns: the reader gives 170, 175
        // and -180, -175, -170. Two rows, one scalar step.
        let east = gfield(
            FieldQuantity::PressureMsl,
            (170.0, 175.0),
            2,
            2,
            vec![vec![0.0, 1.0, 5.0, 6.0]],
        );
        let west = gfield(
            FieldQuantity::PressureMsl,
            (-180.0, -170.0),
            3,
            2,
            vec![vec![2.0, 3.0, 4.0, 7.0, 8.0, 9.0]],
        );
        let (out, skipped) = from_grib(&[east, west]);
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(out.len(), 2);
        let (p0, p1) = (&out[0], &out[1]);
        assert_eq!((p0.part, p1.part), (0, 1));
        // Part 0 ends at 180 with the point at -180 (the first of part 1).
        assert_eq!((p0.west, p0.east, p0.columns), (170.0, 180.0, 3));
        assert_eq!(p0.values, [5.0, 6.0, 7.0, 0.0, 1.0, 2.0]);
        // Part 1 starts at -180.
        assert_eq!((p1.west, p1.east, p1.columns), (-180.0, -170.0, 3));
        assert_eq!(p1.values, [7.0, 8.0, 9.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn a_split_with_the_seam_between_columns_is_resampled_on_an_even_lattice() {
        // Columns at 178.5, 179.5 and -179.5, -178.5, one degree apart: 180
        // is half way between 179.5 and -179.5, so the columns are moved to
        // ..., 179, 180 and -180, -179 (blended from their neighbours).
        let east = gfield(
            FieldQuantity::PressureMsl,
            (178.5, 179.5),
            2,
            2,
            vec![vec![10.0, 20.0, 1.0, 2.0]],
        );
        let west = gfield(
            FieldQuantity::PressureMsl,
            (-179.5, -178.5),
            2,
            2,
            vec![vec![40.0, 50.0, 3.0, 4.0]],
        );
        let (out, _) = from_grib(&[east, west]);
        assert_eq!(out.len(), 2);
        // South row 10 20 | 40 50, north row 1 2 | 3 4, as a ring.
        assert_eq!(
            (out[0].west, out[0].east, out[0].columns),
            (179.0, 180.0, 2)
        );
        assert_eq!(out[0].values, [1.5, 2.5, 15.0, 30.0]);
        assert_eq!(
            (out[1].west, out[1].east, out[1].columns),
            (-180.0, -179.0, 2)
        );
        assert_eq!(out[1].values, [2.5, 3.5, 30.0, 45.0]);
    }

    #[test]
    fn two_pieces_that_both_hold_the_180_column_are_joined() {
        // What NOMADS answers for 170 E to 170 W, asked as two boxes: 180 is
        // the last column of one and, as -180, the first of the other.
        let west = gfield(
            FieldQuantity::PressureMsl,
            (170.0, 180.0),
            3,
            2,
            vec![vec![0.0, 1.0, 2.0, 5.0, 6.0, 7.0]],
        );
        let east = gfield(
            FieldQuantity::PressureMsl,
            (-180.0, -170.0),
            3,
            2,
            vec![vec![2.0, 3.0, 4.0, 7.0, 8.0, 9.0]],
        );
        for fields in [[west.clone(), east.clone()], [east, west]] {
            let (out, skipped) = from_grib(&fields);
            assert!(skipped.is_empty(), "{skipped:?}");
            assert_eq!(out.len(), 2);
            assert_eq!(
                (out[0].west, out[0].east, out[0].columns),
                (170.0, 180.0, 3)
            );
            assert_eq!(out[0].values, [5.0, 6.0, 7.0, 0.0, 1.0, 2.0]);
            assert_eq!(
                (out[1].west, out[1].east, out[1].columns),
                (-180.0, -170.0, 3)
            );
            assert_eq!(out[1].values, [7.0, 8.0, 9.0, 2.0, 3.0, 4.0]);
        }
    }

    #[test]
    fn two_nomads_boxes_read_from_grib_join_across_180() {
        use crate::grib_common::{Msg, file};
        // 177 to 180 E and 180 to 177 W, longitudes as GFS writes them.
        let box_of = |lon1: f64, lon2: f64| {
            Msg::new(0, 3, 1, 0, vec![101_300.0; 8])
                .at_level(101, 0)
                .grid(4, 2, -20.0, lon1, -19.0, lon2)
        };
        let bytes = file(&[box_of(177.0, 180.0), box_of(180.0, 183.0)]);
        let read = crate::read_file(&bytes);
        let (out, skipped) = from_grib(&read.fields);
        assert!(skipped.is_empty(), "{skipped:?} {:?}", read.skipped);
        let edges: Vec<_> = out.iter().map(|p| (p.west, p.east)).collect();
        assert_eq!(edges, [(177.0, 180.0), (-180.0, -177.0)]);
    }

    #[test]
    fn every_output_has_the_even_spacing_the_store_assumes() {
        // (east - west) / (columns - 1) is the source step, for each way a
        // field can meet 180°: plain, split on a column, split between two,
        // a world grid from -180 and one offset from it.
        let rain = |w: f64, e: f64, cols: u32| {
            gfield(
                FieldQuantity::Rain,
                (w, e),
                cols,
                2,
                vec![(0..2 * cols).map(|i| i as f32).collect()],
            )
        };
        let cases: Vec<(Vec<Field>, f64)> = vec![
            (vec![rain(10.0, 14.0, 5)], 1.0),
            (vec![rain(170.0, 175.0, 2), rain(-180.0, -170.0, 3)], 5.0),
            (vec![rain(177.5, 179.5, 3), rain(-179.5, -177.5, 3)], 1.0),
            (vec![rain(-180.0, 90.0, 4)], 90.0),
            (vec![rain(-135.0, 135.0, 4)], 90.0),
            (vec![rain(-179.875, 179.875, 1440)], 0.25),
        ];
        for (fields, step) in cases {
            let (out, skipped) = from_grib(&fields);
            assert!(skipped.is_empty(), "{skipped:?}");
            assert!(!out.is_empty());
            for p in &out {
                let got = (p.east - p.west) / f64::from(p.columns - 1);
                assert!((got - step).abs() < 1e-9, "step {got}, want {step}: {p:?}");
                assert!(p.west >= -180.0 && p.east <= 180.0 && p.west < p.east);
            }
            let reaches = out.iter().any(|p| p.east == 180.0);
            let crossing = fields.len() > 1 || fields[0].lon_east - fields[0].lon_west >= 270.0;
            assert_eq!(reaches, crossing, "part 0 ends at 180 when it crosses");
        }
    }

    #[test]
    fn a_second_grid_of_one_kind_is_named_and_left_out() {
        let a = gfield(FieldQuantity::Rain, (0.0, 1.0), 2, 2, vec![vec![1.0; 4]]);
        let b = gfield(FieldQuantity::Rain, (50.0, 52.0), 3, 2, vec![vec![2.0; 6]]);
        let (out, skipped) = from_grib(&[a, b]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].values, [1.0; 4], "the first one is kept");
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].what, "Rain");
        assert!(skipped[0].reason.contains("second grid"), "{skipped:?}");
    }

    #[test]
    fn a_world_grid_from_minus_180_is_closed_at_180() {
        // 4 columns at -180, -90, 0, 90: the reader's rolled global grid.
        let g = gfield(
            FieldQuantity::PressureMsl,
            (-180.0, 90.0),
            4,
            2,
            vec![vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]],
        );
        let (out, skipped) = from_grib(&[g]);
        assert!(skipped.is_empty());
        assert_eq!(out.len(), 1);
        let p = &out[0];
        assert_eq!((p.part, p.west, p.east, p.columns), (0, -180.0, 180.0, 5));
        // The column at 180 is a copy of the one at -180.
        assert_eq!(p.values, [5.0, 6.0, 7.0, 8.0, 5.0, 1.0, 2.0, 3.0, 4.0, 1.0]);
    }

    #[test]
    fn a_world_grid_offset_from_the_seam_is_one_closed_part() {
        // Columns at -135, -45, 45, 135: moved to -180, -90, 0, 90, 180.
        let g = gfield(
            FieldQuantity::PressureMsl,
            (-135.0, 135.0),
            4,
            2,
            vec![vec![0.0, 10.0, 20.0, 30.0, 100.0, 110.0, 120.0, 130.0]],
        );
        let (out, skipped) = from_grib(&[g]);
        assert!(skipped.is_empty());
        assert_eq!(out.len(), 1);
        let p = &out[0];
        assert_eq!((p.part, p.west, p.east, p.columns), (0, -180.0, 180.0, 5));
        // North row first. Each is half way between two source columns; the
        // ends join 135 and -135 across the seam.
        assert_eq!(
            p.values,
            [
                115.0, 105.0, 115.0, 125.0, 115.0, 15.0, 5.0, 15.0, 25.0, 15.0
            ]
        );
    }

    #[test]
    fn wave_directions_cross_the_seam_the_short_way() {
        let east = gfield(
            FieldQuantity::WaveDirFrom,
            (178.5, 179.5),
            2,
            2,
            vec![vec![350.0; 4]],
        );
        let west = gfield(
            FieldQuantity::WaveDirFrom,
            (-179.5, -178.5),
            2,
            2,
            vec![vec![10.0; 4]],
        );
        let (out, _) = from_grib(&[east, west]);
        // Half way between 350 and 10 is 0 (360), not 180. Part 0 has two
        // columns, 179 and 180; the north row comes first.
        assert_eq!(out[0].columns, 2);
        let seam = out[0].values[1];
        assert!(seam.abs() < 1e-3 || (seam - 360.0).abs() < 1e-3, "{seam}");
    }

    #[test]
    fn a_field_over_the_byte_cap_is_named_and_left_out() {
        // 2500 x 1000 x 5 steps of rain: 50 MB of values.
        let big = gfield(
            FieldQuantity::Rain,
            (0.0, 24.99),
            2500,
            1000,
            vec![vec![0.0; 2_500_000]; 5],
        );
        let small = gfield(
            FieldQuantity::PressureMsl,
            (0.0, 1.0),
            2,
            2,
            vec![vec![1.0; 4]],
        );
        let (out, skipped) = from_grib(&[big, small]);
        assert_eq!(out.len(), 1, "the small one is kept");
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].what, "Rain");
        assert!(skipped[0].reason.contains("too big"), "{skipped:?}");
        assert!(skipped[0].reason.contains("48 MB"), "{skipped:?}");
    }

    #[test]
    fn a_record_head_is_read_without_its_values() {
        let f = PubField {
            quantity: Quantity::Wind,
            height_m: Some(10.0),
            part: 0,
            south: 1.0,
            north: 2.0,
            west: 3.0,
            east: 4.0,
            columns: 3,
            rows: 2,
            valid_ms: vec![1_000, 2_000],
            values: vec![0.5; 24],
        };
        let rec = encode_record(&f).unwrap();
        let head = decode_head(&rec[..RECORD_FIXED + 16], rec.len() as u64).unwrap();
        assert_eq!(head.valid_ms, [1_000, 2_000]);
        assert_eq!(head.values_at as usize, RECORD_FIXED + 16);
        assert_eq!(head.per_grid(), 12);
        assert_eq!((head.columns, head.rows), (3, 2));
        // A record that is not as long as the index says is refused.
        assert!(decode_head(&rec[..RECORD_FIXED + 16], rec.len() as u64 + 4).is_err());
        // A head cut short never panics.
        for n in 0..RECORD_FIXED + 16 {
            assert!(decode_head(&rec[..n], rec.len() as u64).is_err(), "{n}");
        }
    }

    #[test]
    fn one_column_or_one_row_is_skipped_with_a_reason() {
        let one_col = gfield(FieldQuantity::Rain, (0.0, 0.0), 1, 2, vec![vec![1.0, 2.0]]);
        let one_row = gfield(FieldQuantity::Gust, (0.0, 1.0), 2, 1, vec![vec![1.0, 2.0]]);
        let ok = gfield(
            FieldQuantity::Rain,
            (0.0, 1.0),
            2,
            2,
            vec![vec![1.0, 2.0, 3.0, 4.0]],
        );
        let (out, skipped) = from_grib(&[one_col, one_row, ok]);
        assert_eq!(out.len(), 1);
        assert_eq!(skipped.len(), 2);
        assert!(skipped[0].reason.contains("column"), "{skipped:?}");
        assert!(skipped[1].reason.contains("row"), "{skipped:?}");
        assert_eq!(skipped[0].what, "Rain");
    }

    #[test]
    fn too_many_steps_is_skipped_with_a_reason() {
        let grids: Vec<Vec<f32>> = (0..242).map(|_| vec![0.0; 4]).collect();
        let f = gfield(FieldQuantity::Rain, (0.0, 1.0), 2, 2, grids);
        let (out, skipped) = from_grib(&[f]);
        assert!(out.is_empty());
        assert!(skipped[0].reason.contains("242"), "{skipped:?}");
    }

    #[test]
    fn infinite_values_become_no_data() {
        let f = gfield(
            FieldQuantity::Rain,
            (0.0, 1.0),
            2,
            2,
            vec![vec![1.0, f32::INFINITY, f32::NEG_INFINITY, 4.0]],
        );
        let (out, _) = from_grib(&[f]);
        assert_eq!(out[0].values[0..2].iter().filter(|v| v.is_nan()).count(), 1);
        assert!(out[0].values.iter().all(|v| !v.is_infinite()));
    }
}
