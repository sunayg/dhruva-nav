// SPDX-License-Identifier: GPL-3.0-or-later

//! Data areas: their keys, user offsets and which area an object belongs to.

#[path = "support/cm93_writer.rs"]
mod cm93_writer;

use cm93_writer::CellWriter;
use dhruva_cm93::{Dictionary, Level, ReadContext, east_north_to_merc, read_cell, shifted_ring};
use dhruva_core::{LatLon, M_PER_NM, distance_nm};
use dhruva_s57::{Geometry, S57Cell};
use std::path::Path;

const M_COVR: u8 = 1;
const DEPARE: u8 = 3;
const BOYLAT: u8 = 6;
const SOUNDG: u8 = 10;
const WGSOX: u8 = 8;
const WGSOY: u8 = 9;

/// Level E cell at lat 50, lon 100; 1/3 degree each way.
const INDEX: u32 = 4_200_300;

fn cell() -> CellWriter {
    CellWriter::new('E', INDEX as i32)
}

fn le(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn dict() -> Dictionary {
    Dictionary::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/dict")).unwrap()
}

fn read_off(w: &CellWriter, off: &dyn Fn(&str) -> (f64, f64)) -> S57Cell {
    let d = dict();
    let ctx = ReadContext {
        dict: &d,
        level: Level::E,
        cell_index: INDEX,
        subcell: 'A',
        set_id: "set",
        offsets: off,
    };
    read_cell(&w.raw(), &ctx).unwrap().cell
}

fn read0(w: &CellWriter) -> S57Cell {
    read_off(w, &|_| (0.0, 0.0))
}

fn area_payload(refs: &[u16]) -> Vec<u8> {
    let mut v = vec![refs.len() as u16];
    v.extend_from_slice(refs);
    le(&v)
}

fn square(w: &mut CellWriter, x0: u16, y0: u16, x1: u16, y1: u16) -> [u16; 2] {
    [
        w.edge(&[(x0, y0), (x0, y1), (x1, y1)]),
        w.edge(&[(x1, y1), (x1, y0), (x0, y0)]),
    ]
}

fn covr(w: &mut CellWriter, x0: u16, y0: u16, x1: u16, y1: u16) {
    let [a, b] = square(w, x0, y0, x1, y1);
    w.object(M_COVR, 4, &area_payload(&[a, b]), &[]);
}

fn point(w: &mut CellWriter, x: u16, y: u16) {
    let p = w.point2d(x, y);
    w.object(BOYLAT, 1, &le(&[p]), &[]);
}

fn pt(c: &S57Cell, class: &str) -> LatLon {
    let f = c.features.iter().find(|f| f.class == class).unwrap();
    let Geometry::Point(p) = f.geometry else {
        panic!("not a point")
    };
    p
}

fn metres(a: LatLon, b: LatLon) -> f64 {
    distance_nm(a, b) * M_PER_NM
}

/// Metres the point `b` lies east of `a` (signed), along a's parallel.
fn east_of(a: LatLon, b: LatLon) -> f64 {
    let m = metres(
        a,
        LatLon {
            lat: a.lat,
            lon: b.lon,
        },
    );
    if b.lon >= a.lon { m } else { -m }
}

/// Metres the point `b` lies north of `a` (signed), along a's meridian.
fn north_of(a: LatLon, b: LatLon) -> f64 {
    let m = metres(
        a,
        LatLon {
            lat: b.lat,
            lon: a.lon,
        },
    );
    if b.lat >= a.lat { m } else { -m }
}

#[test]
fn area_keys_count_dropped_objects() {
    let mut w = cell();
    let p = w.point2d(10, 10);
    w.object(99, 1, &le(&[p]), &[]); // class not in the dictionary: #0
    w.object(DEPARE, 0x10, &[0], &[]); // kind 0: #1
    covr(&mut w, 1000, 1000, 9000, 9000); // #2
    point(&mut w, 100, 100); // #3
    covr(&mut w, 20000, 1000, 30000, 9000); // #4
    let c = read0(&w);
    assert_eq!(c.areas.len(), 2);
    assert_eq!(c.areas[0].key, "set|E04200300A#2");
    assert_eq!(c.areas[0].label, "E 04200300A");
    assert_eq!(c.areas[1].key, "set|E04200300A#4");
    assert_eq!(c.areas[0].offset_m, (0.0, 0.0));
    assert_eq!(c.areas[0].wgs_shift_m, None);
    assert!(c.areas[0].ring_raw.len() >= 4);
    let ys: Vec<f64> = c.areas[0].ring_raw.iter().map(|p| p.lat).collect();
    let (lo, hi) = (
        ys.iter().cloned().fold(f64::MAX, f64::min),
        ys.iter().cloned().fold(f64::MIN, f64::max),
    );
    assert!((c.areas[0].mid_lat - (lo + hi) / 2.0).abs() < 1e-12);
    // The offset the context returns is kept.
    let c = read_off(&w, &|k| {
        if k.ends_with("#4") {
            (7.0, -3.0)
        } else {
            (0.0, 0.0)
        }
    });
    assert_eq!(c.areas[1].offset_m, (7.0, -3.0));
    assert_eq!(c.areas[0].offset_m, (0.0, 0.0));
}

#[test]
fn hundred_m_east_moves_features_and_coverage() {
    let mut w = cell();
    covr(&mut w, 10000, 10000, 55000, 55000);
    point(&mut w, 32000, 32000);
    let a = read0(&w);
    let b = read_off(&w, &|_| (100.0, 0.0));
    let (p0, p1) = (pt(&a, "BOYLAT"), pt(&b, "BOYLAT"));
    assert!((east_of(p0, p1) - 100.0).abs() < 1.0, "{}", east_of(p0, p1));
    assert!(north_of(p0, p1).abs() < 1.0);
    assert_eq!(b.features[1].area, Some(0));
    // Every coverage vertex moved the same way.
    assert_eq!(a.coverage[0].len(), b.coverage[0].len());
    for (q0, q1) in a.coverage[0].iter().zip(&b.coverage[0]) {
        assert!((east_of(*q0, *q1) - 100.0).abs() < 1.0);
        assert!(north_of(*q0, *q1).abs() < 1.0);
    }
    // The area keeps its raw ring.
    assert_eq!(b.areas[0].ring_raw, a.areas[0].ring_raw);
}

#[test]
fn north_offset_moves_north() {
    let mut w = cell();
    covr(&mut w, 10000, 10000, 55000, 55000);
    point(&mut w, 32000, 32000);
    let a = read0(&w);
    let b = read_off(&w, &|_| (0.0, 100.0));
    let (p0, p1) = (pt(&a, "BOYLAT"), pt(&b, "BOYLAT"));
    assert!(
        (north_of(p0, p1) - 100.0).abs() < 1.0,
        "{}",
        north_of(p0, p1)
    );
    assert!(east_of(p0, p1).abs() < 1.0);
    let (q0, q1) = (a.coverage[0][0], b.coverage[0][0]);
    assert!((north_of(q0, q1) - 100.0).abs() < 1.0);
}

#[test]
fn membership_two_areas() {
    let mut w = cell();
    covr(&mut w, 1000, 10000, 20000, 50000); // #0, left
    covr(&mut w, 40000, 10000, 60000, 50000); // #1, right
    let e = w.edge(&[(41000, 30000), (59000, 30000)]); // centre x 50000: right
    w.object(DEPARE, 2, &le(&[1, e]), &[]);
    point(&mut w, 30000, 30000); // in neither
    point(&mut w, 5000, 30000); // left
    let off = |k: &str| {
        if k.ends_with("#0") {
            (50.0, 0.0)
        } else {
            (0.0, 80.0)
        }
    };
    let a = read0(&w);
    let b = read_off(&w, &off);
    let f = |c: &S57Cell, i: usize| c.features[i].clone();
    // Line: moves by the second area's offset only.
    assert_eq!(f(&b, 2).area, Some(1));
    let (Geometry::Line(l0), Geometry::Line(l1)) = (&f(&a, 2).geometry, &f(&b, 2).geometry) else {
        panic!()
    };
    assert!((north_of(l0[0][0], l1[0][0]) - 80.0).abs() < 1.0);
    assert!(east_of(l0[0][0], l1[0][0]).abs() < 1.0);
    // Point in neither: no area, no move.
    assert_eq!(f(&b, 3).area, None);
    let (Geometry::Point(n0), Geometry::Point(n1)) = (f(&a, 3).geometry, f(&b, 3).geometry) else {
        panic!()
    };
    assert_eq!(n0, n1);
    // Point in the left area moves by its offset.
    assert_eq!(f(&b, 4).area, Some(0));
    let (Geometry::Point(m0), Geometry::Point(m1)) = (f(&a, 4).geometry, f(&b, 4).geometry) else {
        panic!()
    };
    assert!((east_of(m0, m1) - 50.0).abs() < 1.0);
}

#[test]
fn one_area_moves_everything() {
    let mut w = cell();
    covr(&mut w, 1000, 1000, 5000, 5000);
    point(&mut w, 60000, 60000); // far outside the area
    let a = read0(&w);
    let b = read_off(&w, &|_| (100.0, 0.0));
    assert_eq!(b.features[1].area, Some(0));
    let (p0, p1) = (pt(&a, "BOYLAT"), pt(&b, "BOYLAT"));
    assert!((east_of(p0, p1) - 100.0).abs() < 1.0);
}

#[test]
fn soundings_move_one_by_one() {
    let mut w = cell();
    covr(&mut w, 1000, 10000, 20000, 50000); // #0
    covr(&mut w, 40000, 10000, 60000, 50000); // #1
    let r = w.record3d(&[(50000, 30000, 100), (5000, 30000, 100), (30000, 30000, 100)]);
    w.object(SOUNDG, 8, &le(&[r]), &[]);
    let off = |k: &str| {
        if k.ends_with("#0") {
            (50.0, 0.0)
        } else {
            (0.0, 80.0)
        }
    };
    let a = read0(&w);
    let b = read_off(&w, &off);
    let (fa, fb) = (&a.features[2], &b.features[2]);
    assert_eq!(fb.area, Some(1), "the first sounding's area");
    let (Geometry::Soundings(s0), Geometry::Soundings(s1)) = (&fa.geometry, &fb.geometry) else {
        panic!()
    };
    assert!((north_of(s0[0].0, s1[0].0) - 80.0).abs() < 1.0);
    assert!((east_of(s0[1].0, s1[1].0) - 50.0).abs() < 1.0);
    assert_eq!(s0[2].0, s1[2].0, "in neither area");
    assert_eq!(s0[0].1, s1[0].1);
}

#[test]
fn shifted_ring_matches_read_with_offset() {
    let mut w = cell();
    covr(&mut w, 10000, 10000, 55000, 55000);
    let a = read0(&w);
    let b = read_off(&w, &|_| (30.0, -20.0));
    let ring = shifted_ring(&a.areas[0], 30.0, -20.0);
    assert_eq!(ring.len(), b.coverage[0].len());
    for (p, q) in ring.iter().zip(&b.coverage[0]) {
        assert!((p.lat - q.lat).abs() < 1e-9 && (p.lon - q.lon).abs() < 1e-9);
    }
    // The area's own feature, built by the other path, agrees.
    let Geometry::Area(rings) = &b.features[0].geometry else {
        panic!()
    };
    assert_eq!(rings[0].len(), ring.len());
    for (p, q) in ring.iter().zip(&rings[0]) {
        assert!((p.lat - q.lat).abs() < 1e-9 && (p.lon - q.lon).abs() < 1e-9);
    }
    // A zero offset gives the raw ring back.
    assert_eq!(shifted_ring(&a.areas[0], 0.0, 0.0), a.areas[0].ring_raw);
    // The conversion divides by cos(mid_lat).
    let (x, y) = east_north_to_merc(100.0, 50.0, 60.0);
    assert!((x - 200.0).abs() < 1e-9 && (y - 100.0).abs() < 1e-9);
}

#[test]
fn wgs_shift_reported_not_applied() {
    let attrs = [
        &[WGSOX][..],
        &5.0f32.to_le_bytes(),
        &[WGSOY],
        &(-2.5f32).to_le_bytes(),
    ]
    .concat();
    let mut w = cell();
    let [a, b] = square(&mut w, 10000, 10000, 55000, 55000);
    w.object_n(M_COVR, 0x84, &area_payload(&[a, b]), 2, &attrs);
    point(&mut w, 32000, 32000);
    let with = read0(&w);
    let c = with.areas[0].mid_lat.to_radians().cos();
    let (e, n) = with.areas[0].wgs_shift_m.unwrap();
    assert!((e - -5.0 * c).abs() < 1e-9 && (n - 2.5 * c).abs() < 1e-9);
    let mut w2 = cell();
    covr(&mut w2, 10000, 10000, 55000, 55000);
    point(&mut w2, 32000, 32000);
    let without = read0(&w2);
    assert_eq!(without.areas[0].wgs_shift_m, None);
    assert_eq!(pt(&with, "BOYLAT"), pt(&without, "BOYLAT"));
    assert_eq!(with.coverage, without.coverage);
}

#[test]
fn non_finite_offsets_are_zero() {
    let mut w = cell();
    covr(&mut w, 10000, 10000, 55000, 55000);
    point(&mut w, 32000, 32000);
    let a = read0(&w);
    for off in [
        (f64::NAN, f64::INFINITY),
        (f64::NEG_INFINITY, f64::NAN),
        (1e308, -1e308),
    ] {
        let b = read_off(&w, &|_| off);
        let p = pt(&b, "BOYLAT");
        assert!(p.lat.is_finite() && p.lon.is_finite(), "{off:?}");
        assert!(
            b.coverage
                .iter()
                .flatten()
                .all(|q| q.lat.is_finite() && q.lon.is_finite())
        );
        if !(off.0.is_finite() && off.1.is_finite()) {
            assert_eq!(p, pt(&a, "BOYLAT"));
            assert_eq!(b.areas[0].offset_m, (0.0, 0.0));
        }
    }
    let r = shifted_ring(&a.areas[0], f64::NAN, 1e308);
    assert!(r.iter().all(|q| q.lat.is_finite() && q.lon.is_finite()));
}

/// OpenCPN subtracts `_wgsox` and `_wgsoy` (Mercator metres) from the
/// Mercator position (`Transform`, cm93.cpp:2913-2927). The shift Dhruva
/// shows is ground metres east and north: typed into the East and North
/// fields, it moves the area exactly as OpenCPN's shift would.
#[test]
fn wgs_shift_is_east_north_in_ground_metres() {
    const R: f64 = 6_378_388.0;
    let (ox, oy) = (100.0f32, -40.0f32);
    let attrs = [&[WGSOX][..], &ox.to_le_bytes(), &[WGSOY], &oy.to_le_bytes()].concat();
    let mut w = cell();
    let [a, b] = square(&mut w, 10000, 10000, 55000, 55000);
    w.object_n(M_COVR, 0x84, &area_payload(&[a, b]), 2, &attrs);
    point(&mut w, 32000, 32000);
    let c = read0(&w);
    let area = &c.areas[0];
    // Lat 50: cos is well below 1, so the scale is pinned too.
    assert!(area.mid_lat > 49.0 && area.mid_lat < 51.0);
    let cos = area.mid_lat.to_radians().cos();
    let (e, n) = area.wgs_shift_m.unwrap();
    assert!((e - -100.0 * cos).abs() < 1e-9, "east {e}");
    assert!((n - 40.0 * cos).abs() < 1e-9, "north {n}");

    // Copy it into the area's offset: the point lands where OpenCPN's
    // subtraction puts it.
    let p = pt(&c, "BOYLAT");
    let moved = read_off(&w, &|_| (e, n));
    let q = pt(&moved, "BOYLAT");
    let vx = R * p.lon.to_radians() - f64::from(ox);
    let vy = R
        * (std::f64::consts::FRAC_PI_4 + p.lat.to_radians() / 2.0)
            .tan()
            .ln()
        - f64::from(oy);
    let want = LatLon {
        lat: (2.0 * (vy / R).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees(),
        lon: (vx / R).to_degrees(),
    };
    assert!((q.lat - want.lat).abs() < 1e-9, "{q:?} vs {want:?}");
    assert!((q.lon - want.lon).abs() < 1e-9, "{q:?} vs {want:?}");
    // West and north of the unshifted point.
    assert!(east_of(p, q) < -60.0 && north_of(p, q) > 20.0);
}
