// SPDX-License-Identifier: GPL-3.0-or-later
//! TCD header reader. Ported from libtcd 2.2.7 `read_tide_db_header` (public
//! domain, also pasted into OpenCPN `tcmgr.cpp`). Only `BitReader` and checked
//! slicing touch file bytes.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhruva_core::LatLon;

use crate::bits::{BitReader, BitsError};
use crate::error::{Place, TideError};
use crate::station::{Constants, Offsets, StationDetail, StationKind, StationRecord, Units};
use crate::tables::{Constituent, Tables};

const END_MARK: &str = "[END OF ASCII HEADER DATA]";
const MAX_REV: i64 = 2;

/// Every `[KEY] = value` of the ASCII header plus the string tables.
#[derive(Debug, Clone)]
pub(crate) struct TcdHeader {
    pub values: HashMap<String, String>,
    pub major_rev: i64,
    pub header_size: usize,
    pub level_units: Vec<String>,
    pub direction_units: Vec<String>,
    pub restrictions: Vec<String>,
    pub tzfiles: Vec<String>,
    pub countries: Vec<String>,
    pub datums: Vec<String>,
    pub legaleses: Vec<String>,
}

impl TcdHeader {
    pub fn int(&self, file: &Path, key: &str) -> Result<i64, TideError> {
        int_of(file, &self.values, key)
    }
}

fn int_of(file: &Path, values: &HashMap<String, String>, key: &str) -> Result<i64, TideError> {
    let v = values
        .get(key)
        .ok_or_else(|| TideError::format(file, Place::Header, format!("missing [{key}]")))?;
    v.parse::<i64>().map_err(|_| {
        TideError::format(file, Place::Header, format!("[{key}] is not a number: {v}"))
    })
}

/// True if the bytes start like a TCD file.
pub fn is_tcd(bytes: &[u8]) -> bool {
    bytes.starts_with(b"[VERSION] =")
}

/// Read only the constituent tables of a TCD file.
pub fn read_tables(file: &Path, bytes: &[u8]) -> Result<Tables, TideError> {
    read_header(file, bytes).map(|(_, t, _)| t)
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| char::from(c)).collect()
}

fn parse_ascii(file: &Path, bytes: &[u8]) -> Result<(HashMap<String, String>, usize), TideError> {
    if !is_tcd(bytes) {
        return Err(TideError::format(
            file,
            Place::File,
            "not a TCD file (no [VERSION] line)",
        ));
    }
    let mut values = HashMap::new();
    let mut pos = 0usize;
    let mut lineno = 0usize;
    // The header is at most a few KB; stop at the marker or at the end of data.
    while pos < bytes.len() {
        let rest = bytes.get(pos..).unwrap_or(&[]);
        let nl = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
        let line = latin1(rest.get(..nl).unwrap_or(&[]));
        pos += nl + 1;
        lineno += 1;
        if line.contains(END_MARK) {
            return Ok((values, pos));
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(TideError::format(
                file,
                Place::Header,
                format!("bad header line {lineno}"),
            ));
        };
        let k = k.trim();
        let key = k
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(k);
        values.insert(key.to_string(), v.trim().to_string());
    }
    Err(TideError::format(
        file,
        Place::Header,
        "header ends without the end marker",
    ))
}

/// Fixed-size NUL-padded entries. Returns up to `__END__` or `count` entries.
fn string_table(
    file: &Path,
    bytes: &[u8],
    pos: &mut usize,
    max_entries: usize,
    entry_size: usize,
    stop_at_end: bool,
    what: &str,
) -> Result<Vec<String>, TideError> {
    let total = max_entries
        .checked_mul(entry_size)
        .ok_or_else(|| TideError::format(file, Place::Header, format!("{what} table too large")))?;
    let end = pos
        .checked_add(total)
        .ok_or_else(|| TideError::format(file, Place::Header, format!("{what} table too large")))?;
    let block = bytes.get(*pos..end).ok_or_else(|| {
        TideError::format(
            file,
            Place::Header,
            format!("{what} table runs past the end"),
        )
    })?;
    let mut out = Vec::new();
    if entry_size > 0 {
        for entry in block.chunks(entry_size) {
            let n = entry.iter().position(|&b| b == 0).unwrap_or(entry.len());
            let s = latin1(entry.get(..n).unwrap_or(&[]));
            if stop_at_end && s == "__END__" {
                break;
            }
            out.push(s);
        }
    }
    *pos = end;
    Ok(out)
}

fn two_pow(file: &Path, bits: i64, what: &str) -> Result<usize, TideError> {
    if !(0..=20).contains(&bits) {
        return Err(TideError::format(
            file,
            Place::Header,
            format!("{what} BITS out of range: {bits}"),
        ));
    }
    Ok(1usize << bits)
}

/// Packed unsigned values read with `bits` bits each, plus `offset`, over `scale`.
#[allow(clippy::too_many_arguments)]
fn packed(
    file: &Path,
    bytes: &[u8],
    pos: &mut usize,
    count: usize,
    bits: u32,
    offset: i64,
    scale: f64,
    rev1_extra_byte: bool,
    what: &str,
) -> Result<Vec<f64>, TideError> {
    let err = |e: BitsError| TideError::format(file, Place::Header, format!("{what} table {e}"));
    let total_bits = (count as u64)
        .checked_mul(u64::from(bits))
        .ok_or_else(|| TideError::format(file, Place::Header, format!("{what} table too large")))?;
    // Revision 1 files carry one wasted byte (libtcd "wasted byte bug in V1").
    let size = if rev1_extra_byte {
        total_bits / 8 + 1
    } else {
        total_bits.div_ceil(8)
    };
    let size = usize::try_from(size)
        .map_err(|_| TideError::format(file, Place::Header, format!("{what} table too large")))?;
    let end = pos
        .checked_add(size)
        .ok_or_else(|| TideError::format(file, Place::Header, format!("{what} table too large")))?;
    let block = bytes
        .get(*pos..end)
        .ok_or_else(|| err(BitsError::RunsPastEnd))?;
    let mut r = BitReader::new(block, 0);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let v = r.unsigned(bits).map_err(err)?;
        let sum = i64::from(v).checked_add(offset).ok_or_else(|| {
            TideError::format(file, Place::Header, format!("{what} offset out of range"))
        })?;
        out.push(sum as f64 / scale);
    }
    *pos = end;
    Ok(out)
}

/// Returns the header, the tables, and the byte offset of record 0.
pub(crate) fn read_header(
    file: &Path,
    bytes: &[u8],
) -> Result<(TcdHeader, Tables, usize), TideError> {
    let (values, _ascii_end) = parse_ascii(file, bytes)?;
    let mut h = TcdHeader {
        values,
        major_rev: 0,
        header_size: 0,
        level_units: vec![],
        direction_units: vec![],
        restrictions: vec![],
        tzfiles: vec![],
        countries: vec![],
        datums: vec![],
        legaleses: vec![],
    };
    // Missing revision means 0 (pre-1.99), as libtcd.
    h.major_rev = if h.values.contains_key("MAJOR REV") {
        h.int(file, "MAJOR REV")?
    } else {
        0
    };
    if h.major_rev > MAX_REV {
        return Err(TideError::format(
            file,
            Place::Header,
            format!("major revision {} is not supported", h.major_rev),
        ));
    }
    let header_size = h.int(file, "HEADER SIZE")?;
    h.header_size = usize::try_from(header_size)
        .ok()
        .filter(|&n| n <= bytes.len())
        .ok_or_else(|| {
            TideError::format(
                file,
                Place::Header,
                format!(
                    "header size {header_size} is past the end of the file ({} bytes)",
                    bytes.len()
                ),
            )
        })?;

    let kv = h.values.clone();
    let get = |k: &str| int_of(file, &kv, k);
    let nonneg = |k: &str| -> Result<usize, TideError> {
        let v = get(k)?;
        usize::try_from(v)
            .map_err(|_| TideError::format(file, Place::Header, format!("[{k}] is negative")))
    };

    // 4-byte checksum follows the ASCII part; we do not verify it.
    let mut pos = h
        .header_size
        .checked_add(4)
        .filter(|&p| p <= bytes.len())
        .ok_or_else(|| TideError::format(file, Place::Header, "file ends before the tables"))?;

    let level_n = nonneg("LEVEL UNIT TYPES")?;
    let level_sz = nonneg("LEVEL UNIT SIZE")?;
    let dir_n = nonneg("DIRECTION UNIT TYPES")?;
    let dir_sz = nonneg("DIRECTION UNIT SIZE")?;
    let restr_max = two_pow(file, get("RESTRICTION BITS")?, "RESTRICTION")?;
    let restr_sz = nonneg("RESTRICTION SIZE")?;
    let tz_max = two_pow(file, get("TZFILE BITS")?, "TZFILE")?;
    let tz_sz = nonneg("TZFILE SIZE")?;
    let country_max = two_pow(file, get("COUNTRY BITS")?, "COUNTRY")?;
    let country_sz = nonneg("COUNTRY SIZE")?;
    let datum_max = two_pow(file, get("DATUM BITS")?, "DATUM")?;
    let datum_sz = nonneg("DATUM SIZE")?;

    h.level_units = string_table(
        file,
        bytes,
        &mut pos,
        level_n,
        level_sz,
        false,
        "level unit",
    )?;
    h.direction_units = string_table(
        file,
        bytes,
        &mut pos,
        dir_n,
        dir_sz,
        false,
        "direction unit",
    )?;
    h.restrictions = string_table(
        file,
        bytes,
        &mut pos,
        restr_max,
        restr_sz,
        true,
        "restriction",
    )?;
    if h.major_rev < 2 {
        // Skip pedigrees.
        let ped_max = two_pow(file, get("PEDIGREE BITS")?, "PEDIGREE")?;
        let ped_sz = nonneg("PEDIGREE SIZE")?;
        string_table(file, bytes, &mut pos, ped_max, ped_sz, true, "pedigree")?;
    }
    h.tzfiles = string_table(file, bytes, &mut pos, tz_max, tz_sz, true, "time zone")?;
    h.countries = string_table(
        file,
        bytes,
        &mut pos,
        country_max,
        country_sz,
        true,
        "country",
    )?;
    h.datums = string_table(file, bytes, &mut pos, datum_max, datum_sz, true, "datum")?;
    if h.major_rev < 2 {
        h.legaleses = vec!["NULL".to_string()];
    } else {
        let max = two_pow(file, get("LEGALESE BITS")?, "LEGALESE")?;
        let sz = nonneg("LEGALESE SIZE")?;
        h.legaleses = string_table(file, bytes, &mut pos, max, sz, true, "legalese")?;
    }

    let n_const = nonneg("CONSTITUENTS")?;
    let const_sz = nonneg("CONSTITUENT SIZE")?;
    let names = string_table(
        file,
        bytes,
        &mut pos,
        n_const,
        const_sz,
        false,
        "constituent",
    )?;

    let n_years = nonneg("NUMBER OF YEARS")?;
    let first_year = i32::try_from(get("START YEAR")?)
        .map_err(|_| TideError::format(file, Place::Header, "[START YEAR] out of range"))?;
    if n_years == 0
        || i32::try_from(n_years)
            .ok()
            .and_then(|n| first_year.checked_add(n - 1))
            .is_none()
    {
        return Err(TideError::format(
            file,
            Place::Header,
            format!("[START YEAR] {first_year} and [NUMBER OF YEARS] {n_years} are out of range"),
        ));
    }
    if names.len() != n_const {
        return Err(TideError::format(
            file,
            Place::Header,
            format!(
                "{} constituent names found, header says {n_const}",
                names.len()
            ),
        ));
    }
    let bits = |k: &str| -> Result<u32, TideError> {
        u32::try_from(get(k)?)
            .ok()
            .filter(|b| (1..=32).contains(b))
            .ok_or_else(|| TideError::format(file, Place::Header, format!("[{k}] out of range")))
    };
    let scale = |k: &str| -> Result<f64, TideError> {
        let v = get(k)?;
        if v <= 0 {
            return Err(TideError::format(
                file,
                Place::Header,
                format!("[{k}] must be positive"),
            ));
        }
        Ok(v as f64)
    };
    let rev1 = h.major_rev < 2;

    let speeds = packed(
        file,
        bytes,
        &mut pos,
        n_const,
        bits("SPEED BITS")?,
        get("SPEED OFFSET")?,
        scale("SPEED SCALE")?,
        rev1,
        "speed",
    )?;
    let per_year = n_const
        .checked_mul(n_years)
        .ok_or_else(|| TideError::format(file, Place::Header, "year table too large"))?;
    let eq = packed(
        file,
        bytes,
        &mut pos,
        per_year,
        bits("EQUILIBRIUM BITS")?,
        get("EQUILIBRIUM OFFSET")?,
        scale("EQUILIBRIUM SCALE")?,
        rev1,
        "equilibrium",
    )?;
    let nf = packed(
        file,
        bytes,
        &mut pos,
        per_year,
        bits("NODE BITS")?,
        get("NODE OFFSET")?,
        scale("NODE SCALE")?,
        rev1,
        "node factor",
    )?;

    let rows = |flat: Vec<f64>| -> Vec<Vec<f32>> {
        if n_years == 0 {
            return vec![Vec::new(); n_const];
        }
        flat.chunks(n_years)
            .map(|c| c.iter().map(|&v| v as f32).collect())
            .collect()
    };
    if speeds.len() != n_const || eq.len() != per_year || nf.len() != per_year {
        return Err(TideError::format(
            file,
            Place::Header,
            "constituent tables have different lengths",
        ));
    }
    let constituents = names
        .into_iter()
        .zip(speeds)
        .map(|(name, speed_deg_per_hr)| Constituent {
            name,
            speed_deg_per_hr,
        })
        .collect();
    let tables = Tables {
        first_year,
        constituents,
        equilibrium_deg: rows(eq),
        node_factor: rows(nf),
    };
    Ok((h, tables, pos))
}

// ---- station records --------------------------------------------------

/// Bit widths and scales of the record fields, from the ASCII header.
/// Defaults are libtcd's, for older files that lack a key.
#[derive(Debug, Clone)]
struct Layout {
    record_size_bits: u32,
    record_type_bits: u32,
    latitude_bits: u32,
    latitude_scale: f64,
    longitude_bits: u32,
    longitude_scale: f64,
    tzfile_bits: u32,
    station_bits: u32,
    country_bits: u32,
    pedigree_bits: u32,
    restriction_bits: u32,
    legalese_bits: u32,
    date_bits: u32,
    dir_unit_bits: u32,
    direction_bits: u32,
    level_unit_bits: u32,
    datum_offset_bits: u32,
    datum_offset_scale: f64,
    datum_bits: u32,
    time_bits: u32,
    months_on_station_bits: u32,
    confidence_bits: u32,
    constituent_bits: u32,
    amplitude_bits: u32,
    amplitude_scale: f64,
    epoch_bits: u32,
    epoch_scale: f64,
    level_add_bits: u32,
    level_add_scale: f64,
    level_multiply_bits: u32,
    level_multiply_scale: f64,
}

/// libtcd `calculate_bits`: bits needed to hold values 0..=n.
fn calculate_bits(n: usize) -> u32 {
    usize::BITS - n.leading_zeros()
}

impl Layout {
    fn new(file: &Path, h: &TcdHeader) -> Result<Layout, TideError> {
        let bad = |k: &str| TideError::format(file, Place::Header, format!("[{k}] out of range"));
        let bits = |k: &str, default: i64| -> Result<u32, TideError> {
            let v = if h.values.contains_key(k) {
                h.int(file, k)?
            } else {
                default
            };
            u32::try_from(v)
                .ok()
                .filter(|&b| b <= 32)
                .ok_or_else(|| bad(k))
        };
        let scale = |k: &str, default: i64| -> Result<f64, TideError> {
            let v = if h.values.contains_key(k) {
                h.int(file, k)?
            } else {
                default
            };
            if v <= 0 {
                return Err(bad(k));
            }
            Ok(v as f64)
        };
        Ok(Layout {
            record_size_bits: bits("RECORD SIZE BITS", 16)?,
            record_type_bits: bits("RECORD TYPE BITS", 4)?,
            latitude_bits: bits("LATITUDE BITS", 25)?,
            latitude_scale: scale("LATITUDE SCALE", 100_000)?,
            longitude_bits: bits("LONGITUDE BITS", 26)?,
            longitude_scale: scale("LONGITUDE SCALE", 100_000)?,
            tzfile_bits: bits("TZFILE BITS", 10)?,
            station_bits: bits("STATION BITS", 18)?,
            country_bits: bits("COUNTRY BITS", 9)?,
            pedigree_bits: bits("PEDIGREE BITS", 6)?,
            restriction_bits: bits("RESTRICTION BITS", 4)?,
            legalese_bits: bits("LEGALESE BITS", 4)?,
            date_bits: bits("DATE BITS", 27)?,
            dir_unit_bits: bits(
                "DIRECTION UNIT BITS",
                i64::from(calculate_bits(h.direction_units.len().saturating_sub(1))),
            )?,
            direction_bits: bits("DIRECTION BITS", 9)?,
            level_unit_bits: bits(
                "LEVEL UNIT BITS",
                i64::from(calculate_bits(h.level_units.len().saturating_sub(1))),
            )?,
            datum_offset_bits: bits("DATUM OFFSET BITS", 28)?,
            datum_offset_scale: scale("DATUM OFFSET SCALE", 10_000)?,
            datum_bits: bits("DATUM BITS", 7)?,
            time_bits: bits("TIME BITS", 13)?,
            months_on_station_bits: bits("MONTHS ON STATION BITS", 10)?,
            confidence_bits: bits("CONFIDENCE VALUE BITS", 4)?,
            constituent_bits: bits(
                "CONSTITUENT BITS",
                i64::from(calculate_bits(
                    usize::try_from(h.int(file, "CONSTITUENTS")?)
                        .unwrap_or(0)
                        .saturating_sub(1),
                )),
            )?,
            amplitude_bits: bits("AMPLITUDE BITS", 19)?,
            amplitude_scale: scale("AMPLITUDE SCALE", 10_000)?,
            epoch_bits: bits("EPOCH BITS", 16)?,
            epoch_scale: scale("EPOCH SCALE", 100)?,
            level_add_bits: bits("LEVEL ADD BITS", 17)?,
            level_add_scale: scale("LEVEL ADD SCALE", 1000)?,
            level_multiply_bits: bits("LEVEL MULTIPLY BITS", 16)?,
            level_multiply_scale: scale("LEVEL MULTIPLY SCALE", 1000)?,
        })
    }
}

/// Everything needed to decode one record again later.
#[derive(Debug, Clone)]
struct RecordCtx {
    layout: Layout,
    major_rev: i64,
    level_units: Vec<String>,
    tzfiles: Vec<String>,
    n_constituents: usize,
}

const REFERENCE_STATION: u32 = 1;
const SUBORDINATE_STATION: u32 = 2;
/// libtcd MONOLOGUE_LENGTH: no string in a record is longer.
const MAX_STRING: usize = 10_000;

/// A bit reader that names the file and record in its errors.
struct Rd<'a> {
    r: BitReader<'a>,
    file: &'a Path,
    record: usize,
}

impl Rd<'_> {
    fn err(&self, msg: impl Into<String>) -> TideError {
        TideError::format(self.file, Place::Record(self.record), msg)
    }
    fn u(&mut self, bits: u32) -> Result<u32, TideError> {
        self.r.unsigned(bits).map_err(|e| self.err(e.to_string()))
    }
    fn s(&mut self, bits: u32) -> Result<i32, TideError> {
        self.r.signed(bits).map_err(|e| self.err(e.to_string()))
    }
    fn skip(&mut self, bits: u32) -> Result<(), TideError> {
        self.r
            .skip(u64::from(bits))
            .map_err(|e| self.err(e.to_string()))
    }
    fn string(&mut self, what: &str) -> Result<String, TideError> {
        self.r
            .cstring(MAX_STRING)
            .map_err(|e| self.err(format!("{what}: {e}")))
    }
    /// A signed HHMM field as minutes (ruling 2).
    fn hhmm_min(&mut self, bits: u32) -> Result<i32, TideError> {
        let v = i64::from(self.s(bits)?);
        let a = v.abs();
        let min = (a / 100) * 60 + a % 100;
        let signed = if v < 0 { -min } else { min };
        i32::try_from(signed).map_err(|_| self.err("time out of range"))
    }
    fn direction(&mut self, bits: u32) -> Result<Option<f64>, TideError> {
        let d = self.u(bits)?;
        // 360 is north, as the IDX reader takes it; 361 means "none".
        Ok(match d {
            0..=359 => Some(f64::from(d)),
            360 => Some(0.0),
            _ => None,
        })
    }
}

pub(crate) fn units_of(text: &str) -> Option<Units> {
    let t = text.trim().to_ascii_lowercase();
    if t.starts_with("knot") {
        Some(if t.contains('2') || t.contains("squared") {
            Units::KnotsSquared
        } else {
            Units::Knots
        })
    } else if t.starts_with("feet") || t.starts_with("foot") {
        Some(Units::Feet)
    } else if t.starts_with("meter") || t.starts_with("metre") {
        Some(Units::Metres)
    } else {
        None
    }
}

/// A level multiplier of 0 means "not set" (ruling 2).
fn mul_or_one(v: f64) -> f64 {
    if v == 0.0 { 1.0 } else { v }
}

/// Decode one record from `buf` (exactly the record's bytes). libtcd
/// `unpack_tide_record`, revisions 0/1 and 2.
fn parse_record(
    file: &Path,
    ctx: &RecordCtx,
    record: usize,
    buf: &[u8],
) -> Result<(StationRecord, Constants), TideError> {
    let l = &ctx.layout;
    let mut rd = Rd {
        r: BitReader::new(buf, 0),
        file,
        record,
    };
    rd.skip(l.record_size_bits)?;
    let rec_type = rd.u(l.record_type_bits)?;
    if rec_type != REFERENCE_STATION && rec_type != SUBORDINATE_STATION {
        return Err(rd.err(format!("unsupported record type {rec_type}")));
    }
    let lat = f64::from(rd.s(l.latitude_bits)?) / l.latitude_scale;
    let lon = f64::from(rd.s(l.longitude_bits)?) / l.longitude_scale;
    if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 360.0 {
        return Err(rd.err(format!("position {lat}, {lon} is not on Earth")));
    }
    // Some old files use 0..360 east.
    let lon = if lon > 180.0 {
        lon - 360.0
    } else if lon < -180.0 {
        lon + 360.0
    } else {
        lon
    };
    let tz_idx = rd.u(l.tzfile_bits)? as usize;
    let name = rd.string("station name")?;
    let ref_raw = rd.s(l.station_bits)?;
    let zone = ctx
        .tzfiles
        .get(tz_idx)
        .map(|z| z.strip_prefix(':').unwrap_or(z).to_string())
        .ok_or_else(|| rd.err(format!("time zone number {tz_idx} is not in the table")))?;

    let mut station_id = record.to_string();
    let data_source;
    let level_units_idx;
    let mut flood = None;
    let mut ebb = None;
    let detail;
    let mut constants = Constants {
        amplitude: Vec::new(),
        phase_deg: Vec::new(),
    };

    let reference_constants = |rd: &mut Rd| -> Result<(f64, i32, Constants), TideError> {
        let datum_offset = f64::from(rd.s(l.datum_offset_bits)?) / l.datum_offset_scale;
        rd.skip(l.datum_bits)?;
        let zone_min = rd.hhmm_min(l.time_bits)?;
        let meridian_s = zone_min
            .checked_mul(60)
            .ok_or_else(|| rd.err("zone offset out of range"))?;
        rd.skip(l.date_bits)?; // expiration date
        rd.skip(l.months_on_station_bits)?;
        rd.skip(l.date_bits)?; // last date on station
        rd.skip(l.confidence_bits)?;
        let n = ctx.n_constituents;
        let mut c = Constants {
            amplitude: vec![0.0; n],
            phase_deg: vec![0.0; n],
        };
        let count = rd.u(l.constituent_bits)?;
        for _ in 0..count {
            let j = rd.u(l.constituent_bits)? as usize;
            let amp = f64::from(rd.u(l.amplitude_bits)?) / l.amplitude_scale;
            let epoch = f64::from(rd.u(l.epoch_bits)?) / l.epoch_scale;
            match (c.amplitude.get_mut(j), c.phase_deg.get_mut(j)) {
                (Some(a), Some(p)) => {
                    *a = amp;
                    *p = epoch;
                }
                _ => return Err(rd.err(format!("constituent number {j} out of range"))),
            }
        }
        Ok((datum_offset, meridian_s, c))
    };

    let offsets = |rd: &mut Rd, signed_mul: bool| -> Result<(i32, f64, f64), TideError> {
        let t = rd.hhmm_min(l.time_bits)?;
        let add = f64::from(rd.s(l.level_add_bits)?) / l.level_add_scale;
        let mul = if signed_mul {
            f64::from(rd.s(l.level_multiply_bits)?)
        } else {
            f64::from(rd.u(l.level_multiply_bits)?)
        } / l.level_multiply_scale;
        Ok((t, add, mul_or_one(mul)))
    };
    let reference = usize::try_from(ref_raw).unwrap_or(usize::MAX);

    if ctx.major_rev >= 2 {
        rd.skip(l.country_bits)?;
        data_source = rd.string("source")?;
        rd.skip(l.restriction_bits)?;
        rd.string("comments")?;
        rd.string("notes")?;
        rd.skip(l.legalese_bits)?;
        rd.string("station id context")?;
        station_id = rd.string("station id")?;
        rd.skip(l.date_bits)?; // date imported
        rd.string("xfields")?;
        rd.skip(l.dir_unit_bits)?;
        ebb = rd.direction(l.direction_bits)?; // min direction
        flood = rd.direction(l.direction_bits)?; // max direction
        level_units_idx = rd.u(l.level_unit_bits)? as usize;
        if rec_type == REFERENCE_STATION {
            let (datum_offset, meridian_s, c) = reference_constants(&mut rd)?;
            constants = c;
            detail = StationDetail::Reference {
                datum_offset,
                meridian_s,
            };
        } else {
            let (low_time_min, low_add, low_mul) = offsets(&mut rd, false)?;
            let (high_time_min, high_add, high_mul) = offsets(&mut rd, false)?;
            rd.skip(l.time_bits)?; // flood begins
            rd.skip(l.time_bits)?; // ebb begins
            detail = StationDetail::Subordinate(Offsets {
                reference,
                high_time_min,
                high_add,
                high_mul,
                low_time_min,
                low_add,
                low_mul,
            });
        }
    } else {
        rd.skip(l.country_bits)?;
        rd.skip(l.pedigree_bits)?;
        data_source = rd.string("source")?;
        rd.skip(l.restriction_bits)?;
        rd.string("comments")?;
        level_units_idx = rd.u(l.level_unit_bits)? as usize;
        if rec_type == REFERENCE_STATION {
            let (datum_offset, meridian_s, c) = reference_constants(&mut rd)?;
            constants = c;
            detail = StationDetail::Reference {
                datum_offset,
                meridian_s,
            };
        } else {
            rd.skip(l.dir_unit_bits)?;
            rd.skip(l.level_unit_bits)?; // avg level units
            let (low_time_min, low_add, low_mul) = offsets(&mut rd, true)?;
            rd.skip(l.level_add_bits)?; // min avg level
            ebb = rd.direction(l.direction_bits)?;
            let (high_time_min, high_add, high_mul) = offsets(&mut rd, true)?;
            rd.skip(l.level_add_bits)?; // max avg level
            flood = rd.direction(l.direction_bits)?;
            rd.skip(l.time_bits)?; // flood begins
            rd.skip(l.time_bits)?; // ebb begins
            detail = StationDetail::Subordinate(Offsets {
                reference,
                high_time_min,
                high_add,
                high_mul,
                low_time_min,
                low_add,
                low_mul,
            });
        }
    }

    let units_text = ctx.level_units.get(level_units_idx).ok_or_else(|| {
        rd.err(format!(
            "level unit number {level_units_idx} is not in the table"
        ))
    })?;
    let units = units_of(units_text)
        .ok_or_else(|| rd.err(format!("unknown level unit \"{units_text}\"")))?;
    let kind = if units.is_current() {
        StationKind::Current
    } else {
        StationKind::Tide
    };
    let station = StationRecord {
        record,
        name,
        pos: LatLon { lat, lon },
        zone,
        kind,
        units,
        flood_dir_deg: flood,
        ebb_dir_deg: ebb,
        data_source,
        station_id,
        listed: true,
        detail,
    };
    Ok((station, constants))
}

/// Parse a TCD file held in memory. `name` names the file in errors. This
/// is the entry point of the fuzz target: it never panics on any bytes.
pub fn parse_bytes(name: &str, bytes: &[u8]) -> Result<TcdFile, TideError> {
    TcdFile::from_bytes(Path::new(name), bytes)
}

/// A TCD file's stations and tables. The file bytes are not kept; constants
/// are read from the file again on demand.
#[derive(Debug)]
pub struct TcdFile {
    path: PathBuf,
    ctx: RecordCtx,
    tables: Arc<Tables>,
    stations: Vec<StationRecord>,
    /// Byte offset and size of each record.
    index: Vec<(u64, usize)>,
    first_record: u64,
}

impl TcdFile {
    /// Read the header, the tables and every station record.
    pub fn open(path: &Path) -> Result<TcdFile, TideError> {
        crate::file::check_file_size(path)?;
        let bytes = std::fs::read(path).map_err(|source| TideError::Io {
            file: path.to_path_buf(),
            source,
        })?;
        Self::from_bytes(path, &bytes)
    }

    /// Like `open`, for bytes already in memory. `path` names the file in
    /// errors and is where `constants` reads from later.
    pub fn from_bytes(path: &Path, bytes: &[u8]) -> Result<TcdFile, TideError> {
        let (h, tables, record0) = read_header(path, bytes)?;
        let layout = Layout::new(path, &h)?;
        let n_records = usize::try_from(h.int(path, "NUMBER OF RECORDS")?).map_err(|_| {
            TideError::format(path, Place::Header, "[NUMBER OF RECORDS] is negative")
        })?;
        let ctx = RecordCtx {
            layout,
            major_rev: h.major_rev,
            level_units: h.level_units.clone(),
            tzfiles: h.tzfiles.clone(),
            n_constituents: tables.constituents.len(),
        };
        // The count is hostile: never reserve more than the file could hold.
        let cap = n_records.min(bytes.len() / 8);
        let mut stations = Vec::with_capacity(cap);
        let mut index = Vec::with_capacity(cap);
        let mut addr = record0;
        for record in 0..n_records {
            let place = Place::Record(record);
            let tail = bytes
                .get(addr..)
                .filter(|t| !t.is_empty())
                .ok_or_else(|| TideError::format(path, place, "record starts past the end"))?;
            let size = BitReader::new(tail, 0)
                .unsigned(ctx.layout.record_size_bits)
                .map_err(|e| TideError::format(path, place, e.to_string()))?
                as usize;
            if size == 0 {
                return Err(TideError::format(path, place, "record size is 0"));
            }
            let end = addr
                .checked_add(size)
                .filter(|&e| e <= bytes.len())
                .ok_or_else(|| TideError::format(path, place, "record runs past the end"))?;
            let buf = bytes.get(addr..end).unwrap_or(&[]);
            let (station, _) = parse_record(path, &ctx, record, buf)?;
            stations.push(station);
            index.push((addr as u64, size));
            addr = end;
        }
        Ok(TcdFile {
            path: path.to_path_buf(),
            ctx,
            tables: Arc::new(tables),
            stations,
            index,
            first_record: record0 as u64,
        })
    }

    pub fn stations(&self) -> &[StationRecord] {
        &self.stations
    }

    pub fn tables(&self) -> &Arc<Tables> {
        &self.tables
    }

    /// Byte offset of record 0 in the file.
    pub fn first_record_offset(&self) -> u64 {
        self.first_record
    }

    /// Harmonic constants of a reference station, read from the file again.
    pub fn constants(&self, record: usize) -> Result<Constants, TideError> {
        let station = self.stations.get(record).ok_or_else(|| {
            TideError::NotFound(format!("record {record} in {}", self.path.display()))
        })?;
        if !matches!(station.detail, StationDetail::Reference { .. }) {
            return Err(TideError::InvalidInput(format!(
                "record {record} in {} is a subordinate station and has no constants",
                self.path.display()
            )));
        }
        let &(addr, size) = self
            .index
            .get(record)
            .ok_or_else(|| TideError::NotFound(format!("record {record}")))?;
        let io = |source| TideError::Io {
            file: self.path.clone(),
            source,
        };
        let mut f = std::fs::File::open(&self.path).map_err(io)?;
        f.seek(SeekFrom::Start(addr)).map_err(io)?;
        let mut buf = Vec::new();
        f.take(size as u64).read_to_end(&mut buf).map_err(io)?;
        if buf.len() != size {
            return Err(TideError::format(
                &self.path,
                Place::Record(record),
                "file changed since it was opened",
            ));
        }
        parse_record(&self.path, &self.ctx, record, &buf).map(|(_, c)| c)
    }
}

#[cfg(test)]
mod direction_tests {
    use super::*;

    /// Read a 9-bit direction field holding `v` (bits most significant first).
    fn dir(v: u32) -> Option<f64> {
        let packed = v << 7; // 9 bits at the top of 16
        let bytes = [(packed >> 8) as u8, (packed & 0xff) as u8];
        let mut rd = Rd {
            r: BitReader::new(&bytes, 0),
            file: Path::new("t.tcd"),
            record: 0,
        };
        rd.direction(9).unwrap()
    }

    #[test]
    fn direction_360_is_north() {
        assert_eq!(dir(360), Some(0.0));
        assert_eq!(dir(0), Some(0.0));
        assert_eq!(dir(359), Some(359.0));
        // 361 is "no direction"; anything else out of range is none.
        assert_eq!(dir(361), None);
        assert_eq!(dir(400), None);
    }
}
