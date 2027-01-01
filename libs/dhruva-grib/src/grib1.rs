// SPDX-License-Identifier: GPL-3.0-or-later

//! GRIB1 messages (WMO FM 92 edition 1).
//!
//! A GRIB1 message is read into the same [`Grib2Meta`] a GRIB2 message gives,
//! so everything after it (`quantity`, regridding, fields) is one code path.
//! The parameter, the level type and the time are mapped to their GRIB2
//! meaning; the packing is simple packing with an optional bitmap.
//!
//! In the returned `Grib2Meta`, `drs.template` is 0 (simple packing),
//! `drs.section` is the whole binary data section and `data` is its packed
//! values. Use [`unpack_grib1`] (or `unpack_message`) on the result, not the
//! GRIB2 `unpack`.
//!
//! Supported: grid types 0 (latitude/longitude) and 4 (Gaussian, regular or
//! reduced), time range indicators 0, 1, 2, 3, 4 and 10, simple packing, the
//! bitmap section. Everything else is reported by name.

use std::ops::Range;

use crate::error::MsgError;
use crate::grib2::sections::{DrsDef, Grib2Meta, GridDef, Level, ProductDef};
use crate::scan::RawMessage;

type R<T> = Result<T, String>;

use crate::MAX_POINTS;

fn bytes_at(b: &[u8], i: usize, n: usize) -> R<&[u8]> {
    let end = i.checked_add(n).ok_or("offset overflow")?;
    b.get(i..end)
        .ok_or_else(|| format!("section too short (needs byte {end})"))
}
fn u8_at(b: &[u8], i: usize) -> R<u8> {
    Ok(bytes_at(b, i, 1)?[0])
}
fn u16_at(b: &[u8], i: usize) -> R<u16> {
    let s = bytes_at(b, i, 2)?;
    Ok(u16::from_be_bytes([s[0], s[1]]))
}
fn u24_at(b: &[u8], i: usize) -> R<usize> {
    let s = bytes_at(b, i, 3)?;
    Ok((usize::from(s[0]) << 16) | (usize::from(s[1]) << 8) | usize::from(s[2]))
}
/// Sign and magnitude, 24 bits, in thousandths of a degree.
fn milli_at(b: &[u8], i: usize) -> R<f64> {
    let v = u24_at(b, i)?;
    let mag = (v & 0x7f_ffff) as f64;
    Ok(if v & 0x80_0000 != 0 { -mag } else { mag } / 1000.0)
}
/// Sign and magnitude, 16 bits.
fn s16_at(b: &[u8], i: usize) -> R<i32> {
    let v = u16_at(b, i)?;
    let mag = i32::from(v & 0x7fff);
    Ok(if v & 0x8000 != 0 { -mag } else { mag })
}

/// IBM System/360 single-precision float: sign, 7-bit base-16 exponent
/// (excess 64), 24-bit fraction.
fn ibm_f64(b: &[u8], i: usize) -> R<f64> {
    let s = bytes_at(b, i, 4)?;
    let mant = (u32::from(s[1]) << 16) | (u32::from(s[2]) << 8) | u32::from(s[3]);
    if mant == 0 {
        return Ok(0.0);
    }
    let exp = i32::from(s[0] & 0x7f) - 64;
    let v = f64::from(mant) / f64::from(1u32 << 24) * 16f64.powi(exp);
    Ok(if s[0] & 0x80 != 0 { -v } else { v })
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Milliseconds in one unit of GRIB1 code table 4.
fn unit_ms(code: u8) -> R<i64> {
    Ok(match code {
        0 => 60_000,
        1 => 3_600_000,
        2 => 86_400_000,
        10 => 3 * 3_600_000,
        11 => 6 * 3_600_000,
        12 => 12 * 3_600_000,
        13 => 15 * 60_000,
        14 => 30 * 60_000,
        254 => 1000,
        c => return Err(format!("time unit {c} (code table 4) is not supported")),
    })
}

/// Where the sections of a message are.
struct Sections {
    pds: Range<usize>,
    gds: Option<Range<usize>>,
    bms: Option<Range<usize>>,
    bds: Range<usize>,
}

fn sections(b: &[u8]) -> R<Sections> {
    if b.len() < 12 || &b[..4] != b"GRIB" || &b[b.len() - 4..] != b"7777" {
        return Err("not a complete GRIB message".into());
    }
    if b[7] != 1 {
        return Err(format!("edition {} is not GRIB1", b[7]));
    }
    let end = b.len() - 4;
    let mut pos = 8usize;
    let mut next = |what: &str, min: usize| -> R<Range<usize>> {
        let len = u24_at(b, pos)?;
        if len < min {
            return Err(format!("{what} has length {len}"));
        }
        let e = pos.checked_add(len).ok_or("section length overflow")?;
        if e > end {
            return Err(format!("{what} runs past the end of the message"));
        }
        let r = pos..e;
        pos = e;
        Ok(r)
    };
    let pds = next("the product definition section", 28)?;
    let flags = u8_at(b, pds.start + 7)?;
    let gds = if flags & 0x80 != 0 {
        Some(next("the grid description section", 28)?)
    } else {
        None
    };
    let bms = if flags & 0x40 != 0 {
        Some(next("the bitmap section", 6)?)
    } else {
        None
    };
    let bds = next("the binary data section", 11)?;
    Ok(Sections { pds, gds, bms, bds })
}

/// Read the grid, product and packing of a GRIB1 message.
///
/// Parameter and level are mapped to GRIB2 codes (see the module text), so
/// `quantity` works on the result. A parameter this reader does not know is
/// kept as discipline 255, category = parameter table version, number =
/// parameter, which `quantity` reports as `Other`.
pub fn decode_grib1_meta(m: &RawMessage) -> Result<Grib2Meta, MsgError> {
    decode(m).map_err(|reason| MsgError::new(m.index, reason))
}

fn decode(m: &RawMessage) -> R<Grib2Meta> {
    let b = m.bytes;
    let s = sections(b)?;
    let pds = &b[s.pds.clone()];

    let (ref_time_ms, product) = product_def(pds)?;
    let gds_range = s
        .gds
        .clone()
        .ok_or("has no grid description section (predefined grids are not supported)")?;
    let grid = grid_def(&b[gds_range])?;

    let bitmap = match &s.bms {
        None => None,
        Some(r) => {
            let t = u16_at(b, r.start + 4)?;
            if t != 0 {
                return Err(format!("predefined bitmap {t} is not supported"));
            }
            Some(r.start + 6..r.end)
        }
    };

    // Number of packed values, when the grid is known.
    let num_points = match grid_points(&grid) {
        Ok(total) => match &bitmap {
            None => total,
            Some(r) => b[r.clone()]
                .iter()
                .map(|x| u64::from(x.count_ones()))
                .sum::<u64>()
                .min(total),
        },
        Err(_) => 0,
    };

    Ok(Grib2Meta {
        ref_time_ms,
        grid,
        product,
        drs: DrsDef {
            template: 0,
            num_points: u32::try_from(num_points).unwrap_or(u32::MAX),
            section: s.bds.clone(),
        },
        bitmap,
        data: s.bds.start + 11..s.bds.end,
    })
}

/// Octet numbers below are 1-based, as in the WMO tables.
fn product_def(pds: &[u8]) -> R<(i64, ProductDef)> {
    let table = u8_at(pds, 3)?;
    let center = u8_at(pds, 4)?;
    let param = u8_at(pds, 8)?;
    let level_type = u8_at(pds, 9)?;
    let level_raw = u16_at(pds, 10)?;

    // Reference time: year of century (octet 13) and century (octet 25).
    let yoc = i64::from(u8_at(pds, 12)?);
    let century = i64::from(u8_at(pds, 24)?);
    if century == 0 {
        return Err("reference time has century 0".into());
    }
    let year = if yoc == 0 {
        century * 100
    } else {
        (century - 1) * 100 + yoc
    };
    let mo = i64::from(u8_at(pds, 13)?);
    let d = i64::from(u8_at(pds, 14)?);
    let h = i64::from(u8_at(pds, 15)?);
    let mi = i64::from(u8_at(pds, 16)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 {
        return Err(format!("impossible date {year}-{mo}-{d} {h}:{mi}"));
    }
    let ref_ms = ((days_from_civil(year, mo, d) * 24 + h) * 60 + mi) * 60_000;

    let unit = unit_ms(u8_at(pds, 17)?)?;
    let p1 = i64::from(u8_at(pds, 18)?);
    let p2 = i64::from(u8_at(pds, 19)?);
    let range = u8_at(pds, 20)?;
    let (forecast_end_ms, mut interval) = match range {
        0 | 1 => (ref_ms + p1 * unit, None),
        // 10: P1 takes both octets.
        10 => (ref_ms + i64::from(u16_at(pds, 18)?) * unit, None),
        // 2 and 3: valid (or averaged) between P1 and P2; 4: accumulated
        // between P1 and P2.
        2..=4 => {
            let (a, e) = (ref_ms + p1 * unit, ref_ms + p2 * unit);
            (e, Some((a, e)))
        }
        r => return Err(format!("uses time range indicator {r}, not supported")),
    };

    let (d, c, n) = map_param(center, table, param);
    let mut level = map_level(level_type, level_raw);
    // ECMWF writes 10u, 10v and the 10 m gust (table 128, 165, 166 and 49) on
    // level type 1 (surface), level 0. By definition they are 10 m values.
    if center == 98 && table == 128 && level_type == 1 && matches!(param, 49 | 165 | 166) {
        level = Level {
            kind: 103,
            value: 10.0,
        };
    }
    // Accumulated rain with no interval runs from the start of the forecast.
    if interval.is_none() && (d, c, n) == (0, 1, 8) && forecast_end_ms > ref_ms {
        interval = Some((ref_ms, forecast_end_ms));
    }
    Ok((
        ref_ms,
        ProductDef {
            discipline: d,
            category: c,
            number: n,
            level,
            forecast_end_ms,
            interval,
            ensemble: None,
            stat_process: None,
        },
    ))
}

/// GRIB1 level type (code table 3) to GRIB2 code table 4.5.
fn map_level(kind: u8, raw: u16) -> Level {
    let v = f64::from(raw);
    let (kind, value) = match kind {
        1 => (1, 0.0),           // ground or water surface
        2 => (2, 0.0),           // cloud base
        3 => (3, 0.0),           // cloud top
        4 => (4, 0.0),           // 0 degree isotherm
        6 => (6, 0.0),           // maximum wind level
        7 => (7, 0.0),           // tropopause
        8 => (8, 0.0),           // top of atmosphere
        100 => (100, v * 100.0), // isobaric, hPa to Pa
        102 => (101, 0.0),       // mean sea level
        103 => (102, v),         // metres above mean sea level
        105 => (103, v),         // metres above ground
        160 => (160, v),         // metres below sea level
        200 => (10, 0.0),        // entire atmosphere
        201 => (11, 0.0),        // entire ocean
        _ => (255, 0.0),
    };
    Level { kind, value }
}

/// Parameter to GRIB2 (discipline, category, number).
///
/// Table 2 (WMO, with NCEP's local numbers) is used for every centre except
/// ECMWF's local tables (centre 98, table version other than 2). Unknown
/// parameters map to discipline 255 (see [`decode_grib1_meta`]).
fn map_param(center: u8, table: u8, param: u8) -> (u8, u8, u8) {
    let known = if center == 98 && table != 2 {
        ecmwf_param(table, param)
    } else {
        wmo_param(center, param)
    };
    known.unwrap_or((255, table, param))
}

fn wmo_param(center: u8, param: u8) -> Option<(u8, u8, u8)> {
    Some(match param {
        1 => (0, 3, 0),   // PRES
        2 => (0, 3, 1),   // PRMSL
        7 => (0, 3, 5),   // HGT
        11 => (0, 0, 0),  // TMP
        17 => (0, 0, 6),  // DPT
        31 => (0, 2, 0),  // WDIR
        32 => (0, 2, 1),  // WIND
        33 => (0, 2, 2),  // UGRD
        34 => (0, 2, 3),  // VGRD
        49 => (10, 1, 2), // UOGRD
        50 => (10, 1, 3), // VOGRD
        52 => (0, 1, 1),  // RH
        54 => (0, 1, 3),  // PWAT
        59 => (0, 1, 7),  // PRATE
        61 => (0, 1, 8),  // APCP
        71 => (0, 6, 1),  // TCDC
        // Waves, table 2: 100 HTSGW, 101-103 wind waves (direction, height,
        // period), 104-106 swell, 107 DIRPW, 108 PERPW.
        100 => (10, 0, 3),
        101 => (10, 0, 4),
        102 => (10, 0, 5),
        103 => (10, 0, 6),
        104 => (10, 0, 7),
        105 => (10, 0, 8),
        106 => (10, 0, 9),
        107 => (10, 0, 10),
        108 => (10, 0, 11),
        // NCEP local table.
        157 if center == 7 => (0, 7, 6),  // CAPE
        180 if center == 7 => (0, 2, 22), // GUST
        _ => return None,
    })
}

/// ECMWF table 128 (atmosphere) and table 140 (waves). The same numbers mean
/// other things in other tables, so the table decides.
fn ecmwf_param(table: u8, param: u8) -> Option<(u8, u8, u8)> {
    Some(match (table, param) {
        (128, 49) => (0, 2, 22),   // 10FG
        (128, 59) => (0, 7, 6),    // CAPE
        (128, 151) => (0, 3, 1),   // MSL
        (128, 164) => (0, 6, 1),   // TCC
        (128, 165) => (0, 2, 2),   // 10U
        (128, 166) => (0, 2, 3),   // 10V
        (128, 167) => (0, 0, 0),   // 2T
        (128, 168) => (0, 0, 6),   // 2D
        (128, 228) => (0, 1, 8),   // TP, metres of water
        (140, 229) => (10, 0, 3),  // SWH
        (140, 230) => (10, 0, 10), // MWD
        (140, 232) => (10, 0, 11), // MWP
        _ => return None,
    })
}

/// True for ECMWF's total precipitation, which is in metres of water; the
/// unpacker turns it into kg m-2.
fn is_ecmwf_precip(pds: &[u8]) -> bool {
    matches!(
        (u8_at(pds, 4), u8_at(pds, 3), u8_at(pds, 8)),
        (Ok(98), Ok(128), Ok(228))
    )
}

fn grid_def(g: &[u8]) -> R<GridDef> {
    let kind = u8_at(g, 5)?;
    if kind != 0 && kind != 4 {
        return Ok(GridDef::Unsupported(u16::from(kind)));
    }
    let ni_raw = u16_at(g, 6)?;
    let nj = u32::from(u16_at(g, 8)?);
    let lat1 = milli_at(g, 10)?;
    let lon1 = milli_at(g, 13)?;
    let lat2 = milli_at(g, 17)?;
    let lon2 = milli_at(g, 20)?;
    let step = |raw: u16| {
        if raw == u16::MAX {
            0.0
        } else {
            f64::from(raw) / 1000.0
        }
    };
    let di = step(u16_at(g, 23)?);
    let last = u16_at(g, 25)?;
    let scan = u8_at(g, 27)?;
    if kind == 0 {
        if ni_raw == u16::MAX {
            return Err(
                "latitude/longitude grid with a variable row length is not supported".into(),
            );
        }
        return Ok(GridDef::LatLon {
            ni: u32::from(ni_raw),
            nj,
            lat1,
            lon1,
            lat2,
            lon2,
            di,
            dj: step(last),
            scan,
        });
    }
    // Gaussian: octets 26-27 hold N. A reduced grid has Ni = 65535 and a
    // list of row lengths starting at octet PV.
    let pl = if ni_raw == u16::MAX {
        let nv = usize::from(u8_at(g, 3)?);
        let pv = usize::from(u8_at(g, 4)?);
        if pv == 255 {
            return Err("reduced Gaussian grid without a point list".into());
        }
        let start = pv.checked_sub(1).ok_or("bad point list position")? + nv * 4;
        let raw = bytes_at(g, start, nj as usize * 2)?;
        Some(
            raw.as_chunks::<2>()
                .0
                .iter()
                .map(|c| u32::from(u16::from_be_bytes(*c)))
                .collect(),
        )
    } else {
        None
    };
    Ok(GridDef::Gaussian {
        ni: if pl.is_some() { 0 } else { u32::from(ni_raw) },
        nj,
        lat1,
        lon1,
        lat2,
        lon2,
        di,
        n: u32::from(last),
        scan,
        pl,
    })
}

fn grid_points(g: &GridDef) -> R<u64> {
    match g {
        GridDef::LatLon { ni, nj, .. } => Ok(u64::from(*ni) * u64::from(*nj)),
        GridDef::Gaussian { ni, nj, pl, .. } => match pl {
            Some(pl) => Ok(pl.iter().map(|&x| u64::from(x)).sum()),
            None => Ok(u64::from(*ni) * u64::from(*nj)),
        },
        GridDef::Unsupported(t) => Err(format!("grid type {t} is not supported")),
    }
}

/// Unpack the values of one GRIB1 message (simple packing).
///
/// One value per grid point in the file's scan order, `NaN` where the bitmap
/// says the value is missing. Value = (R + X * 2^E) / 10^D, with R the IBM
/// float reference value. ECMWF's total precipitation (metres of water) is
/// multiplied by 1000 so it reads in kg m-2 like every other rain field.
/// Spherical harmonics, second-order packing and a bit count that runs past
/// the data give an error that names the cause.
pub fn unpack_grib1(m: &RawMessage, meta: &Grib2Meta) -> Result<Vec<f32>, MsgError> {
    unpack_inner(m, meta).map_err(|reason| MsgError::new(m.index, reason))
}

fn unpack_inner(m: &RawMessage, meta: &Grib2Meta) -> R<Vec<f32>> {
    if m.edition != 1 {
        return Err("not a GRIB1 message".into());
    }
    let b = m.bytes;
    let s = sections(b)?;
    let pds = &b[s.pds.clone()];
    let bds = &b[s.bds.clone()];

    let total = grid_points(&meta.grid)?;
    if total > MAX_POINTS {
        return Err(format!(
            "grid has {total} points, more than the {MAX_POINTS} allowed"
        ));
    }
    let total = total as usize;

    let flags = u8_at(bds, 3)?;
    if flags & 0x80 != 0 {
        return Err("holds spherical harmonic coefficients, not supported".into());
    }
    if flags & 0x40 != 0 {
        return Err("uses second-order (complex) packing, not supported".into());
    }
    let unused_bits = u64::from(flags & 0x0f);
    let e = s16_at(bds, 4)?;
    let reference = ibm_f64(bds, 6)?;
    let nbits = u32::from(u8_at(bds, 10)?);
    let decimal = s16_at(pds, 26)?;
    let scale = 2f64.powi(e);
    let div = 10f64.powi(decimal);
    let unit = if is_ecmwf_precip(pds) { 1000.0 } else { 1.0 };
    let value = |x: u64| -> f32 { ((reference + x as f64 * scale) / div * unit) as f32 };

    // Which grid points carry a value.
    let present: Option<Vec<bool>> = match &s.bms {
        None => None,
        Some(r) => {
            let bits = bytes_at(b, r.start + 6, r.len().saturating_sub(6))?;
            if (bits.len() as u64) * 8 < total as u64 {
                return Err(format!(
                    "bitmap has {} bits for {total} grid points",
                    bits.len() * 8
                ));
            }
            Some(
                (0..total)
                    .map(|i| bits[i / 8] & (0x80 >> (i % 8)) != 0)
                    .collect(),
            )
        }
    };
    let n = match &present {
        None => total,
        Some(f) => f.iter().filter(|&&p| p).count(),
    };

    let packed: Vec<f32> = if nbits == 0 {
        // A constant field: every X is 0.
        vec![value(0); n]
    } else {
        if nbits > 32 {
            return Err(format!("{nbits} bits per value is not supported"));
        }
        let data = bytes_at(bds, 11, bds.len().saturating_sub(11))?;
        let avail = (data.len() as u64 * 8).saturating_sub(unused_bits);
        let need = n as u64 * u64::from(nbits);
        if need > avail {
            return Err(format!(
                "{n} values of {nbits} bits need {need} bits but the data holds {avail}"
            ));
        }
        let mut out = Vec::with_capacity(n);
        let mut bit = 0usize;
        for _ in 0..n {
            let mut x = 0u64;
            for _ in 0..nbits {
                x = (x << 1) | u64::from((data[bit / 8] >> (7 - bit % 8)) & 1);
                bit += 1;
            }
            out.push(value(x));
        }
        out
    };

    Ok(match present {
        None => packed,
        Some(flags) => {
            let mut it = packed.into_iter();
            flags
                .into_iter()
                .map(|p| {
                    if p {
                        it.next().unwrap_or(f32::NAN)
                    } else {
                        f32::NAN
                    }
                })
                .collect()
        }
    })
}
