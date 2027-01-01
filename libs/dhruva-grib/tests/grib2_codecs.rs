// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for the CCSDS (5.42) and JPEG 2000 (5.40) packings.
//!
//! The fixtures are two small cuts (44-46 N, 6-4 W, 6 h) from grib.bosun.io,
//! ECMWF open data, one asked for with `encoding=ccsds` and one with
//! `encoding=jpeg`. They hold the same 36 messages of 8 x 8 points.
//!
//! No `wgrib2` was available. The reference values below come from GDAL 3.12
//! (g2clib with libaec and OpenJPEG), an independent decoder:
//! `gdallocationinfo --config GRIB_NORMALIZE_UNITS NO -valonly -geoloc FILE LON LAT`
//! at the five points in `POINTS`, one value per band (band n is message n).
//! The CCSDS and JPEG files gave identical GDAL values at every point.

use grib::grib2::unpack::supported_packings;
use grib::{Grib2Meta, GridDef, RawMessage, decode_grib2_meta, scan, unpack};
use proptest::prelude::*;

const CCSDS: &[u8] = include_bytes!("../testdata/bosun_ecmwf0p25_ccsds_small.grb2");
const JPEG: &[u8] = include_bytes!("../testdata/bosun_ecmwf0p25_jpeg_small.grb2");

/// (longitude, latitude) of the five reference points.
const POINTS: [(f64, f64); 5] = [
    (-6.0, 44.0),
    (-5.5, 44.5),
    (-5.0, 45.0),
    (-4.5, 45.5),
    (-4.25, 45.75),
];

/// GDAL values, `REF[message][point]`, in the file's own units (K, Pa, m/s ...).
const REF: [[f64; 5]; 36] = [
    [
        285.990539550781,
        285.740539550781,
        284.490539550781,
        284.490539550781,
        283.990539550781,
    ],
    [
        101525.890625,
        101365.890625,
        101173.890625,
        101029.890625,
        100965.890625,
    ],
    [101525.0, 101353.0, 101177.0, 101033.0, 100961.0],
    [48.0, 0.0, 80.0, 96.0, 64.0],
    [0.0, 0.0, 0.0, 0.0, 0.0],
    [
        11.814453125,
        12.001953125,
        11.189453125,
        10.314453125,
        9.783203125,
    ],
    [
        -8.09159851074219,
        -10.1853485107422,
        -10.3728485107422,
        -11.2478485107422,
        -10.9040985107422,
    ],
    [
        101645.0234375,
        101485.0234375,
        101293.0234375,
        101181.0234375,
        101101.0234375,
    ],
    [
        101635.0625,
        101479.0625,
        101307.0625,
        101171.0625,
        101087.0625,
    ],
    [
        19.8502082824707,
        20.2252082824707,
        20.2877082824707,
        19.9127082824707,
        19.3502082824707,
    ],
    [
        0.001007080078125,
        0.001312255859375,
        0.0010986328125,
        0.001068115234375,
        0.00103759765625,
    ],
    [
        286.328430175781,
        285.828430175781,
        285.328430175781,
        284.578430175781,
        284.578430175781,
    ],
    [
        285.1337890625,
        284.8837890625,
        284.3837890625,
        283.8837890625,
        283.6337890625,
    ],
    [
        11.3614349365234,
        9.76768493652344,
        8.98643493652344,
        8.70518493652344,
        8.89268493652344,
    ],
    [32.0, 40.0, 48.0, 16.0, 120.0],
    [
        -8.73579406738281,
        -10.2045440673828,
        -11.1732940673828,
        -11.2357940673828,
        -11.1107940673828,
    ],
    [
        285.338531494141,
        285.088531494141,
        285.088531494141,
        284.088531494141,
        284.338531494141,
    ],
    [
        101811.4296875,
        101667.4296875,
        101491.4296875,
        101363.4296875,
        101299.4296875,
    ],
    [
        101809.6875,
        101661.6875,
        101509.6875,
        101361.6875,
        101297.6875,
    ],
    [
        17.8042449951172,
        18.1167449951172,
        18.8667449951172,
        18.9292449951172,
        18.9292449951172,
    ],
    [
        0.0018310546875,
        0.00189208984375,
        0.00189208984375,
        0.00164794921875,
        0.00128173828125,
    ],
    [
        285.675659179688,
        285.675659179688,
        285.425659179688,
        285.675659179688,
        285.425659179688,
    ],
    [
        285.08984375,
        285.08984375,
        284.58984375,
        284.08984375,
        284.33984375,
    ],
    [
        9.19357299804688,
        8.16232299804688,
        7.34982299804688,
        7.19357299804688,
        6.97482299804688,
    ],
    [24.0, 32.0, 16.0, 32.0, 24.0],
    [
        -9.22984313964844,
        -9.79234313964844,
        -10.8548431396484,
        -11.9485931396484,
        -11.9798431396484,
    ],
    [
        285.669982910156,
        285.669982910156,
        285.419982910156,
        285.669982910156,
        285.419982910156,
    ],
    [
        4.62940502166748,
        4.83253002166748,
        4.81690502166748,
        4.69190502166748,
        4.59815502166748,
    ],
    [
        305.500579833984,
        303.500579833984,
        298.000579833984,
        295.500579833984,
        294.500579833984,
    ],
    [
        9.00362205505371,
        8.90987205505371,
        8.97237205505371,
        8.97237205505371,
        8.94112205505371,
    ],
    [
        4.73877954483032,
        4.75440454483032,
        4.87940454483032,
        4.78565454483032,
        4.70752954483032,
    ],
    [
        308.0009765625,
        306.0009765625,
        303.0009765625,
        300.5009765625,
        299.0009765625,
    ],
    [
        9.14474868774414,
        9.11349868774414,
        9.20724868774414,
        9.23849868774414,
        9.20724868774414,
    ],
    [
        4.6919002532959,
        4.7544002532959,
        4.9106502532959,
        4.9106502532959,
        4.8481502532959,
    ],
    [
        310.000183105469,
        308.500183105469,
        307.000183105469,
        305.000183105469,
        304.000183105469,
    ],
    [
        9.40804290771484,
        9.43929290771484,
        9.50179290771484,
        9.50179290771484,
        9.43929290771484,
    ],
];

fn messages(bytes: &[u8]) -> Vec<(RawMessage<'_>, Grib2Meta)> {
    scan(bytes)
        .into_iter()
        .map(|m| {
            let m = m.expect("message scans");
            let meta = decode_grib2_meta(&m).expect("meta decodes");
            (m, meta)
        })
        .collect()
}

/// Index of a geographic point in the file's scan order (south to north, west
/// to east, longitudes 0..360).
fn index_of(meta: &Grib2Meta, lon: f64, lat: f64) -> usize {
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
    assert_eq!(scan, 0x40, "south to north, west to east");
    let i = ((lon - lon1).rem_euclid(360.0) / di).round() as usize;
    let j = ((lat - lat1) / dj).round() as usize;
    j * ni as usize + i
}

/// The quantum of the packing: 2^E / 10^D (octets 16-19 of section 5).
fn step(m: &RawMessage<'_>, meta: &Grib2Meta) -> f64 {
    let s = &m.bytes[meta.drs.section.clone()];
    let sm = |i: usize| {
        let v = u16::from_be_bytes([s[i], s[i + 1]]);
        let mag = i32::from(v & 0x7fff);
        if v & 0x8000 != 0 { -mag } else { mag }
    };
    2f64.powi(sm(15)) / 10f64.powi(sm(17))
}

/// Physical limits of what the fixtures hold (any ocean point, any season).
fn range(d: u8, c: u8, n: u8, level_kind: u8) -> Option<(f32, f32)> {
    Some(match (d, c, n, level_kind) {
        (0, 0, 0, _) => (230.0, 330.0),          // 2 m temperature, K
        (0, 3, 0, 101) => (90_000.0, 108_000.0), // MSL pressure, Pa
        (0, 3, 0, _) => (50_000.0, 110_000.0),   // surface pressure, Pa
        (0, 2, 2 | 3, _) => (-60.0, 60.0),       // 10 m wind, m/s
        (0, 2, 22, _) => (0.0, 80.0),            // gust, m/s
        (0, 7, 6, _) => (0.0, 10_000.0),         // CAPE, J/kg
        (10, 0, 3, _) => (0.0, 25.0),            // wave height, m
        _ => return None,
    })
}

fn check_file(bytes: &[u8]) {
    let msgs = messages(bytes);
    assert_eq!(msgs.len(), 36);
    for (k, (m, meta)) in msgs.iter().enumerate() {
        let v = unpack(m, meta).unwrap_or_else(|e| panic!("message {k}: {e:?}"));
        assert_eq!(v.len(), 64, "message {k}");
        let p = &meta.product;
        let limits = range(p.discipline, p.category, p.number, p.level.kind);
        for (i, x) in v.iter().enumerate() {
            assert!(x.is_finite(), "message {k} point {i} is {x}");
            if let Some((lo, hi)) = limits {
                assert!((lo..=hi).contains(x), "message {k} point {i} is {x}");
            }
        }
        for (pi, &(lon, lat)) in POINTS.iter().enumerate() {
            let got = f64::from(v[index_of(meta, lon, lat)]);
            let want = REF[k][pi];
            // f32 holds 7 digits; GDAL prints 15 of a double.
            let tol = want.abs() * 2e-7 + step(m, meta) * 1e-3 + 1e-9;
            assert!(
                (got - want).abs() <= tol,
                "message {k} point {pi}: got {got}, GDAL says {want}"
            );
        }
    }
}

#[test]
fn bosun_ecmwf_ccsds_matches_reference() {
    for (m, meta) in messages(CCSDS) {
        assert_eq!(meta.drs.template, 42);
        let _ = m;
    }
    check_file(CCSDS);
}

#[test]
fn bosun_ecmwf_jpeg_matches_reference() {
    for (m, meta) in messages(JPEG) {
        assert_eq!(meta.drs.template, 40);
        let _ = m;
    }
    check_file(JPEG);
}

#[test]
fn ccsds_and_jpeg_files_agree_at_every_point() {
    let (a, b) = (messages(CCSDS), messages(JPEG));
    assert_eq!(a.len(), b.len());
    for (k, ((ma, mea), (mb, meb))) in a.iter().zip(&b).enumerate() {
        assert_eq!(mea.product, meb.product, "message {k}");
        let (va, vb) = (unpack(ma, mea).unwrap(), unpack(mb, meb).unwrap());
        assert_eq!(va.len(), vb.len());
        // Both files hold the same integers, so the values differ by at most
        // one quantum of the packing (rounding of R, E and D may differ).
        let tol = step(ma, mea).max(step(mb, meb));
        for (i, (x, y)) in va.iter().zip(&vb).enumerate() {
            let d = (f64::from(*x) - f64::from(*y)).abs();
            assert!(
                d <= tol + f64::from(x.abs()) * 1e-6,
                "message {k} point {i}: {x} vs {y}"
            );
        }
    }
}

#[test]
fn supported_packings_lists_what_unpack_reads() {
    let s = supported_packings();
    for t in [0, 2, 3, 4, 40, 42] {
        assert!(s.contains(&t), "5.{t} missing");
    }
    assert!(!s.contains(&41), "PNG must not be listed");
}

/// A copy of the first CCSDS message with a different template number.
fn with_template(bytes: &[u8], template: u16) -> Vec<u8> {
    let (m, meta) = messages(bytes).remove(0);
    let mut copy = m.bytes.to_vec();
    let at = meta.drs.section.start + 9;
    copy[at..at + 2].copy_from_slice(&template.to_be_bytes());
    copy
}

#[test]
fn png_packing_is_named_not_supported() {
    let bytes = with_template(CCSDS, 41);
    let (m, meta) = messages(&bytes).remove(0);
    assert_eq!(meta.drs.template, 41);
    let e = unpack(&m, &meta).unwrap_err();
    let text = format!("{e:?}");
    assert!(text.contains("PNG"), "{text}");
    assert!(text.contains("5.41"), "{text}");
    assert!(text.contains("not supported"), "{text}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// Damaged compressed data (section 7) or template fields (section 5)
    /// give an error or some numbers, never a panic.
    #[test]
    fn damaged_codec_data_never_panics(
        jpeg in any::<bool>(),
        msg in 0usize..36,
        hits in proptest::collection::vec((any::<u16>(), any::<u8>()), 1..12),
        in_drs in any::<bool>(),
        cut in proptest::option::of(any::<u16>()),
    ) {
        let src = if jpeg { JPEG } else { CCSDS };
        let (m, meta) = messages(src).swap_remove(msg);
        let mut copy = m.bytes.to_vec();
        let r = if in_drs { meta.drs.section.clone() } else { meta.data.clone() };
        for (pos, val) in hits {
            let at = r.start + usize::from(pos) % r.len().max(1);
            if at < copy.len() {
                copy[at] = val;
            }
        }
        // Optionally zero the tail of the data, as a cut-off download would.
        if let Some(c) = cut {
            let from = meta.data.start + usize::from(c) % meta.data.len().max(1);
            for b in &mut copy[from..meta.data.end] {
                *b = 0;
            }
        }
        for rm in scan(&copy).into_iter().flatten() {
            if let Ok(meta) = decode_grib2_meta(&rm) {
                let _ = unpack(&rm, &meta);
            }
        }
    }
}
