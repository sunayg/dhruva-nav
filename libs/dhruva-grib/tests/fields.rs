// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for `read_file`: from messages to fields.
//!
//! Real files: the NOMADS and bosun fixtures and the Irish Sea GRIB1 file.
//! Where no fixture fits (a grid across 180°, CAPE, damaged messages, rain
//! that goes down) the messages come from the encoder in `common/`.

mod common;

use common::{HOUR_MS, Msg, REF_MS, file};
use grib::{Field, FieldQuantity, FileResult, decode_meta, open, read_file, scan, unpack_message};
use proptest::prelude::*;

const NOMADS: &[u8] = include_bytes!("../testdata/nomads_gfs_f024_10x10.grb2");
const NOMADS_WAVE: &[u8] = include_bytes!("../testdata/nomads_gfswave_f024_htsgw_biscay.grb2");
const IRISH: &[u8] = include_bytes!("../testdata/irish-sea-uniform-wind.grb");
const CCSDS: &[u8] = include_bytes!("../testdata/bosun_ecmwf0p25_ccsds_small.grb2");
const JPEG: &[u8] = include_bytes!("../testdata/bosun_ecmwf0p25_jpeg_small.grb2");

/// Values of message `i` of a file, straight from the unpackers.
fn raw_values(bytes: &[u8], i: usize) -> Vec<f32> {
    let data = open(bytes).unwrap();
    let ms = scan(&data);
    let m = ms[i].as_ref().unwrap();
    let meta = decode_meta(m).unwrap();
    unpack_message(m, &meta).unwrap()
}

fn find(r: &FileResult, q: FieldQuantity) -> Vec<&Field> {
    r.fields.iter().filter(|f| f.quantity == q).collect()
}

fn one(r: &FileResult, q: FieldQuantity) -> &Field {
    let v = find(r, q);
    assert_eq!(v.len(), 1, "{q:?} in {:?}", r.fields);
    v[0]
}

fn close(a: f32, b: f32) -> bool {
    (a.is_nan() && b.is_nan()) || (a - b).abs() <= 1e-6 * (1.0 + a.abs().max(b.abs()))
}

/// Check what every `Field` promises, whatever the file.
fn check_invariants(r: &FileResult) {
    for f in &r.fields {
        assert_eq!(f.valid_ms.len(), f.grids.len());
        assert!(f.valid_ms.windows(2).all(|w| w[0] < w[1]), "steps sorted");
        let per = (f.columns * f.rows) as usize * if f.vector { 2 } else { 1 };
        assert!(f.grids.iter().all(|g| g.len() == per));
        assert!(f.lat_south <= f.lat_north);
        assert!(f.lon_west >= -180.0 && f.lon_east <= 180.0 && f.lon_west <= f.lon_east);
        if f.vector {
            assert!(matches!(
                f.quantity,
                FieldQuantity::Wind | FieldQuantity::Current
            ));
        }
    }
}

// ---- real files ------------------------------------------------------------

/// The NOMADS 10x10 sample holds PRMSL, 10 m wind, and rain twice (6 h and
/// 24 h accumulations). It has no gust, so the gust is checked on the bosun
/// file and on the synthetic ones below.
#[test]
fn nomads_sample_gives_wind_pressure_gust_rain() {
    let r = read_file(NOMADS);
    check_invariants(&r);
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    assert!(r.not_shown.is_empty(), "{:?}", r.not_shown);
    assert_eq!(r.model.as_deref(), Some("NCEP GFS"));
    assert_eq!(r.run_ms, REF_MS);
    assert_eq!(r.fields.len(), 3, "{:?}", r.fields);
    assert!(find(&r, FieldQuantity::Gust).is_empty());

    let valid = REF_MS + 24 * HOUR_MS;
    let w = one(&r, FieldQuantity::Wind);
    assert!(w.vector);
    assert_eq!(w.height_m, Some(10.0));
    assert_eq!((w.columns, w.rows), (41, 41));
    assert_eq!((w.lat_south, w.lat_north), (40.0, 50.0));
    // Longitudes 350..360 in the file.
    assert_eq!((w.lon_west, w.lon_east), (-10.0, 0.0));
    assert_eq!(w.valid_ms, vec![valid]);

    let p = one(&r, FieldQuantity::PressureMsl);
    assert!(!p.vector);
    assert_eq!(p.valid_ms, vec![valid]);
    assert!(
        p.grids[0]
            .iter()
            .all(|&v| (90_000.0..110_000.0).contains(&v))
    );

    // Rain: the file has 18-24 h and 0-24 h accumulations for the same time.
    // One Field, one step, and the rate is the shorter one: 6 h.
    let rain = one(&r, FieldQuantity::Rain);
    assert_eq!(rain.valid_ms, vec![valid]);
    let acc6 = raw_values(NOMADS, 3);
    let acc24 = raw_values(NOMADS, 4);
    assert!(
        acc6.iter().zip(&acc24).any(|(a, b)| a != b),
        "fixture check"
    );
    for (rate, acc) in rain.grids[0].iter().zip(&acc6) {
        assert!(close(*rate, acc / (6.0 * 3600.0)), "{rate} vs {acc}");
    }
}

#[test]
fn wind_is_one_vector_field_from_u_and_v() {
    let r = read_file(NOMADS);
    let w = one(&r, FieldQuantity::Wind);
    let (u, v) = (raw_values(NOMADS, 1), raw_values(NOMADS, 2));
    assert_eq!(w.grids.len(), 1);
    assert_eq!(w.grids[0].len(), u.len() + v.len());
    assert_eq!(&w.grids[0][..u.len()], &u[..]);
    assert_eq!(&w.grids[0][u.len()..], &v[..]);
    // The wave file is a scalar field with the level it has.
    let wave = read_file(NOMADS_WAVE);
    check_invariants(&wave);
    let h = one(&wave, FieldQuantity::WaveHeight);
    assert!(!h.vector);
    assert_eq!((h.columns, h.rows), (41, 41));
    assert_eq!(wave.model.as_deref(), Some("NCEP GFS-Wave"));
}

#[test]
fn irish_sea_9_steps_wind_6_ms_east() {
    let r = read_file(IRISH);
    check_invariants(&r);
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    assert_eq!(r.fields.len(), 1);
    let w = &r.fields[0];
    assert_eq!(w.quantity, FieldQuantity::Wind);
    assert!(w.vector);
    assert_eq!((w.columns, w.rows), (41, 31));
    // The file runs north to south (57 to 51); the field runs south to north.
    assert_eq!((w.lat_south, w.lat_north), (51.0, 57.0));
    assert_eq!((w.lon_west, w.lon_east), (-9.0, -1.0));
    assert_eq!(w.valid_ms.len(), 9);
    for (k, t) in w.valid_ms.iter().enumerate() {
        assert_eq!(*t, r.run_ms + 3 * k as i64 * HOUR_MS);
    }
    let n = (41 * 31) as usize;
    for g in &w.grids {
        assert!(g[..n].iter().all(|&u| (u - 6.0).abs() < 1e-3), "u is 6 m/s");
        assert!(g[n..].iter().all(|&v| v.abs() < 1e-3), "v is 0");
    }
}

#[test]
fn bosun_ecmwf_gives_fields() {
    let r = read_file(CCSDS);
    check_invariants(&r);
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    assert_eq!(r.model.as_deref(), Some("ECMWF"));
    // The bosun files are a run of 2026-12-22 00:00 UTC.
    let run = REF_MS + 24 * HOUR_MS;
    assert_eq!(r.run_ms, run);
    let steps = |f: &Field| {
        f.valid_ms
            .iter()
            .map(|t| (t - run) / HOUR_MS)
            .collect::<Vec<_>>()
    };

    let w = one(&r, FieldQuantity::Wind);
    assert!(w.vector);
    assert_eq!(steps(w), vec![0, 3, 6]);
    assert_eq!((w.columns, w.rows), (8, 8));
    // 354..355.75 east in the file.
    assert_eq!((w.lon_west, w.lon_east), (-6.0, -4.25));
    assert_eq!((w.lat_south, w.lat_north), (44.0, 45.75));
    assert!(w.grids[0][..64].iter().all(|u| (9.0..13.0).contains(u)));

    let gust = one(&r, FieldQuantity::Gust);
    assert_eq!(steps(gust), vec![3, 6]);
    assert!(
        gust.grids[0].iter().all(|g| (19.0..21.0).contains(g)),
        "m/s"
    );

    // Mean sea level only: the pressure on the surface is "not shown".
    let p = one(&r, FieldQuantity::PressureMsl);
    assert_eq!(steps(p), vec![0, 3, 6]);
    assert!(
        p.grids[0]
            .iter()
            .all(|&v| (100_000.0..102_000.0).contains(&v))
    );

    assert_eq!(steps(one(&r, FieldQuantity::WaveHeight)), vec![0, 3, 6]);
    let dir = one(&r, FieldQuantity::WaveDirFrom);
    assert_eq!(steps(dir), vec![0, 3, 6]);
    assert!(dir.grids[0].iter().all(|d| (290.0..310.0).contains(d)));
    let per = one(&r, FieldQuantity::WavePeriod);
    assert!(per.grids[0].iter().all(|t| (8.0..10.0).contains(t)));

    // ECMWF's total precipitation is metres from the start of the run.
    // 0 h is the empty baseline; 3 h and 6 h give rates in kg m-2 s-1.
    let rain = one(&r, FieldQuantity::Rain);
    assert_eq!(steps(rain), vec![3, 6]);
    let (a3, a6) = (raw_values(CCSDS, 10), raw_values(CCSDS, 20));
    for i in 0..64 {
        assert!(close(rain.grids[0][i], a3[i] * 1000.0 / 10_800.0), "3 h");
        let want = ((a6[i] - a3[i]) * 1000.0 / 10_800.0).max(0.0);
        assert!(close(rain.grids[1][i], want), "6 h");
    }

    // Everything else is named, not read.
    assert!(
        r.not_shown.iter().any(|s| s.contains("Temperature")),
        "{:?}",
        r.not_shown
    );
    assert!(r.not_shown.iter().any(|s| s.contains("CAPE")));
    assert!(r.not_shown.iter().any(|s| s.starts_with("Pressure")));

    // The JPEG 2000 copy gives the same fields.
    let j = read_file(JPEG);
    assert!(j.skipped.is_empty(), "{:?}", j.skipped);
    assert_eq!(j.fields.len(), r.fields.len());
    for (a, b) in r.fields.iter().zip(&j.fields) {
        assert_eq!(
            (a.quantity, a.vector, &a.valid_ms),
            (b.quantity, b.vector, &b.valid_ms)
        );
        for (ga, gb) in a.grids.iter().zip(&b.grids) {
            assert!(
                ga.iter()
                    .zip(gb)
                    .all(|(x, y)| (x - y).abs() <= 1e-3 * (1.0 + x.abs()))
            );
        }
    }
}

#[test]
fn compressed_file_is_opened_first() {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(IRISH).unwrap();
    let gz = e.finish().unwrap();
    assert_eq!(read_file(&gz), read_file(IRISH));
    // A damaged compressed file is named, not a panic.
    let r = read_file(&gz[..gz.len() / 2]);
    assert!(r.fields.is_empty());
    assert_eq!(r.skipped.len(), 1);
}

// ---- synthetic messages ------------------------------------------------------

#[test]
fn rain_rate_from_accumulation_never_negative() {
    // kg m-2 since the start of the run, two points. The first point's total
    // goes down from 3 h to 6 h (a restarted counter, or rounding).
    let at = |h, a: f32, b: f32| {
        Msg::new(0, 1, 8, h, vec![a, b, a, b, a, b])
            .at_level(1, 0)
            .interval(0, h)
    };
    let bytes = file(&[
        at(0, 0.0, 0.0),
        at(3, 3.0, 6.0),
        at(6, 1.0, 9.0),
        at(9, 4.0, 12.0),
    ]);
    let r = read_file(&bytes);
    check_invariants(&r);
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    let rain = one(&r, FieldQuantity::Rain);
    let steps: Vec<i64> = rain
        .valid_ms
        .iter()
        .map(|t| (t - REF_MS) / HOUR_MS)
        .collect();
    assert_eq!(steps, vec![3, 6, 9]);
    let d = 10_800.0f32;
    let want = [(3.0 / d, 6.0 / d), (0.0, 3.0 / d), (3.0 / d, 3.0 / d)];
    for (g, (a, b)) in rain.grids.iter().zip(want) {
        assert!(g.iter().all(|v| *v >= 0.0));
        assert!(close(g[0], a) && close(g[1], b), "{g:?} vs {a} {b}");
    }
}

#[test]
fn rain_per_interval_style_and_both_styles_count_once() {
    // NOAA style: 6 h windows (0-6, 6-12) and also 0-12 from the start.
    let w = |from, to, x: f32| {
        Msg::new(0, 1, 8, from, vec![x; 6])
            .at_level(1, 0)
            .interval(from, to)
    };
    let bytes = file(&[w(0, 6, 6.0), w(6, 12, 12.0), w(0, 12, 18.0)]);
    let r = read_file(&bytes);
    let rain = one(&r, FieldQuantity::Rain);
    let steps: Vec<i64> = rain
        .valid_ms
        .iter()
        .map(|t| (t - REF_MS) / HOUR_MS)
        .collect();
    assert_eq!(steps, vec![6, 12]);
    let d = 6.0 * 3600.0;
    assert!(close(rain.grids[0][0], 6.0 / d));
    assert!(
        close(rain.grids[1][0], 12.0 / d),
        "6-12 h window, not 18/12 h"
    );
    // Only the per-interval style, from a later run hour.
    let r = read_file(&file(&[w(18, 24, 12.0)]));
    let rain = one(&r, FieldQuantity::Rain);
    assert!(close(rain.grids[0][0], 12.0 / d));
}

#[test]
fn rows_and_columns_come_out_south_to_north_west_to_east() {
    // Three rows north to south (52, 51, 50), two columns.
    let north_first = Msg::new(0, 3, 1, 0, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
        .at_level(101, 0)
        .grid(2, 3, 52.0, -10.0, 50.0, -9.0)
        .scan(0);
    let f = &read_file(&north_first.build()).fields[0];
    assert_eq!((f.lat_south, f.lat_north), (50.0, 52.0));
    assert_eq!(f.grids[0], vec![5.0, 6.0, 3.0, 4.0, 1.0, 2.0]);
    // Rows south to north already, columns east to west (10 W is the east end).
    let east_first = Msg::new(0, 3, 1, 0, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
        .at_level(101, 0)
        .grid(2, 3, 50.0, -9.0, 52.0, -10.0)
        .scan(0x80 | 0x40);
    let f = &read_file(&east_first.build()).fields[0];
    assert_eq!((f.lon_west, f.lon_east), (-10.0, -9.0));
    assert_eq!(f.grids[0], vec![2.0, 1.0, 4.0, 3.0, 6.0, 5.0]);
}

#[test]
fn scan_orders_that_are_not_read_are_named() {
    let m = Msg::new(0, 3, 1, 0, vec![1.0; 6])
        .at_level(101, 0)
        .scan(0x40 | 0x20);
    let r = read_file(&m.build());
    assert!(r.fields.is_empty());
    assert_eq!(r.skipped.len(), 1);
    assert!(
        r.skipped[0].reason.contains("column"),
        "{}",
        r.skipped[0].reason
    );
    let m = Msg::new(0, 3, 1, 0, vec![1.0; 6])
        .at_level(101, 0)
        .scan(0x40 | 0x10);
    assert!(
        read_file(&m.build()).skipped[0]
            .reason
            .contains("alternate")
    );
}

#[test]
fn lon_0_360_file_comes_out_minus180_180() {
    // A regional grid at 350..358 east, 2 degrees apart, as NOAA writes it.
    let m = |h, x: f32| {
        Msg::new(
            0,
            3,
            1,
            h,
            vec![
                x,
                x + 1.0,
                x + 2.0,
                x + 3.0,
                x + 4.0,
                x + 5.0,
                x + 6.0,
                x + 7.0,
            ],
        )
        .at_level(101, 0)
        .grid(4, 2, 49.0, 350.0, 50.0, 356.0)
    };
    let r = read_file(&file(&[m(0, 1.0)]));
    check_invariants(&r);
    let f = one(&r, FieldQuantity::PressureMsl);
    assert_eq!((f.lon_west, f.lon_east), (-10.0, -4.0));
    assert_eq!(f.columns, 4);
    assert_eq!(f.grids[0][0], 1.0, "data not moved, only the longitudes");

    // A whole-world grid (0..315 by 45) is rolled to start at -180: one Field.
    let world = Msg::new(0, 3, 1, 0, (0..16).map(|i| i as f32).collect())
        .at_level(101, 0)
        .grid(8, 2, -10.0, 0.0, 10.0, 315.0);
    let f = &read_file(&world.build()).fields[0];
    assert_eq!(f.columns, 8);
    assert_eq!((f.lon_west, f.lon_east), (-180.0, 135.0));
    // Column 4 of the file is 180 degrees, so it comes first.
    assert_eq!(&f.grids[0][..8], &[4.0, 5.0, 6.0, 7.0, 0.0, 1.0, 2.0, 3.0]);
    assert_eq!(
        &f.grids[0][8..],
        &[12.0, 13.0, 14.0, 15.0, 8.0, 9.0, 10.0, 11.0]
    );
}

#[test]
fn grid_crossing_180_splits_in_two() {
    // 170..190 east in 5 degree steps: five columns, 180 is the third.
    let g = |m: Msg| m.grid(5, 2, 10.0, 170.0, 11.0, 190.0);
    let vals: Vec<f32> = (0..10).map(|i| i as f32).collect();
    let bytes = file(&[
        g(Msg::u(0, vals.clone())),
        g(Msg::v(0, vals.iter().map(|v| v + 100.0).collect())),
        g(Msg::u(3, vals.clone())),
        g(Msg::v(3, vals.iter().map(|v| v + 100.0).collect())),
    ]);
    let r = read_file(&bytes);
    check_invariants(&r);
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    let winds = find(&r, FieldQuantity::Wind);
    assert_eq!(winds.len(), 2, "{winds:?}");
    let (east, west) = (winds[0], winds[1]);
    assert_eq!(
        (east.lon_west, east.lon_east, east.columns),
        (170.0, 175.0, 2)
    );
    assert_eq!(
        (west.lon_west, west.lon_east, west.columns),
        (-180.0, -170.0, 3)
    );
    // No gap and no overlap across the meridian: 175 + 5 = 180 = -180.
    assert_eq!(east.lon_east + 5.0, west.lon_west + 360.0);
    for f in &winds {
        assert_eq!(f.valid_ms.len(), 2);
        assert_eq!((f.lat_south, f.lat_north, f.rows), (10.0, 11.0, 2));
    }
    // East part: file columns 0, 1; west part: 2, 3, 4. U then V.
    assert_eq!(
        east.grids[0],
        vec![0.0, 1.0, 5.0, 6.0, 100.0, 101.0, 105.0, 106.0]
    );
    assert_eq!(
        west.grids[0],
        vec![
            2.0, 3.0, 4.0, 7.0, 8.0, 9.0, 102.0, 103.0, 104.0, 107.0, 108.0, 109.0
        ]
    );
}

#[test]
fn cape_listed_as_not_shown() {
    let bytes = file(&[
        Msg::new(0, 7, 6, 0, vec![1.0; 6]).at_level(1, 0), // CAPE
        Msg::u(0, vec![5.0; 6]).at_level(100, 50_000),     // 500 hPa (Pa in the file)
        Msg::u(0, vec![5.0; 6]),
        Msg::v(0, vec![0.0; 6]),
    ]);
    let r = read_file(&bytes);
    check_invariants(&r);
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    assert_eq!(r.fields.len(), 1);
    assert_eq!(r.fields[0].quantity, FieldQuantity::Wind);
    assert_eq!(r.fields[0].height_m, Some(10.0));
    assert!(
        r.not_shown.iter().any(|s| s.contains("CAPE")),
        "{:?}",
        r.not_shown
    );
    // Wind at a pressure level is not the 10 m wind.
    assert!(
        r.not_shown
            .iter()
            .any(|s| s.to_lowercase().contains("wind") && s.contains("hPa")),
        "{:?}",
        r.not_shown
    );
    // Each name once.
    let mut sorted = r.not_shown.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), r.not_shown.len());
}

#[test]
fn mixed_good_and_bad_messages_load_the_good() {
    let good = |h| {
        [
            Msg::u(h, vec![3.0; 6]).build(),
            Msg::v(h, vec![4.0; 6]).build(),
        ]
        .concat()
    };
    let mut png = Msg::new(0, 3, 1, 6, vec![1.0; 6]).at_level(101, 0);
    png.packing = 41;
    let mut polar = Msg::new(0, 3, 1, 6, vec![1.0; 6]).at_level(101, 0);
    polar.grid_template = 20;
    let mut bytes = Vec::new();
    bytes.extend(good(0)); // 0, 1
    bytes.extend(png.build()); // 2: PNG packing
    bytes.extend(b"GRIB\0\0\0\x02\0\0\0\0\xff\xff\xff\xffxx"); // 3: cut short
    bytes.extend(good(3)); // 4, 5
    bytes.extend(polar.build()); // 6: a grid this reader does not know
    bytes.extend(Msg::new(0, 3, 1, 0, vec![1.0; 6]).at_level(101, 0).build()); // 7: fine

    let r = read_file(&bytes);
    check_invariants(&r);
    let w = one(&r, FieldQuantity::Wind);
    assert_eq!(w.valid_ms, vec![REF_MS, REF_MS + 3 * HOUR_MS]);
    assert_eq!(w.grids[1], [vec![3.0; 6], vec![4.0; 6]].concat());
    assert_eq!(one(&r, FieldQuantity::PressureMsl).valid_ms, vec![REF_MS]);

    let named: Vec<(usize, &str)> = r
        .skipped
        .iter()
        .map(|e| (e.index, e.reason.as_str()))
        .collect();
    assert_eq!(named.len(), 3, "{named:?}");
    assert!(
        named.iter().any(|(i, t)| *i == 2 && t.contains("PNG")),
        "{named:?}"
    );
    assert!(
        named
            .iter()
            .any(|(i, t)| *i == 3 && t.contains("cut short")),
        "{named:?}"
    );
    assert!(
        named.iter().any(|(i, t)| *i == 6 && t.contains("20")),
        "{named:?}"
    );
}

#[test]
fn lonely_u_or_v_is_named_and_the_rest_loads() {
    let bytes = file(&[
        Msg::u(0, vec![1.0; 6]),
        Msg::v(0, vec![2.0; 6]),
        Msg::u(3, vec![1.0; 6]), // no V at 3 h
    ]);
    let r = read_file(&bytes);
    let w = one(&r, FieldQuantity::Wind);
    assert_eq!(w.valid_ms, vec![REF_MS]);
    assert_eq!(r.skipped.len(), 1);
    assert_eq!(r.skipped[0].index, 2);
    assert!(r.skipped[0].reason.contains('V'), "{}", r.skipped[0].reason);
}

#[test]
fn steps_sorted_and_duplicates_keep_the_first() {
    let p = |h, x: f32| Msg::new(0, 3, 1, h, vec![x; 6]).at_level(101, 0);
    let r = read_file(&file(&[p(6, 6.0), p(0, 0.0), p(3, 3.0), p(3, 99.0)]));
    let f = one(&r, FieldQuantity::PressureMsl);
    let steps: Vec<i64> = f.valid_ms.iter().map(|t| (t - REF_MS) / HOUR_MS).collect();
    assert_eq!(steps, vec![0, 3, 6]);
    assert_eq!(
        f.grids.iter().map(|g| g[0]).collect::<Vec<_>>(),
        vec![0.0, 3.0, 6.0]
    );
}

#[test]
fn separate_grids_and_levels_give_separate_fields() {
    let a = Msg::new(0, 3, 1, 0, vec![1.0; 6]).at_level(101, 0);
    let b = Msg::new(0, 3, 1, 3, vec![2.0; 6]).at_level(101, 0);
    let c = b.clone().grid(3, 2, 59.0, -10.0, 60.0, -8.0); // elsewhere
    let r = read_file(&file(&[a, b, c]));
    let p = find(&r, FieldQuantity::PressureMsl);
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].valid_ms.len(), 2);
    assert_eq!(p[1].valid_ms.len(), 1);
}

#[test]
fn nothing_in_the_file_is_not_a_panic() {
    for bytes in [&b""[..], b"GRIB", b"hello world", &[0u8; 100]] {
        let r = read_file(bytes);
        assert!(r.fields.is_empty());
        assert_eq!(r.run_ms, 0);
        assert_eq!(r.model, None);
    }
}

// ---- damaged files: the fuzz target's stable stand-in -----------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn damaged_fixtures_never_panic(
        which in 0usize..6,
        edits in proptest::collection::vec((any::<proptest::sample::Index>(), any::<u8>()), 0..12),
        cut in proptest::option::of(any::<proptest::sample::Index>()),
    ) {
        let synthetic = file(&[Msg::u(0, vec![1.0; 6]), Msg::v(0, vec![2.0; 6])]);
        let files: [&[u8]; 6] = [NOMADS, NOMADS_WAVE, IRISH, CCSDS, JPEG, &synthetic];
        let mut b = files[which].to_vec();
        for (at, v) in edits {
            let i = at.index(b.len());
            b[i] = v;
        }
        if let Some(c) = cut {
            b.truncate(c.index(b.len() + 1));
        }
        check_invariants(&read_file(&b));
    }

    #[test]
    fn random_bytes_never_panic(b in proptest::collection::vec(any::<u8>(), 0..400)) {
        check_invariants(&read_file(&b));
        let mut with_magic = b"GRIB".to_vec();
        with_magic.extend(&b);
        check_invariants(&read_file(&with_magic));
    }
}

// ---- review fixes ---------------------------------------------------------------

#[test]
fn a_grid_ending_exactly_at_180_keeps_plus_180() {
    // 170..180 east, 11 columns, one degree apart.
    let g = |m: Msg| m.grid(11, 2, 10.0, 170.0, 11.0, 180.0);
    let vals: Vec<f32> = (0..22).map(|i| i as f32).collect();
    let r = read_file(&file(&[g(Msg::u(0, vals.clone())), g(Msg::v(0, vals))]));
    check_invariants(&r);
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    let w = one(&r, FieldQuantity::Wind);
    assert_eq!((w.lon_west, w.lon_east, w.columns), (170.0, 180.0, 11));
}

#[test]
fn a_grid_ending_at_180_in_reverse_scan_keeps_plus_180() {
    // Same area, columns written east to west (scan flag 0x80).
    let g = |m: Msg| m.grid(11, 2, 10.0, 180.0, 11.0, 170.0).scan(0x40 | 0x80);
    let vals: Vec<f32> = (0..22).map(|i| i as f32).collect();
    let r = read_file(&file(&[g(Msg::u(0, vals.clone())), g(Msg::v(0, vals))]));
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    let w = one(&r, FieldQuantity::Wind);
    assert_eq!((w.lon_west, w.lon_east, w.columns), (170.0, 180.0, 11));
}

#[test]
fn a_grid_from_170_to_190_still_splits_with_no_gap_or_overlap() {
    // 170..190 in one-degree steps: 21 columns; 180 is the eleventh.
    let g = |m: Msg| m.grid(21, 2, 10.0, 170.0, 11.0, 190.0);
    let vals: Vec<f32> = (0..42).map(|i| i as f32).collect();
    let r = read_file(&file(&[g(Msg::u(0, vals.clone())), g(Msg::v(0, vals))]));
    check_invariants(&r);
    let winds = find(&r, FieldQuantity::Wind);
    assert_eq!(winds.len(), 2);
    let cols: u32 = winds.iter().map(|f| f.columns).sum();
    assert_eq!(cols, 21);
    let (east, west) = (winds[0], winds[1]);
    assert_eq!((east.lon_west, east.lon_east), (170.0, 179.0));
    assert_eq!((west.lon_west, west.lon_east), (-180.0, -170.0));
    assert_eq!(east.lon_east + 1.0, west.lon_west + 360.0);
}

#[test]
fn huge_constant_grids_in_a_tiny_file_are_skipped_quickly() {
    // Each message is a few hundred bytes and claims 20 million points.
    let big = |h| {
        Msg::new(0, 3, 1, h, vec![])
            .at_level(101, 0)
            .grid(20_000, 1_000, 10.0, 0.0, 11.0, 19.999)
            .constant(101_325.0)
    };
    let bytes = file(&[big(0), big(3), big(6), big(9)]);
    assert!(bytes.len() < 4000);
    let start = std::time::Instant::now();
    let r = read_file(&bytes);
    assert!(start.elapsed().as_secs() < 20);
    let kept: usize = r.fields.iter().flat_map(|f| &f.grids).map(Vec::len).sum();
    assert!(kept <= 24_000_000, "kept {kept} values");
    // 20 M fits once; the others are over the budget.
    assert_eq!(r.fields.len(), 1, "{:?}", r.skipped);
    assert_eq!(r.fields[0].grids.len(), 1);
    assert_eq!(r.skipped.len(), 3, "{:?}", r.skipped);
    assert!(
        r.skipped.iter().all(|e| e.reason.contains("too large")),
        "{:?}",
        r.skipped
    );
}

#[test]
fn a_message_with_millions_of_columns_is_refused_before_any_allocation() {
    // ni = 60 million, one row, 2.9 KB: more than the point limit.
    let m = Msg::new(0, 3, 1, 0, vec![])
        .at_level(101, 0)
        .grid(60_000_000, 1, 10.0, 0.0, 10.0, 59.999)
        .constant(1.0);
    let r = read_file(&m.build());
    assert!(r.fields.is_empty());
    assert_eq!(r.skipped.len(), 1);
    // A single row of 40 million columns is under the point limit but over
    // the budget.
    let m = Msg::new(0, 3, 1, 0, vec![])
        .at_level(101, 0)
        .grid(40_000_000, 1, 10.0, 0.0, 10.0, 39.999)
        .constant(1.0);
    let r = read_file(&m.build());
    assert!(r.fields.is_empty());
    assert_eq!(r.skipped.len(), 1);
}

/// (0,1,52) is a rate unless the message is an accumulation (4.8 or 4.11 with
/// statistical process 1).
#[test]
fn total_precipitation_0_1_52_is_a_rate_or_an_accumulation_by_its_process() {
    let tp = |h: u32, vals: Vec<f32>, stat: u8| {
        Msg::new(0, 1, 52, h, vals)
            .at_level(1, 0)
            .interval(0, h)
            .stat(stat)
    };
    let acc_values = |h: f32| vec![h * 3.6; 6];
    // Accumulation in kg m-2: 3.6 kg m-2 per hour is 0.001 kg m-2 s-1.
    let bytes = file(&[tp(1, acc_values(1.0), 1), tp(2, acc_values(2.0), 1)]);
    let r = read_file(&bytes);
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    let rain = one(&r, FieldQuantity::Rain);
    assert_eq!(rain.valid_ms.len(), 2);
    assert!(
        rain.grids[0].iter().all(|v| (v - 0.001).abs() < 1e-5),
        "{:?}",
        rain.grids
    );
    assert!(
        rain.grids[1].iter().all(|v| (v - 0.001).abs() < 1e-5),
        "{:?}",
        rain.grids
    );
    // The same code with statistical process 0 (average) is a rate already.
    let bytes = file(&[tp(1, vec![0.001; 6], 0), tp(2, vec![0.002; 6], 0)]);
    let r = read_file(&bytes);
    let rain = one(&r, FieldQuantity::Rain);
    assert!(
        rain.grids[0].iter().all(|v| (v - 0.001).abs() < 1e-5),
        "{:?}",
        rain.grids
    );
    assert!(
        rain.grids[1].iter().all(|v| (v - 0.002).abs() < 1e-5),
        "{:?}",
        rain.grids
    );
    // An instantaneous message (template 4.0) is a rate.
    let inst = Msg::new(0, 1, 52, 3, vec![0.005; 6]).at_level(1, 0);
    let r = read_file(&inst.build());
    let rain = one(&r, FieldQuantity::Rain);
    assert!(rain.grids[0].iter().all(|v| (v - 0.005).abs() < 1e-5));
}

#[test]
fn u_and_v_of_different_ensemble_members_or_runs_are_never_paired() {
    // GRIB1 has no members; use two runs: the second file is a day later.
    let u = Msg::u(0, vec![1.0; 6]);
    let v = Msg::v(0, vec![2.0; 6]);
    let mut later = Msg::v(0, vec![9.0; 6]).build();
    // Move the reference time of the second V a day on (section 1, octet 15:
    // day). Section 1 starts at byte 16; its body byte 10 (the day) is at
    // section byte 15.
    later[16 + 15] = 22;
    let mut bytes = file(&[u, v]);
    bytes.extend(later);
    let r = read_file(&bytes);
    let w = one(&r, FieldQuantity::Wind);
    // The first run is kept, with its own V.
    assert_eq!(w.grids[0][6], 2.0);
    assert!(
        r.not_shown
            .iter()
            .any(|t| t.contains("Wind") && t.contains("run")),
        "{:?}",
        r.not_shown
    );
}
