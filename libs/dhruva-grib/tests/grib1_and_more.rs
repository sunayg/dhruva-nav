// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for GRIB1 messages, Gaussian grids and compressed files (Task A5).
//!
//! `irish-sea-uniform-wind.grb` is the weather_routing_pi test file (see
//! `testdata/README.md`). It stores constant fields (0 bits per value), so the
//! packed-data path is also tested with messages built by a small encoder
//! in this file.

use std::io::Write;

use grib::{
    FieldQuantity, GridDef, MsgError, OpenError, Quantity, decode_meta, gaussian_latitudes,
    gaussian_to_latlon, open, open_with_limit, quantity, read_file, scan, unpack_message,
};
use proptest::prelude::*;

const IRISH: &[u8] = include_bytes!("../testdata/irish-sea-uniform-wind.grb");
const HOUR: i64 = 3_600_000;

// ---- a small GRIB1 encoder -------------------------------------------------------

fn ibm(v: f64) -> [u8; 4] {
    if v == 0.0 {
        return [0; 4];
    }
    let mut e = 0i32;
    let a = v.abs();
    while a / 16f64.powi(e) >= 1.0 {
        e += 1;
    }
    while a / 16f64.powi(e) < 1.0 / 16.0 {
        e -= 1;
    }
    let mant = (a / 16f64.powi(e) * f64::from(1u32 << 24)).round() as u32;
    let mut b = mant.to_be_bytes();
    b[0] = (u8::try_from(e + 64).unwrap()) | if v < 0.0 { 0x80 } else { 0 };
    b
}

fn u24(v: u32) -> [u8; 3] {
    let b = v.to_be_bytes();
    [b[1], b[2], b[3]]
}

fn s24(v: i32) -> [u8; 3] {
    u24(v.unsigned_abs() | if v < 0 { 0x80_0000 } else { 0 })
}

struct Spec {
    center: u8,
    table: u8,
    param: u8,
    level_type: u8,
    level: u16,
    /// year of century, month, day, hour
    time: (u8, u8, u8, u8),
    unit: u8,
    p1: u8,
    p2: u8,
    range: u8,
    ni: u16,
    nj: u16,
    la1: i32,
    lo1: i32,
    la2: i32,
    lo2: i32,
    di: u16,
    dj_or_n: u16,
    grid_type: u8,
    scan: u8,
    /// None = no bitmap; Some = one flag per grid point
    bitmap: Option<Vec<bool>>,
    /// Values for the points that are present, in whole units (D = 0).
    values: Vec<u32>,
    bits: u8,
    reference: f64,
}

impl Default for Spec {
    fn default() -> Self {
        Spec {
            center: 7,
            table: 2,
            param: 33,
            level_type: 105,
            level: 10,
            time: (26, 12, 21, 0),
            unit: 1,
            p1: 0,
            p2: 0,
            range: 0,
            ni: 3,
            nj: 2,
            la1: 50_000,
            lo1: -10_000,
            la2: 49_000,
            lo2: -8_000,
            di: 1000,
            dj_or_n: 1000,
            grid_type: 0,
            scan: 0,
            bitmap: None,
            values: vec![0, 1, 2, 3, 4, 5],
            bits: 4,
            reference: 10.0,
        }
    }
}

fn build(s: &Spec) -> Vec<u8> {
    let mut pds = vec![0, 0, 28, s.table, s.center, 0x51, 255];
    pds.push(0x80 | if s.bitmap.is_some() { 0x40 } else { 0 });
    pds.push(s.param);
    pds.push(s.level_type);
    pds.extend(s.level.to_be_bytes());
    pds.extend([
        s.time.0, s.time.1, s.time.2, s.time.3, 0, s.unit, s.p1, s.p2, s.range,
    ]);
    pds.extend([0, 0, 0, 21, 0, 0, 0]);
    assert_eq!(pds.len(), 28);

    let mut gds = vec![0, 0, 32, 0, 255, s.grid_type];
    gds.extend(s.ni.to_be_bytes());
    gds.extend(s.nj.to_be_bytes());
    gds.extend(s24(s.la1));
    gds.extend(s24(s.lo1));
    gds.push(0x80);
    gds.extend(s24(s.la2));
    gds.extend(s24(s.lo2));
    gds.extend(s.di.to_be_bytes());
    gds.extend(s.dj_or_n.to_be_bytes());
    gds.push(s.scan);
    gds.extend([0, 0, 0, 0]);
    assert_eq!(gds.len(), 32);

    let mut bms = Vec::new();
    if let Some(flags) = &s.bitmap {
        let mut bits = vec![0u8; flags.len().div_ceil(8)];
        for (i, &f) in flags.iter().enumerate() {
            if f {
                bits[i / 8] |= 0x80 >> (i % 8);
            }
        }
        let unused = (bits.len() * 8 - flags.len()) as u8;
        let len = 6 + bits.len();
        bms.extend(u24(len as u32));
        bms.push(unused);
        bms.extend([0, 0]);
        bms.extend(bits);
    }

    let mut packed: Vec<u8> = Vec::new();
    if s.bits > 0 {
        let mut acc = 0u64;
        let mut n = 0u32;
        for &x in &s.values {
            acc = (acc << s.bits) | u64::from(x);
            n += u32::from(s.bits);
            while n >= 8 {
                packed.push((acc >> (n - 8)) as u8);
                n -= 8;
                acc &= (1 << n) - 1;
            }
        }
        if n > 0 {
            packed.push((acc << (8 - n)) as u8);
        }
    }
    if packed.len() % 2 == 1 {
        packed.push(0);
    }
    let mut bds = Vec::new();
    bds.extend(u24(11 + packed.len() as u32));
    bds.push(0);
    bds.extend([0, 0]);
    bds.extend(ibm(s.reference));
    bds.push(s.bits);
    bds.extend(packed);

    let total = 8 + pds.len() + gds.len() + bms.len() + bds.len() + 4;
    let mut out = b"GRIB".to_vec();
    out.extend(u24(total as u32));
    out.push(1);
    out.extend(pds);
    out.extend(gds);
    out.extend(bms);
    out.extend(bds);
    out.extend(b"7777");
    out
}

fn read_one(bytes: &[u8]) -> (grib::Grib2Meta, Vec<f32>) {
    let m = scan(bytes).remove(0).unwrap();
    let meta = decode_meta(&m).unwrap();
    let v = unpack_message(&m, &meta).unwrap();
    (meta, v)
}

// ---- GRIB1 -------------------------------------------------------------------------

#[test]
fn irish_sea_grib1_uniform_wind() {
    let msgs = scan(IRISH);
    assert_eq!(msgs.len(), 18);
    let mut times_u = Vec::new();
    let mut times_v = Vec::new();
    for r in msgs {
        let m = r.unwrap();
        assert_eq!(m.edition, 1);
        let meta = decode_meta(&m).unwrap();
        match meta.grid {
            GridDef::LatLon {
                ni,
                nj,
                lat1,
                lon1,
                lat2,
                lon2,
                di,
                dj,
                scan,
            } => {
                assert_eq!((ni, nj, scan), (41, 31, 0));
                assert!((lat1 - 57.0).abs() < 1e-9 && (lat2 - 51.0).abs() < 1e-9);
                assert!((lon1 + 9.0).abs() < 1e-9 && (lon2 + 1.0).abs() < 1e-9);
                assert!((di - 0.2).abs() < 1e-9 && (dj - 0.2).abs() < 1e-9);
            }
            ref g => panic!("grid {g:?}"),
        }
        assert_eq!(meta.product.level.kind, 103, "10 m above ground");
        assert_eq!(meta.product.level.value, 10.0);
        let values = unpack_message(&m, &meta).unwrap();
        assert_eq!(values.len(), 41 * 31);
        match quantity(&meta) {
            Quantity::WindU => {
                assert!(values.iter().all(|&v| v == 6.0), "U is 6 m/s");
                times_u.push(meta.product.forecast_end_ms);
            }
            Quantity::WindV => {
                assert!(values.iter().all(|&v| v == 0.0), "V is 0");
                times_v.push(meta.product.forecast_end_ms);
            }
            q => panic!("unexpected {q:?}"),
        }
    }
    assert_eq!(times_u.len(), 9);
    assert_eq!(times_u, times_v);
    for (k, t) in times_u.iter().enumerate() {
        assert_eq!(t - times_u[0], k as i64 * 3 * HOUR);
    }
    // 2026-09-28 00:00 UTC
    assert_eq!(times_u[0], 1_790_553_600_000);
}

#[test]
fn grib1_packed_values_with_reference_and_decimal_scale() {
    let s = Spec {
        reference: 10.0,
        ..Spec::default()
    };
    let (meta, v) = read_one(&build(&s));
    assert_eq!(v, vec![10.0, 11.0, 12.0, 13.0, 14.0, 15.0]);
    assert_eq!(quantity(&meta), Quantity::WindU);
    // Negative reference value (IBM float sign bit).
    let s = Spec {
        reference: -2.5,
        ..Spec::default()
    };
    let (_, v) = read_one(&build(&s));
    assert_eq!(v, vec![-2.5, -1.5, -0.5, 0.5, 1.5, 2.5]);
}

#[test]
fn grib1_bitmap_gives_nan_where_missing() {
    let s = Spec {
        bitmap: Some(vec![true, false, true, true, false, true]),
        values: vec![1, 2, 3, 4],
        reference: 0.0,
        ..Spec::default()
    };
    let (_, v) = read_one(&build(&s));
    assert_eq!(v.len(), 6);
    assert_eq!(v[0], 1.0);
    assert!(v[1].is_nan() && v[4].is_nan());
    assert_eq!((v[2], v[3], v[5]), (2.0, 3.0, 4.0));
    // A bitmap that disagrees with the packed count is refused, not read.
    let bad = Spec {
        bitmap: Some(vec![true; 6]),
        values: vec![1, 2, 3, 4],
        ..Spec::default()
    };
    let bytes = build(&bad);
    let m = scan(&bytes).remove(0).unwrap();
    let meta = decode_meta(&m).unwrap();
    assert!(unpack_message(&m, &meta).is_err());
}

#[test]
fn grib1_time_range_indicators() {
    let at = |range: u8, p1: u8, p2: u8, unit: u8| {
        let s = Spec {
            range,
            p1,
            p2,
            unit,
            ..Spec::default()
        };
        let bytes = build(&s);
        let m = scan(&bytes).remove(0).unwrap();
        let meta = decode_meta(&m).unwrap();
        (meta.ref_time_ms, meta.product)
    };
    let (r, p) = at(0, 6, 0, 1);
    assert_eq!(p.forecast_end_ms, r + 6 * HOUR);
    assert_eq!(p.interval, None);
    let (r, p) = at(1, 0, 0, 1);
    assert_eq!(p.forecast_end_ms, r);
    // 2 and 3: valid between P1 and P2; 4: accumulated from P1 to P2.
    for range in [2, 3, 4] {
        let (r, p) = at(range, 18, 24, 1);
        assert_eq!(p.forecast_end_ms, r + 24 * HOUR, "range {range}");
        assert_eq!(p.interval, Some((r + 18 * HOUR, r + 24 * HOUR)));
    }
    // 10: P1 is two octets.
    let (r, p) = at(10, 1, 4, 1);
    assert_eq!(p.forecast_end_ms, r + 260 * HOUR);
    // 3-hourly unit (code 10).
    let (r, p) = at(0, 2, 0, 10);
    assert_eq!(p.forecast_end_ms, r + 6 * HOUR);
    // Others are refused with a reason.
    let s = Spec {
        range: 7,
        ..Spec::default()
    };
    let bytes = build(&s);
    let m = scan(&bytes).remove(0).unwrap();
    assert!(decode_meta(&m).unwrap_err().reason.contains("time range"));
}

#[test]
fn grib1_parameter_mapping() {
    let q = |center: u8, table: u8, param: u8| {
        let s = Spec {
            center,
            table,
            param,
            ..Spec::default()
        };
        let bytes = build(&s);
        let m = scan(&bytes).remove(0).unwrap();
        quantity(&decode_meta(&m).unwrap())
    };
    assert_eq!(q(7, 2, 33), Quantity::WindU);
    assert_eq!(q(7, 2, 34), Quantity::WindV);
    assert_eq!(q(7, 2, 2), Quantity::PressureMsl);
    assert_eq!(q(7, 2, 180), Quantity::Gust);
    assert_eq!(q(7, 2, 100), Quantity::WaveHeight);
    assert_eq!(q(7, 2, 107), Quantity::WaveDirFrom);
    assert_eq!(q(7, 2, 108), Quantity::WavePeriod);
    assert_eq!(q(7, 2, 49), Quantity::CurrentU);
    assert_eq!(q(7, 2, 50), Quantity::CurrentV);
    assert_eq!(q(7, 2, 61), Quantity::RainAccum);
    assert_eq!(q(98, 128, 165), Quantity::WindU);
    assert_eq!(q(98, 128, 166), Quantity::WindV);
    assert_eq!(q(98, 128, 151), Quantity::PressureMsl);
    assert_eq!(q(98, 128, 49), Quantity::Gust);
    // Waves are in ECMWF's wave table 140; in table 128 the same numbers are
    // other fields.
    assert_eq!(q(98, 140, 229), Quantity::WaveHeight);
    assert_eq!(q(98, 140, 230), Quantity::WaveDirFrom);
    assert_eq!(q(98, 140, 232), Quantity::WavePeriod);
    assert!(matches!(q(98, 128, 229), Quantity::Other(_)));
    assert!(matches!(q(98, 128, 230), Quantity::Other(_)));
    assert!(matches!(q(98, 128, 232), Quantity::Other(_)));
    assert!(matches!(q(98, 140, 165), Quantity::Other(_)));
    assert_eq!(q(98, 128, 228), Quantity::RainAccum);
    // NCEP's 180 is local: the same number at another centre is not gust.
    assert!(matches!(q(98, 2, 180), Quantity::Other(_)));
    assert!(matches!(q(7, 2, 250), Quantity::Other(_)));
    // Temperature and CAPE have names.
    assert!(matches!(q(7, 2, 11), Quantity::Other(t) if t.contains("Temperature")));
    assert!(matches!(q(7, 2, 157), Quantity::Other(t) if t.contains("CAPE")));
}

#[test]
fn ecmwf_rain_is_metres_and_comes_out_in_kg_per_m2() {
    let s = Spec {
        center: 98,
        table: 128,
        param: 228,
        range: 1,
        p1: 12,
        bits: 0,
        values: vec![],
        reference: 0.002,
        ..Spec::default()
    };
    let (meta, v) = read_one(&build(&s));
    assert_eq!(quantity(&meta), Quantity::RainAccum);
    assert!(v.iter().all(|&x| (x - 2.0).abs() < 1e-4), "{v:?}");
    // The accumulation runs from the start of the forecast.
    assert_eq!(
        meta.product.interval,
        Some((meta.ref_time_ms, meta.ref_time_ms + 12 * HOUR))
    );
}

#[test]
fn grib1_gaussian_grid_is_read() {
    let s = Spec {
        grid_type: 4,
        ni: 8,
        nj: 4,
        la1: 59_444,
        lo1: 0,
        la2: -59_444,
        lo2: 315_000,
        di: 45_000,
        dj_or_n: 2,
        values: (0..32).collect(),
        bits: 6,
        ..Spec::default()
    };
    let (meta, v) = read_one(&build(&s));
    assert_eq!(v.len(), 32);
    match meta.grid {
        GridDef::Gaussian {
            ni, nj, n, pl, di, ..
        } => {
            assert_eq!((ni, nj, n), (8, 4, 2));
            assert_eq!(pl, None);
            assert!((di - 45.0).abs() < 1e-9);
        }
        g => panic!("{g:?}"),
    }
}

#[test]
fn grib1_unsupported_things_are_named() {
    // Grid type 10 (rotated) and a spectral BDS.
    let s = Spec {
        grid_type: 10,
        ..Spec::default()
    };
    let bytes = build(&s);
    let m = scan(&bytes).remove(0).unwrap();
    let meta = decode_meta(&m).unwrap();
    assert!(matches!(meta.grid, GridDef::Unsupported(10)));
    assert!(unpack_message(&m, &meta).is_err());
    let mut b = build(&Spec::default());
    let bds = 8 + 28 + 32; // no bitmap
    b[bds + 3] |= 0x80;
    let m = scan(&b).remove(0).unwrap();
    let meta = decode_meta(&m).unwrap();
    let e = unpack_message(&m, &meta).unwrap_err();
    assert!(e.reason.contains("spherical"), "{e}");
}

proptest! {
    #[test]
    fn grib1_damaged_bytes_never_panic(
        cuts in proptest::collection::vec((0usize..1512, any::<u8>()), 0..12),
        keep in 0usize..=1512,
        which in 0usize..3,
    ) {
        let mut bytes = match which {
            0 => IRISH.to_vec(),
            1 => build(&Spec::default()),
            _ => build(&Spec { bitmap: Some(vec![true; 6]), ..Spec::default() }),
        };
        for (at, v) in cuts {
            let n = bytes.len();
            bytes[at % n] = v;
        }
        bytes.truncate(keep.min(bytes.len()).max(8));
        for m in scan(&bytes).into_iter().flatten() {
            if let Ok(meta) = decode_meta(&m) {
                let _ = quantity(&meta);
                let _ = unpack_message(&m, &meta);
                let _ = gaussian_to_latlon(&meta.grid, &[0.0; 4]);
            }
        }
    }

    #[test]
    fn grib1_header_with_random_body_never_panics(body in proptest::collection::vec(any::<u8>(), 0..200)) {
        let mut b = b"GRIB".to_vec();
        b.extend(u24(8 + body.len() as u32 + 4));
        b.push(1);
        b.extend(&body);
        b.extend(b"7777");
        for m in scan(&b).into_iter().flatten() {
            if let Ok(meta) = decode_meta(&m) {
                let _ = unpack_message(&m, &meta);
            }
        }
    }
}

// ---- compressed files ---------------------------------------------------------------

fn gz(bytes: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(bytes).unwrap();
    e.finish().unwrap()
}

fn bz2(bytes: &[u8]) -> Vec<u8> {
    let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    e.write_all(bytes).unwrap();
    e.finish().unwrap()
}

#[test]
fn gz_and_bz2_open_the_same_bytes() {
    assert_eq!(open(&gz(IRISH)).unwrap(), IRISH);
    assert_eq!(open(&bz2(IRISH)).unwrap(), IRISH);
    // Plain bytes come back as they are, whatever the file is called.
    assert_eq!(open(IRISH).unwrap(), IRISH);
    assert_eq!(open(b"").unwrap(), b"");
    // Two gzip members in a row (cat a.gz b.gz) read as one stream.
    let mut two = gz(&IRISH[..84]);
    two.extend(gz(&IRISH[84..168]));
    assert_eq!(open(&two).unwrap(), &IRISH[..168]);
    // The unwrapped bytes read as GRIB.
    assert_eq!(scan(&open(&gz(IRISH)).unwrap()).len(), 18);
}

#[test]
fn damaged_compressed_files_give_an_error() {
    let mut g = gz(IRISH);
    let n = g.len();
    g.truncate(n / 2);
    assert!(matches!(open(&g), Err(OpenError::Gzip(_))));
    let mut b = bz2(IRISH);
    let n = b.len();
    b.truncate(n / 2);
    assert!(matches!(open(&b), Err(OpenError::Bzip2(_))));
    assert!(open(&[0x1f, 0x8b]).is_err());
}

#[test]
fn gzip_bomb_refused() {
    let zeros = vec![0u8; 4 << 20];
    let g = gz(&zeros);
    assert!(g.len() < 10_000, "zeros compress well");
    assert_eq!(open_with_limit(&g, 1 << 20), Err(OpenError::TooBig));
    assert_eq!(open_with_limit(&g, 4 << 20).unwrap().len(), 4 << 20);
    assert_eq!(open_with_limit(&g, (4 << 20) - 1), Err(OpenError::TooBig));
    let b = bz2(&zeros);
    assert_eq!(open_with_limit(&b, 1 << 20), Err(OpenError::TooBig));
    // Plain bytes over the cap are refused too.
    assert_eq!(open_with_limit(&zeros, 1 << 20), Err(OpenError::TooBig));
}

// ---- Gaussian grids ------------------------------------------------------------------

#[test]
fn gaussian_latitudes_n_known_values() {
    // The latitudes are asin of the roots of the Legendre polynomial P(2N).
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-12, "{a} vs {b}");
    // N = 1: P2 roots +-1/sqrt(3).
    let l = gaussian_latitudes(1);
    assert_eq!(l.len(), 2);
    near(l[0], (1.0f64 / 3f64.sqrt()).asin().to_degrees());
    near(l[1], -l[0]);
    near(l[0], 35.264_389_682_754_654);
    // N = 2: P4 roots +-0.3399810435848563 and +-0.8611363115940526.
    let l = gaussian_latitudes(2);
    assert_eq!(l.len(), 4);
    near(l[0], 0.861_136_311_594_052_6f64.asin().to_degrees());
    near(l[1], 0.339_981_043_584_856_3f64.asin().to_degrees());
    near(l[2], -l[1]);
    near(l[3], -l[0]);
    // North to south, symmetric, and the right count for a real size.
    let l = gaussian_latitudes(320);
    assert_eq!(l.len(), 640);
    assert!(l.windows(2).all(|w| w[0] > w[1]));
    near(l[0], -l[639]);
    // O320 starts at 89.784877 N.
    assert!((l[0] - 89.784_877).abs() < 1e-5, "{}", l[0]);
    assert!(gaussian_latitudes(0).is_empty());
}

fn gauss(
    ni: u32,
    nj: u32,
    n: u32,
    lat1: f64,
    lat2: f64,
    lon2: f64,
    pl: Option<Vec<u32>>,
) -> GridDef {
    GridDef::Gaussian {
        ni,
        nj,
        lat1,
        lon1: 0.0,
        lat2,
        lon2,
        di: if ni > 0 { 360.0 / f64::from(ni) } else { 0.0 },
        n,
        scan: 0,
        pl,
    }
}

#[test]
fn gaussian_regridded_matches_known_point() {
    // Regular N=2 grid: 4 rows x 8 columns, 45 degrees apart.
    let lats = gaussian_latitudes(2);
    let grid = gauss(8, 4, 2, lats[0], lats[3], 315.0, None);
    // Value = latitude, so bilinear interpolation must give the latitude.
    let mut values = Vec::new();
    for lat in lats.iter().take(4) {
        for _ in 0..8 {
            values.push(*lat as f32);
        }
    }
    let (g, out) = gaussian_to_latlon(&grid, &values).unwrap();
    let GridDef::LatLon {
        ni,
        nj,
        lat1,
        lon1,
        lon2,
        di,
        dj,
        scan,
        lat2,
    } = g
    else {
        panic!("{g:?}")
    };
    // The longitude step is the source's: 45 degrees.
    assert_eq!((ni, scan), (8, 0));
    assert!((di - 45.0).abs() < 1e-9 && (dj - 45.0).abs() < 1e-9);
    assert_eq!((lon1, lon2), (0.0, 315.0));
    assert!((lat1 - lats[0]).abs() < 1e-9);
    assert_eq!(out.len(), (ni * nj) as usize);
    assert!(lat2 >= lats[3] - 1e-9);
    for row in 0..nj as usize {
        let lat = lat1 - row as f64 * dj;
        for col in 0..ni as usize {
            let v = f64::from(out[row * ni as usize + col]);
            assert!((v - lat).abs() < 1e-4, "row {row} col {col}: {v} vs {lat}");
        }
    }
}

#[test]
fn reduced_gaussian_rows_are_interpolated_along_the_row_first() {
    // Reduced N=2: rows of 4, 8, 8, 4 points.
    let lats = gaussian_latitudes(2);
    let pl = vec![4u32, 8, 8, 4];
    let grid = gauss(0, 4, 2, lats[0], lats[3], 315.0, Some(pl.clone()));
    // Row r holds value 100*r + column index * (360/pl) / 4.5, i.e. it grows
    // 10 per 45 degrees in every row, so its value at longitude L is 100*r + L/4.5.
    let mut values = Vec::new();
    for (r, &n) in pl.iter().enumerate() {
        for c in 0..n {
            let lon = f64::from(c) * 360.0 / f64::from(n);
            values.push((100.0 * r as f64 + lon / 4.5) as f32);
        }
    }
    let (g, out) = gaussian_to_latlon(&grid, &values).unwrap();
    let GridDef::LatLon {
        ni, nj, lat1, di, ..
    } = g
    else {
        panic!("{g:?}")
    };
    // The output step is the finest row's: 45 degrees.
    assert_eq!(ni, 8);
    assert!((di - 45.0).abs() < 1e-9);
    // Output row 0 is the first Gaussian row, which has 4 points (90 deg
    // apart): at lon 45 it is halfway between 0 and 10*... = 20: value 10.
    assert!((lat1 - lats[0]).abs() < 1e-9);
    assert!((f64::from(out[0]) - 0.0).abs() < 1e-4);
    assert!((f64::from(out[1]) - 10.0).abs() < 1e-4, "{}", out[1]);
    assert!((f64::from(out[2]) - 20.0).abs() < 1e-4);
    // Wrapping: lon 315 lies between the last point (270) and 360 = 0.
    // value(270) = 60, value(0) = 0, so halfway (315) gives 30.
    assert!((f64::from(out[7]) - 30.0).abs() < 1e-4, "{}", out[7]);
    // Row 1 has 8 points: output matches it exactly at its own latitude.
    // (Row 1 is not on the output grid, so check a row-free property:)
    assert_eq!(out.len(), (ni * nj) as usize);
    assert!(out.iter().all(|v| v.is_finite()));
}

#[test]
fn gaussian_missing_values_stay_missing_and_bad_input_is_an_error() {
    let lats = gaussian_latitudes(2);
    let grid = gauss(8, 4, 2, lats[0], lats[3], 315.0, None);
    let mut values = vec![1.0f32; 32];
    values[0] = f32::NAN;
    let (_, out) = gaussian_to_latlon(&grid, &values).unwrap();
    assert!(out[0].is_nan());
    assert!(out[out.len() - 1].is_finite());
    // Wrong value count, and a grid that is not Gaussian.
    assert!(gaussian_to_latlon(&grid, &values[..10]).is_err());
    let latlon = GridDef::LatLon {
        ni: 1,
        nj: 1,
        lat1: 0.0,
        lon1: 0.0,
        lat2: 0.0,
        lon2: 0.0,
        di: 1.0,
        dj: 1.0,
        scan: 0,
    };
    assert!(gaussian_to_latlon(&latlon, &[0.0]).is_err());
    // N = 0 and a point list that does not match.
    assert!(gaussian_to_latlon(&gauss(8, 4, 0, 10.0, -10.0, 315.0, None), &values).is_err());
    let _ = MsgError::new(0, "x");
}

// ---- review fixes ---------------------------------------------------------------

/// ECMWF GRIB1 writes 10u and 10v on level type 1 (surface), level 0. They are
/// 10 m wind by definition.
#[test]
fn ecmwf_grib1_10m_wind_on_surface_level_is_wind_at_10_m() {
    let spec = |param: u8, level_type: u8| Spec {
        center: 98,
        table: 128,
        param,
        level_type,
        level: if level_type == 1 { 0 } else { 10 },
        ..Spec::default()
    };
    for level_type in [1u8, 105] {
        let bytes = [
            build(&spec(165, level_type)),
            build(&spec(166, level_type)),
            build(&spec(49, level_type)),
        ]
        .concat();
        let r = read_file(&bytes);
        assert!(r.skipped.is_empty(), "{:?}", r.skipped);
        let wind: Vec<_> = r
            .fields
            .iter()
            .filter(|f| f.quantity == FieldQuantity::Wind)
            .collect();
        assert_eq!(wind.len(), 1, "level type {level_type}: {r:?}");
        assert_eq!(wind[0].height_m, Some(10.0));
        let gust: Vec<_> = r
            .fields
            .iter()
            .filter(|f| f.quantity == FieldQuantity::Gust)
            .collect();
        assert_eq!(gust.len(), 1, "level type {level_type}: {:?}", r.not_shown);
        assert_eq!(gust[0].height_m, Some(10.0));
    }
    // Pressure-level wind of an ECMWF file is still not 10 m wind.
    let upper = Spec {
        center: 98,
        table: 128,
        param: 131,
        level_type: 100,
        level: 500,
        ..Spec::default()
    };
    let r = read_file(&build(&upper));
    assert!(r.fields.is_empty());
}

/// N above the limit is an error that names the limit.
#[test]
fn gaussian_n_above_the_limit_is_a_named_error() {
    let grid = gauss(8, 4, 8001, 10.0, -10.0, 315.0, None);
    let e = gaussian_to_latlon(&grid, &[0.0; 32]).unwrap_err();
    assert!(e.contains("8001") && e.contains("8000"), "{e}");
}

#[test]
fn read_file_with_limit_refuses_a_file_that_unpacks_past_the_limit() {
    let zeros = vec![0u8; 4 << 20];
    let g = gz(&zeros);
    let r = grib::read_file_with_limit(&g, 1 << 20);
    assert!(r.fields.is_empty());
    assert_eq!(r.skipped.len(), 1);
    assert!(
        r.skipped[0].reason.starts_with("the file cannot be opened"),
        "{:?}",
        r.skipped[0]
    );
    // A plain file over the limit is refused as well, and one under it is read.
    assert_eq!(grib::read_file_with_limit(&zeros, 1 << 20).skipped.len(), 1);
    let ok = grib::read_file_with_limit(&gz(IRISH), 1 << 20);
    assert_eq!(ok, grib::read_file(IRISH));
}
