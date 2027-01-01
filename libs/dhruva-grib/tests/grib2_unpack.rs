// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for GRIB2 value unpacking (templates 5.0, 5.2, 5.3, 5.4 and bitmaps).
//!
//! No `wgrib2` was available, so expected values are either computed by hand
//! from the bytes (see `nomads_prmsl_values_in_range`), checked against
//! physical limits, compared with another file of the same run, or built by a
//! small encoder in this file.

use grib::{Grib2Meta, GridDef, MsgError, RawMessage, decode_grib2_meta, scan, unpack};
use proptest::prelude::*;

const FIXTURE: &[u8] = include_bytes!("../testdata/nomads_gfs_f024_10x10.grb2");
const GLOBAL: &[u8] = include_bytes!("../testdata/nomads_gfs_f024_prmsl_global_complex.grb2");
const WAVE: &[u8] = include_bytes!("../testdata/nomads_gfswave_f024_htsgw_biscay.grb2");

fn first(bytes: &[u8]) -> (RawMessage<'_>, Grib2Meta) {
    nth(bytes, 0)
}

fn nth(bytes: &[u8], i: usize) -> (RawMessage<'_>, Grib2Meta) {
    let m = scan(bytes).remove(i).unwrap();
    let meta = decode_grib2_meta(&m).unwrap();
    (m, meta)
}

/// Value at a geographic point of a regular lat/lon grid in the file's own
/// scan order (rows north to south or south to north, longitudes 0..360 or
/// -180..180, west to east).
fn at(meta: &Grib2Meta, v: &[f32], lat: f64, lon: f64) -> f32 {
    let GridDef::LatLon {
        ni,
        lat1,
        lon1,
        di,
        dj,
        scan,
        ..
    } = meta.grid
    else {
        panic!("not a lat/lon grid")
    };
    assert_eq!(scan & 0x80, 0, "west to east only");
    let dlon = (lon - lon1).rem_euclid(360.0);
    let i = (dlon / di).round() as usize;
    let j = ((lat - lat1).abs() / dj).round() as usize;
    v[j * ni as usize + i]
}

// ---- real files ----------------------------------------------------------

#[test]
fn nomads_prmsl_values_in_range() {
    let (m, meta) = first(FIXTURE);
    let v = unpack(&m, &meta).unwrap();
    assert_eq!(v.len(), 41 * 41);
    for x in &v {
        assert!((90_000.0..=110_000.0).contains(x), "{x}");
    }
    // By hand from the bytes: section 5 says R = 0x4973ff0b = 999408.6875,
    // E = 2, D = 1, 13 bits per value. Section 7 starts c0 d5 ...; the first
    // 13 bits are 1100000011010 = 6170. Y = (R + X * 2^E) / 10^D
    // = (999408.6875 + 6170 * 4) / 10 = 102408.86875 Pa.
    assert!((f64::from(v[0]) - 102_408.869).abs() < 0.05, "{}", v[0]);
}

#[test]
fn nomads_wind_and_rain_values_are_plausible() {
    for (i, lo, hi) in [(1, -60.0, 60.0), (2, -60.0, 60.0), (3, 0.0, 500.0)] {
        let (m, meta) = nth(FIXTURE, i);
        let v = unpack(&m, &meta).unwrap();
        assert_eq!(v.len(), 41 * 41);
        assert!(v.iter().all(|x| (lo..=hi).contains(x)), "message {i}");
    }
}

#[test]
fn complex_packing_matches_reference() {
    let (m, meta) = first(GLOBAL);
    assert_eq!(
        meta.drs.template, 3,
        "fixture is complex packing with spatial differencing"
    );
    let v = unpack(&m, &meta).unwrap();
    assert_eq!(v.len(), 1440 * 721);
    assert!(v.iter().all(|x| (87_000.0..=108_500.0).contains(x)));
    let mean = v.iter().map(|&x| f64::from(x)).sum::<f64>() / v.len() as f64;
    assert!((100_000.0..=102_500.0).contains(&mean), "mean {mean}");

    // The 10x10 file is the same run (2026-12-21 00z, +24 h), repacked by the
    // NOMADS filter, so the values agree to the packing precision (0.1 Pa).
    let (m2, meta2) = first(FIXTURE);
    let small = unpack(&m2, &meta2).unwrap();
    assert_eq!(meta.ref_time_ms, meta2.ref_time_ms);
    assert_eq!(meta.product.forecast_end_ms, meta2.product.forecast_end_ms);
    for (lat, lon) in [
        (45.0, -5.0),
        (40.0, -10.0),
        (50.0, 0.0),
        (47.25, -2.5),
        (42.5, -7.75),
    ] {
        let a = at(&meta, &v, lat, lon);
        let b = at(&meta2, &small, lat, lon);
        assert!((a - b).abs() < 1.0, "({lat},{lon}): {a} vs {b}");
    }
}

#[test]
fn bitmap_marks_land_nan() {
    let (m, meta) = first(WAVE);
    assert_eq!(meta.drs.template, 0);
    let bm = meta.bitmap.clone().expect("fixture has a bitmap");
    let v = unpack(&m, &meta).unwrap();
    assert_eq!(v.len(), 41 * 41);

    // NaN exactly where the bitmap bit is 0.
    let bits = &m.bytes[bm];
    for (i, x) in v.iter().enumerate() {
        let present = bits[i / 8] & (0x80 >> (i % 8)) != 0;
        assert_eq!(!x.is_nan(), present, "point {i}");
    }
    let n_ok = v.iter().filter(|x| !x.is_nan()).count();
    assert_eq!(n_ok, meta.drs.num_points as usize);
    assert!(n_ok > 0 && n_ok < v.len());
    // Significant wave height at sea: 0..30 m.
    assert!(
        v.iter()
            .filter(|x| !x.is_nan())
            .all(|x| (0.0..30.0).contains(x))
    );
    // Bay of Biscay is sea, inland France (45 N, 0 E) is land.
    assert!(!at(&meta, &v, 45.0, -5.0).is_nan());
    assert!(at(&meta, &v, 45.0, 0.0).is_nan());
}

#[test]
fn bad_bit_count_is_error_not_panic() {
    let (m, meta) = first(FIXTURE);

    // Data section cut to half: the bit count runs past the data.
    let mut short = meta.clone();
    short.data = short.data.start..short.data.start + (short.data.len() / 2);
    assert!(unpack(&m, &short).is_err());

    // Section 5 claims 32 bits per value.
    let mut bytes = m.bytes.to_vec();
    bytes[meta.drs.section.start + 19] = 32;
    let bad = RawMessage { bytes: &bytes, ..m };
    assert!(unpack(&bad, &meta).is_err());

    // A range that is not inside the message.
    let mut out = meta.clone();
    out.data = 0..m.bytes.len() + 10;
    assert!(unpack(&m, &out).is_err());
    let mut out = meta.clone();
    out.drs.section = m.bytes.len() - 3..m.bytes.len() + 5;
    assert!(unpack(&m, &out).is_err());
}

#[test]
fn unsupported_packings_are_named() {
    let (m, meta) = first(FIXTURE);
    let mut bytes = m.bytes.to_vec();
    let at = meta.drs.section.start + 9;
    for (t, text) in [
        (41u16, "PNG packing (5.41), not supported"),
        (50, "spectral data packing (5.50)"),
        (61, "5.61"),
    ] {
        bytes[at..at + 2].copy_from_slice(&t.to_be_bytes());
        let mm = RawMessage { bytes: &bytes, ..m };
        let mut meta_t = meta.clone();
        meta_t.drs.template = t;
        let e = unpack(&mm, &meta_t).unwrap_err();
        assert!(e.reason.contains(text), "{}", e.reason);
        assert_eq!(e.index, m.index);
    }
}

// ---- synthetic messages --------------------------------------------------

fn sec(num: u8, body: &[u8]) -> Vec<u8> {
    let mut s = ((body.len() + 5) as u32).to_be_bytes().to_vec();
    s.push(num);
    s.extend_from_slice(body);
    s
}

/// Build a one-field GRIB2 message on an `ni` x `nj` grid. `drs` is section 5
/// from octet 6 on (number of packed points, template, template fields).
fn build(ni: u32, nj: u32, drs: &[u8], bitmap: Option<&[u8]>, data: &[u8]) -> Vec<u8> {
    let mut s1 = vec![0u8; 16];
    s1[7..9].copy_from_slice(&2026u16.to_be_bytes());
    s1[9..14].copy_from_slice(&[12, 21, 0, 0, 0]);
    let mut s3 = vec![0u8; 67];
    s3[25..29].copy_from_slice(&ni.to_be_bytes());
    s3[29..33].copy_from_slice(&nj.to_be_bytes());
    let mut s4 = vec![0u8; 29];
    s4[12] = 1; // time unit: hours
    s4[17] = 255; // no level
    let s6 = match bitmap {
        None => sec(6, &[255]),
        Some(b) => {
            let mut v = vec![0];
            v.extend_from_slice(b);
            sec(6, &v)
        }
    };
    let mut body = Vec::new();
    for s in [
        sec(1, &s1),
        sec(3, &s3),
        sec(4, &s4),
        sec(5, drs),
        s6,
        sec(7, data),
    ] {
        body.extend_from_slice(&s);
    }
    let total = 16 + body.len() + 4;
    let mut m = b"GRIB\0\0\0\x02".to_vec();
    m.extend_from_slice(&(total as u64).to_be_bytes());
    m.extend_from_slice(&body);
    m.extend_from_slice(b"7777");
    m
}

fn run(msg: &[u8]) -> Result<Vec<f32>, MsgError> {
    let m = scan(msg).remove(0).unwrap();
    let meta = decode_grib2_meta(&m)?;
    unpack(&m, &meta)
}

fn sm16(v: i16) -> [u8; 2] {
    let mag = v.unsigned_abs();
    (if v < 0 { mag | 0x8000 } else { mag }).to_be_bytes()
}

/// R, E, D, bits, original type: the first fields of templates 5.0, 5.2, 5.3.
fn head(r: f32, e: i16, d: i16, bits: u8) -> Vec<u8> {
    let mut v = r.to_be_bytes().to_vec();
    v.extend_from_slice(&sm16(e));
    v.extend_from_slice(&sm16(d));
    v.push(bits);
    v.push(0);
    v
}

fn drs_with(n: u32, template: u16, fields: &[u8]) -> Vec<u8> {
    let mut v = n.to_be_bytes().to_vec();
    v.extend_from_slice(&template.to_be_bytes());
    v.extend_from_slice(fields);
    v
}

struct Bits(Vec<u8>, usize);
impl Bits {
    fn new() -> Self {
        Bits(Vec::new(), 0)
    }
    fn put(&mut self, v: u64, n: u32) {
        for k in (0..n).rev() {
            if self.1.is_multiple_of(8) {
                self.0.push(0);
            }
            if (v >> k) & 1 == 1 {
                *self.0.last_mut().unwrap() |= 0x80 >> (self.1 % 8);
            }
            self.1 += 1;
        }
    }
    fn align(&mut self) {
        self.1 = self.0.len() * 8;
    }
}

fn bits_for(v: u64) -> u32 {
    64 - v.leading_zeros()
}

#[test]
fn simple_packing_scales_with_r_e_and_d() {
    // Y = (10 + X * 2^1) / 10^1
    let drs = drs_with(4, 0, &head(10.0, 1, 1, 8));
    let msg = build(2, 2, &drs, None, &[0, 1, 2, 255]);
    assert_eq!(run(&msg).unwrap(), vec![1.0, 1.2, 1.4, 52.0]);
    // Negative binary and decimal scale: Y = (-3 + X * 2^-1) / 10^-1, X = 2 and 15
    let drs = drs_with(2, 0, &head(-3.0, -1, -1, 4));
    let msg = build(2, 1, &drs, None, &[0x2f]);
    assert_eq!(run(&msg).unwrap(), vec![-20.0, 45.0]);
}

#[test]
fn simple_packing_odd_bit_widths_cross_bytes() {
    // 3 values of 13 bits.
    let mut b = Bits::new();
    for x in [8191u64, 0, 4660] {
        b.put(x, 13);
    }
    let drs = drs_with(3, 0, &head(0.0, 0, 0, 13));
    let msg = build(3, 1, &drs, None, &b.0);
    assert_eq!(run(&msg).unwrap(), vec![8191.0, 0.0, 4660.0]);
}

#[test]
fn zero_bit_width_is_a_constant_field() {
    let drs = drs_with(6, 0, &head(5.0, 0, 1, 0));
    let msg = build(3, 2, &drs, None, &[]);
    assert_eq!(run(&msg).unwrap(), vec![0.5; 6]);
}

#[test]
fn simple_packing_with_bitmap_puts_nan_at_missing_points() {
    // 10 points; bitmap 1011 0000 01......; 4 present... (bits 0,2,3,9)
    let drs = drs_with(4, 0, &head(0.0, 0, 0, 8));
    let msg = build(
        5,
        2,
        &drs,
        Some(&[0b1011_0000, 0b0100_0000]),
        &[7, 8, 9, 10],
    );
    let v = run(&msg).unwrap();
    let want = [
        7.0,
        f32::NAN,
        8.0,
        9.0,
        f32::NAN,
        f32::NAN,
        f32::NAN,
        f32::NAN,
        f32::NAN,
        10.0,
    ];
    assert_eq!(v.len(), 10);
    for (a, b) in v.iter().zip(want) {
        assert!(a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()) || a == &b);
    }
    // Constant field under a bitmap.
    let drs = drs_with(2, 0, &head(3.0, 0, 0, 0));
    let msg = build(2, 2, &drs, Some(&[0b0110_0000]), &[]);
    let v = run(&msg).unwrap();
    assert!(v[0].is_nan() && v[3].is_nan());
    assert_eq!((v[1], v[2]), (3.0, 3.0));
}

#[test]
fn bitmap_count_that_disagrees_with_section_5_is_error() {
    let drs = drs_with(3, 0, &head(0.0, 0, 0, 8));
    let msg = build(2, 2, &drs, Some(&[0b1111_0000]), &[1, 2, 3]);
    assert!(run(&msg).is_err());
    // A bitmap that is too short for the grid.
    let drs = drs_with(4, 0, &head(0.0, 0, 0, 8));
    let msg = build(5, 2, &drs, Some(&[0b1111_0000]), &[1, 2, 3, 4]);
    assert!(run(&msg).is_err());
}

#[test]
fn ieee_32_and_64_bit() {
    let vals = [101_325.5f32, -0.25, 1e-3, 0.0];
    let data: Vec<u8> = vals.iter().flat_map(|v| v.to_be_bytes()).collect();
    let msg = build(2, 2, &drs_with(4, 4, &[1]), None, &data);
    assert_eq!(run(&msg).unwrap(), vals.to_vec());

    let v64 = [101_325.123_456_789f64, -2.5, 1e10];
    let data: Vec<u8> = v64.iter().flat_map(|v| v.to_be_bytes()).collect();
    let msg = build(3, 1, &drs_with(3, 4, &[2]), None, &data);
    assert_eq!(
        run(&msg).unwrap(),
        v64.iter().map(|&x| x as f32).collect::<Vec<_>>()
    );

    // Too little data, and an unknown precision.
    let msg = build(3, 1, &drs_with(3, 4, &[2]), None, &data[..23]);
    assert!(run(&msg).is_err());
    let msg = build(3, 1, &drs_with(3, 4, &[3]), None, &data);
    assert!(run(&msg).is_err());
}

/// Encode groups as template 5.2/5.3 would. `values[i]` is the value for
/// point i (`None` = missing, coded as all ones in its group).
struct Complex {
    fields: Vec<u8>,
    data: Vec<u8>,
}

#[allow(clippy::too_many_arguments)]
fn encode_complex(
    groups: &[Vec<Option<u64>>],
    order: u8,
    extras: &[i64],
    min_diff: i64,
    r: f32,
    e: i16,
    d: i16,
    missing_mode: u8,
) -> Complex {
    let ng = groups.len();
    // Per group: reference (min) and width. A group with missing values keeps
    // the all-ones code free by widening by one bit when needed.
    let mut refs = Vec::new();
    let mut widths = Vec::new();
    for g in groups {
        let present: Vec<u64> = g.iter().flatten().copied().collect();
        let has_missing = g.iter().any(Option::is_none);
        let lo = present.iter().copied().min().unwrap_or(0);
        let hi = present.iter().copied().max().unwrap_or(0);
        let mut w = bits_for(hi - lo);
        // With missing values on, the all-ones code is reserved in every group.
        if missing_mode > 0 && (has_missing && w == 0 || w > 0 && (1u64 << w) - 1 == hi - lo) {
            w += 1;
        }
        refs.push(lo);
        widths.push(w);
    }
    let nbits = refs.iter().map(|&x| bits_for(x + 1)).max().unwrap().max(1);
    let wmax = *widths.iter().max().unwrap();
    let bw = bits_for(u64::from(wmax)).max(1);
    let lens: Vec<u64> = groups.iter().map(|g| g.len() as u64).collect();
    let lmax = *lens[..ng - 1].iter().max().unwrap_or(&0);
    let bl = bits_for(lmax).max(1);
    let npoints: u64 = lens.iter().sum();

    let mut b = Bits::new();
    let ext = 2usize; // octets per extra descriptor
    if order > 0 {
        for &x in extras {
            let mag = x.unsigned_abs();
            b.put(if x < 0 { mag | 0x8000 } else { mag }, 16);
        }
        let mag = min_diff.unsigned_abs();
        b.put(if min_diff < 0 { mag | 0x8000 } else { mag }, 16);
    }
    for &x in &refs {
        b.put(x, nbits);
    }
    b.align();
    for &w in &widths {
        b.put(u64::from(w), bw);
    }
    b.align();
    for &l in &lens[..ng - 1] {
        b.put(l, bl);
    }
    b.put(0, bl); // slot for the last group (true length is in section 5)
    b.align();
    for (g, (&r0, &w)) in groups.iter().zip(refs.iter().zip(&widths)) {
        for v in g {
            let code = match v {
                Some(x) => x - r0,
                None => (1u64 << w) - 1,
            };
            b.put(code, w);
        }
    }
    b.align();

    let mut f = head(r, e, d, nbits as u8);
    f.push(1); // group splitting method: general
    f.push(missing_mode);
    f.extend_from_slice(&0u32.to_be_bytes()); // primary substitute
    f.extend_from_slice(&0xffff_ffffu32.to_be_bytes()); // secondary substitute
    f.extend_from_slice(&(ng as u32).to_be_bytes());
    f.push(0); // reference for group widths
    f.push(bw as u8);
    f.extend_from_slice(&0u32.to_be_bytes()); // reference for group lengths
    f.push(1); // length increment
    f.extend_from_slice(&(*lens.last().unwrap() as u32).to_be_bytes());
    f.push(bl as u8);
    if order > 0 {
        f.push(order);
        f.push(ext as u8);
    }
    let _ = npoints;
    Complex {
        fields: f,
        data: b.0,
    }
}

fn groups_of(vals: &[u64], size: usize) -> Vec<Vec<Option<u64>>> {
    vals.chunks(size)
        .map(|c| c.iter().map(|&x| Some(x)).collect())
        .collect()
}

#[test]
fn complex_packing_without_differencing() {
    let vals: Vec<u64> = vec![5, 7, 6, 100, 90, 95, 0, 0, 0, 3, 1, 2, 9];
    let c = encode_complex(&groups_of(&vals, 3), 0, &[], 0, 1.0, 0, 1, 0);
    let drs = drs_with(vals.len() as u32, 2, &c.fields);
    let msg = build(13, 1, &drs, None, &c.data);
    let want: Vec<f32> = vals.iter().map(|&x| (1.0 + x as f32) / 10.0).collect();
    assert_eq!(run(&msg).unwrap(), want);
}

#[test]
fn complex_packing_with_missing_values() {
    let g = vec![
        vec![Some(4), None, Some(6)],
        vec![None, None],
        vec![Some(9), Some(8), Some(9)],
    ];
    let c = encode_complex(&g, 0, &[], 0, 0.0, 0, 0, 1);
    let drs = drs_with(8, 2, &c.fields);
    let msg = build(8, 1, &drs, None, &c.data);
    let v = run(&msg).unwrap();
    let want = [4.0, f32::NAN, 6.0, f32::NAN, f32::NAN, 9.0, 8.0, 9.0];
    for (a, b) in v.iter().zip(want) {
        assert!(a == &b || (a.is_nan() && b.is_nan()), "{v:?}");
    }
}

#[test]
fn spatial_differencing_order_1_and_2() {
    let x: Vec<i64> = vec![1000, 1010, 1005, 1030, 1100, 1090, 1090, 1085, 1200, 1210];
    // Order 1: stream holds d[i] - min(d) for i >= 1, and 0 at i = 0.
    let d1: Vec<i64> = (1..x.len()).map(|i| x[i] - x[i - 1]).collect();
    let m1 = *d1.iter().min().unwrap();
    let mut s1: Vec<u64> = vec![0];
    s1.extend(d1.iter().map(|&d| (d - m1) as u64));
    let c = encode_complex(&groups_of(&s1, 4), 1, &[x[0]], m1, 0.0, 0, 1, 0);
    let msg = build(10, 1, &drs_with(10, 3, &c.fields), None, &c.data);
    let want: Vec<f32> = x.iter().map(|&v| v as f32 / 10.0).collect();
    assert_eq!(run(&msg).unwrap(), want);

    // Order 2.
    let d2: Vec<i64> = (2..x.len())
        .map(|i| x[i] - 2 * x[i - 1] + x[i - 2])
        .collect();
    let m2 = *d2.iter().min().unwrap();
    let mut s2: Vec<u64> = vec![0, 0];
    s2.extend(d2.iter().map(|&d| (d - m2) as u64));
    let c = encode_complex(&groups_of(&s2, 3), 2, &[x[0], x[1]], m2, 0.0, 0, 1, 0);
    let msg = build(10, 1, &drs_with(10, 3, &c.fields), None, &c.data);
    assert_eq!(run(&msg).unwrap(), want);

    // A negative minimum of the differences, E and R applied after differencing.
    let c = encode_complex(&groups_of(&s1, 4), 1, &[x[0]], m1, 100.0, 1, 0, 0);
    let msg = build(10, 1, &drs_with(10, 3, &c.fields), None, &c.data);
    let want2: Vec<f32> = x.iter().map(|&v| 100.0 + v as f32 * 2.0).collect();
    assert!(m1 < 0);
    assert_eq!(run(&msg).unwrap(), want2);
}

#[test]
fn spatial_differencing_skips_missing_values() {
    // Non-missing sequence 50, 53, 51 with a missing point in the middle.
    let min = -2;
    let g = vec![vec![Some(0u64), None, Some(5), Some(0)]];
    // stream for the non-missing points: 0, (5 + min = 3), (0 + min = -2)
    let c = encode_complex(&g, 1, &[50], min, 0.0, 0, 0, 1);
    let msg = build(4, 1, &drs_with(4, 3, &c.fields), None, &c.data);
    let v = run(&msg).unwrap();
    assert_eq!(v[0], 50.0);
    assert!(v[1].is_nan());
    assert_eq!((v[2], v[3]), (53.0, 51.0));
}

#[test]
fn complex_with_bitmap() {
    let vals: Vec<u64> = vec![1, 2, 3, 4];
    let c = encode_complex(&groups_of(&vals, 2), 0, &[], 0, 0.0, 0, 0, 0);
    let msg = build(
        3,
        2,
        &drs_with(4, 2, &c.fields),
        Some(&[0b1101_1000]),
        &c.data,
    );
    let v = run(&msg).unwrap();
    assert_eq!((v[0], v[1], v[3], v[4]), (1.0, 2.0, 3.0, 4.0));
    assert!(v[2].is_nan() && v[5].is_nan());
}

#[test]
fn damaged_complex_data_is_error() {
    let vals: Vec<u64> = (0..20).collect();
    let c = encode_complex(&groups_of(&vals, 5), 1, &[0], 0, 0.0, 0, 0, 0);
    let drs = drs_with(20, 3, &c.fields);
    // Cut data.
    for cut in 0..c.data.len() {
        let msg = build(20, 1, &drs, None, &c.data[..cut]);
        assert!(run(&msg).is_err(), "cut at {cut}");
    }
    // Group lengths that do not add up to the number of points.
    let msg = build(20, 1, &drs_with(21, 3, &c.fields), None, &c.data);
    assert!(run(&msg).is_err());
}

// ---- never panic -----------------------------------------------------------

fn corrupt_and_unpack(bytes: &[u8], edits: &[(usize, u8)], cut: usize) {
    let mut buf = bytes.to_vec();
    for &(i, b) in edits {
        let n = buf.len();
        buf[i % n] = b;
    }
    let keep = buf.len() - cut % (buf.len() / 2);
    for r in scan(&buf[..keep]) {
        if let Ok(m) = r
            && let Ok(meta) = decode_grib2_meta(&m)
        {
            let _ = unpack(&m, &meta);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn unpack_never_panics_on_damaged_simple(
        edits in proptest::collection::vec((0usize..FIXTURE.len(), any::<u8>()), 1..16),
        cut in 0usize..4096,
    ) {
        corrupt_and_unpack(FIXTURE, &edits, cut);
    }

    #[test]
    fn unpack_never_panics_on_damaged_complex(
        edits in proptest::collection::vec((0usize..GLOBAL.len(), any::<u8>()), 1..16),
        cut in 0usize..4096,
    ) {
        corrupt_and_unpack(GLOBAL, &edits, cut);
    }

    /// Edits aimed at section 5 and the start of section 7, where the counts are.
    #[test]
    fn unpack_never_panics_on_damaged_section_5_and_7(
        edits in proptest::collection::vec((0usize..400, any::<u8>()), 1..12),
    ) {
        let (m, meta) = first(GLOBAL);
        let mut buf = m.bytes.to_vec();
        for (i, b) in edits {
            let at = meta.drs.section.start + i % (meta.drs.section.len() + 64);
            if at < buf.len() - 4 {
                buf[at] = b;
            }
        }
        let mm = RawMessage { bytes: &buf, ..m };
        let _ = unpack(&mm, &meta);
        if let Ok(meta2) = decode_grib2_meta(&mm) {
            let _ = unpack(&mm, &meta2);
        }
    }

    #[test]
    fn unpack_never_panics_on_damaged_data_section_and_lengths(
        edits in proptest::collection::vec((0usize..400, any::<u8>()), 1..12),
        new_len in 0usize..2000,
        new_num in any::<u32>(),
    ) {
        let (m, meta) = first(GLOBAL);
        let mut buf = m.bytes.to_vec();
        for (i, b) in edits {
            let at = meta.data.start + i;
            if at < buf.len() - 4 {
                buf[at] = b;
            }
        }
        let mm = RawMessage { bytes: &buf, ..m };
        let mut meta2 = meta.clone();
        meta2.data = meta.data.start..meta.data.start + new_len;
        let _ = unpack(&mm, &meta2);
        let mut meta3 = meta.clone();
        meta3.drs.num_points = new_num;
        let _ = unpack(&mm, &meta3);
        let _ = unpack(&mm, &meta);
    }
}
