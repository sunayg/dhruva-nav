// SPDX-License-Identifier: GPL-3.0-or-later

//! Pick: the objects drawn under a point.

// The S-57 test cell writer of dhruva-s57, shared rather than copied.
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use dhruva_core::{Bounds, LatLon, TileId, lonlat_to_world_px, world_px_to_lonlat};
use dhruva_s52::{
    DisplayCategory, LOGICAL_PX_PER_MM, Library, PickRequest, Picked, RasterClip, S52Settings,
    pick, select_lookup, view_scale,
};
use dhruva_s57::{CellSource, Feature, Geometry, PreparedCell, Prim, S57Cell, open_prepared};
use s57_writer::{BUOY, CellSpec, HOLE, SOUNDINGS, write_cell};
use std::collections::BTreeMap;

fn lib() -> &'static Library {
    Library::builtin()
}

fn ll(lat: f64, lon: f64) -> LatLon {
    LatLon { lat, lon }
}

/// `p` moved `dx_px` world pixels east at integer zoom `z`.
fn east_px(p: LatLon, dx_px: f64, z: u8) -> LatLon {
    let (x, y) = lonlat_to_world_px(p, z);
    world_px_to_lonlat(x + dx_px, y, z)
}

fn request(at: LatLon, zoom: f64) -> PickRequest {
    PickRequest {
        at,
        zoom,
        radius_px: 20.0,
        px_per_mm: LOGICAL_PX_PER_MM,
        settings: S52Settings::default(),
        clip_out: Vec::new(),
        cell_scales: Vec::new(),
        cell_ranks: Vec::new(),
    }
}

struct Written {
    _dir: tempfile::TempDir,
    cell: PreparedCell,
}

/// The writer's cell, opened through the prepared-cell path.
fn written(spec: CellSpec) -> Written {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("{}.000", spec.name));
    write_cell(&path, spec);
    let cell = open_prepared(&path, &dir.path().join("cache")).unwrap();
    Written { _dir: dir, cell }
}

fn bounds_of(points: &[LatLon]) -> Bounds {
    let mut b = Bounds {
        south: f64::MAX,
        west: f64::MAX,
        north: f64::MIN,
        east: f64::MIN,
    };
    for p in points {
        b.south = b.south.min(p.lat);
        b.north = b.north.max(p.lat);
        b.west = b.west.min(p.lon);
        b.east = b.east.max(p.lon);
    }
    b
}

fn feature(class: &str, geometry: Geometry, attrs: &[(&str, &str)]) -> Feature {
    let (prim, points): (Prim, Vec<LatLon>) = match &geometry {
        Geometry::Point(p) => (Prim::Point, vec![*p]),
        Geometry::Soundings(s) => (Prim::Point, s.iter().map(|(p, _)| *p).collect()),
        Geometry::Line(l) => (Prim::Line, l.concat()),
        Geometry::Area(a) => (Prim::Area, a.concat()),
    };
    Feature {
        class: class.to_string(),
        prim,
        attrs: attrs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        bounds: bounds_of(&points),
        geometry,
        scamin: None,
        strokes: None,
        area: None,
    }
}

/// A cell built by hand, covering `coverage` (one closed ring).
fn hand_cell(scale: u32, coverage: Vec<LatLon>, features: Vec<Feature>) -> PreparedCell {
    PreparedCell::new(S57Cell {
        name: "DH5HAND1".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: scale,
        bounds: bounds_of(&coverage),
        coverage: vec![coverage],
        features,
        covers_nothing: false,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    })
}

/// A clockwise square ring around `c`, `half` degrees each way.
fn square(c: LatLon, half: f64) -> Vec<LatLon> {
    vec![
        ll(c.lat - half, c.lon - half),
        ll(c.lat + half, c.lon - half),
        ll(c.lat + half, c.lon + half),
        ll(c.lat - half, c.lon + half),
        ll(c.lat - half, c.lon - half),
    ]
}

fn buoy(at: LatLon) -> Feature {
    feature(
        "BOYLAT",
        Geometry::Point(at),
        &[("CATLAM", "1"), ("COLOUR", "3")],
    )
}

/// The classes picked, in order.
fn classes(cells: &[&PreparedCell], picked: &[Picked]) -> Vec<String> {
    picked
        .iter()
        .map(|p| cells[p.cell].cell.features[p.feature].class.clone())
        .collect()
}

#[test]
fn pick_point_within_radius() {
    let at = ll(40.05, -73.95);
    let cell = hand_cell(10_000, square(at, 0.05), vec![buoy(at)]);
    let cells = [&cell];
    let got = |p: LatLon, zoom: f64| classes(&cells, &pick(&cells, &request(p, zoom), lib()));
    assert_eq!(got(east_px(at, 10.0, 16), 16.0), ["BOYLAT"]);
    assert!(got(east_px(at, 30.0, 16), 16.0).is_empty());
    // Distances are pixels at the fractional zoom: 16 px at zoom 16 is
    // 16 × √2 ≈ 22.6 px at zoom 16.5.
    assert_eq!(got(east_px(at, 16.0, 16), 16.0), ["BOYLAT"]);
    assert!(got(east_px(at, 16.0, 16), 16.5).is_empty());
    let p = pick(&cells, &request(at, 16.0), lib());
    assert_eq!(
        p,
        [Picked {
            cell: 0,
            feature: 0,
            depth_m: None
        }]
    );
}

#[test]
fn pick_area_containing_point() {
    // The writer's DEPARE has a hole (HOLE), with an LNDARE in it.
    let w = written(CellSpec::default());
    let cells = [&w.cell];
    let got = |p: LatLon| classes(&cells, &pick(&cells, &request(p, 14.0), lib()));
    let open_water = got(ll(40.09, -73.99));
    assert!(open_water.contains(&"DEPARE".to_string()), "{open_water:?}");
    let hole = ll((HOLE[0].0 + HOLE[2].0) / 2.0, (HOLE[0].1 + HOLE[2].1) / 2.0);
    let in_hole = got(hole);
    assert!(!in_hole.contains(&"DEPARE".to_string()), "{in_hole:?}");
    assert!(in_hole.contains(&"LNDARE".to_string()), "{in_hole:?}");
    // Outside the cell: nothing.
    assert!(got(ll(40.2, -73.95)).is_empty());
}

#[test]
fn pick_orders_points_lines_areas() {
    let at = ll(40.05, -73.95);
    let pile = feature("PILPNT", Geometry::Point(at), &[]);
    let lateral = buoy(at);
    let (lp, bp) = (
        select_lookup(&pile, lib()).unwrap().priority,
        select_lookup(&lateral, lib()).unwrap().priority,
    );
    assert!(bp > lp, "BOYLAT {bp}, PILPNT {lp}");
    // File order: area, line, low point, high point.
    let features = vec![
        feature(
            "DEPARE",
            Geometry::Area(vec![square(at, 0.01)]),
            &[("DRVAL1", "5"), ("DRVAL2", "10")],
        ),
        feature(
            "DEPCNT",
            Geometry::Line(vec![vec![ll(40.04, -73.95), ll(40.06, -73.95)]]),
            &[("VALDCO", "5")],
        ),
        pile,
        lateral,
    ];
    let cell = hand_cell(10_000, square(at, 0.05), features);
    let cells = [&cell];
    let p = pick(&cells, &request(at, 16.0), lib());
    assert_eq!(
        classes(&cells, &p),
        ["BOYLAT", "PILPNT", "DEPCNT", "DEPARE"]
    );
    assert_eq!(
        p.iter().map(|p| p.feature).collect::<Vec<_>>(),
        [3, 2, 1, 0]
    );
    // A line counts within the radius of its segments.
    let near_line = east_px(at, 10.0, 16);
    let p = pick(&cells, &request(near_line, 16.0), lib());
    assert_eq!(
        classes(&cells, &p),
        ["BOYLAT", "PILPNT", "DEPCNT", "DEPARE"]
    );
    let off_line = east_px(at, 30.0, 16);
    let p = pick(&cells, &request(off_line, 16.0), lib());
    assert_eq!(classes(&cells, &p), ["DEPARE"]);
}

#[test]
fn pick_uses_finest_cell_at_point() {
    let c = ll(40.05, -73.95);
    let inside = c;
    let outside = ll(40.12, -73.95);
    let coarse = hand_cell(50_000, square(c, 0.1), vec![buoy(inside), buoy(outside)]);
    let fine = hand_cell(10_000, square(c, 0.02), vec![buoy(inside)]);
    let cells = [&coarse, &fine];
    let at = |p: LatLon| pick(&cells, &request(p, 16.0), lib());
    assert_eq!(
        at(inside),
        [Picked {
            cell: 1,
            feature: 0,
            depth_m: None
        }]
    );
    assert_eq!(
        at(outside),
        [Picked {
            cell: 0,
            feature: 1,
            depth_m: None
        }]
    );
    // Nowhere covered: nothing.
    assert!(at(ll(41.0, -73.95)).is_empty());
}

#[test]
fn pick_under_finer_raster_is_empty() {
    let at = ll(40.05, -73.95);
    let cell = hand_cell(50_000, square(at, 0.05), vec![buoy(at)]);
    let cells = [&cell];
    let with_raster = |scale: u32| {
        let req = PickRequest {
            clip_out: vec![RasterClip {
                rank: 0,
                scale,
                chart_scale: scale,
                rough: false,
                rings: vec![square(at, 0.01)],
            }],
            ..request(at, 16.0)
        };
        pick(&cells, &req, lib())
    };
    // A finer raster wins there: the cell is not drawn.
    assert!(with_raster(10_000).is_empty());
    // A coarser raster does not.
    assert_eq!(with_raster(100_000).len(), 1);
    // Outside the finer raster the cell shows.
    let req = PickRequest {
        clip_out: vec![RasterClip {
            rank: 0,
            scale: 10_000,
            chart_scale: 10_000,
            rough: false,
            rings: vec![square(ll(40.08, -73.95), 0.01)],
        }],
        ..request(at, 16.0)
    };
    assert_eq!(pick(&cells, &req, lib()).len(), 1);
}

#[test]
fn pick_respects_scamin_and_category() {
    // The writer's buoy has SCAMIN 22 000: hidden at zoom 13, shown at 17.
    let w = written(CellSpec::default());
    let cells = [&w.cell];
    let buoy_at = ll(BUOY.0, BUOY.1);
    let has_buoy = |zoom: f64| {
        classes(&cells, &pick(&cells, &request(buoy_at, zoom), lib()))
            .contains(&"BOYLAT".to_string())
    };
    assert!(!has_buoy(13.0));
    assert!(has_buoy(17.0));

    // A seabed area point is in the Other category: not drawn, not
    // listed, under the default Standard.
    let at = ll(40.05, -73.95);
    let seabed = feature("SBDARE", Geometry::Point(at), &[("NATSUR", "4")]);
    assert_eq!(
        select_lookup(&seabed, lib()).unwrap().category,
        DisplayCategory::Other
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![seabed]);
    let cells = [&cell];
    assert!(pick(&cells, &request(at, 16.0), lib()).is_empty());
    let other = PickRequest {
        settings: S52Settings {
            category: DisplayCategory::Other,
            ..S52Settings::default()
        },
        ..request(at, 16.0)
    };
    assert_eq!(classes(&cells, &pick(&cells, &other, lib())), ["SBDARE"]);
}

#[test]
fn pick_sounding_reports_depth() {
    let w = written(CellSpec::default());
    let cells = [&w.cell];
    let (lat, lon, depth_m) = SOUNDINGS[1];
    let at = east_px(ll(lat, lon), 5.0, 17);
    // Soundings are in the Other category: not drawn, not listed, under
    // the default Standard.
    let standard = pick(&cells, &request(at, 17.0), lib());
    assert!(!classes(&cells, &standard).contains(&"SOUNDG".to_string()));
    let req = PickRequest {
        settings: S52Settings {
            category: DisplayCategory::Other,
            ..S52Settings::default()
        },
        ..request(at, 17.0)
    };
    // With depth numbers on, a tap finds them below All too.
    let numbers = PickRequest {
        settings: S52Settings {
            show_soundings: true,
            ..S52Settings::default()
        },
        ..request(at, 17.0)
    };
    let found = pick(&cells, &numbers, lib());
    assert!(classes(&cells, &found).contains(&"SOUNDG".to_string()));
    let p = pick(&cells, &req, lib());
    let sounding = p
        .iter()
        .find(|p| cells[p.cell].cell.features[p.feature].class == "SOUNDG")
        .expect("sounding picked");
    assert_eq!(sounding.depth_m, Some(depth_m));
    // Soundings are points: before the depth area.
    assert_eq!(
        classes(&cells, &p).first().map(String::as_str),
        Some("SOUNDG")
    );
    // Other features have no depth.
    assert!(
        p.iter()
            .filter(|p| cells[p.cell].cell.features[p.feature].class != "SOUNDG")
            .all(|p| p.depth_m.is_none())
    );
}

#[test]
fn pick_lists_at_most_50() {
    let at = ll(40.05, -73.95);
    let cell = hand_cell(
        10_000,
        square(at, 0.05),
        (0..80).map(|_| buoy(at)).collect(),
    );
    let cells = [&cell];
    let p = pick(&cells, &request(at, 16.0), lib());
    assert_eq!(p.len(), 50);
    // Same priority: file order.
    assert_eq!(p[0].feature, 0);
    assert_eq!(p[49].feature, 49);
}

/// The real cells of `DHRUVA_TEST_ENC`: a pick at the middle of each
/// cell's bounds at zoom 14 lists at least one object.
#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn real_pick_lists_objects() {
    let dir = std::path::PathBuf::from(std::env::var("DHRUVA_TEST_ENC").unwrap());
    let cache = tempfile::tempdir().unwrap();
    let mut files: Vec<std::path::PathBuf> = walk(&dir)
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "000"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no .000 files in {}", dir.display());
    for path in files {
        let cell = open_prepared(&path, cache.path()).unwrap();
        let b = cell.cell.bounds;
        let at = ll((b.south + b.north) / 2.0, (b.west + b.east) / 2.0);
        let cells = [&cell];
        let p = pick(&cells, &request(at, 14.0), lib());
        assert!(!p.is_empty(), "{}: nothing at {at:?}", path.display());
    }
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn pick_cell_without_coverage_uses_bounds() {
    // Ruling R7a: a cell with no coverage covers its bounds rectangle, as
    // the chart catalogue and the builder treat it.
    let c = ll(40.05, -73.95);
    let outside = ll(40.12, -73.95);
    let coarse = hand_cell(50_000, square(c, 0.1), vec![buoy(c), buoy(outside)]);
    let mut fine = hand_cell(10_000, square(c, 0.02), vec![buoy(c)]);
    fine.cell.coverage.clear();
    let cells = [&coarse, &fine];
    let at = |p: LatLon| pick(&cells, &request(p, 16.0), lib());
    // Inside the fine cell's bounds: the fine cell.
    assert_eq!(
        at(c),
        [Picked {
            cell: 1,
            feature: 0,
            depth_m: None
        }]
    );
    // Outside them: the coarse cell.
    assert_eq!(
        at(outside),
        [Picked {
            cell: 0,
            feature: 1,
            depth_m: None
        }]
    );
    // Alone, outside its bounds: nothing.
    let alone = [&fine];
    assert!(pick(&alone, &request(outside, 16.0), lib()).is_empty());
}

/// The tile at zoom `z` that holds `p`.
fn tile_at(p: LatLon, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(p, z);
    TileId {
        z,
        x: (x / 256.0).floor() as u32,
        y: (y / 256.0).floor() as u32,
    }
}

#[test]
fn pick_uses_layer_tile_zoom() {
    // Ruling R7b: the vector layer draws tiles at round(zoom), so pick
    // decides SCAMIN at that zoom. The writer's buoy (SCAMIN 22 000) is
    // hidden at tile zoom n and shown at n + 1.
    let w = written(CellSpec::default());
    let cells = [&w.cell];
    let buoy_at = ll(BUOY.0, BUOY.1);
    let n = (0..22u8)
        .find(|&z| {
            view_scale(tile_at(buoy_at, z), LOGICAL_PX_PER_MM) > 22_000.0
                && view_scale(tile_at(buoy_at, z + 1), LOGICAL_PX_PER_MM) < 22_000.0
        })
        .expect("a zoom where SCAMIN switches");
    let has_buoy = |zoom: f64| {
        classes(&cells, &pick(&cells, &request(buoy_at, zoom), lib()))
            .contains(&"BOYLAT".to_string())
    };
    let n = f64::from(n);
    assert!(!has_buoy(n));
    assert!(!has_buoy(n + 0.4));
    assert!(has_buoy(n + 0.6), "drawn at tile zoom {}", n + 1.0);
    assert!(has_buoy(n + 1.0));
}

#[test]
fn pick_across_180_both_sides() {
    let ring = vec![
        ll(-17.0, 179.9),
        ll(-16.0, 179.9),
        ll(-16.0, -179.9),
        ll(-17.0, -179.9),
        ll(-17.0, 179.9),
    ];
    let b = Bounds {
        south: -17.0,
        west: 179.9,
        north: -16.0,
        east: -179.9,
    };
    let mut depare = feature(
        "DEPARE",
        Geometry::Area(vec![ring.clone()]),
        &[("DRVAL1", "5"), ("DRVAL2", "10")],
    );
    depare.bounds = b;
    let cell = PreparedCell::new(S57Cell {
        name: "DH5ACROS".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 10_000,
        bounds: b,
        coverage: vec![ring],
        features: vec![depare],
        covers_nothing: false,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    });
    let cells = [&cell];
    for zoom in [0.0, 1.0, 2.0, 12.0] {
        for lon in [179.95, -179.95] {
            let got = classes(&cells, &pick(&cells, &request(ll(-16.5, lon), zoom), lib()));
            assert_eq!(got, ["DEPARE"], "at lon {lon}, zoom {zoom}");
        }
        // Outside the box on either side: nothing.
        for lon in [179.8, -179.8, 0.0] {
            let got = classes(&cells, &pick(&cells, &request(ll(-16.5, lon), zoom), lib()));
            assert!(got.is_empty(), "at lon {lon}, zoom {zoom}: {got:?}");
        }
    }
}

fn depare_box(west: f64, east: f64) -> Feature {
    let ring = vec![
        ll(-17.0, west),
        ll(-16.0, west),
        ll(-16.0, east),
        ll(-17.0, east),
        ll(-17.0, west),
    ];
    feature(
        "DEPARE",
        Geometry::Area(vec![ring]),
        &[("DRVAL1", "5"), ("DRVAL2", "10")],
    )
}

fn cell_without_coverage(b: Bounds, covers_nothing: bool, features: Vec<Feature>) -> PreparedCell {
    PreparedCell::new(S57Cell {
        name: "DH5WIDE4".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 10_000,
        bounds: b,
        coverage: Vec::new(),
        covers_nothing,
        features,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    })
}

#[test]
fn pick_in_a_covers_nothing_cell() {
    let b = Bounds {
        south: -18.0,
        west: -180.0,
        north: -15.0,
        east: 180.0,
    };
    let mut near_180 = depare_box(179.9, -179.9);
    near_180.bounds = Bounds {
        south: -17.0,
        west: 179.9,
        north: -16.0,
        east: -179.9,
    };
    let cell = cell_without_coverage(b, true, vec![near_180, depare_box(-10.0, 10.0)]);
    let cells = [&cell];
    for (lon, want) in [(179.95, 1), (-179.95, 1), (0.0, 1), (90.0, 0)] {
        let got = classes(&cells, &pick(&cells, &request(ll(-16.5, lon), 10.0), lib()));
        assert_eq!(got.len(), want, "at lon {lon}: {got:?}");
    }
    // Outside its latitude band nothing is covered.
    assert!(classes(&cells, &pick(&cells, &request(ll(-30.0, 0.0), 10.0), lib())).is_empty());
}

#[test]
fn pick_in_a_cell_with_wide_bounds_and_no_coverage() {
    // Bounds -170..170 (not across 180) are 340 degrees wide.
    let b = Bounds {
        south: -18.0,
        west: -170.0,
        north: -15.0,
        east: 170.0,
    };
    let cell = cell_without_coverage(b, false, vec![depare_box(-10.0, 10.0)]);
    let cells = [&cell];
    let got = |lon: f64| classes(&cells, &pick(&cells, &request(ll(-16.5, lon), 10.0), lib()));
    assert_eq!(got(0.0), ["DEPARE"]);
    assert!(got(175.0).is_empty());
    assert!(got(-175.0).is_empty());
}

/// A CM93 cell (scale 1:7500) by hand.
fn cm93_cell(coverage: Vec<LatLon>, features: Vec<Feature>) -> PreparedCell {
    PreparedCell::new(S57Cell {
        name: "CM93TEST".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 7_500,
        bounds: bounds_of(&coverage),
        coverage: vec![coverage],
        features,
        covers_nothing: false,
        update_issues: Vec::new(),
        source: CellSource::Cm93,
        areas: Vec::new(),
    })
}

#[test]
fn pick_enc_over_cm93_returns_enc() {
    let at = ll(40.05, -73.95);
    let cm93 = cm93_cell(square(at, 0.05), vec![buoy(at)]);
    let enc = hand_cell(50_000, square(at, 0.05), vec![buoy(at)]);
    let cells = [&cm93, &enc];
    let got = pick(&cells, &request(at, 16.0), lib());
    assert!(!got.is_empty());
    assert!(got.iter().all(|p| p.cell == 1), "{got:?}");
    // Where only CM93 reaches, it answers.
    let cm93_only = ll(40.09, -73.95);
    let enc = hand_cell(50_000, square(at, 0.01), vec![buoy(at)]);
    let cm93 = cm93_cell(square(at, 0.05), vec![buoy(cm93_only)]);
    let got = pick(&[&cm93, &enc], &request(cm93_only, 16.0), lib());
    assert!(
        !got.is_empty() && got.iter().all(|p| p.cell == 0),
        "{got:?}"
    );
}

#[test]
fn pick_under_kap_returns_nothing_from_cm93() {
    let at = ll(40.05, -73.95);
    let cell = cm93_cell(square(at, 0.05), vec![buoy(at)]);
    let with_raster = |scale: u32| {
        let req = PickRequest {
            clip_out: vec![RasterClip {
                rank: 0,
                scale,
                chart_scale: scale,
                rough: false,
                rings: vec![square(at, 0.01)],
            }],
            ..request(at, 16.0)
        };
        pick(&[&cell], &req, lib())
    };
    // A KAP of 1:1 000 000 still wins over CM93.
    assert!(with_raster(1_000_000).is_empty());
    // A pack over CM93 wins too.
    assert!(with_raster(dhruva_s57::PACK_OVER_CM93_RANK).is_empty());
    // No raster: the buoy answers.
    let req = request(at, 16.0);
    assert_eq!(pick(&[&cell], &req, lib()).len(), 1);
}

#[test]
fn pick_under_a_too_rough_kap_asks_the_finer_cm93_cell() {
    let at = ll(40.05, -73.95);
    let cell = cm93_cell(square(at, 0.05), vec![buoy(at)]);
    let picked_in = |scale: u32, rank: u32, cell_rank: u32| {
        let req = PickRequest {
            clip_out: vec![RasterClip {
                rank,
                scale,
                chart_scale: scale,
                rough: true,
                rings: vec![square(at, 0.01)],
            }],
            cell_scales: vec![50_000],
            cell_ranks: vec![cell_rank],
            ..request(at, 16.0)
        };
        pick(&[&cell], &req, lib()).len()
    };
    let picked = |scale: u32, rank: u32| picked_in(scale, rank, u32::MAX);
    // Coarser than the cell: the cell is drawn, so it answers.
    assert_eq!(picked(1_000_000, u32::MAX), 1);
    // Finer: the KAP is drawn.
    assert_eq!(picked(20_000, u32::MAX), 0);
    // In a saved folder order the KAP's place wins.
    assert_eq!(picked(1_000_000, 0), 0);
    // As in the draw: in the cell's own folder the rule holds, and a
    // folder below the cell's never cuts it.
    assert_eq!(picked_in(1_000_000, 1, 1), 1);
    assert_eq!(picked_in(20_000, 1, 1), 0);
    assert_eq!(picked_in(20_000, 2, 1), 1);
}

#[test]
fn pick_where_a_pack_hides_cm93_asks_the_enc_under_it() {
    let at = ll(40.05, -73.95);
    let enc = hand_cell(3_000_000, square(at, 0.05), vec![buoy(at)]);
    let cm93 = cm93_cell(square(at, 0.05), vec![buoy(at)]);
    let req = PickRequest {
        clip_out: vec![RasterClip {
            rank: u32::MAX,
            scale: dhruva_s57::PACK_OVER_CM93_RANK,
            chart_scale: 8_000,
            rough: false,
            rings: vec![square(at, 0.01)],
        }],
        cell_scales: vec![3_000_000, 50_000],
        ..request(at, 16.0)
    };
    let got = pick(&[&enc, &cm93], &req, lib());
    assert_eq!(got.iter().map(|p| p.cell).collect::<Vec<_>>(), [0]);
}

#[test]
fn pick_under_a_pack_of_a_higher_folder_stops_above_a_lower_enc() {
    let at = ll(40.05, -73.95);
    let enc = hand_cell(3_000_000, square(at, 0.05), vec![buoy(at)]);
    let cm93 = cm93_cell(square(at, 0.05), vec![buoy(at)]);
    let picked = |pack_rank: u32| {
        let req = PickRequest {
            clip_out: vec![RasterClip {
                rank: pack_rank,
                scale: dhruva_s57::PACK_OVER_CM93_RANK,
                chart_scale: 8_000,
                rough: false,
                rings: vec![square(at, 0.01)],
            }],
            cell_scales: vec![3_000_000, 50_000],
            cell_ranks: vec![1, 2],
            ..request(at, 16.0)
        };
        pick(&[&enc, &cm93], &req, lib()).len()
    };
    // The pack's folder is above the ENC's: the pack is what is drawn.
    assert_eq!(picked(0), 0);
    // In the ENC's folder or below it, the ENC is drawn over the pack.
    assert_eq!(picked(1), 1);
    assert_eq!(picked(2), 1);
}
