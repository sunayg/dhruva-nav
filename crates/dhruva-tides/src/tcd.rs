// SPDX-License-Identifier: GPL-3.0-or-later
//! TCD header reader. Ported from libtcd 2.2.7 `read_tide_db_header` (public
//! domain, also pasted into OpenCPN `tcmgr.cpp`). Only `BitReader` and checked
//! slicing touch file bytes.

use std::collections::HashMap;
use std::path::Path;

use crate::bits::{BitReader, BitsError};
use crate::error::{Place, TideError};
use crate::tables::{Constituent, Tables};

const END_MARK: &str = "[END OF ASCII HEADER DATA]";
const MAX_REV: i64 = 2;

/// Every `[KEY] = value` of the ASCII header plus the string tables.
#[derive(Debug, Clone)]
#[allow(dead_code)] // fields are used by the record readers in later tasks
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

#[allow(dead_code)]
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
