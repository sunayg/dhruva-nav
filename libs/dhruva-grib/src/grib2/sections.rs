// SPDX-License-Identifier: GPL-3.0-or-later

//! GRIB2 section layout and metadata (WMO FM 92, sections 0-8).

use std::ops::Range;

use crate::error::MsgError;
use crate::scan::RawMessage;

/// Grid of a field. Angles are degrees as written in the file: longitudes may
/// be 0..360 and the scan flags are the raw octet (flag table 3.4).
#[derive(Debug, Clone, PartialEq)]
pub enum GridDef {
    /// Template 3.0, regular latitude/longitude.
    LatLon {
        ni: u32,
        nj: u32,
        lat1: f64,
        lon1: f64,
        lat2: f64,
        lon2: f64,
        /// Step in degrees; 0 if the file leaves it out.
        di: f64,
        dj: f64,
        scan: u8,
    },
    /// Template 3.40, Gaussian latitude/longitude (regular or reduced).
    Gaussian {
        /// 0 for a reduced grid (the file leaves Ni out).
        ni: u32,
        nj: u32,
        lat1: f64,
        lon1: f64,
        lat2: f64,
        lon2: f64,
        /// Step in degrees; 0 if the file leaves it out.
        di: f64,
        /// Parallels between a pole and the equator.
        n: u32,
        scan: u8,
        /// Points on each parallel, for a reduced grid.
        pl: Option<Vec<u32>>,
    },
    /// Any other grid template, by number.
    Unsupported(u16),
}

/// A vertical level (code table 4.5). `kind` is the first fixed surface type
/// (255 = missing); `value` is the scaled value in the table's unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    pub kind: u8,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProductDef {
    pub discipline: u8,
    pub category: u8,
    pub number: u8,
    pub level: Level,
    /// Valid time: reference time plus forecast time, or the end of the
    /// interval for templates 4.8 and 4.11.
    pub forecast_end_ms: i64,
    /// Start and end of the accumulation or statistics period.
    pub interval: Option<(i64, i64)>,
    /// Perturbation number for ensemble templates 4.1 and 4.11.
    pub ensemble: Option<u16>,
    /// Statistical process of the first time range (code table 4.10: 0
    /// average, 1 accumulation, 2 maximum ...) for templates 4.8 and 4.11;
    /// `None` for an instantaneous message or a GRIB1 message.
    pub stat_process: Option<u8>,
}

/// Section 5, kept as a range so the unpacker can read its template fields.
#[derive(Debug, Clone, PartialEq)]
pub struct DrsDef {
    /// Data representation template number (5.0, 5.2, 5.3, 5.40, 5.42 ...).
    pub template: u16,
    /// Number of data points that are packed (section 5, octets 6-9).
    pub num_points: u32,
    /// The whole of section 5, as a range into `RawMessage::bytes`.
    pub section: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Grib2Meta {
    pub ref_time_ms: i64,
    pub grid: GridDef,
    pub product: ProductDef,
    pub drs: DrsDef,
    /// Bitmap bits (after the indicator octet), if section 6 carries one.
    pub bitmap: Option<Range<usize>>,
    /// Packed data of section 7 (after its five header octets).
    pub data: Range<usize>,
}

type R<T> = Result<T, String>;

fn bytes_at(b: &[u8], i: usize, n: usize) -> R<&[u8]> {
    let end = i.checked_add(n).ok_or("offset overflow")?;
    b.get(i..end)
        .ok_or_else(|| format!("section too short (needs byte {end})"))
}
fn u8_at(b: &[u8], i: usize) -> R<u8> {
    Ok(bytes_at(b, i, 1)?[0])
}
fn u16_at(b: &[u8], i: usize) -> R<u16> {
    Ok(u16::from_be_bytes(
        bytes_at(b, i, 2)?.try_into().map_err(|_| "short")?,
    ))
}
fn u32_at(b: &[u8], i: usize) -> R<u32> {
    Ok(u32::from_be_bytes(
        bytes_at(b, i, 4)?.try_into().map_err(|_| "short")?,
    ))
}
/// GRIB2 signed integers are sign and magnitude.
fn s32_at(b: &[u8], i: usize) -> R<i64> {
    let v = u32_at(b, i)?;
    let mag = i64::from(v & 0x7fff_ffff);
    Ok(if v & 0x8000_0000 != 0 { -mag } else { mag })
}
fn s8_at(b: &[u8], i: usize) -> R<i32> {
    let v = u8_at(b, i)?;
    let mag = i32::from(v & 0x7f);
    Ok(if v & 0x80 != 0 { -mag } else { mag })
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

fn time_ms(b: &[u8], i: usize) -> R<i64> {
    // year(2) month day hour minute second
    let y = i64::from(u16_at(b, i)?);
    let mo = i64::from(u8_at(b, i + 2)?);
    let d = i64::from(u8_at(b, i + 3)?);
    let h = i64::from(u8_at(b, i + 4)?);
    let mi = i64::from(u8_at(b, i + 5)?);
    let s = i64::from(u8_at(b, i + 6)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return Err(format!("impossible date {y}-{mo}-{d} {h}:{mi}:{s}"));
    }
    Ok(((days_from_civil(y, mo, d) * 24 + h) * 60 + mi) * 60_000 + s * 1000)
}

/// Milliseconds in one unit of code table 4.4.
fn unit_ms(code: u8) -> R<i64> {
    Ok(match code {
        0 => 60_000,
        1 => 3_600_000,
        2 => 86_400_000,
        10 => 3 * 3_600_000,
        11 => 6 * 3_600_000,
        12 => 12 * 3_600_000,
        13 => 1000,
        c => return Err(format!("time unit {c} (code table 4.4) is not supported")),
    })
}

/// Split a message into its sections: (number, range in the message).
fn split_sections(b: &[u8]) -> R<Vec<(u8, Range<usize>)>> {
    if b.len() < 20 || &b[..4] != b"GRIB" || &b[b.len() - 4..] != b"7777" {
        return Err("not a complete GRIB message".into());
    }
    if b[7] != 2 {
        return Err(format!("edition {} is not GRIB2", b[7]));
    }
    let end = b.len() - 4;
    let mut pos = 16usize;
    let mut out = Vec::new();
    while pos < end {
        let len = u32_at(b, pos)? as usize;
        let num = u8_at(b, pos + 4)?;
        if len < 5 {
            return Err(format!("section {num} has length {len}"));
        }
        let sec_end = pos.checked_add(len).ok_or("section length overflow")?;
        if sec_end > end {
            return Err(format!("section {num} runs past the end of the message"));
        }
        out.push((num, pos..sec_end));
        pos = sec_end;
    }
    Ok(out)
}

/// Read the grid, product and packing descriptions of a GRIB2 message.
///
/// Messages with more than one field, a reused bitmap (indicator 254) or an
/// unknown product template give an error that names the cause.
pub fn decode_grib2_meta(m: &RawMessage) -> Result<Grib2Meta, MsgError> {
    decode(m).map_err(|reason| MsgError::new(m.index, reason))
}

fn decode(m: &RawMessage) -> R<Grib2Meta> {
    let b = m.bytes;
    let secs = split_sections(b)?;
    let find = |n: u8| -> R<Range<usize>> {
        let mut it = secs.iter().filter(|(k, _)| *k == n);
        let first = it.next().ok_or_else(|| format!("section {n} is missing"))?;
        if it.next().is_some() {
            return Err("holds more than one field; not supported".into());
        }
        Ok(first.1.clone())
    };
    let s1 = find(1)?;
    let s3 = find(3)?;
    let s4 = find(4)?;
    let s5 = find(5)?;
    let s6 = find(6)?;
    let s7 = find(7)?;

    // Section 1: reference time is octets 13-19.
    let ref_time_ms = time_ms(b, s1.start + 12)?;

    let grid = grid_def(&b[s3.clone()])?;
    let product = product_def(&b[s4.clone()], b[6], ref_time_ms)?;

    let drs = DrsDef {
        template: u16_at(b, s5.start + 9)?,
        num_points: u32_at(b, s5.start + 5)?,
        section: s5,
    };

    let bitmap = match u8_at(b, s6.start + 5)? {
        255 => None,
        0 => Some(s6.start + 6..s6.end),
        254 => return Err("reuses the bitmap of an earlier message; not supported".into()),
        n => return Err(format!("predefined bitmap {n} is not supported")),
    };

    Ok(Grib2Meta {
        ref_time_ms,
        grid,
        product,
        drs,
        bitmap,
        data: s7.start + 5..s7.end,
    })
}

/// Fields shared by templates 3.0 and 3.40 (octet numbers are 1-based):
/// 31-34 Ni, 35-38 Nj, 39-42 basic angle, 43-46 subdivisions, 47-50 La1,
/// 51-54 Lo1, 56-59 La2, 60-63 Lo2, 64-67 Di, 68-71 Dj (3.0) or N (3.40),
/// 72 scan flags.
struct LatLonCommon {
    ni: u32,
    nj: u32,
    lat1: f64,
    lon1: f64,
    lat2: f64,
    lon2: f64,
    di: f64,
    /// Dj in degrees (3.0); meaningless for 3.40.
    dj: f64,
    /// Octets 68-71 as written (N for 3.40).
    last_raw: u32,
    scan: u8,
}

fn lat_lon_common(s: &[u8]) -> R<LatLonCommon> {
    let basic = u32_at(s, 38)?;
    let sub = u32_at(s, 42)?;
    let unit = if basic == 0 || sub == 0 || sub == u32::MAX || basic == u32::MAX {
        1e-6
    } else {
        f64::from(basic) / f64::from(sub)
    };
    let ang = |i: usize| -> R<f64> { Ok(s32_at(s, i)? as f64 * unit) };
    let step = |v: u32| {
        if v == u32::MAX {
            0.0
        } else {
            f64::from(v) * unit
        }
    };
    let last_raw = u32_at(s, 67)?;
    Ok(LatLonCommon {
        ni: u32_at(s, 30)?,
        nj: u32_at(s, 34)?,
        lat1: ang(46)?,
        lon1: ang(50)?,
        lat2: ang(55)?,
        lon2: ang(59)?,
        di: step(u32_at(s, 63)?),
        dj: step(last_raw),
        last_raw,
        scan: u8_at(s, 71)?,
    })
}

fn grid_def(s: &[u8]) -> R<GridDef> {
    let template = u16_at(s, 12)?;
    match template {
        0 => {
            let g = lat_lon_common(s)?;
            Ok(GridDef::LatLon {
                ni: g.ni,
                nj: g.nj,
                lat1: g.lat1,
                lon1: g.lon1,
                lat2: g.lat2,
                lon2: g.lon2,
                di: g.di,
                dj: g.dj,
                scan: g.scan,
            })
        }
        40 => {
            let g = lat_lon_common(s)?;
            let ni = if g.ni == u32::MAX { 0 } else { g.ni };
            // Octet 11 is the width of the optional list, octet 12 says it is used.
            let width = usize::from(u8_at(s, 10)?);
            let interp = u8_at(s, 11)?;
            let pl = if width > 0 && interp == 1 {
                let count = g.nj as usize;
                let need = count.checked_mul(width).ok_or("point list overflow")?;
                let raw = bytes_at(s, 72, need)?;
                Some(
                    raw.chunks_exact(width)
                        .map(|c| c.iter().fold(0u32, |a, &x| (a << 8) | u32::from(x)))
                        .collect(),
                )
            } else {
                None
            };
            Ok(GridDef::Gaussian {
                ni,
                nj: g.nj,
                lat1: g.lat1,
                lon1: g.lon1,
                lat2: g.lat2,
                lon2: g.lon2,
                di: g.di,
                n: g.last_raw,
                scan: g.scan,
                pl,
            })
        }
        t => Ok(GridDef::Unsupported(t)),
    }
}

fn level(s: &[u8], first_type_at: usize) -> R<Level> {
    // type(1) scale factor(1) scaled value(4); sign-magnitude scale factor.
    let kind = u8_at(s, first_type_at)?;
    if kind == 255 {
        return Ok(Level { kind, value: 0.0 });
    }
    let scale = s8_at(s, first_type_at + 1)?;
    let raw = u32_at(s, first_type_at + 2)?;
    if raw == u32::MAX {
        return Ok(Level { kind, value: 0.0 });
    }
    Ok(Level {
        kind,
        value: f64::from(raw) * 10f64.powi(-scale),
    })
}

fn product_def(s: &[u8], discipline: u8, ref_ms: i64) -> R<ProductDef> {
    let template = u16_at(s, 7)?;
    if !matches!(template, 0 | 1 | 8 | 11) {
        return Err(format!("uses product template 4.{template}, not supported"));
    }
    let category = u8_at(s, 9)?;
    let number = u8_at(s, 10)?;
    let unit = unit_ms(u8_at(s, 17)?)?;
    let ft = i64::from(u32_at(s, 18)?);
    let level = level(s, 22)?;
    let start = ref_ms + ft * unit;

    let ensemble = match template {
        1 | 11 => Some(u16::from(u8_at(s, 35)?)),
        _ => None,
    };
    // Octet 47 of template 4.8, octet 50 of 4.11.
    let stat_process = match template {
        8 => u8_at(s, 46).ok(),
        11 => u8_at(s, 49).ok(),
        _ => None,
    };
    let (forecast_end_ms, interval) = match template {
        8 | 11 => {
            // 4.8 has the end of the overall interval at octet 35, 4.11 at 38.
            let at = if template == 8 { 34 } else { 37 };
            let end = time_ms(s, at)?;
            (end, Some((start, end)))
        }
        _ => (start, None),
    };
    Ok(ProductDef {
        discipline,
        category,
        number,
        level,
        forecast_end_ms,
        interval,
        ensemble,
        stat_process,
    })
}
