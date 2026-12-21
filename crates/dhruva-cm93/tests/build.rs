// SPDX-License-Identifier: GPL-3.0-or-later

//! A parsed cell as an S-57 cell: where things land, how rings wind, soundings
//! and coverage.

#[path = "support/cm93_writer.rs"]
mod cm93_writer;

use cm93_writer::CellWriter;
use dhruva_cm93::{Cm93Error, Dictionary, Level, ReadContext, read_cell};
use dhruva_core::{LatLon, rings_contain};
use dhruva_s57::{CellSource, Geometry, Prim, S57Cell};
use std::path::Path;

const R: f64 = 6_378_388.0;
// Classes of the made-up dictionary.
const M_COVR: u8 = 1;
const DEPARE: u8 = 3;
const LNDARE: u8 = 9;
const SOUNDG: u8 = 10;
const BOYLAT: u8 = 6;
/// A point area in file units: fraction of the cell, 0..=1.
fn px(f: f64) -> u16 {
    (f * 65535.0).round() as u16
}

fn le(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn dict() -> Dictionary {
    Dictionary::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/dict")).unwrap()
}

fn read_with(w: &CellWriter, level: Level, index: u32) -> Result<S57Cell, Cm93Error> {
    let d = dict();
    let none = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &d,
        level,
        cell_index: index,
        subcell: 'A',
        set_id: "set",
        offsets: &none,
    };
    read_cell(&w.raw(), &ctx).map(|c| c.cell)
}

/// Level E cell at lat 5, lon 100; 1/3 degree each way.
const E_INDEX: u32 = 2_850_300;
fn e_cell() -> CellWriter {
    CellWriter::new('E', E_INDEX as i32)
}
fn read_e(w: &CellWriter) -> S57Cell {
    read_with(w, Level::E, E_INDEX).unwrap()
}

/// Independent inverse Mercator on the CM93 sphere, to check the transform.
fn lat_of(northing: f64) -> f64 {
    (northing / R).sinh().atan().to_degrees()
}
fn northing_of(lat: f64) -> f64 {
    R * (std::f64::consts::FRAC_PI_4 + lat.to_radians() / 2.0)
        .tan()
        .ln()
}
/// Where file y (0..=65535) of the E cell lands.
fn e_lat(y: u16) -> f64 {
    let (n0, n1) = (northing_of(5.0), northing_of(5.0 + 1.0 / 3.0));
    lat_of(n0 + (n1 - n0) * f64::from(y) / 65535.0)
}
fn e_lon(x: u16) -> f64 {
    100.0 + f64::from(x) / 65535.0 / 3.0
}

/// Square ring as two edges, clockwise on the map when `cw` (x east, y north).
fn square(w: &mut CellWriter, x0: u16, y0: u16, x1: u16, y1: u16, cw: bool) -> [u16; 2] {
    if cw {
        [
            w.edge(&[(x0, y0), (x0, y1), (x1, y1)]),
            w.edge(&[(x1, y1), (x1, y0), (x0, y0)]),
        ]
    } else {
        [
            w.edge(&[(x0, y0), (x1, y0), (x1, y1)]),
            w.edge(&[(x1, y1), (x0, y1), (x0, y0)]),
        ]
    }
}

fn area_payload(refs: &[u16]) -> Vec<u8> {
    let mut v = vec![refs.len() as u16];
    v.extend_from_slice(refs);
    le(&v)
}

/// Twice the signed area, lon as x: negative is clockwise.
fn signed(ring: &[LatLon]) -> f64 {
    ring.windows(2)
        .map(|w| w[0].lon * w[1].lat - w[1].lon * w[0].lat)
        .sum()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} vs {b}");
}

/// For the 4-degree cell: one file unit is 6e-5 degrees, and `px` rounds.
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-3, "{a} vs {b}");
}

fn feature<'a>(c: &'a S57Cell, class: &str) -> &'a dhruva_s57::Feature {
    c.features.iter().find(|f| f.class == class).unwrap()
}

#[test]
fn point_line_area_land_where_written() {
    let mut w = e_cell();
    let p = w.point2d(0, 0);
    let p2 = w.point2d(65535, 32768);
    let e = w.edge(&[(100, 200), (30000, 40000), (65535, 65535)]);
    let [a, b] = square(&mut w, 1000, 1000, 9000, 9000, true);
    w.object(BOYLAT, 1, &le(&[p]), &[]);
    w.object(BOYLAT, 1, &le(&[p2]), &[]);
    w.object(DEPARE, 2, &le(&[1, e]), &[]);
    w.object(LNDARE, 4, &area_payload(&[a, b]), &[]);
    let c = read_e(&w);
    assert_eq!(c.source, CellSource::Cm93);
    assert_eq!(c.name, "E02850300A");
    assert_eq!(c.compilation_scale, 0);
    assert_eq!(c.features.len(), 4);
    let f0 = &c.features[0];
    assert_eq!(f0.prim, Prim::Point);
    assert!(f0.strokes.is_none() && f0.scamin.is_none() && f0.area.is_none());
    let Geometry::Point(pt) = f0.geometry else {
        panic!()
    };
    near(pt.lat, 5.0);
    near(pt.lon, 100.0);
    let Geometry::Point(pt) = c.features[1].geometry else {
        panic!()
    };
    near(pt.lat, e_lat(32768));
    near(pt.lon, e_lon(65535));
    let Geometry::Line(parts) = &c.features[2].geometry else {
        panic!()
    };
    assert_eq!(c.features[2].prim, Prim::Line);
    assert_eq!(parts.len(), 1);
    let want = [(100, 200), (30000, 40000), (65535, 65535)];
    assert_eq!(parts[0].len(), 3);
    for (p, (x, y)) in parts[0].iter().zip(want) {
        near(p.lon, e_lon(x));
        near(p.lat, e_lat(y));
    }
    let Geometry::Area(rings) = &c.features[3].geometry else {
        panic!()
    };
    assert_eq!(c.features[3].prim, Prim::Area);
    assert_eq!(rings.len(), 1);
    assert_eq!(rings[0].first(), rings[0].last());
    assert_eq!(rings[0].len(), 5);
    near(rings[0][0].lon, e_lon(1000));
    near(rings[0][0].lat, e_lat(1000));
    // Bounds of the cell are the header's.
    near(c.bounds.south, 5.0);
    near(c.bounds.west, 100.0);
    near(c.bounds.north, 5.0 + 1.0 / 3.0);
    near(c.bounds.east, 100.0 + 1.0 / 3.0);
    assert!(!c.covers_nothing);
    assert!(c.areas.is_empty());
}

#[test]
fn backwards_edge_is_reversed() {
    let mut w = e_cell();
    let e0 = w.edge(&[(100, 100), (200, 200)]);
    let e1 = w.edge(&[(300, 300), (400, 400)]);
    // e0 forwards, then e1 backwards (bit 15); bits 13 and 14 ignored.
    w.object(
        DEPARE,
        2,
        &area_payload(&[e0 | (1 << 13), e1 | 0x8000 | (1 << 14)]),
        &[],
    );
    let c = read_e(&w);
    let Geometry::Line(parts) = &c.features[0].geometry else {
        panic!()
    };
    let pts: Vec<LatLon> = parts.iter().flatten().copied().collect();
    let want = [(100, 100), (200, 200), (400, 400), (300, 300)];
    assert_eq!(pts.len(), 4);
    for (p, (x, y)) in pts.iter().zip(want) {
        near(p.lon, e_lon(x));
        near(p.lat, e_lat(y));
    }
}

#[test]
fn area_with_hole_winds_like_s57() {
    let mut w = e_cell();
    // Outer given counter-clockwise, hole clockwise: both must flip.
    let [a, b] = square(&mut w, 1000, 1000, 20000, 20000, false);
    let [c, d] = square(&mut w, 5000, 5000, 9000, 9000, true);
    w.object(LNDARE, 4, &area_payload(&[a, b, c, d]), &[]);
    let cell = read_e(&w);
    let Geometry::Area(rings) = &cell.features[0].geometry else {
        panic!()
    };
    assert_eq!(rings.len(), 2);
    assert!(signed(&rings[0]) < 0.0, "outer is clockwise");
    assert!(signed(&rings[1]) > 0.0, "hole is counter-clockwise");
    near(rings[0][0].lon.min(rings[0][1].lon), e_lon(1000));
}

#[test]
fn ring_that_never_closes_is_dropped_area_kept() {
    let mut w = e_cell();
    let [a, b] = square(&mut w, 1000, 1000, 9000, 9000, true);
    let open = w.edge(&[(20000, 20000), (30000, 30000)]);
    w.object(LNDARE, 4, &area_payload(&[a, b, open]), &[]);
    let open2 = w.edge(&[(20000, 20000), (30000, 30000)]);
    w.object(DEPARE, 4, &area_payload(&[open2]), &[]);
    let cell = read_e(&w);
    assert_eq!(cell.features.len(), 1, "an area with no ring is dropped");
    let Geometry::Area(rings) = &cell.features[0].geometry else {
        panic!()
    };
    assert_eq!(rings.len(), 1);
}

#[test]
fn soundings_both_sides_of_12000() {
    let mut w = e_cell();
    let r = w.record3d(&[(1000, 2000, 11999), (3000, 4000, 12005), (5000, 6000, 0)]);
    w.object(SOUNDG, 8, &le(&[r]), &[]);
    let c = read_e(&w);
    let f = &c.features[0];
    assert_eq!(f.prim, Prim::Point);
    let Geometry::Soundings(s) = &f.geometry else {
        panic!()
    };
    assert_eq!(s.len(), 3);
    near(s[0].1, 1199.9);
    near(s[1].1, 5.0);
    near(s[2].1, 0.0);
    near(s[0].0.lon, e_lon(1000));
    near(s[0].0.lat, e_lat(2000));
    near(f.bounds.west, e_lon(1000));
    near(f.bounds.east, e_lon(5000));
    near(f.bounds.south, e_lat(2000));
    near(f.bounds.north, e_lat(6000));
}

#[test]
fn unknown_class_and_no_geometry_dropped() {
    let mut w = e_cell();
    let p = w.point2d(100, 100);
    w.object(99, 1, &le(&[p]), &[]); // class not in the dictionary
    w.object(DEPARE, 0x10, &[0], &[]); // related-object parent: kind 0
    w.object(BOYLAT, 1, &le(&[p]), &[]);
    let c = read_e(&w);
    assert_eq!(c.features.len(), 1);
    assert_eq!(c.features[0].class, "BOYLAT");
}

fn covr(w: &mut CellWriter, x0: u16, y0: u16, x1: u16, y1: u16) {
    let [a, b] = square(w, x0, y0, x1, y1, true);
    w.object(M_COVR, 4, &area_payload(&[a, b]), &[]);
}

#[test]
fn mcovr_after_features_still_coverage() {
    let mut w = e_cell();
    let [a, b] = square(&mut w, 1000, 1000, 9000, 9000, true);
    w.object(LNDARE, 4, &area_payload(&[a, b]), &[]);
    covr(&mut w, 10000, 10000, 30000, 30000);
    let c = read_e(&w);
    assert_eq!(c.coverage.len(), 1);
    let xs: Vec<f64> = c.coverage[0].iter().map(|p| p.lon).collect();
    let lo = xs.iter().cloned().fold(f64::MAX, f64::min);
    let hi = xs.iter().cloned().fold(f64::MIN, f64::max);
    near(lo, e_lon(10000));
    near(hi, e_lon(30000));
    assert_eq!(c.coverage[0].first(), c.coverage[0].last());
}

#[test]
fn two_overlapping_mcovr_become_one_ring() {
    let mut w = e_cell();
    covr(&mut w, 1000, 1000, 30000, 30000);
    covr(&mut w, 20000, 20000, 50000, 50000);
    let c = read_e(&w);
    assert_eq!(c.coverage.len(), 1);
    let ll = |x, y| LatLon {
        lat: e_lat(y),
        lon: e_lon(x),
    };
    assert!(rings_contain(&c.coverage, ll(25000, 25000))); // overlap
    assert!(rings_contain(&c.coverage, ll(5000, 5000))); // first only
    assert!(rings_contain(&c.coverage, ll(45000, 45000))); // second only
    assert!(!rings_contain(&c.coverage, ll(5000, 45000))); // neither
}

#[test]
fn no_mcovr_covers_cell_square() {
    let mut w = e_cell();
    let p = w.point2d(5, 5);
    w.object(BOYLAT, 1, &le(&[p]), &[]);
    let c = read_e(&w);
    assert_eq!(c.coverage.len(), 1);
    let r = &c.coverage[0];
    assert_eq!(r.first(), r.last());
    let lons: Vec<f64> = r.iter().map(|p| p.lon).collect();
    let lats: Vec<f64> = r.iter().map(|p| p.lat).collect();
    near(lons.iter().cloned().fold(f64::MAX, f64::min), 100.0);
    near(
        lons.iter().cloned().fold(f64::MIN, f64::max),
        100.0 + 1.0 / 3.0,
    );
    near(lats.iter().cloned().fold(f64::MAX, f64::min), 5.0);
    near(
        lats.iter().cloned().fold(f64::MIN, f64::max),
        5.0 + 1.0 / 3.0,
    );
}

#[test]
fn cell_across_180() {
    // Level C, 4 degrees wide: lon 178 to 182, lat 5 to 9.
    let index = 2_850_534;
    let mut w = CellWriter::new('C', index);
    let p = w.point2d(px(0.75), px(0.5)); // lon 181 -> -179
    let e = w.edge(&[(px(0.4), px(0.5)), (px(0.6), px(0.5))]); // 179.6 to 180.4
    w.object(BOYLAT, 1, &le(&[p]), &[]);
    w.object(DEPARE, 2, &le(&[1, e]), &[]);
    covr(&mut w, px(0.25), px(0.25), px(0.75), px(0.75)); // 179 to 181
    covr(&mut w, px(0.5), px(0.5), px(0.9), px(0.9)); // overlaps the first
    let c = read_with(&w, Level::C, index as u32).unwrap();
    assert_eq!((c.bounds.west, c.bounds.east), (178.0, -178.0));
    assert!(!c.covers_nothing);
    let Geometry::Point(pt) = c.features[0].geometry else {
        panic!()
    };
    close(pt.lon, -179.0);
    let Geometry::Line(parts) = &c.features[1].geometry else {
        panic!()
    };
    close(parts[0][0].lon, 179.6);
    close(parts[0][1].lon, -179.6);
    let b = c.features[1].bounds;
    assert!(b.west > b.east, "line bounds cross 180: {b:?}");
    close(b.west, 179.6);
    close(b.east, -179.6);
    // Coverage: one ring, wrapped into -180..180, holding both sides.
    assert_eq!(c.coverage.len(), 1);
    assert!(c.coverage[0].iter().all(|p| p.lon.abs() <= 180.0));
    let at = |lon| LatLon { lat: 7.0, lon };
    assert!(rings_contain(&c.coverage, at(179.5)));
    assert!(rings_contain(&c.coverage, at(-179.5)));
    assert!(rings_contain(&c.coverage, at(180.0)));
    assert!(!rings_contain(&c.coverage, at(178.5)));
    assert!(!rings_contain(&c.coverage, at(-178.0)));
    // No coverage object: the cell square, across 180.
    let mut w2 = CellWriter::new('C', index);
    let p = w2.point2d(1, 1);
    w2.object(BOYLAT, 1, &le(&[p]), &[]);
    let c2 = read_with(&w2, Level::C, index as u32).unwrap();
    assert_eq!(c2.coverage.len(), 1);
    assert!(rings_contain(&c2.coverage, at(179.0)));
    assert!(rings_contain(&c2.coverage, at(-179.0)));
    assert!(!rings_contain(&c2.coverage, at(177.0)));
}

#[test]
fn feature_bounds_from_points_not_edge_boxes() {
    let mut w = e_cell();
    // Two long edges; the line uses only the last stretch of each, as
    // the points it holds (one edge twice would still be the same box).
    let e0 = w.edge(&[(100, 100), (60000, 60000), (2000, 3000)]);
    let e1 = w.edge(&[(2000, 3000), (4000, 5000)]);
    w.object(DEPARE, 2, &le(&[1, e1]), &[]);
    w.object(LNDARE, 2, &le(&[2, e0, e1]), &[]);
    let c = read_e(&w);
    let b = c.features[0].bounds;
    near(b.west, e_lon(2000));
    near(b.east, e_lon(4000));
    near(b.south, e_lat(3000));
    near(b.north, e_lat(5000));
    let b = c.features[1].bounds;
    near(b.west, e_lon(100));
    near(b.east, e_lon(60000));
    near(b.south, e_lat(100));
    near(b.north, e_lat(60000));
    let _ = feature(&c, "DEPARE");
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    let d = dict();
    let none = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &d,
        level: Level::E,
        cell_index: E_INDEX,
        subcell: 'A',
        set_id: "set",
        offsets: &none,
    };
    assert!(read_cell(&[1, 2, 3], &ctx).is_err());
}
