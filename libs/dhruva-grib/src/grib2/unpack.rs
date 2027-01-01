// SPDX-License-Identifier: GPL-3.0-or-later

//! GRIB2 data unpacking: section 5 (data representation), section 6
//! (bitmap) and section 7 (data).
//!
//! Templates: 5.0 simple packing, 5.2 and 5.3 complex packing (5.3 with
//! spatial differencing of order 1 or 2) and 5.4 IEEE floating point. The bit
//! layouts follow the WMO FM 92 GRIB2 template definitions. Every offset and
//! length is checked; damaged input gives an error, never a panic.

use std::ops::Range;

use crate::error::MsgError;
use crate::grib2::sections::{Grib2Meta, GridDef};
use crate::grib2::{ccsds, jpeg2000};
use crate::scan::RawMessage;

type R<T> = Result<T, String>;

use crate::MAX_POINTS;

/// Data representation templates (5.x) that [`unpack`] reads.
pub fn supported_packings() -> &'static [u16] {
    &[0, 2, 3, 4, 40, 42]
}

/// Unpack the values of one GRIB2 message.
///
/// The result has one value per grid point in the file's scan order, with
/// `NaN` where the bitmap says the value is missing (and for values the
/// packing itself marks as missing). Unsupported packings, a bit count that
/// runs past the data, and counts that disagree give an error that names the
/// cause.
pub fn unpack(m: &RawMessage, meta: &Grib2Meta) -> Result<Vec<f32>, MsgError> {
    unpack_inner(m, meta).map_err(|reason| MsgError::new(m.index, reason))
}

fn unpack_inner(m: &RawMessage, meta: &Grib2Meta) -> R<Vec<f32>> {
    // Reject what we cannot read before looking at anything else.
    match meta.drs.template {
        0 | 2 | 3 | 4 | 40 | 42 => {}
        41 => return Err("uses PNG packing (5.41), not supported".into()),
        50..=53 => {
            return Err(format!(
                "uses spectral data packing (5.{}), not supported",
                meta.drs.template
            ));
        }
        t => {
            return Err(format!(
                "uses data representation template 5.{t}, not supported"
            ));
        }
    }

    let total = grid_points(&meta.grid)?;
    let n_packed = u64::from(meta.drs.num_points);
    if total > MAX_POINTS {
        return Err(format!(
            "grid has {total} points, more than the {MAX_POINTS} allowed"
        ));
    }

    let drs = slice(m.bytes, &meta.drs.section, "section 5")?;
    let data = slice(m.bytes, &meta.data, "section 7")?;

    // Bitmap: which grid points carry a value.
    let present: Option<Vec<bool>> = match &meta.bitmap {
        None => {
            if n_packed != total {
                return Err(format!(
                    "section 5 says {n_packed} values but the grid has {total} points and no bitmap"
                ));
            }
            None
        }
        Some(r) => {
            let bits = slice(m.bytes, r, "bitmap")?;
            if (bits.len() as u64) * 8 < total {
                return Err(format!(
                    "bitmap has {} bits for {total} grid points",
                    bits.len() * 8
                ));
            }
            let flags: Vec<bool> = (0..total as usize)
                .map(|i| bits[i / 8] & (0x80 >> (i % 8)) != 0)
                .collect();
            let set = flags.iter().filter(|&&p| p).count() as u64;
            if set != n_packed {
                return Err(format!(
                    "bitmap marks {set} points present but section 5 says {n_packed} values"
                ));
            }
            Some(flags)
        }
    };

    let n = usize::try_from(n_packed).map_err(|_| "too many values")?;
    let packed = match meta.drs.template {
        0 => simple(drs, data, n)?,
        2 | 3 => complex(drs, data, n, meta.drs.template == 3)?,
        40 => jpeg2000(drs, data, n)?,
        42 => ccsds(drs, data, n)?,
        _ => ieee(drs, data, n)?,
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

fn slice<'a>(b: &'a [u8], r: &Range<usize>, what: &str) -> R<&'a [u8]> {
    b.get(r.clone())
        .ok_or_else(|| format!("{what} lies outside the message"))
}

/// Number of grid points, from the grid definition.
fn grid_points(g: &GridDef) -> R<u64> {
    match g {
        GridDef::LatLon { ni, nj, .. } => Ok(u64::from(*ni) * u64::from(*nj)),
        GridDef::Gaussian { ni, nj, pl, .. } => match pl {
            Some(pl) => Ok(pl.iter().map(|&x| u64::from(x)).sum()),
            None if *ni == 0 => Err("reduced Gaussian grid without a point list".into()),
            None => Ok(u64::from(*ni) * u64::from(*nj)),
        },
        GridDef::Unsupported(t) => Err(format!("grid template 3.{t} is not supported")),
    }
}

// ---- byte and bit helpers ----------------------------------------------------

fn bytes_at(b: &[u8], i: usize, n: usize) -> R<&[u8]> {
    let end = i.checked_add(n).ok_or("offset overflow")?;
    b.get(i..end)
        .ok_or_else(|| "section 5 is too short for its template".to_string())
}
fn u8_at(b: &[u8], i: usize) -> R<u8> {
    Ok(bytes_at(b, i, 1)?[0])
}
fn u16_at(b: &[u8], i: usize) -> R<u16> {
    let v = bytes_at(b, i, 2)?;
    Ok(u16::from_be_bytes([v[0], v[1]]))
}
fn u32_at(b: &[u8], i: usize) -> R<u32> {
    let v = bytes_at(b, i, 4)?;
    Ok(u32::from_be_bytes([v[0], v[1], v[2], v[3]]))
}
fn f32_at(b: &[u8], i: usize) -> R<f32> {
    Ok(f32::from_bits(u32_at(b, i)?))
}
/// Sign and magnitude, 16 bits (the scale factors E and D).
fn s16_at(b: &[u8], i: usize) -> R<i32> {
    let v = u16_at(b, i)?;
    let mag = i32::from(v & 0x7fff);
    Ok(if v & 0x8000 != 0 { -mag } else { mag })
}

/// Reads big-endian bit fields; every read is checked against the data end.
struct BitReader<'a> {
    data: &'a [u8],
    /// Position in bits.
    pos: u64,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn total_bits(&self) -> u64 {
        self.data.len() as u64 * 8
    }

    /// Read `n` bits (0..=32) as an unsigned number.
    fn read(&mut self, n: u32) -> R<u64> {
        if n == 0 {
            return Ok(0);
        }
        if n > 32 {
            return Err(format!("{n}-bit values are not supported"));
        }
        let end = self.pos + u64::from(n);
        if end > self.total_bits() {
            return Err("data section is too short for the bit counts in section 5".into());
        }
        let first = (self.pos / 8) as usize;
        let last = ((end - 1) / 8) as usize;
        let mut acc: u64 = 0;
        for &b in &self.data[first..=last] {
            acc = (acc << 8) | u64::from(b);
        }
        let used = (last - first + 1) as u64 * 8;
        let shift = used - (self.pos % 8) - u64::from(n);
        self.pos = end;
        Ok((acc >> shift) & ((1u64 << n) - 1))
    }

    /// Skip to the next byte boundary.
    fn align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }

    /// Check that `count` fields of `bits` bits each still fit.
    fn need(&self, count: u64, bits: u32) -> R<()> {
        let bits_needed = count
            .checked_mul(u64::from(bits))
            .ok_or("bit count overflow")?;
        let end = self
            .pos
            .checked_add(bits_needed)
            .ok_or("bit count overflow")?;
        if end > self.total_bits() {
            return Err("data section is too short for the bit counts in section 5".into());
        }
        Ok(())
    }
}

/// Y = (R + X * 2^E) / 10^D
struct Scale {
    r: f64,
    two_e: f64,
    ten_d: f64,
}

impl Scale {
    fn read(drs: &[u8]) -> R<Self> {
        Ok(Self {
            r: f64::from(f32_at(drs, 11)?),
            two_e: 2f64.powi(s16_at(drs, 15)?),
            ten_d: 10f64.powi(s16_at(drs, 17)?),
        })
    }

    fn apply(&self, x: i64) -> f32 {
        ((self.r + x as f64 * self.two_e) / self.ten_d) as f32
    }
}

// ---- 5.0 simple packing --------------------------------------------------------

fn simple(drs: &[u8], data: &[u8], n: usize) -> R<Vec<f32>> {
    let scale = Scale::read(drs)?;
    let nbits = u32::from(u8_at(drs, 19)?);
    if nbits == 0 {
        // A constant field: every X is 0.
        return Ok(vec![scale.apply(0); n]);
    }
    if nbits > 32 {
        return Err(format!("{nbits} bits per value is not supported"));
    }
    let mut r = BitReader::new(data);
    r.need(n as u64, nbits)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(scale.apply(r.read(nbits)? as i64));
    }
    Ok(out)
}

// ---- 5.40 JPEG 2000 and 5.42 CCSDS ---------------------------------------------

/// Run a decoder from a dependency, turning a panic inside it into an error.
/// (Where panics abort, as on `wasm32-wasip2`, this cannot help; the
/// decoders are meant not to panic.)
fn guarded(what: &str, f: impl FnOnce() -> R<Vec<u32>>) -> R<Vec<u32>> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err(format!("{what} decoder failed on this data")))
}

/// Turn the packed integers of 5.40 and 5.42 into values.
fn scaled(scale: &Scale, xs: Vec<u32>, signed: bool) -> Vec<f32> {
    xs.into_iter()
        .map(|x| {
            scale.apply(if signed {
                i64::from(x as i32)
            } else {
                i64::from(x)
            })
        })
        .collect()
}

/// 5.40: octets 12-22 are R, E, D, bit count, original type, compression
/// type and ratio. Section 7 is a JPEG 2000 codestream.
fn jpeg2000(drs: &[u8], data: &[u8], n: usize) -> R<Vec<f32>> {
    let scale = Scale::read(drs)?;
    let nbits = u32::from(u8_at(drs, 19)?);
    if nbits == 0 {
        // A constant field: no image is stored.
        return Ok(vec![scale.apply(0); n]);
    }
    let xs = guarded("JPEG 2000", || jpeg2000::decode_samples(data, n, nbits))?;
    Ok(scaled(&scale, xs, false))
}

/// 5.42: octets 12-25 are R, E, D, bit count, original type, `ccsdsFlags`,
/// block size and reference sample interval. Section 7 is the AEC stream.
fn ccsds(drs: &[u8], data: &[u8], n: usize) -> R<Vec<f32>> {
    let scale = Scale::read(drs)?;
    let nbits = u8_at(drs, 19)?;
    if nbits == 0 {
        return Ok(vec![scale.apply(0); n]);
    }
    let p = ccsds::CcsdsParams {
        bits_per_sample: nbits,
        flags: u8_at(drs, 21)?,
        block_size: u8_at(drs, 22)?,
        rsi: u16_at(drs, 23)?,
    };
    let signed = p.flags & 1 != 0;
    let xs = guarded("CCSDS", || ccsds::decode_samples(&p, data, n))?;
    Ok(scaled(&scale, xs, signed))
}

// ---- 5.4 IEEE floating point ---------------------------------------------------

fn ieee(drs: &[u8], data: &[u8], n: usize) -> R<Vec<f32>> {
    let width = match u8_at(drs, 11)? {
        1 => 4usize,
        2 => 8,
        p => {
            return Err(format!(
                "IEEE precision {p} (code table 5.7) is not supported"
            ));
        }
    };
    let need = n.checked_mul(width).ok_or("data length overflow")?;
    let raw = data
        .get(..need)
        .ok_or("data section is too short for the number of values in section 5")?;
    Ok(raw
        .chunks_exact(width)
        .map(|c| {
            if width == 4 {
                f32::from_be_bytes([c[0], c[1], c[2], c[3]])
            } else {
                f64::from_be_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]) as f32
            }
        })
        .collect())
}

// ---- 5.2 and 5.3 complex packing -----------------------------------------------

/// Sign and magnitude, with the top bit of `octets` octets as the sign.
fn sign_magnitude(v: u64, octets: u32) -> i64 {
    let sign = 1u64 << (octets * 8 - 1);
    let mag = (v & (sign - 1)) as i64;
    if v & sign != 0 { -mag } else { mag }
}

fn complex(drs: &[u8], data: &[u8], n: usize, differenced: bool) -> R<Vec<f32>> {
    let scale = Scale::read(drs)?;
    let nbits = u32::from(u8_at(drs, 19)?);
    let missing_mode = u8_at(drs, 22)?;
    if missing_mode > 2 {
        return Err(format!(
            "missing value management {missing_mode} is not supported"
        ));
    }
    let ng = u64::from(u32_at(drs, 31)?);
    let ref_width = u32::from(u8_at(drs, 35)?);
    let width_bits = u32::from(u8_at(drs, 36)?);
    let ref_len = u64::from(u32_at(drs, 37)?);
    let len_inc = u64::from(u8_at(drs, 41)?);
    let true_last = u64::from(u32_at(drs, 42)?);
    let len_bits = u32::from(u8_at(drs, 46)?);
    let (order, extra) = if differenced {
        let order = u8_at(drs, 47)?;
        let extra = u32::from(u8_at(drs, 48)?);
        if !(1..=2).contains(&order) {
            return Err(format!(
                "spatial differencing of order {order} is not supported"
            ));
        }
        if !(1..=4).contains(&extra) {
            return Err(format!(
                "{extra} octets for the differencing values is not supported"
            ));
        }
        (order, extra)
    } else {
        (0, 0)
    };
    if nbits > 32 || width_bits > 32 || len_bits > 32 {
        return Err("a bit count in section 5 is larger than 32".into());
    }

    let mut r = BitReader::new(data);

    // Extra descriptors: the first value(s) and the minimum of the differences.
    let mut firsts = [0i64; 2];
    let mut min_diff = 0i64;
    if order > 0 {
        r.need(u64::from(order) + 1, extra * 8)?;
        for slot in firsts.iter_mut().take(usize::from(order)) {
            *slot = sign_magnitude(r.read(extra * 8)?, extra);
        }
        min_diff = sign_magnitude(r.read(extra * 8)?, extra);
        r.align();
    }

    if n == 0 {
        return Ok(Vec::new());
    }
    if ng == 0 || ng > n as u64 {
        return Err(format!("{ng} groups for {n} values"));
    }

    // Group reference values, widths and lengths (each block ends on a byte).
    r.need(ng, nbits)?;
    let ng = ng as usize;
    let mut refs = Vec::with_capacity(ng);
    for _ in 0..ng {
        refs.push(r.read(nbits)?);
    }
    r.align();
    r.need(ng as u64, width_bits)?;
    let mut widths = Vec::with_capacity(ng);
    for _ in 0..ng {
        let w = u64::from(ref_width) + r.read(width_bits)?;
        if w > 32 {
            return Err(format!("a group width of {w} bits is not supported"));
        }
        widths.push(w as u32);
    }
    r.align();
    r.need(ng as u64, len_bits)?;
    let mut lens = Vec::with_capacity(ng);
    let mut sum: u64 = 0;
    for g in 0..ng {
        let stored = r.read(len_bits)?;
        let len = if g + 1 == ng {
            true_last
        } else {
            ref_len
                .checked_add(stored.checked_mul(len_inc).ok_or("group length overflow")?)
                .ok_or("group length overflow")?
        };
        sum = sum.checked_add(len).ok_or("group length overflow")?;
        if sum > n as u64 {
            return Err("group lengths add up to more than the number of values".into());
        }
        lens.push(len as usize);
    }
    r.align();
    if sum != n as u64 {
        return Err(format!(
            "group lengths add up to {sum}, section 5 says {n} values"
        ));
    }

    // The values of every group: `None` where the packing marks a missing value.
    let mut xs: Vec<Option<i64>> = Vec::with_capacity(n);
    for g in 0..ng {
        let (w, len, base) = (widths[g], lens[g], refs[g]);
        if w == 0 {
            let top = (1u64 << nbits) - 1;
            let miss = nbits > 0
                && match missing_mode {
                    0 => false,
                    1 => base == top,
                    _ => base == top || base + 1 == top,
                };
            let v = if miss { None } else { Some(base as i64) };
            xs.resize(xs.len() + len, v);
            continue;
        }
        r.need(len as u64, w)?;
        let top = (1u64 << w) - 1;
        for _ in 0..len {
            let raw = r.read(w)?;
            let miss = match missing_mode {
                0 => false,
                1 => raw == top,
                _ => raw == top || raw + 1 == top,
            };
            xs.push(if miss {
                None
            } else {
                Some((base + raw) as i64)
            });
        }
    }

    // Undo the spatial differencing over the values that are present.
    if order > 0 {
        let (mut prev, mut prev2) = (0i64, 0i64);
        for (count, x) in xs.iter_mut().flatten().enumerate() {
            let v = if count < usize::from(order) {
                firsts[count]
            } else {
                let d = x.wrapping_add(min_diff);
                if order == 1 {
                    d.wrapping_add(prev)
                } else {
                    d.wrapping_add(prev.wrapping_mul(2)).wrapping_sub(prev2)
                }
            };
            *x = v;
            prev2 = prev;
            prev = v;
        }
    }

    Ok(xs
        .into_iter()
        .map(|x| x.map_or(f32::NAN, |x| scale.apply(x)))
        .collect())
}
