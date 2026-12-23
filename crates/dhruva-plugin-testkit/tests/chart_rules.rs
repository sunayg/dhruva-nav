// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The rules of `chart-query` (reserved.wit), on the fake chart service
//! directly (no plugin).

mod common;

use common::*;
use dhruva_plugin_host::testkit::HostError;
use dhruva_plugin_testkit::ChartSet;
use dhruva_plugin_testkit::chart_query::SegmentClass::{Clear, Land, Shallow, Unknown};
use dhruva_plugin_testkit::geo::M_PER_NM;

fn charts(features: Vec<serde_json::Value>) -> ChartSet {
    ChartSet::from_geojson(&collection(features)).expect("chart file")
}

#[test]
fn a_segment_across_an_island_is_land_and_first_fail_is_on_its_shore() {
    let c = charts(vec![
        coverage("enc", 3, 0.0, 59.0, 10.0, 61.0),
        land("enc", 4.9, 59.95, 5.1, 60.05),
    ]);
    let r = c
        .check_segment(&seg((60.0, 4.0), (60.0, 6.0)), opts(0.0, 0.0))
        .unwrap();
    assert_eq!(r.class, Land);
    assert!(!r.base_map_only);
    let at = r.first_fail.expect("land has a first point");
    // The west shore of the island, to within a few metres.
    assert!((at.lon_deg - 4.9).abs() < 0.0001, "{at:?}");
    // The great circle runs 0.0037° north of the parallel at lon 4.9.
    assert!((at.lat_deg - 60.0037).abs() < 0.0005, "{at:?}");
}

/// A ~200 nm leg along 60°N: the great circle bulges about 2 nm north of the
/// straight lat/lon line at the middle.
#[test]
fn long_high_latitude_leg_follows_great_circle_not_straight_line() {
    let leg = seg((60.0, 0.0), (60.0, 6.0));
    // An island on the great circle, near the middle (at lon 3 it is at
    // about 60.034°N), 2 nm north of the parallel.
    let on_gc = charts(vec![
        coverage("enc", 3, -1.0, 58.0, 7.0, 62.0),
        land("enc", 2.99, 60.025, 3.01, 60.045),
    ]);
    let r = on_gc.check_segment(&leg, opts(0.0, 0.0)).unwrap();
    assert_eq!(r.class, Land, "the great circle runs over the island");
    let at = r.first_fail.unwrap();
    assert!((at.lon_deg - 2.99).abs() < 0.001, "{at:?}");
    assert!(
        at.lat_deg > 60.02,
        "the path is north of the parallel: {at:?}"
    );

    // An island on the straight lat/lon line, 2 nm south of the great circle.
    let on_line = charts(vec![
        coverage("enc", 3, -1.0, 58.0, 7.0, 62.0),
        land("enc", 2.99, 59.99, 3.01, 60.01),
    ]);
    let r = on_line.check_segment(&leg, opts(0.0, 0.0)).unwrap();
    assert_eq!(r.class, Clear, "the great circle passes north of it");
    assert!(r.first_fail.is_none());
}

#[test]
fn the_worst_class_wins_and_first_fail_is_where_it_starts() {
    // Along 60°N from lon 0 to 4: uncharted until lon 1, then shallow water
    // from 1.5, then land from 3.
    let c = charts(vec![
        coverage("enc", 3, 1.0, 59.0, 10.0, 61.0),
        depth_area("enc", 2.0, 1.5, 59.0, 10.0, 61.0),
        land("enc", 3.0, 59.9, 3.1, 60.1),
    ]);
    let leg = seg((60.0, 0.0), (60.0, 4.0));
    let r = c.check_segment(&leg, opts(5.0, 0.0)).unwrap();
    assert_eq!(r.class, Land);
    assert!((r.first_fail.unwrap().lon_deg - 3.0).abs() < 0.0001);

    let short = seg((60.0, 0.0), (60.0, 2.5));
    let r = c.check_segment(&short, opts(5.0, 0.0)).unwrap();
    assert_eq!(r.class, Shallow);
    assert!((r.first_fail.unwrap().lon_deg - 1.5).abs() < 0.0001);
    assert!(!r.base_map_only);
    // Deep enough for a 1 m draught: only the uncharted stretch is left.
    let r = c.check_segment(&short, opts(1.0, 0.0)).unwrap();
    assert_eq!(r.class, Unknown);
    assert!((r.first_fail.unwrap().lon_deg - 0.0).abs() < 0.0001);
    assert!(r.base_map_only);
}

#[test]
fn a_segment_outside_every_chart_is_unknown_never_clear() {
    let r = ChartSet::empty()
        .check_segment(&seg((10.0, 10.0), (10.0, 11.0)), opts(0.0, 0.0))
        .unwrap();
    assert_eq!(r.class, Unknown);
    assert!(r.base_map_only);
}

#[test]
fn clearance_is_looked_for_past_the_edge_of_a_chart() {
    // The chart ends at lon 5. A leg 100 m inside the edge, with 500 m
    // clearance, reaches ground the chart does not cover.
    let c = charts(vec![coverage("enc", 3, 0.0, 59.0, 5.0, 61.0)]);
    let inside = seg((60.0, 4.0), (60.5, 4.0));
    assert_eq!(
        c.check_segment(&inside, opts(0.0, 500.0)).unwrap().class,
        Clear
    );
    let near_edge = seg((60.0, 4.9985), (60.5, 4.9985));
    let r = c.check_segment(&near_edge, opts(0.0, 500.0)).unwrap();
    assert_eq!(r.class, Unknown);
    assert!(r.base_map_only);
    assert_eq!(
        c.check_segment(&near_edge, opts(0.0, 50.0)).unwrap().class,
        Clear
    );
}

#[test]
fn each_place_is_judged_by_the_finest_chart_that_covers_it() {
    let island = (60.0, 5.0);
    let leg = seg((60.0, 4.5), (60.0, 5.5));
    // A coarse chart with an island under a fine chart with open water.
    let c = charts(vec![
        coverage("cm93", 1, 0.0, 59.0, 10.0, 61.0),
        land("cm93", 4.95, 59.95, 5.05, 60.05),
        coverage("enc", 3, 4.0, 59.5, 6.0, 60.5),
    ]);
    assert_eq!(c.check_segment(&leg, opts(0.0, 0.0)).unwrap().class, Clear);
    // And the other way round.
    let c = charts(vec![
        coverage("cm93", 1, 0.0, 59.0, 10.0, 61.0),
        coverage("enc", 3, 4.0, 59.5, 6.0, 60.5),
        land(
            "enc",
            island.1 - 0.05,
            island.0 - 0.05,
            island.1 + 0.05,
            island.0 + 0.05,
        ),
    ]);
    assert_eq!(c.check_segment(&leg, opts(0.0, 0.0)).unwrap().class, Land);
    // The coarse chart's land still counts where the fine chart is not.
    let c = charts(vec![
        coverage("cm93", 1, 0.0, 59.0, 10.0, 61.0),
        land("cm93", 7.0, 59.9, 7.1, 60.1),
        coverage("enc", 3, 4.0, 59.5, 6.0, 60.5),
    ]);
    let r = c
        .check_segment(&seg((60.0, 6.5), (60.0, 7.5)), opts(0.0, 0.0))
        .unwrap();
    assert_eq!(r.class, Land);
}

#[test]
fn base_map_land_gets_a_berth_of_at_least_two_nautical_miles() {
    // Base-map coast at lon 5 and east of it; no chart anywhere near.
    let c = charts(vec![base_land(5.0, 55.0, 6.0, 65.0)]);
    let nm_to_deg = |nm: f64| nm / 60.0 / 60.0_f64.to_radians().cos();
    let at_1nm = seg((60.0, 5.0 - nm_to_deg(1.0)), (60.1, 5.0 - nm_to_deg(1.0)));
    let r = c.check_segment(&at_1nm, opts(0.0, 0.0)).unwrap();
    assert_eq!((r.class, r.base_map_only), (Land, true));
    let at_3nm = seg((60.0, 5.0 - nm_to_deg(3.0)), (60.1, 5.0 - nm_to_deg(3.0)));
    let r = c.check_segment(&at_3nm, opts(0.0, 0.0)).unwrap();
    assert_eq!(
        (r.class, r.base_map_only),
        (Unknown, true),
        "the base map has no depths"
    );
    // A clearance above 2 nm becomes the berth.
    let r = c.check_segment(&at_3nm, opts(0.0, 4.0 * M_PER_NM)).unwrap();
    assert_eq!(r.class, Land);
}

#[test]
fn base_map_land_under_a_chart_is_ignored_and_the_chart_decides() {
    let c = charts(vec![
        coverage("enc", 3, 0.0, 59.0, 10.0, 61.0),
        base_land(4.0, 59.4, 6.0, 60.6),
    ]);
    let r = c
        .check_segment(&seg((60.0, 4.5), (60.0, 5.5)), opts(0.0, 0.0))
        .unwrap();
    assert_eq!(r.class, Clear);
}

#[test]
fn land_from_the_base_map_just_past_a_chart_edge_is_base_map_only() {
    // ENC water to lon 5; base-map coast from lon 5.01.
    let c = charts(vec![
        coverage("enc", 3, 0.0, 59.0, 5.0, 61.0),
        base_land(5.01, 55.0, 6.0, 65.0),
    ]);
    let r = c
        .check_segment(&seg((59.9, 4.99), (60.1, 4.99)), opts(0.0, 0.0))
        .unwrap();
    assert_eq!(r.class, Land, "the berth reaches the base-map coast");
    assert!(r.base_map_only);
}

#[test]
fn dangers_count_by_depth_and_those_that_dry_are_land() {
    let c = charts(vec![
        coverage("enc", 3, 0.0, 59.0, 10.0, 61.0),
        danger("enc", 3.0, 5.0, 60.0),
        danger("enc", -0.5, 7.0, 60.0),
    ]);
    // A rock 3 m under water. A meridian is a great circle, so the first path
    // runs over it and the second 83 m east of it.
    let path = seg((59.5, 5.0), (60.5, 5.0));
    let off = seg((59.5, 5.0015), (60.5, 5.0015));
    assert_eq!(
        c.check_segment(&path, opts(5.0, 0.0)).unwrap().class,
        Shallow
    );
    assert_eq!(c.check_segment(&path, opts(2.0, 0.0)).unwrap().class, Clear);
    assert_eq!(c.check_segment(&off, opts(5.0, 0.0)).unwrap().class, Clear);
    assert_eq!(
        c.check_segment(&off, opts(5.0, 100.0)).unwrap().class,
        Shallow
    );
    let dries = seg((59.5, 7.0), (60.5, 7.0));
    assert_eq!(c.check_segment(&dries, opts(0.0, 0.0)).unwrap().class, Land);
}

#[test]
fn a_segment_across_the_antimeridian_hits_land_on_both_sides() {
    // The island is cut at 180° in two polygons, as GeoJSON wants.
    let c = charts(vec![
        coverage("enc", 3, 170.0, -5.0, 180.0, 5.0),
        coverage("enc", 3, -180.0, -5.0, -170.0, 5.0),
        land("enc", 179.9, -0.1, 180.0, 0.1),
        land("enc", -180.0, -0.1, -179.9, 0.1),
    ]);
    let r = c
        .check_segment(&seg((0.0, 179.5), (0.0, -179.5)), opts(0.0, 0.0))
        .unwrap();
    assert_eq!(r.class, Land);
    assert!((r.first_fail.unwrap().lon_deg - 179.9).abs() < 0.0001);
    // The other way round, the first point is the east shore.
    let r = c
        .check_segment(&seg((0.0, -179.5), (0.0, 179.5)), opts(0.0, 0.0))
        .unwrap();
    assert!((r.first_fail.unwrap().lon_deg + 179.9).abs() < 0.0001);
}

#[test]
fn a_polygon_with_longitudes_past_180_works_too() {
    let c = charts(vec![
        coverage("enc", 3, 170.0, -5.0, 190.0, 5.0),
        land("enc", 179.9, -0.1, 180.1, 0.1),
    ]);
    let r = c
        .check_segment(&seg((0.0, -179.5), (0.0, -179.0)), opts(0.0, 0.0))
        .unwrap();
    assert_eq!(r.class, Clear);
    let r = c
        .check_segment(&seg((0.0, 179.0), (0.0, -179.0)), opts(0.0, 0.0))
        .unwrap();
    assert_eq!(r.class, Land);
}

#[test]
fn a_zero_length_segment_is_checked_as_a_point() {
    let c = charts(vec![
        coverage("enc", 3, 0.0, 59.0, 10.0, 61.0),
        land("enc", 4.9, 59.95, 5.1, 60.05),
    ]);
    assert_eq!(
        c.check_segment(&seg((60.0, 5.0), (60.0, 5.0)), opts(0.0, 0.0))
            .unwrap()
            .class,
        Land
    );
    assert_eq!(
        c.check_segment(&seg((60.0, 3.0), (60.0, 3.0)), opts(0.0, 0.0))
            .unwrap()
            .class,
        Clear
    );
}

#[test]
fn bad_numbers_and_limits_are_refused() {
    let c = ChartSet::empty();
    let bad = |segs: Vec<_>, o| c.check_segments(&segs, o);
    let invalid = |r: Result<_, HostError>| matches!(r, Err(HostError::InvalidInput(_)));
    assert!(invalid(bad(
        vec![seg((f64::NAN, 0.0), (0.0, 0.0))],
        opts(0.0, 0.0)
    )));
    assert!(invalid(bad(
        vec![seg((91.0, 0.0), (0.0, 0.0))],
        opts(0.0, 0.0)
    )));
    assert!(invalid(bad(
        vec![seg((0.0, 0.0), (0.0, 181.0))],
        opts(0.0, 0.0)
    )));
    assert!(invalid(bad(
        vec![seg((0.0, 0.0), (1.0, 1.0))],
        opts(-1.0, 0.0)
    )));
    assert!(invalid(bad(
        vec![seg((0.0, 0.0), (1.0, 1.0))],
        opts(0.0, f64::INFINITY)
    )));
    // Exactly opposite ends: no one shorter arc.
    assert!(invalid(bad(
        vec![seg((10.0, 20.0), (-10.0, -160.0))],
        opts(0.0, 0.0)
    )));
    let many = vec![seg((0.0, 0.0), (0.0, 0.001)); 10_001];
    assert!(matches!(
        bad(many, opts(0.0, 0.0)),
        Err(HostError::TooLarge)
    ));
    let ok = vec![seg((0.0, 0.0), (0.0, 0.001)); 10_000];
    assert_eq!(bad(ok, opts(0.0, 0.0)).unwrap().len(), 10_000);
}

#[test]
fn one_result_per_segment_in_order() {
    let c = charts(vec![
        coverage("enc", 3, 0.0, 59.0, 10.0, 61.0),
        land("enc", 4.9, 59.95, 5.1, 60.05),
    ]);
    let r = c
        .check_segments(
            &[
                seg((60.5, 4.0), (60.5, 6.0)),
                seg((60.0, 4.0), (60.0, 6.0)),
                seg((60.5, 1.0), (60.5, 2.0)),
            ],
            opts(0.0, 0.0),
        )
        .unwrap();
    let classes: Vec<_> = r.iter().map(|x| x.class).collect();
    assert_eq!(classes, vec![Clear, Land, Clear]);
}

#[test]
fn chart_file_errors_name_the_feature() {
    let e =
        ChartSet::from_geojson(&collection(vec![land("nowhere", 0.0, 0.0, 1.0, 1.0)])).unwrap_err();
    assert!(e.contains("feature 0") && e.contains("nowhere"), "{e}");
    let e = ChartSet::from_geojson("{").unwrap_err();
    assert!(e.contains("not JSON"), "{e}");
    let e = ChartSet::from_geojson(&collection(vec![feature(
        serde_json::json!({"kind": "reef"}),
        serde_json::json!(null),
    )]))
    .unwrap_err();
    assert!(e.contains("reef"), "{e}");
}

#[test]
fn a_chart_flush_against_another_keeps_the_edge_of_the_covered_area() {
    // A coarse chart covers lon 0 to 10; a finer one lon 0 to 5 shares its
    // west, south and north edges. The covered area still ends at lon 0.
    // A leg 100 m inside lon 0 with 1000 m clearance reaches uncovered ground.
    let flush = charts(vec![
        coverage("coarse", 1, 0.0, 59.0, 10.0, 61.0),
        coverage("fine", 3, 0.0, 59.0, 5.0, 61.0),
    ]);
    let alone = charts(vec![coverage("coarse", 1, 0.0, 59.0, 10.0, 61.0)]);
    let leg = seg((60.0, 0.0018), (60.5, 0.0018));
    for (name, c) in [("coarse alone", &alone), ("flush", &flush)] {
        let r = c.check_segment(&leg, opts(0.0, 1000.0)).unwrap();
        assert_eq!(r.class, Unknown, "{name}");
        assert!(r.base_map_only, "{name}");
    }
    // And the mask agrees: that cell must not be `open`.
    let area = dhruva_plugin_testkit::chart_query::MaskArea {
        south_deg: 60.0,
        west_deg: 0.0,
        north_deg: 60.1,
        east_deg: 0.1,
    };
    let g = flush.safety_mask(area, 0.1, opts(0.0, 1000.0)).unwrap();
    assert_eq!(g.cells[0] & 3, MASK_CHECK, "check, not open");
}

fn tri_coverage(name: &str, finest: i64, ring: [[f64; 2]; 3]) -> serde_json::Value {
    let mut r = ring.to_vec();
    r.push(ring[0]);
    feature(
        serde_json::json!({"kind": "coverage", "chart": name, "finest": finest}),
        polygon(serde_json::json!([r])),
    )
}

#[test]
fn a_chart_edge_lying_along_part_of_a_sloped_edge_keeps_the_rest_of_it() {
    // B's south-east edge lies along A's sloped edge from lon 3.15 to 5.95
    // (B's corner at 5.95 touches A's edge; no vertex is shared). The covered
    // area still ends along A's edge from 5.95 to 7.
    let a = [[0.0, 59.0], [7.0, 61.0], [5.0, 58.0]];
    let b = [[5.95, 60.7], [3.15, 59.9], [1.0, 62.0]];
    let both = charts(vec![tri_coverage("a", 1, a), tri_coverage("b", 3, b)]);
    let alone = charts(vec![tri_coverage("a", 1, a)]);
    // 200 m inside A's edge (south of it), clearance 1000 m.
    let line = |lon: f64| 59.0 + lon * 2.0 / 7.0;
    let leg = seg((line(6.3) - 0.0018, 6.3), (line(6.8) - 0.0018, 6.8));
    for (name, c) in [("A alone", &alone), ("A and B", &both)] {
        let r = c.check_segment(&leg, opts(0.0, 1000.0)).unwrap();
        assert_eq!(r.class, Unknown, "{name}");
        let area = dhruva_plugin_testkit::chart_query::MaskArea {
            south_deg: 60.83,
            west_deg: 6.45,
            north_deg: 60.84,
            east_deg: 6.46,
        };
        let g = c.safety_mask(area, 0.01, opts(0.0, 1000.0)).unwrap();
        assert_ne!(
            g.cells[0] & 3,
            MASK_OPEN,
            "{name}: the cell must not be open"
        );
    }
}

/// `a` alone and `a` with `b`: the leg must check `unknown`, and no mask cell
/// over it may be `open`, in both cases.
fn assert_edge_kept(
    a: [[f64; 2]; 3],
    b: [[f64; 2]; 3],
    leg: dhruva_plugin_host::testkit::chart_query::Segment,
    mask_cell: Option<(f64, f64)>,
    clearance_m: f64,
) {
    let both = charts(vec![tri_coverage("a", 1, a), tri_coverage("b", 3, b)]);
    let alone = charts(vec![tri_coverage("a", 1, a)]);
    let (lat0, lat1) = (
        leg.from.lat_deg.min(leg.to.lat_deg),
        leg.from.lat_deg.max(leg.to.lat_deg),
    );
    let (lon0, lon1) = (
        leg.from.lon_deg.min(leg.to.lon_deg),
        leg.from.lon_deg.max(leg.to.lon_deg),
    );
    // Either the given cell (south-west corner, 0.01° wide) or the cells the
    // leg passes through.
    let (step, area) = match mask_cell {
        Some((south, west)) => (
            0.01,
            dhruva_plugin_testkit::chart_query::MaskArea {
                south_deg: south,
                west_deg: west,
                north_deg: south + 0.01,
                east_deg: west + 0.01,
            },
        ),
        None => (
            0.001,
            dhruva_plugin_testkit::chart_query::MaskArea {
                south_deg: (lat0 / 0.001).floor() * 0.001,
                west_deg: (lon0 / 0.001).floor() * 0.001,
                north_deg: (lat1 / 0.001).ceil() * 0.001,
                east_deg: (lon1 / 0.001).ceil() * 0.001,
            },
        ),
    };
    for (name, c) in [("A alone", &alone), ("A and B", &both)] {
        let r = c.check_segment(&leg, opts(0.0, clearance_m)).unwrap();
        assert_eq!(r.class, Unknown, "{name}");
        let g = c.safety_mask(area, step, opts(0.0, clearance_m)).unwrap();
        for i in 0..(g.rows * g.columns) as usize {
            let v = (g.cells[i / 4] >> (2 * (i % 4))) & 3;
            assert_ne!(v, MASK_OPEN, "{name}: cell {i} of the mask is open");
        }
    }
}

#[test]
fn a_chart_corner_a_hair_off_a_sloped_edge_still_cuts_it() {
    // The layout above with every corner of B moved 1e-8° off A's edge, out
    // of A along its normal: no corner touches exactly.
    let a = [[0.0, 59.0], [7.0, 61.0], [5.0, 58.0]];
    let n = 1e-8 / 53f64.sqrt();
    let shift = |p: [f64; 2]| [p[0] - 2.0 * n, p[1] + 7.0 * n];
    let b = [shift([5.95, 60.7]), shift([3.15, 59.9]), shift([1.0, 62.0])];
    let line = |lon: f64| 59.0 + lon * 2.0 / 7.0;
    let leg = seg((line(6.3) - 0.0018, 6.3), (line(6.8) - 0.0018, 6.8));
    assert_edge_kept(a, b, leg, Some((60.83, 6.45)), 1000.0);
}

#[test]
fn a_hair_off_a_sloped_edge_at_75_north() {
    let a = [
        [154.40275457547716, 75.43649928789165],
        [154.65897760051126, 75.6611260373516],
        [154.58267826436742, 75.20475170008405],
    ];
    let b = [
        [154.55595701958066, 75.57080950411417],
        [154.44993113274185, 75.47785825464688],
        [154.44245341302138, 75.59333323379082],
    ];
    let leg = seg(
        (75.58832470730076, 154.5790097815102),
        (75.58858424901166, 154.5793058000406),
    );
    assert_edge_kept(a, b, leg, None, 1000.0);
}

// ------------------------------------------------ slivers and seams in one feature

fn multi(kind: serde_json::Value, parts: &[(f64, f64, f64, f64)]) -> serde_json::Value {
    let coords: Vec<serde_json::Value> =
        parts.iter().map(|&(w, s, e, n)| rect(w, s, e, n)).collect();
    feature(
        kind,
        serde_json::json!({"type": "MultiPolygon", "coordinates": coords}),
    )
}

// The cell values of the WIT (`mask-cell`): `check` is 0.
const MASK_CHECK: u8 = 0;
const MASK_OPEN: u8 = 2;
const MASK_OPEN_UNCHARTED: u8 = 3;

/// The value of every cell of a mask, row by row.
fn mask_cells(
    c: &ChartSet,
    (south, west, north, east): (f64, f64, f64, f64),
    cell_deg: f64,
    clearance_m: f64,
) -> Vec<u8> {
    let area = dhruva_plugin_testkit::chart_query::MaskArea {
        south_deg: south,
        west_deg: west,
        north_deg: north,
        east_deg: east,
    };
    let g = c
        .safety_mask(area, cell_deg, opts(0.0, clearance_m))
        .unwrap();
    (0..(g.rows * g.columns) as usize)
        .map(|i| (g.cells[i / 4] >> (2 * (i % 4))) & 3)
        .collect()
}

/// One ring: a strip (lon 5.0 to 6.1, lat 60.0 to 60.1) joined by a bridge
/// (lon 6.0 to 6.1) to a comb whose top is `g` below the strip. The comb has
/// four gaps open to the strip, down to lat 59.91. So the strip's south edge
/// nearly touches the comb's top, an edge of the same ring.
fn strip_and_comb(g: f64) -> serde_json::Value {
    let top = 60.0 - g;
    let gaps = [(5.8, 5.95), (5.55, 5.7), (5.3, 5.45), (5.1, 5.2)];
    let mut ring = vec![
        [6.1, 59.9],
        [6.1, 60.1],
        [5.0, 60.1],
        [5.0, 60.0],
        [6.0, 60.0],
        [6.0, top],
    ];
    for (x0, x1) in gaps {
        ring.extend([[x1, top], [x1, 59.91], [x0, 59.91], [x0, top]]);
    }
    ring.extend([[5.0, top], [5.0, 59.9], [6.1, 59.9]]);
    serde_json::json!([ring])
}

#[test]
fn a_comb_a_hair_below_its_own_strip_keeps_the_strip_edge_over_the_gaps() {
    for g in [1e-8, 5e-8] {
        // As coverage: the gap (lon 5.3 to 5.45) is uncharted, 556 m south of
        // the point.
        let cov = charts(vec![feature(
            serde_json::json!({"kind": "coverage", "chart": "comb", "finest": 3}),
            polygon(strip_and_comb(g)),
        )]);
        let p = seg((60.005, 5.375), (60.005, 5.375));
        let r = cov.check_segment(&p, opts(0.0, 1000.0)).unwrap();
        assert_eq!(r.class, Unknown, "coverage, g {g}");
        let cells = mask_cells(&cov, (60.0045, 5.3745, 60.0055, 5.3755), 0.001, 1000.0);
        assert!(!cells.contains(&MASK_OPEN), "coverage, g {g}: {cells:?}");
        // As land: the strip is land 556 m north of the point.
        let land = charts(vec![
            coverage("enc", 3, 4.0, 59.0, 7.0, 61.0),
            feature(
                serde_json::json!({"kind": "land", "chart": "enc"}),
                polygon(strip_and_comb(g)),
            ),
        ]);
        let p = seg((59.995, 5.375), (59.995, 5.375));
        let r = land.check_segment(&p, opts(0.0, 1000.0)).unwrap();
        assert_eq!(r.class, Land, "land, g {g}");
        let cells = mask_cells(&land, (59.9945, 5.3745, 59.9955, 5.3755), 0.001, 1000.0);
        assert!(
            !cells.contains(&MASK_OPEN) && !cells.contains(&MASK_OPEN_UNCHARTED),
            "land, g {g}: {cells:?}"
        );
    }
}

#[test]
fn a_hairline_between_two_parts_of_one_land_feature_is_not_open_water() {
    for g in [1e-9, 1e-8, 5e-8] {
        let parts = [(5.0, 59.0, 6.0, 60.0 - g), (5.0, 60.0 + g, 6.0, 61.0)];
        let vector = charts(vec![
            coverage("enc", 3, 4.0, 58.0, 7.0, 62.0),
            multi(serde_json::json!({"kind": "land", "chart": "enc"}), &parts),
        ]);
        let base = charts(vec![multi(
            serde_json::json!({"kind": "base-land"}),
            &parts,
        )]);
        let p = seg((60.0, 5.5), (60.0, 5.5));
        for (name, c) in [("land", &vector), ("base-land", &base)] {
            for cl in [0.0, 1000.0] {
                let r = c.check_segment(&p, opts(0.0, cl)).unwrap();
                assert_eq!(r.class, Land, "{name}, g {g}, clearance {cl}");
            }
            // The row of cells centred on lat 60.0 lies on the hairline.
            let cells = mask_cells(c, (59.9905, 5.495, 60.0095, 5.505), 0.001, 0.0);
            assert!(
                !cells.contains(&MASK_OPEN) && !cells.contains(&MASK_OPEN_UNCHARTED),
                "{name}, g {g}: {cells:?}"
            );
        }
    }
}

#[test]
fn a_leg_along_a_hairline_through_land_is_land() {
    for g in [1e-8, 5e-8] {
        let parts = [(5.0, 59.0, 5.5 - g, 61.0), (5.5 + g, 59.0, 6.0, 61.0)];
        let c = charts(vec![
            coverage("enc", 3, 4.0, 58.0, 7.0, 62.0),
            multi(serde_json::json!({"kind": "land", "chart": "enc"}), &parts),
        ]);
        let leg = seg((59.2, 5.5), (60.8, 5.5));
        for cl in [0.0, 1000.0] {
            let r = c.check_segment(&leg, opts(0.0, cl)).unwrap();
            assert_eq!(r.class, Land, "g {g}, clearance {cl}");
        }
    }
}
