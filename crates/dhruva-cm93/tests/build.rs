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

// ---- Fix round 1: corrupt headers ----

/// Header float slots after the 10-byte prolog.
const LON_MIN: usize = 0;
const LAT_MIN: usize = 1;
const LON_MAX: usize = 2;
const LAT_MAX: usize = 3;
const E_MIN: usize = 4;
const N_MIN: usize = 5;
const E_MAX: usize = 6;
const N_MAX: usize = 7;

fn patched(w: &CellWriter, edits: &[(usize, f64)]) -> Vec<u8> {
    let mut raw = w.raw();
    for &(slot, v) in edits {
        let at = 10 + 8 * slot;
        raw[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }
    raw
}

fn read_bytes(raw: &[u8], level: Level, index: u32) -> Result<S57Cell, Cm93Error> {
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
    read_cell(raw, &ctx).map(|c| c.cell)
}

fn two_covr() -> CellWriter {
    let mut w = e_cell();
    covr(&mut w, 1000, 1000, 30000, 30000);
    covr(&mut w, 20000, 20000, 50000, 50000);
    w
}

#[test]
fn overflowing_easting_span_is_corrupt_not_a_panic() {
    let raw = patched(&two_covr(), &[(E_MIN, 1e308), (E_MAX, -1e308)]);
    let r = read_bytes(&raw, Level::E, E_INDEX);
    assert!(matches!(r, Err(Cm93Error::Corrupt(_))), "{r:?}");
}

#[test]
fn overflowing_northing_span_is_corrupt_not_a_panic() {
    let raw = patched(&two_covr(), &[(N_MIN, -1e308), (N_MAX, 1e308)]);
    let r = read_bytes(&raw, Level::E, E_INDEX);
    assert!(matches!(r, Err(Cm93Error::Corrupt(_))), "{r:?}");
}

#[test]
fn cell_ending_at_180_with_east_edge_past_it_keeps_its_coverage_narrow() {
    // lon 179.6667 to 180, but the east easting is a hair past pi * R, so
    // the east edge lands at -179.9999998.
    let mut w = CellWriter::new('E', 2_850_539);
    covr(&mut w, 0, 1000, 40000, 30000);
    covr(&mut w, 30000, 5000, 65535, 40000);
    let raw = patched(
        &w,
        &[
            (LON_MIN, 539.0 / 3.0),
            (LON_MAX, 180.0),
            (E_MAX, std::f64::consts::PI * R * (1.0 + 1e-9)),
        ],
    );
    let c = read_bytes(&raw, Level::E, 2_850_539).unwrap();
    assert_eq!(c.coverage.len(), 1);
    let at = |lon| LatLon { lat: 5.15, lon };
    assert!(rings_contain(&c.coverage, at(179.7)));
    assert!(rings_contain(&c.coverage, at(179.95)));
    assert!(!rings_contain(&c.coverage, at(178.0)));
    assert!(!rings_contain(&c.coverage, at(0.0)));
}

#[test]
fn impossible_header_boxes_are_corrupt() {
    let w = two_covr();
    for (name, edits) in [
        ("360 wide", vec![(LON_MAX, 100.0 + 360.0)]),
        ("wider than 360", vec![(LON_MAX, 100.0 + 400.0)]),
        ("south above north", vec![(LAT_MIN, 6.0), (LAT_MAX, 5.0)]),
        ("south below -90", vec![(LAT_MIN, -91.0)]),
        ("north above 90", vec![(LAT_MAX, 91.0)]),
    ] {
        let r = read_bytes(&patched(&w, &edits), Level::E, E_INDEX);
        assert!(matches!(r, Err(Cm93Error::Corrupt(_))), "{name}: {r:?}");
    }
}

/// A land area of four separate edges; the edges in `masked` get bit 13.
fn four_edge_area(masked: &[usize]) -> CellWriter {
    let mut w = e_cell();
    covr(&mut w, 100, 100, 60000, 60000);
    let (a, b) = (1000, 9000);
    let e = [
        w.edge(&[(a, a), (b, a)]),
        w.edge(&[(b, a), (b, b)]),
        w.edge(&[(b, b), (a, b)]),
        w.edge(&[(a, b), (a, a)]),
    ];
    let refs: Vec<u16> = e
        .iter()
        .enumerate()
        .map(|(i, &r)| {
            if masked.contains(&i) {
                r | (1 << 13)
            } else {
                r
            }
        })
        .collect();
    w.object(LNDARE, 4, &area_payload(&refs), &[]);
    w
}

fn read_shifted(w: &CellWriter, east_m: f64, north_m: f64) -> S57Cell {
    let d = dict();
    let off = move |_: &str| (east_m, north_m);
    let ctx = ReadContext {
        dict: &d,
        level: Level::E,
        cell_index: E_INDEX,
        subcell: 'A',
        set_id: "set",
        offsets: &off,
    };
    read_cell(&w.raw(), &ctx).unwrap().cell
}

#[test]
fn bit13_edges_not_stroked() {
    let c = read_e(&four_edge_area(&[1, 3]));
    let f = feature(&c, "LNDARE");
    // The ring is whole: bit 13 does not change the fill.
    let Geometry::Area(rings) = &f.geometry else {
        panic!()
    };
    assert_eq!(rings.len(), 1);
    // Strokes: edge 0 and edge 2 only, as two runs (a skipped edge breaks).
    let strokes = f.strokes.as_ref().expect("strokes set");
    let want: [[(u16, u16); 2]; 2] = [[(1000, 1000), (9000, 1000)], [(9000, 9000), (1000, 9000)]];
    assert_eq!(strokes.len(), 2);
    for (s, w) in strokes.iter().zip(want) {
        assert_eq!(s.points.len(), 2);
        assert_eq!(s.quapos, None);
        for (p, (x, y)) in s.points.iter().zip(w) {
            near(p.lon, e_lon(x));
            near(p.lat, e_lat(y));
        }
    }
    // Nothing masked: the whole ring is stroked (strokes None).
    let c = read_e(&four_edge_area(&[]));
    assert!(feature(&c, "LNDARE").strokes.is_none());
    // Adjacent kept edges join into one run.
    let c = read_e(&four_edge_area(&[0, 3]));
    let s = feature(&c, "LNDARE").strokes.as_ref().unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].points.len(), 3);
    // Every edge masked: nothing is stroked.
    let c = read_e(&four_edge_area(&[0, 1, 2, 3]));
    assert_eq!(feature(&c, "LNDARE").strokes, Some(Vec::new()));
}

#[test]
fn area_strokes_follow_offset() {
    let w = four_edge_area(&[1, 3]);
    let a = read_e(&w);
    let b = read_shifted(&w, 100.0, 0.0);
    let (sa, sb) = (
        feature(&a, "LNDARE").strokes.as_ref().unwrap(),
        feature(&b, "LNDARE").strokes.as_ref().unwrap(),
    );
    assert_eq!(sa.len(), sb.len());
    let (Geometry::Area(ra), Geometry::Area(rb)) = (
        &feature(&a, "LNDARE").geometry,
        &feature(&b, "LNDARE").geometry,
    ) else {
        panic!()
    };
    for (p, q) in sa.iter().zip(sb) {
        for (p0, p1) in p.points.iter().zip(&q.points) {
            let east = (p1.lon - p0.lon).to_radians() * R * p0.lat.to_radians().cos();
            assert!((east - 100.0).abs() < 1.0, "{east}");
            assert!((p1.lat - p0.lat).abs() < 1e-6);
        }
    }
    // The ring moved by the same amount as its strokes.
    let east = (rb[0][0].lon - ra[0][0].lon).to_radians() * R * ra[0][0].lat.to_radians().cos();
    assert!((east - 100.0).abs() < 1.0, "{east}");
}

// ---- A danger area's edge that no shore line draws ----

const OBSTRN: u8 = 30;
const WRECKS: u8 = 31;
const UWTROC: u8 = 32;
const COALNE: u8 = 33;
const DEPCNT: u8 = 34;
const SLCONS: u8 = 35;
const ZEMCNT: u8 = 36;

/// [`dict`] with the classes of the edge tests.
fn edge_dict() -> Dictionary {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/dict");
    let to = tempfile::tempdir().unwrap();
    let mut classes = std::fs::read_to_string(from.join("CM93OBJ.DIC")).unwrap();
    for (name, n) in [
        ("OBSTRN", OBSTRN),
        ("WRECKS", WRECKS),
        ("UWTROC", UWTROC),
        ("COALNE", COALNE),
        ("DEPCNT", DEPCNT),
        ("SLCONS", SLCONS),
        ("ZEMCNT", ZEMCNT),
    ] {
        classes.push_str(&format!("\n{name}|{n}|A|6|{name} (made up)|OBJNAM"));
    }
    std::fs::write(to.path().join("CM93OBJ.DIC"), classes).unwrap();
    std::fs::copy(from.join("CM93ATTR.DIC"), to.path().join("CM93ATTR.DIC")).unwrap();
    Dictionary::load(to.path()).unwrap()
}

/// An area of `class` with four edges, those in `flagged` with bit 13. Each
/// entry of `others` is one more object: its class, geometry kind and the
/// edge (0..4) it uses, run backwards.
fn flagged_area(class: u8, flagged: &[usize], others: &[(u8, u8, usize)]) -> S57Cell {
    let mut w = e_cell();
    covr(&mut w, 100, 100, 60000, 60000);
    let (a, b) = (1000, 9000);
    let e = [
        w.edge(&[(a, a), (b, a)]),
        w.edge(&[(b, a), (b, b)]),
        w.edge(&[(b, b), (a, b)]),
        w.edge(&[(a, b), (a, a)]),
    ];
    let refs: Vec<u16> = e
        .iter()
        .enumerate()
        .map(|(i, &r)| if flagged.contains(&i) { r | 1 << 13 } else { r })
        .collect();
    w.object(class, 4, &area_payload(&refs), &[]);
    for &(other, kind, i) in others {
        w.object(other, kind, &area_payload(&[e[i] | 1 << 15 | 1 << 13]), &[]);
    }
    let d = edge_dict();
    let none = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &d,
        level: Level::E,
        cell_index: E_INDEX,
        subcell: 'A',
        set_id: "set",
        offsets: &none,
    };
    read_cell(&w.raw(), &ctx).unwrap().cell
}

/// The points of each stroked run of the first feature of `class`.
fn run_lengths(c: &S57Cell, class: &str) -> Option<Vec<usize>> {
    let strokes = feature(c, class).strokes.as_ref()?;
    Some(strokes.iter().map(|s| s.points.len()).collect())
}

#[test]
fn a_danger_strokes_a_flagged_edge_that_no_shore_line_draws() {
    for (class, name) in [(OBSTRN, "OBSTRN"), (WRECKS, "WRECKS"), (UWTROC, "UWTROC")] {
        for line in [COALNE, SLCONS, ZEMCNT] {
            // Edge 1 is also a shore line, edge 3 only the depth area's.
            let c = flagged_area(class, &[1, 3], &[(line, 2, 1), (DEPARE, 4, 3)]);
            // Edge 0, then edges 2 and 3 joined.
            assert_eq!(run_lengths(&c, name), Some(vec![2, 3]), "{name}");
        }
        // No shore line, only a contour, which Standard hides: the whole
        // ring is stroked.
        let c = flagged_area(class, &[1, 3], &[(DEPARE, 4, 3), (DEPCNT, 2, 1)]);
        assert_eq!(run_lengths(&c, name), None, "{name}");
        // Every edge a line's: nothing is stroked.
        let all = [0, 1, 2, 3].map(|i| (COALNE, 2, i));
        let c = flagged_area(class, &[0, 1, 2, 3], &all);
        assert_eq!(run_lengths(&c, name), Some(Vec::new()), "{name}");
    }
}

/// Two dangers that touch: the edge they share is dotted once.
#[test]
fn a_danger_leaves_a_flagged_edge_to_the_danger_that_draws_it() {
    let d = edge_dict();
    let mut w = e_cell();
    covr(&mut w, 100, 100, 60000, 60000);
    let shared = w.edge(&[(9000, 1000), (9000, 9000)]);
    let left = w.edge(&[(9000, 9000), (1000, 9000), (1000, 1000), (9000, 1000)]);
    let right = w.edge(&[(9000, 1000), (17000, 1000), (17000, 9000), (9000, 9000)]);
    w.object(OBSTRN, 4, &area_payload(&[shared | 1 << 13, left]), &[]);
    w.object(WRECKS, 4, &area_payload(&[right, shared | 1 << 15]), &[]);
    let none = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &d,
        level: Level::E,
        cell_index: E_INDEX,
        subcell: 'A',
        set_id: "set",
        offsets: &none,
    };
    let c = read_cell(&w.raw(), &ctx).unwrap().cell;
    assert_eq!(run_lengths(&c, "OBSTRN"), Some(vec![4]));
    assert_eq!(run_lengths(&c, "WRECKS"), None);
}

#[test]
fn other_areas_leave_every_flagged_edge() {
    let c = flagged_area(LNDARE, &[1, 3], &[(DEPARE, 4, 3)]);
    assert_eq!(run_lengths(&c, "LNDARE"), Some(vec![2, 2]));
}
