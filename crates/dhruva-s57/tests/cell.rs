// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "support/s57_writer.rs"]
mod s57_writer;

use dhruva_core::{Bounds, LatLon, unwrap_lons};
use dhruva_s57::{
    CM93_RANK, CellSource, EdgeSpan, Feature, Geometry, PACK_OVER_CM93_RANK, Prim, S57Cell,
    S57Error, StrokePart,
};
use s57_writer::{
    AROUND, BESIDE, BUOY, CONTOUR, COVER_HOLE, CellSpec, HOLE, NO_COVERAGE, SOUNDINGS, SQUARE,
    UNKNOWN_ATTR, UNKNOWN_CLASS, cell_bytes, write_cell,
};
use std::path::{Path, PathBuf};

const EPS: f64 = 1e-7;

fn open(spec: CellSpec) -> S57Cell {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("{}.000", spec.name));
    write_cell(&path, spec);
    S57Cell::open(&path).unwrap()
}

fn cell() -> S57Cell {
    open(CellSpec::default())
}

fn feature<'a>(cell: &'a S57Cell, class: &str) -> &'a Feature {
    let mut it = cell.features.iter().filter(|f| f.class == class);
    let f = it.next().unwrap_or_else(|| panic!("no {class} feature"));
    assert!(it.next().is_none(), "more than one {class} feature");
    f
}

fn close(a: LatLon, b: (f64, f64)) -> bool {
    (a.lat - b.0).abs() < EPS && (a.lon - b.1).abs() < EPS
}

/// Rings are closed (last point = first). Compare two closed rings in the
/// same direction, whatever point they start at.
fn same_ring(got: &[LatLon], want: &[(f64, f64)]) -> bool {
    assert!(close(
        got[0],
        (got[got.len() - 1].lat, got[got.len() - 1].lon)
    ));
    let (got, want) = (&got[..got.len() - 1], &want[..want.len() - 1]);
    got.len() == want.len()
        && (0..got.len()).any(|s| (0..got.len()).all(|i| close(got[(s + i) % got.len()], want[i])))
}

/// Twice the signed area (lon as x, lat as y): negative when clockwise.
fn signed_area(r: &[LatLon]) -> f64 {
    r.windows(2)
        .map(|w| w[0].lon * w[1].lat - w[1].lon * w[0].lat)
        .sum()
}

#[test]
fn reads_dataset_parameters() {
    let c = open(CellSpec {
        name: "DH4ABCDE".into(),
        edition: 11,
        update: 0,
        compilation_scale: 45_000,
        ..CellSpec::default()
    });
    assert_eq!(c.name, "DH4ABCDE");
    assert_eq!(c.edition, 11);
    assert_eq!(c.update, 0);
    assert_eq!(c.compilation_scale, 45_000);
    let b = c.bounds;
    assert!((b.south - 40.0).abs() < EPS && (b.north - 40.1).abs() < EPS);
    assert!((b.west + 74.0).abs() < EPS && (b.east + 73.9).abs() < EPS);
}

#[test]
fn area_with_hole() {
    let c = cell();
    let f = feature(&c, "DEPARE");
    assert!(matches!(f.prim, Prim::Area));
    let Geometry::Area(rings) = &f.geometry else {
        panic!("DEPARE is not an area: {:?}", f.geometry);
    };
    assert_eq!(rings.len(), 2);
    assert!(same_ring(&rings[0], &SQUARE), "outer {:?}", rings[0]);
    assert!(same_ring(&rings[1], &HOLE), "hole {:?}", rings[1]);
    assert!(signed_area(&rings[0]) * signed_area(&rings[1]) < 0.0);
    assert_eq!(f.attrs["DRVAL1"], "0");
    assert_eq!(f.attrs["DRVAL2"], "5");

    // LNDARE uses the hole's edge reversed, as its exterior.
    let land = feature(&c, "LNDARE");
    let Geometry::Area(rings) = &land.geometry else {
        panic!("LNDARE is not an area");
    };
    let mut reversed = HOLE;
    reversed.reverse();
    assert_eq!(rings.len(), 1);
    assert!(same_ring(&rings[0], &reversed), "land {:?}", rings[0]);
}

#[test]
fn edge_reversed_by_ornt() {
    let c = cell();
    let f = feature(&c, "DEPCNT");
    assert!(matches!(f.prim, Prim::Line));
    assert_eq!(f.attrs["VALDCO"], "5");
    let Geometry::Line(parts) = &f.geometry else {
        panic!("DEPCNT is not a line: {:?}", f.geometry);
    };
    assert_eq!(parts.len(), 1);
    let line = &parts[0];
    assert_eq!(line.len(), CONTOUR.len());
    for (p, w) in line.iter().zip(CONTOUR.iter().rev()) {
        assert!(close(*p, *w), "{p:?} vs {w:?}");
    }
}

#[test]
fn soundings_scaled_by_somf() {
    let c = cell();
    let f = feature(&c, "SOUNDG");
    assert!(matches!(f.prim, Prim::Point));
    let Geometry::Soundings(s) = &f.geometry else {
        panic!("SOUNDG has no soundings: {:?}", f.geometry);
    };
    assert_eq!(s.len(), 3);
    for ((p, depth), &(lat, lon, d)) in s.iter().zip(&SOUNDINGS) {
        assert!(close(*p, (lat, lon)));
        assert!((depth - d).abs() < 1e-9, "{depth} vs {d}");
    }
}

#[test]
fn coverage_from_m_covr() {
    let c = cell();
    assert_eq!(c.coverage.len(), 1);
    assert!(same_ring(&c.coverage[0], &SQUARE), "{:?}", c.coverage[0]);
}

/// Even-odd point-in-rings test (lon as x, lat as y).
fn in_rings(rings: &[Vec<LatLon>], lat: f64, lon: f64) -> bool {
    let mut odd = false;
    for r in rings {
        for w in r.windows(2) {
            let (a, b) = (w[0], w[1]);
            if (a.lat > lat) != (b.lat > lat) {
                let x = a.lon + (lat - a.lat) / (b.lat - a.lat) * (b.lon - a.lon);
                if lon < x {
                    odd = !odd;
                }
            }
        }
    }
    odd
}

#[test]
fn coverage_has_holes_and_catcov2() {
    let c = open(CellSpec {
        coverage_hole: true,
        no_coverage_area: true,
        ..CellSpec::default()
    });
    assert_eq!(c.coverage.len(), 3, "{:?}", c.coverage);
    for want in [&SQUARE, &COVER_HOLE, &NO_COVERAGE] {
        assert!(
            c.coverage.iter().any(|r| same_ring(r, want)
                || same_ring(&r.iter().rev().copied().collect::<Vec<_>>(), want)),
            "{want:?} not in {:?}",
            c.coverage
        );
    }
    // In the hole and in the CATCOV=2 square: not covered.
    assert!(!in_rings(&c.coverage, 40.02, -73.92));
    assert!(!in_rings(&c.coverage, 40.08, -73.925));
    // Elsewhere inside the square: covered.
    assert!(in_rings(&c.coverage, 40.05, -73.95));
    assert!(in_rings(&c.coverage, 40.095, -73.905));
    // The bounds are still the CATCOV=1 square's.
    assert!((c.bounds.south - 40.0).abs() < EPS && (c.bounds.north - 40.1).abs() < EPS);
    assert!((c.bounds.west + 74.0).abs() < EPS && (c.bounds.east + 73.9).abs() < EPS);
}

#[test]
fn catcov2_outside_or_filling_hole_stays_uncovered() {
    // CATCOV=2 beside the CATCOV=1 square, and one filling its hole
    // exactly: neither lies inside the CATCOV=1 coverage, so both are
    // left out (read even-odd they would count as covered).
    let c = open(CellSpec {
        coverage_hole: true,
        no_coverage_beside: true,
        no_coverage_in_hole: true,
        ..CellSpec::default()
    });
    assert_eq!(
        c.features
            .iter()
            .filter(
                |f| f.class == "M_COVR" && f.attrs.get("CATCOV").map(String::as_str) == Some("2")
            )
            .count(),
        2
    );
    assert_eq!(c.coverage.len(), 2, "{:?}", c.coverage);
    for want in [&SQUARE, &COVER_HOLE] {
        assert!(
            c.coverage.iter().any(|r| same_ring(r, want)
                || same_ring(&r.iter().rev().copied().collect::<Vec<_>>(), want)),
            "{want:?} not in {:?}",
            c.coverage
        );
    }
    // In the hole and beside the square: not covered.
    assert!(!in_rings(&c.coverage, 40.02, -73.92));
    let beside = (
        (BESIDE[0].0 + BESIDE[2].0) / 2.0,
        (BESIDE[0].1 + BESIDE[2].1) / 2.0,
    );
    assert!(!in_rings(&c.coverage, beside.0, beside.1));
    // Elsewhere inside the square: covered.
    assert!(in_rings(&c.coverage, 40.05, -73.95));
}

#[test]
fn catcov2_around_catcov1_keeps_its_hole() {
    // The usual layout: CATCOV=2 is the cell rectangle with the CATCOV=1
    // data area as its hole. It lies outside the data area, so it is left
    // out and the coverage is the square alone, not turned inside out.
    let c = open(CellSpec {
        no_coverage_around: true,
        ..CellSpec::default()
    });
    assert_eq!(c.coverage.len(), 1, "{:?}", c.coverage);
    assert!(same_ring(&c.coverage[0], &SQUARE), "{:?}", c.coverage[0]);
    // Inside the square: covered; in the CATCOV=2 area round it: not.
    assert!(in_rings(&c.coverage, 40.05, -73.95));
    assert!(!in_rings(&c.coverage, 39.95, -74.05));
    let (lat, lon) = (
        (AROUND[0].0 + 40.0) / 2.0,
        (AROUND[0].1 + AROUND[2].1) / 2.0,
    );
    assert!(!in_rings(&c.coverage, lat, lon));
}

#[test]
fn attributes_by_acronym() {
    let c = cell();
    let f = feature(&c, "BOYLAT");
    assert!(matches!(f.prim, Prim::Point));
    assert_eq!(f.attrs["COLOUR"], "3");
    assert_eq!(f.attrs["CATLAM"], "1");
    assert_eq!(f.attrs["NOBJNM"], "Bouée");
    assert_eq!(f.scamin, Some(22_000));
    let Geometry::Point(p) = f.geometry else {
        panic!("BOYLAT is not a point");
    };
    assert!(close(p, BUOY));
    assert!(close(
        LatLon {
            lat: f.bounds.south,
            lon: f.bounds.west
        },
        BUOY
    ));
    assert_eq!(feature(&c, "DEPARE").scamin, None);
}

#[test]
fn national_attributes_in_ucs2() {
    let c = open(CellSpec {
        nall: 2,
        ..CellSpec::default()
    });
    assert_eq!(feature(&c, "BOYLAT").attrs["NOBJNM"], "Bouée");
}

#[test]
fn unknown_codes_keep_their_number_and_no_geometry_is_skipped() {
    let c = cell();
    let f = feature(&c, &UNKNOWN_CLASS.to_string());
    assert_eq!(f.attrs[&UNKNOWN_ATTR.to_string()], "x");
    assert!(c.features.iter().all(|f| f.class != "C_AGGR"));
    assert_eq!(c.features.len(), 7);
}

/// A part as written: its points (lat, lon) and QUAPOS.
type WantPart<'a> = (&'a [(f64, f64)], Option<u8>);

/// Whether the parts are `want`, in order.
fn same_points(parts: &[StrokePart], want: &[WantPart]) -> bool {
    parts.len() == want.len()
        && parts.iter().zip(want).all(|(p, (pts, q))| {
            p.quapos == *q
                && p.points.len() == pts.len()
                && p.points.iter().zip(pts.iter()).all(|(a, b)| close(*a, *b))
        })
}

/// Whether any part steps straight between `a` and `b` (either way).
fn has_segment(parts: &[StrokePart], a: (f64, f64), b: (f64, f64)) -> bool {
    parts.iter().any(|p| {
        p.points
            .windows(2)
            .any(|w| (close(w[0], a) && close(w[1], b)) || (close(w[0], b) && close(w[1], a)))
    })
}

#[test]
fn plain_features_have_no_strokes() {
    // DEPCNT's edge is its own, with no QUAPOS: the geometry is stroked.
    let c = cell();
    assert!(feature(&c, "DEPCNT").strokes.is_none());
}

#[test]
fn shared_edges_carry_their_ids() {
    // COALNE runs along edges 2 and 3 (NW to NE to SE), which DEPARE and
    // M_COVR use too.
    let c = open(CellSpec {
        coastline: true,
        ..CellSpec::default()
    });
    let f = feature(&c, "COALNE");
    let strokes = f.strokes.as_ref().expect("COALNE has strokes");
    assert!(
        same_points(strokes, &[(&[SQUARE[1], SQUARE[2], SQUARE[3]], None)]),
        "{strokes:?}"
    );
    assert_eq!(
        strokes[0].shared,
        [
            EdgeSpan {
                id: 2,
                first: 0,
                last: 1
            },
            EdgeSpan {
                id: 3,
                first: 1,
                last: 2
            }
        ]
    );
    // DEPARE shares its hole (edge 5) with LNDARE and its sides with
    // M_COVR and COALNE: every edge is shared.
    let d = feature(&c, "DEPARE");
    let mut ids: Vec<u32> = d
        .strokes
        .iter()
        .flatten()
        .flat_map(|p| p.shared.iter().map(|e| e.id))
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    // Each span covers its edge's points.
    for part in d.strokes.iter().flatten() {
        for e in &part.shared {
            assert!(e.first < e.last && (e.last as usize) < part.points.len());
        }
    }
}

#[test]
fn area_skips_cell_limit_edges() {
    // Edge 1 is the square's west side, SW to NW.
    let c = open(CellSpec {
        cell_limit_edge: Some(1),
        ..CellSpec::default()
    });
    let f = feature(&c, "DEPARE");
    let strokes = f.strokes.as_ref().expect("DEPARE has strokes");
    assert!(!has_segment(strokes, SQUARE[0], SQUARE[1]), "{strokes:?}");
    // The other three sides, joined, and the hole.
    assert!(strokes.iter().all(|p| p.quapos.is_none()));
    let sides = [SQUARE[1], SQUARE[2], SQUARE[3], SQUARE[0]];
    assert!(
        strokes
            .iter()
            .any(|p| same_points(std::slice::from_ref(p), &[(&sides, None)])),
        "{strokes:?}"
    );
    assert!(has_segment(strokes, HOLE[0], HOLE[1]));
    assert_eq!(strokes.len(), 2);
    // The fill rings are unchanged.
    let Geometry::Area(rings) = &f.geometry else {
        panic!("DEPARE is not an area");
    };
    assert!(same_ring(&rings[0], &SQUARE));
    assert!(same_ring(&rings[1], &HOLE));
    // M_COVR uses the same edge without USAG 3: all four sides.
    let cover = feature(&c, "M_COVR");
    let cover = cover.strokes.as_ref().expect("M_COVR shares its edges");
    assert!(has_segment(cover, SQUARE[0], SQUARE[1]), "{cover:?}");
}

#[test]
fn masked_edge_not_stroked() {
    // DEPARE's first pointer, the hole's edge, has MASK 1; edge 1's VRPT
    // pointers have MASK 1 too, which masks nothing.
    let c = open(CellSpec {
        marked_pointers: true,
        ..CellSpec::default()
    });
    let f = feature(&c, "DEPARE");
    let strokes = f.strokes.as_ref().expect("DEPARE has strokes");
    assert_eq!(strokes.len(), 1, "{strokes:?}");
    assert!(same_ring(&strokes[0].points, &SQUARE), "{strokes:?}");
    let Geometry::Area(rings) = &f.geometry else {
        panic!("DEPARE is not an area");
    };
    assert_eq!(rings.len(), 2);
    // LNDARE uses the hole's edge without MASK.
    let land = feature(&c, "LNDARE");
    let land = land.strokes.as_ref().expect("LNDARE shares its edge");
    assert!(has_segment(land, HOLE[0], HOLE[1]), "{land:?}");
}

#[test]
fn edge_quapos_reaches_parts() {
    let c = open(CellSpec {
        coastline: true,
        edge_quapos: vec![(2, 4)],
        ..CellSpec::default()
    });
    let f = feature(&c, "COALNE");
    let Geometry::Line(parts) = &f.geometry else {
        panic!("COALNE is not a line");
    };
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].len(), 3);
    assert!(!f.attrs.contains_key("QUAPOS"));
    let strokes = f.strokes.as_ref().expect("COALNE has strokes");
    assert!(
        same_points(
            strokes,
            &[
                (&[SQUARE[1], SQUARE[2]], Some(4)),
                (&[SQUARE[2], SQUARE[3]], None)
            ]
        ),
        "{strokes:?}"
    );
}

#[test]
fn truncated_cell_is_corrupt_not_panic() {
    let bytes = cell_bytes(&CellSpec::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("HALF.000");
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    assert!(matches!(S57Cell::open(&path), Err(S57Error::Corrupt(_))));
    // No prefix panics. (One ending on a record boundary may still be a
    // valid, smaller cell.)
    for n in (0..bytes.len()).step_by(7) {
        std::fs::write(&path, &bytes[..n]).unwrap();
        let _ = S57Cell::open(&path);
    }
}

#[test]
fn not_s57_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("TEXT.000");
    std::fs::write(&path, b"this is not a chart at all, just some text").unwrap();
    assert!(matches!(S57Cell::open(&path), Err(S57Error::Corrupt(_))));
}

fn find_cells(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            find_cells(&p, out);
        } else if p.extension().is_some_and(|x| x == "000") {
            out.push(p);
        }
    }
}

#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn real_cells_open() {
    let Some(dir) = std::env::var_os("DHRUVA_TEST_ENC") else {
        eprintln!("DHRUVA_TEST_ENC not set; skipping");
        return;
    };
    let mut cells = Vec::new();
    find_cells(Path::new(&dir), &mut cells);
    cells.sort();
    assert!(!cells.is_empty(), "no *.000 cells under {dir:?}");
    for p in cells {
        let t = std::time::Instant::now();
        let c = S57Cell::open(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let count = |prim: fn(&Prim) -> bool| c.features.iter().filter(|f| prim(&f.prim)).count();
        println!(
            "{}: edition {} update {} scale 1:{} features {} (points {}, lines {}, areas {}), \
             coverage rings {}, bounds {:?}, {:?}",
            c.name,
            c.edition,
            c.update,
            c.compilation_scale,
            c.features.len(),
            count(|p| matches!(p, Prim::Point)),
            count(|p| matches!(p, Prim::Line)),
            count(|p| matches!(p, Prim::Area)),
            c.coverage.len(),
            c.bounds,
            t.elapsed(),
        );
        let with_strokes: Vec<&Vec<StrokePart>> = c
            .features
            .iter()
            .filter_map(|f| f.strokes.as_ref())
            .collect();
        let parts: usize = with_strokes.iter().map(|s| s.len()).sum();
        let quapos = with_strokes
            .iter()
            .flat_map(|s| s.iter())
            .filter(|p| p.quapos.is_some())
            .count();
        println!(
            "{}: {} features with strokes, {parts} parts, {quapos} with QUAPOS",
            c.name,
            with_strokes.len()
        );
        assert!(!c.features.is_empty(), "{}: no features", p.display());
        assert!(!c.coverage.is_empty(), "{}: no coverage", p.display());
        assert!(c.bounds.north > c.bounds.south && c.bounds.lon_span_deg() > 0.0);
    }
}

// Cells across 180°.

/// The test square moved to lon 179.95 .. -179.95, lat about -17.
fn across_180() -> CellSpec {
    CellSpec {
        shift_deg: (-57.0, 253.95),
        ..CellSpec::default()
    }
}

fn unwrapped_span_deg(points: &[LatLon]) -> f64 {
    let pts = unwrap_lons(points, points[0].lon);
    let lo = pts.iter().map(|p| p.lon).fold(f64::MAX, f64::min);
    let hi = pts.iter().map(|p| p.lon).fold(f64::MIN, f64::max);
    hi - lo
}

fn bbox(south: f64, west: f64, north: f64, east: f64) -> Bounds {
    Bounds {
        south,
        west,
        north,
        east,
    }
}

#[test]
fn cell_across_180_reads() {
    let c = open(across_180());
    assert!(c.bounds.west > c.bounds.east, "{:?}", c.bounds);
    assert!(c.bounds.lon_span_deg() < 1.0, "{:?}", c.bounds);
    let Geometry::Area(rings) = &feature(&c, "DEPARE").geometry else {
        panic!("DEPARE is not an area");
    };
    // Points keep their sign: some east of 179, some west of -179.
    let pts: Vec<&LatLon> = rings.iter().flatten().collect();
    assert!(pts.iter().any(|p| p.lon > 179.0));
    assert!(pts.iter().any(|p| p.lon < -179.0));
    assert!(pts.iter().all(|p| p.lon.abs() > 179.0));
    // Found from both sides of 180.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("DH5TEST1.000");
    write_cell(&path, across_180());
    let prepared = dhruva_s57::open_prepared(&path, dir.path()).unwrap();
    for q in [
        bbox(-16.99, 179.96, -16.95, 179.99),
        bbox(-16.99, -179.99, -16.95, -179.96),
    ] {
        assert!(
            prepared.features_in(&q).any(|f| f.class == "DEPARE"),
            "{q:?}"
        );
    }
}

#[test]
fn cell_across_180_without_coverage_has_wrapped_bounds() {
    let c = open(CellSpec {
        no_coverage: true,
        ..across_180()
    });
    assert!(c.coverage.is_empty());
    assert!(c.bounds.west > c.bounds.east, "{:?}", c.bounds);
    assert!(c.bounds.lon_span_deg() < 1.0, "{:?}", c.bounds);
}

#[test]
fn no_coverage_area_across_180_cuts_coverage() {
    let c = open(CellSpec {
        no_coverage_area: true,
        ..across_180()
    });
    // The square's ring and the CATCOV 2 ring.
    assert_eq!(c.coverage.len(), 2);
}

/// Opens a cell whose coverage is `ring`, which is too wide for a ring.
fn wide_cell(ring: Vec<(f64, f64)>) -> S57Cell {
    open(CellSpec {
        coverage_override: Some(ring),
        ..CellSpec::default()
    })
}

fn assert_covers_nothing(c: &S57Cell) {
    assert!(c.covers_nothing);
    assert!(c.coverage.is_empty(), "{:?}", c.coverage);
    assert_eq!((c.bounds.west, c.bounds.east), (-180.0, 180.0));
    assert!(c.bounds.south <= c.bounds.north);
    assert!(!c.features.is_empty());
}

#[test]
fn cell_wrapping_world_opens_and_covers_nothing() {
    let c = wide_cell(vec![
        (10.0, -170.0),
        (10.0, -50.0),
        (11.0, 70.0),
        (10.0, -170.0),
    ]);
    assert_covers_nothing(&c);
    assert!(
        c.bounds.south <= 10.0 && c.bounds.north >= 11.0,
        "{:?}",
        c.bounds
    );
    assert!(!cell().covers_nothing);
}

#[test]
fn cell_spanning_half_the_world_opens_and_covers_nothing() {
    // Closed, but 240 degrees wide.
    let c = wide_cell(vec![
        (10.0, -120.0),
        (11.0, -60.0),
        (11.0, 0.0),
        (11.0, 60.0),
        (10.0, 120.0),
        (10.0, 60.0),
        (10.0, 0.0),
        (10.0, -60.0),
        (10.0, -120.0),
    ]);
    assert_covers_nothing(&c);
}

#[test]
fn wide_feature_is_dropped() {
    let c = open(CellSpec {
        wide_line: Some(vec![
            (10.0, -170.0),
            (10.0, -50.0),
            (10.0, 70.0),
            (10.0, 150.0),
        ]),
        ..CellSpec::default()
    });
    assert!(!c.features.is_empty());
    for f in &c.features {
        let pts: Vec<LatLon> = match &f.geometry {
            Geometry::Point(p) => vec![*p],
            Geometry::Soundings(s) => s.iter().map(|(p, _)| *p).collect(),
            Geometry::Line(parts) | Geometry::Area(parts) => {
                parts.iter().flatten().copied().collect()
            }
        };
        assert!(unwrapped_span_deg(&pts) < 180.0, "{}", f.class);
    }
    // The line is gone; the coastline class is not otherwise in the cell.
    assert!(c.features.iter().all(|f| f.class != "COALNE"));
}

fn bare_cell(source: CellSource, compilation_scale: u32) -> S57Cell {
    let mut c = open(CellSpec::default());
    c.source = source;
    c.compilation_scale = compilation_scale;
    c
}

#[test]
fn rank_scale_of_cm93_is_below_every_chart() {
    let cm93 = bare_cell(CellSource::Cm93, 7_500);
    assert_eq!(cm93.rank_scale(), u32::MAX - 1);
    let s57 = bare_cell(CellSource::S57, 0);
    assert_eq!(s57.rank_scale(), S57Cell::NO_SCALE);
    assert_eq!(bare_cell(CellSource::S57, 22_000).rank_scale(), 22_000);
    const { assert!(PACK_OVER_CM93_RANK > S57Cell::NO_SCALE) };
    const { assert!(PACK_OVER_CM93_RANK < CM93_RANK) };
}

#[test]
fn s57_cells_read_as_s57_with_no_areas() {
    let c = cell();
    assert_eq!(c.source, CellSource::S57);
    assert!(c.areas.is_empty());
    assert!(!c.features.is_empty());
    assert!(c.features.iter().all(|f| f.area.is_none()));
}
