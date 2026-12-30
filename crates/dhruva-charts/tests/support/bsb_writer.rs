// SPDX-License-Identifier: GPL-3.0-or-later
//! Test-only BSB/KAP writer: the inverse of the decoder in `src/bsb.rs`.
#![allow(dead_code)]

use std::fs;
use std::path::Path;

/// (pixel x, pixel y, lat, lon)
pub type Ref = (f64, f64, f64, f64);

pub struct Spec<'a> {
    pub w: u32,
    pub h: u32,
    pub depth: u8,
    pub palette: &'a [[u8; 3]],
    pub dsk: Option<&'a [[u8; 3]]>,
    pub ngt: Option<&'a [[u8; 3]]>,
    /// Pixel values, row-major, each below `1 << depth`.
    pub pixels: &'a [u8],
    pub refs: &'a [Ref],
    /// (lat, lon) polygon; `None` writes the REF points in order.
    pub ply: Option<Vec<(f64, f64)>>,
    pub scale: u32,
    pub projection: &'a str,
    /// Extra raw header lines (for example `WPX/...`).
    pub extra: Vec<String>,
    /// Write `1A 0D 0A 1A 00` instead of `1A 00`.
    pub long_terminator: bool,
    /// Every pixel is this index and `pixels` is ignored (one run per row,
    /// so very wide charts stay a few bytes a row).
    pub uniform: Option<u8>,
}

impl<'a> Spec<'a> {
    pub fn new(
        w: u32,
        h: u32,
        depth: u8,
        palette: &'a [[u8; 3]],
        pixels: &'a [u8],
        refs: &'a [Ref],
    ) -> Self {
        Spec {
            w,
            h,
            depth,
            palette,
            dsk: None,
            ngt: None,
            pixels,
            refs,
            ply: None,
            scale: 50_000,
            projection: "MERCATOR",
            extra: Vec::new(),
            long_terminator: false,
            uniform: None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn write_bsb(
    path: &Path,
    w: u32,
    h: u32,
    depth: u8,
    palette: &[[u8; 3]],
    pixels: &[u8],
    refs: &[Ref],
    scale: u32,
) {
    // The reader takes a chart's scale from its picture when the header is
    // more than ten times off. A one-colour chart is given enough pixels for
    // its header to stand, so a few pixels can still be a harbour chart.
    let flat = pixels
        .first()
        .copied()
        .filter(|v| pixels.iter().all(|p| p == v));
    let k = flat.map_or(1, |_| enlarge(w, h, refs, scale));
    let big: Vec<Ref> = refs
        .iter()
        .map(|r| (r.0 * f64::from(k), r.1 * f64::from(k), r.2, r.3))
        .collect();
    let mut s = Spec::new(w * k, h * k, depth, palette, pixels, &big);
    s.scale = scale;
    if k > 1 {
        s.uniform = flat;
    }
    write_bsb_spec(path, &s);
}

/// How many times larger each side must be for a picture of `w` x `h` pixels
/// over `refs` to agree with 1:`scale` (1 if it already does).
fn enlarge(w: u32, h: u32, refs: &[Ref], scale: u32) -> u32 {
    const M_PER_DEG: f64 = 111_120.0;
    let span = |f: fn(&Ref) -> f64| {
        let v = refs.iter().map(f);
        v.clone().fold(f64::MIN, f64::max) - v.fold(f64::MAX, f64::min)
    };
    if refs.is_empty() || scale == 0 {
        return 1;
    }
    let mid = refs.iter().map(|r| r.2).sum::<f64>() / refs.len() as f64;
    let mut lon = span(|r| r.3);
    if lon > 180.0 {
        lon = 360.0 - lon; // across 180 degrees
    }
    let east = lon * M_PER_DEG * mid.to_radians().cos() / f64::from(w);
    let north = span(|r| r.2) * M_PER_DEG / f64::from(h);
    // Metres a dot of 0.2 mm covers at this scale.
    let dot = f64::from(scale) * 0.0002;
    let off = east.max(north) / dot;
    if !off.is_finite() || off <= 8.0 {
        return 1;
    }
    ((off / 5.0).ceil() as u32).min(65_536 / w.max(h).max(1))
}

/// Bytes of a KAP file.
pub fn bsb_bytes(s: &Spec) -> Vec<u8> {
    if s.uniform.is_none() {
        assert_eq!(s.pixels.len(), (s.w * s.h) as usize);
    }
    let mut out: Vec<u8> = Vec::new();
    let line = |out: &mut Vec<u8>, l: &str| {
        out.extend_from_slice(l.as_bytes());
        out.extend_from_slice(b"\r\n");
    };
    line(&mut out, "! test chart written by bsb_writer");
    line(&mut out, "VER/2.0");
    line(&mut out, "BSB/NA=Test Chart");
    line(
        &mut out,
        &format!("    NU=UNKNOWN,RA={},{},DU=72", s.w, s.h),
    );
    line(
        &mut out,
        &format!("KNP/SC={},GD=WGS 84,PR={},PP=0.00", s.scale, s.projection),
    );
    line(&mut out, "    PI=UNKNOWN,SP=UNKNOWN,SK=0.0,TA=90");
    for (i, r) in s.refs.iter().enumerate() {
        line(
            &mut out,
            &format!("REF/{},{},{},{:.6},{:.6}", i + 1, r.0, r.1, r.2, r.3),
        );
    }
    let ply: Vec<(f64, f64)> = match &s.ply {
        Some(p) => p.clone(),
        None => s.refs.iter().map(|r| (r.2, r.3)).collect(),
    };
    for (i, p) in ply.iter().enumerate() {
        line(&mut out, &format!("PLY/{},{:.6},{:.6}", i + 1, p.0, p.1));
    }
    for e in &s.extra {
        line(&mut out, e);
    }
    let pal = |out: &mut Vec<u8>, tag: &str, p: &[[u8; 3]]| {
        for (i, c) in p.iter().enumerate() {
            let l = format!("{}/{},{},{},{}", tag, i, c[0], c[1], c[2]);
            out.extend_from_slice(l.as_bytes());
            out.extend_from_slice(b"\r\n");
        }
    };
    pal(&mut out, "RGB", s.palette);
    if let Some(p) = s.dsk {
        pal(&mut out, "DSK", p);
    }
    if let Some(p) = s.ngt {
        pal(&mut out, "NGT", p);
    }
    if s.long_terminator {
        out.extend_from_slice(&[0x1A, 0x0D, 0x0A, 0x1A, 0x00]);
    } else {
        out.extend_from_slice(&[0x1A, 0x00]);
    }
    out.push(s.depth);

    let mut offsets: Vec<u32> = Vec::new();
    for y in 0..s.h {
        offsets.push(out.len() as u32);
        write_varint(&mut out, y + 1);
        if let Some(v) = s.uniform {
            write_run(&mut out, s.depth, v, s.w - 1);
            out.push(0);
            continue;
        }
        let row = &s.pixels[(y * s.w) as usize..((y + 1) * s.w) as usize];
        let mut x = 0;
        while x < row.len() {
            let v = row[x];
            assert!(u32::from(v) < (1 << s.depth));
            let mut n = 1;
            while x + n < row.len() && row[x + n] == v {
                n += 1;
            }
            write_run(&mut out, s.depth, v, (n - 1) as u32);
            x += n;
        }
        out.push(0);
    }
    let table_start = out.len() as u32;
    for o in offsets {
        out.extend_from_slice(&o.to_be_bytes());
    }
    out.extend_from_slice(&table_start.to_be_bytes());
    out
}

pub fn write_bsb_spec(path: &Path, s: &Spec) {
    fs::write(path, bsb_bytes(s)).unwrap();
}

fn write_varint(out: &mut Vec<u8>, n: u32) {
    let mut digits = vec![(n & 0x7F) as u8];
    let mut rest = n >> 7;
    while rest > 0 {
        digits.push((rest & 0x7F) as u8 | 0x80);
        rest >>= 7;
    }
    digits.reverse();
    out.extend_from_slice(&digits);
}

/// One run: `count` = pixels in run minus one.
fn write_run(out: &mut Vec<u8>, depth: u8, value: u8, count: u32) {
    let m = u32::from(7 - depth);
    let mut k = 0u32; // continuation bytes
    while u64::from(count) >= 1u64 << (m + 7 * k) {
        k += 1;
    }
    let mut first = (value << m) | (count >> (7 * k)) as u8;
    if k > 0 {
        first |= 0x80;
    }
    if first == 0 {
        // A zero byte ends the row, so a single pixel of index 0 is written
        // as 0x80 (continuation, count 0) then 0x00 (count digit 0). Real
        // encoders avoid index 0; decoders must still read this form.
        out.push(0x80);
        out.push(0x00);
        return;
    }
    out.push(first);
    for i in (0..k).rev() {
        let mut b = ((count >> (7 * i)) & 0x7F) as u8;
        if i > 0 {
            b |= 0x80;
        }
        out.push(b);
    }
}

/// Small deterministic generator for test data (no `rand` dependency).
pub struct Lcg(pub u64);

impl Lcg {
    pub fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}
