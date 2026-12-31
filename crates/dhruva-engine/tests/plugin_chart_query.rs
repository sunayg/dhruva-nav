// SPDX-License-Identifier: GPL-3.0-or-later

//! The `chart-query` service on charts built in memory (plan Task B1).
//! Real-ENC tests are at the end and `#[ignore]`d unless `DHRUVA_TEST_ENC`
//! points at a folder of S-57 cells.

#[path = "support/synth_charts.rs"]
mod synth;

use dhruva_engine::plugins::chart_query::{
    CellRef, ChartQuery, Limits, MASK_CACHE_BYTES, MASK_CACHE_ENTRIES,
};
use dhruva_plugin_protocol::{HostError, SegmentClass, SegmentResult};
use std::sync::Arc;
use std::time::Duration;
use synth::*;

const LAND: u8 = 1;
const OPEN: u8 = 2;
const OPEN_UNCHARTED: u8 = 3;

fn svc(s: Synth) -> ChartQuery {
    ChartQuery::new(s.arc())
}

fn one(
    q: &ChartQuery,
    a: (f64, f64),
    b: (f64, f64),
    min_depth: f64,
    clearance: f64,
) -> SegmentResult {
    q.check_segments(&[seg(a, b)], &opts(min_depth, clearance))
        .expect("checked")
        .remove(0)
}

fn near(p: Option<dhruva_plugin_protocol::LatLon>, lat: f64, lon: f64, tol_deg: f64) -> bool {
    p.is_some_and(|p| (p.lat_deg - lat).abs() < tol_deg && (p.lon_deg - lon).abs() < tol_deg)
}

/// A general cell with a block of land, and a harbour cell over part of it.
fn general_and_harbour() -> Synth {
    let general = cell(
        "GENERAL1",
        90_000,
        (50.00, 5.00, 50.20, 5.30),
        vec![
            depare(50.00, 5.00, 50.20, 5.30, 20.0),
            lndare(50.08, 5.08, 50.12, 5.22),
        ],
    );
    let harbour = water_cell("HARBOUR1", 5_000, (50.09, 5.10, 50.11, 5.20), 12.0, vec![]);
    Synth::new(vec![general, harbour])
}

#[test]
fn harbour_cell_beats_general_cell() {
    let q = svc(general_and_harbour());
    // Inside the harbour cell the general cell's land does not count.
    let r = one(&q, (50.10, 5.11), (50.10, 5.19), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Clear, "{r:?}");
    assert!(r.first_fail.is_none() && !r.base_map_only);
    // Outside it the general cell's land is land, and the leg says where it
    // starts (the land edge at 5.08).
    let r = one(&q, (50.10, 5.05), (50.10, 5.15), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
    assert!(near(r.first_fail, 50.10, 5.08, 2e-4), "{r:?}");
    assert!(!r.base_map_only);
    // The clearance looks past the harbour cell's edge into the general
    // cell's land (700 m from the edge, a clearance of 3 km).
    let r = one(&q, (50.10, 5.11), (50.10, 5.19), 5.0, 3000.0);
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
    // The other way round: a finer chart's land beats a coarser chart's
    // water.
    let finer_land = cell(
        "HARBOUR2",
        5_000,
        (50.09, 5.10, 50.11, 5.20),
        vec![
            depare(50.09, 5.10, 50.11, 5.20, 12.0),
            lndare(50.0995, 5.149, 50.1005, 5.151),
        ],
    );
    let coarse_water = water_cell("GENERAL2", 90_000, (50.00, 5.00, 50.20, 5.30), 20.0, vec![]);
    let q = svc(Synth::new(vec![coarse_water, finer_land]));
    let r = one(&q, (50.10, 5.11), (50.10, 5.19), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
    assert!(near(r.first_fail, 50.10, 5.149, 2e-4), "{r:?}");
    // CM93 never beats an ENC: its land under an ENC's water does not
    // count, and its land beyond the ENC's edge does. The CM93 land runs
    // from 5.12 to 5.25; the ENC covers up to 5.20.
    let cm = cm93_cell(
        "CM93A",
        7,
        (50.00, 5.00, 50.20, 5.30),
        vec![
            depare(50.00, 5.00, 50.20, 5.30, 20.0),
            lndare(50.095, 5.12, 50.105, 5.25),
        ],
    );
    let enc = water_cell("ENC1", 22_000, (50.08, 5.10, 50.12, 5.20), 9.0, vec![]);
    let q = svc(Synth::new(vec![cm, enc]));
    assert_eq!(
        one(&q, (50.10, 5.11), (50.10, 5.19), 5.0, 0.0).class,
        SegmentClass::Clear
    );
    let r = one(&q, (50.10, 5.22), (50.10, 5.28), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
    assert!(near(r.first_fail, 50.10, 5.22, 2e-4), "{r:?}");
    assert!(!r.base_map_only);
    // A finer CM93 level beats a coarser one, and an ENC beats both.
    let coarse = cm93_cell(
        "CM93C",
        2,
        (50.00, 5.00, 50.20, 5.30),
        vec![depare(50.00, 5.00, 50.20, 5.30, 20.0)],
    );
    let fine = cm93_cell(
        "CM93F",
        7,
        (50.09, 5.10, 50.11, 5.20),
        vec![
            depare(50.09, 5.10, 50.11, 5.20, 20.0),
            lndare(50.0995, 5.149, 50.1005, 5.151),
        ],
    );
    let q = svc(Synth::new(vec![coarse, fine]));
    let r = one(&q, (50.10, 5.11), (50.10, 5.19), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
}

#[test]
fn drying_area_is_shallow() {
    let c = cell(
        "DRY1",
        22_000,
        (50.00, 5.00, 50.20, 5.30),
        vec![
            depare(50.00, 5.00, 50.20, 5.30, 12.0),
            // A drying bank: DRVAL1 below 0 (it dries by 1.2 m).
            depare(50.10, 5.10, 50.12, 5.20, -1.2),
        ],
    );
    let q = svc(Synth::new(vec![c]));
    // Across the bank: shallow, even when only 0 m is asked for. It is
    // shallow, not land.
    let r = one(&q, (50.11, 5.05), (50.11, 5.25), 0.0, 0.0);
    assert_eq!(r.class, SegmentClass::Shallow, "{r:?}");
    assert!(near(r.first_fail, 50.11, 5.10, 2e-4), "{r:?}");
    // Past it, in deep water.
    let r = one(&q, (50.05, 5.05), (50.05, 5.25), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Clear, "{r:?}");
    // The clearance reaches the bank from 200 m off.
    assert_eq!(
        one(&q, (50.0982, 5.05), (50.0982, 5.25), 2.0, 300.0).class,
        SegmentClass::Shallow
    );
    assert_eq!(
        one(&q, (50.0982, 5.05), (50.0982, 5.25), 2.0, 100.0).class,
        SegmentClass::Clear
    );
    // A bank no shallower than the depth asked is no trouble.
    let c = cell(
        "DEEPER",
        22_000,
        (50.00, 5.00, 50.20, 5.30),
        vec![
            depare(50.00, 5.00, 50.20, 5.30, 12.0),
            depare(50.10, 5.10, 50.12, 5.20, 4.0),
        ],
    );
    let q = svc(Synth::new(vec![c]));
    assert_eq!(
        one(&q, (50.11, 5.05), (50.11, 5.25), 4.0, 0.0).class,
        SegmentClass::Clear
    );
    assert_eq!(
        one(&q, (50.11, 5.05), (50.11, 5.25), 4.5, 0.0).class,
        SegmentClass::Shallow
    );
}

/// CM93's drying ground (`ITDARE`) as the reader hands it over: a depth
/// area, mostly with no depth at all (issue #215).
fn cm93_drying(s: f64, w: f64, n: f64, e: f64, attrs: &[(&str, &str)]) -> dhruva_s57::Feature {
    let mut a = attrs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let class = dhruva_cm93::map_feature("ITDARE", 4, &mut a);
    let a: Vec<(&str, &str)> = a.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    area(&class, vec![ring(s, w, n, e)], &a)
}

#[test]
fn cm93_drying_ground_is_shallow_not_unknown() {
    // With no depth, with only a deepest one, and with a shallowest one of
    // 0: ground that dries is shallow, whatever depth is asked for.
    let cases: [&[(&str, &str)]; 3] = [&[], &[("DRVAL2", "0")], &[("DRVAL1", "0")]];
    for attrs in cases {
        let c = cm93_cell(
            "CM93DRY",
            7,
            (50.00, 5.00, 50.20, 5.30),
            vec![
                depare(50.00, 5.00, 50.10, 5.30, 12.0),
                cm93_drying(50.10, 5.00, 50.20, 5.30, attrs),
            ],
        );
        let q = svc(Synth::new(vec![c]));
        // A leg that ends on it, with no clearance and no depth asked for.
        let r = one(&q, (50.05, 5.10), (50.15, 5.10), 0.0, 0.0);
        assert_eq!(r.class, SegmentClass::Shallow, "{attrs:?}: {r:?}");
        assert!(near(r.first_fail, 50.10, 5.10, 2e-4), "{attrs:?}: {r:?}");
        // One that lies on it all the way.
        let r = one(&q, (50.12, 5.10), (50.18, 5.20), 0.0, 0.0);
        assert_eq!(r.class, SegmentClass::Shallow, "{attrs:?}: {r:?}");
        // The water beside it stays clear.
        let r = one(&q, (50.05, 5.05), (50.05, 5.25), 5.0, 0.0);
        assert_eq!(r.class, SegmentClass::Clear, "{attrs:?}: {r:?}");
    }
}

/// A CM93 cell over `cover` whose features are drawn by the s52 builder as
/// CM93 (the synthetic `cm93_cell` is marked S-57).
fn drawn_cm93(cover: (f64, f64, f64, f64), features: Vec<dhruva_s57::Feature>) -> CellRef {
    let r = ring(cover.0, cover.1, cover.2, cover.3);
    let c = dhruva_s57::PreparedCell::new(dhruva_s57::S57Cell {
        name: "CM93THIN".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 7_500,
        bounds: dhruva_core::Bounds {
            south: cover.0,
            west: cover.1,
            north: cover.2,
            east: cover.3,
        },
        coverage: vec![r],
        features,
        covers_nothing: false,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::Cm93,
        areas: Vec::new(),
    });
    CellRef {
        name: "CM93THIN".into(),
        rank: dhruva_engine::plugins::chart_query::cm93_rank(7),
        cell: Arc::new(c),
    }
}

/// Drawing thins a zoomed-out CM93 chart (a buoy, a restricted area and a
/// danger deeper than 30 m are left out of a coarse tile), but a route
/// check reads the cells: its answers do not depend on what was drawn.
#[test]
fn a_route_check_does_not_depend_on_the_tile_drawn() {
    use dhruva_s52::{LOGICAL_PX_PER_MM, Library, S52Settings, VectorRequest, build_draw_list};
    let cover = (50.00, 5.00, 50.20, 5.30);
    let c = drawn_cm93(
        cover,
        vec![
            depare(cover.0, cover.1, cover.2, cover.3, 80.0),
            wreck(50.10, 5.10, 45.0),
            wreck(50.15, 5.20, 4.0),
            area(
                "RESARE",
                vec![ring(50.05, 5.20, 50.08, 5.25)],
                &[("RESTRN", "1")],
            ),
            feature(
                "BOYLAT",
                dhruva_s57::Geometry::Point(ll(50.12, 5.15)),
                &[("CATLAM", "1"), ("COLOUR", "3")],
            ),
        ],
    );
    let cells = [c.cell.clone()];
    let q = svc(Synth::new(vec![c]));
    let checks = |q: &ChartQuery| {
        [
            // Straight over the 45 m wreck, asked for 60 m.
            one(q, (50.05, 5.10), (50.15, 5.10), 60.0, 0.0),
            // Over it again, asked for 40 m: deep enough.
            one(q, (50.05, 5.10), (50.15, 5.10), 40.0, 0.0),
            // Over the 4 m wreck, asked for 6 m.
            one(q, (50.10, 5.20), (50.20, 5.20), 6.0, 0.0),
            // Through the restricted area and past the buoy.
            one(q, (50.04, 5.22), (50.10, 5.22), 10.0, 0.0),
            one(q, (50.12, 5.10), (50.12, 5.20), 10.0, 0.0),
        ]
    };
    let before = checks(&q);
    assert_eq!(before[0].class, SegmentClass::Shallow, "{:?}", before[0]);
    assert!(
        near(before[0].first_fail, 50.10, 5.10, 1e-4),
        "{:?}",
        before[0]
    );
    assert_eq!(before[1].class, SegmentClass::Clear, "{:?}", before[1]);
    assert_eq!(before[2].class, SegmentClass::Shallow, "{:?}", before[2]);
    // Draw a coarse tile (the wreck and the buoy are left out) and a fine
    // one (they are drawn), then check again.
    let mut sizes = Vec::new();
    for z in [8u8, 14] {
        let (x, y) = dhruva_core::lonlat_to_world_px(ll(50.10, 5.10), z);
        let req = VectorRequest {
            tile: dhruva_core::TileId {
                z,
                x: (x / 256.0) as u32,
                y: (y / 256.0) as u32,
            },
            // A deep safety contour, so the 45 m wreck is an isolated
            // danger and is drawn at the standard detail.
            settings: S52Settings {
                shallow_m: 10.0,
                safety_m: 60.0,
                deep_m: 100.0,
                ..S52Settings::default()
            },
            px_per_mm: LOGICAL_PX_PER_MM,
            clip_out: Vec::new(),
            cell_scales: Vec::new(),
        };
        let refs: Vec<&dhruva_s57::PreparedCell> = cells.iter().map(|c| &**c).collect();
        let list = build_draw_list(&refs, &req, Library::builtin());
        sizes.push(
            list.items
                .iter()
                .filter(|i| matches!(i, dhruva_s52::DrawItem::Symbol { .. }))
                .count(),
        );
        assert_eq!(checks(&q), before, "after drawing zoom {z}");
    }
    // The coarse tile holds only the 4 m wreck (never left out): the deep
    // wreck and the buoy are not drawn.
    assert_eq!(sizes[0], 1, "symbols in the coarse tile: {sizes:?}");
    assert!(sizes[1] > 0, "no symbols in the fine tile: {sizes:?}");
}

#[test]
fn wreck_within_clearance_is_shallow() {
    let c = water_cell(
        "WRECK1",
        22_000,
        (50.00, 5.00, 50.20, 5.30),
        30.0,
        vec![wreck(50.10, 5.10, 4.0), rock(50.15, 5.15, 1.0)],
    );
    let q = svc(Synth::new(vec![c]));
    // 78 m off the wreck (4 m over it), asked for 6 m.
    let (a, b) = ((50.1007, 5.05), (50.1007, 5.15));
    assert_eq!(one(&q, a, b, 6.0, 100.0).class, SegmentClass::Shallow);
    assert_eq!(one(&q, a, b, 6.0, 50.0).class, SegmentClass::Clear);
    // Deep enough for the wreck: no trouble however close.
    assert_eq!(one(&q, a, b, 3.0, 500.0).class, SegmentClass::Clear);
    // Straight over it (a point is never stepped over). A meridian is a
    // great circle, so the leg really passes over the wreck.
    let r = one(&q, (50.05, 5.10), (50.15, 5.10), 6.0, 0.0);
    assert_eq!(r.class, SegmentClass::Shallow, "{r:?}");
    assert!(near(r.first_fail, 50.10, 5.10, 1e-4), "{r:?}");
    // A rock 1 m under, hit exactly with no clearance, at a slant.
    let r = one(&q, (50.12, 5.15), (50.18, 5.15), 2.0, 0.0);
    assert_eq!(r.class, SegmentClass::Shallow, "{r:?}");
    // A sounding is a danger like a rock.
    let c = water_cell(
        "SOUND1",
        22_000,
        (50.00, 5.00, 50.20, 5.30),
        30.0,
        vec![sounding(50.10, 5.10, 2.5)],
    );
    let q = svc(Synth::new(vec![c]));
    assert_eq!(
        one(&q, (50.1005, 5.05), (50.1005, 5.15), 5.0, 100.0).class,
        SegmentClass::Shallow
    );
}

#[test]
fn raster_only_area_is_unknown_never_clear() {
    // Raster charts are not vector charts: the service never sees them, so a
    // place only a raster covers is a place with no vector chart.
    let q = svc(Synth::new(vec![]));
    let r = one(&q, (50.10, 5.05), (50.10, 5.15), 0.0, 0.0);
    assert_eq!(r.class, SegmentClass::Unknown, "{r:?}");
    assert!(r.base_map_only);
    assert!(near(r.first_fail, 50.10, 5.05, 1e-9), "{r:?}");
    // A leg inside a vector chart whose clearance reaches uncharted water is
    // at best unknown.
    let c = water_cell("EDGE1", 22_000, (50.00, 5.00, 50.20, 5.30), 20.0, vec![]);
    let q = svc(Synth::new(vec![c]));
    assert_eq!(
        one(&q, (50.10, 5.05), (50.10, 5.25), 5.0, 100.0).class,
        SegmentClass::Clear
    );
    let r = one(&q, (50.1996, 5.05), (50.1996, 5.25), 5.0, 1000.0);
    assert_eq!(r.class, SegmentClass::Unknown, "{r:?}");
    assert!(r.base_map_only);
    // A leg that leaves the chart: unknown from where the clearance reaches
    // the edge.
    let r = one(&q, (50.10, 5.20), (50.10, 5.40), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Unknown, "{r:?}");
    assert!(near(r.first_fail, 50.10, 5.30, 2e-4), "{r:?}");
    // A gap inside a vector chart (no depth area there: unsurveyed, a pontoon
    // or damaged data) is unknown too, and not a base-map matter.
    let c = cell(
        "GAP1",
        22_000,
        (50.00, 5.00, 50.20, 5.30),
        vec![depare(50.00, 5.00, 50.20, 5.15, 20.0)],
    );
    let q = svc(Synth::new(vec![c]));
    let r = one(&q, (50.10, 5.05), (50.10, 5.25), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Unknown, "{r:?}");
    assert!(!r.base_map_only, "{r:?}");
    assert!(near(r.first_fail, 50.10, 5.15, 2e-4), "{r:?}");
    // A depth area with no DRVAL1 is not a depth.
    let broken = area(
        "DEPARE",
        vec![ring(50.0, 5.0, 50.2, 5.3)],
        &[("DRVAL2", "30")],
    );
    let q = svc(Synth::new(vec![cell(
        "BROKEN",
        22_000,
        (50.00, 5.00, 50.20, 5.30),
        vec![broken],
    )]));
    assert_eq!(
        one(&q, (50.10, 5.05), (50.10, 5.25), 0.0, 0.0).class,
        SegmentClass::Unknown
    );
}

#[test]
fn base_map_land_gets_2_nm() {
    // Base-map land, and no vector chart anywhere.
    let q = svc(Synth::new(vec![]).with_base(vec![(50.00, 5.00, 50.05, 5.10)]));
    let nm = 1852.0 / 111_195.0; // degrees of latitude in a nautical mile
    // 1.6 nm off: land (the berth is 2 nm), and said to be the base map's.
    let r = one(
        &q,
        (50.05 + 1.6 * nm, 5.0),
        (50.05 + 1.6 * nm, 5.1),
        0.0,
        0.0,
    );
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
    assert!(r.base_map_only);
    // 2.4 nm off: not land, but unknown (the base map has no depths).
    let r = one(
        &q,
        (50.05 + 2.4 * nm, 5.0),
        (50.05 + 2.4 * nm, 5.1),
        0.0,
        0.0,
    );
    assert_eq!(r.class, SegmentClass::Unknown, "{r:?}");
    // A clearance above 2 nm is the berth.
    let r = one(
        &q,
        (50.05 + 2.4 * nm, 5.0),
        (50.05 + 2.4 * nm, 5.1),
        0.0,
        3.0 * 1852.0,
    );
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
    // A leg along the coast comes within the berth where the coast turns.
    let r = one(&q, (50.20, 5.05), (50.04, 5.05), 0.0, 0.0);
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
    assert!(r.base_map_only);
    // Where an ENC covers, the base map is not used: its land is not looked
    // for under the chart, and the chart's water is clear.
    let c = water_cell("ENC2", 22_000, (50.00, 5.00, 50.20, 5.10), 20.0, vec![]);
    let q = svc(Synth::new(vec![c]).with_base(vec![(50.00, 5.00, 50.05, 5.10)]));
    let r = one(&q, (50.10, 5.01), (50.10, 5.09), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Clear, "{r:?}");
    // …but base-map coast just past the ENC's edge is land (the leg says so).
    let q = svc(Synth::new(vec![water_cell(
        "ENC3",
        22_000,
        (50.10, 5.00, 50.20, 5.10),
        20.0,
        vec![],
    )])
    .with_base(vec![(50.00, 5.00, 50.095, 5.10)]));
    let r = one(&q, (50.15, 5.01), (50.15, 5.09), 5.0, 100.0);
    assert_eq!(r.class, SegmentClass::Clear, "{r:?}");
    let r = one(&q, (50.103, 5.01), (50.103, 5.09), 5.0, 100.0);
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
    assert!(r.base_map_only, "{r:?}");
}

#[test]
fn mask_open_only_where_all_charted_and_deep() {
    let c = cell(
        "MASK1",
        22_000,
        (49.90, 4.90, 50.10, 5.10),
        vec![
            depare(49.90, 4.90, 50.10, 5.10, 20.0),
            // A shoal and an island in it.
            depare(49.96, 4.96, 49.98, 5.00, 1.0),
            lndare(50.00, 5.02, 50.08, 5.10),
        ],
    );
    let q = svc(Synth::new(vec![c]));
    let area = whole((49.88, 4.88, 50.12, 5.12));
    let g = q.safety_mask(&area, 0.02, &opts(5.0, 0.0)).unwrap();
    let expect = |span: f64| (span / 0.02_f64).ceil() as u32;
    assert_eq!(
        (g.columns, g.rows),
        (
            expect(area.east_deg - area.west_deg),
            expect(area.north_deg - area.south_deg)
        )
    );
    let at = |lat: f64, lon: f64| {
        let row = ((area.north_deg - lat) / 0.02).floor() as u32;
        let col = ((lon - area.west_deg) / 0.02).floor() as u32;
        cell_value(&g, row, col)
    };
    // Deep, charted water away from everything: open.
    assert_eq!(at(49.93, 5.07), OPEN);
    assert_eq!(at(50.07, 4.93), OPEN);
    // The shoal and the island are never open; the island is land.
    assert_ne!(at(49.97, 4.98), OPEN);
    assert_eq!(at(50.04, 5.06), LAND);
    // Uncharted water far from the chart is not open (it is "open-uncharted"
    // or "check", never "open").
    assert_ne!(at(50.11, 5.11), OPEN);
    assert_ne!(at(49.89, 4.89), OPEN);
    // Every open cell is clear by `check-segments`, every land cell land.
    for row in 0..g.rows {
        for col in 0..g.columns {
            let v = cell_value(&g, row, col);
            let n = area.north_deg - f64::from(row) * 0.02;
            let w = area.west_deg + f64::from(col) * 0.02;
            let (a, b) = ((n - 0.0005, w + 0.0005), (n - 0.0195, w + 0.0195));
            let r = one(&q, a, b, 5.0, 0.0);
            match v {
                OPEN => assert_eq!(r.class, SegmentClass::Clear, "({row},{col}) {r:?}"),
                LAND => assert_eq!(r.class, SegmentClass::Land, "({row},{col}) {r:?}"),
                OPEN_UNCHARTED => assert_eq!(r.class, SegmentClass::Unknown, "({row},{col}) {r:?}"),
                _ => {}
            }
        }
    }
    // A bigger clearance only ever makes fewer cells open.
    let g2 = q.safety_mask(&area, 0.02, &opts(5.0, 3000.0)).unwrap();
    let count = |g: &dhruva_plugin_protocol::SafetyGrid| {
        (0..g.rows)
            .flat_map(|r| (0..g.columns).map(move |c| (r, c)))
            .filter(|(r, c)| cell_value(g, *r, *c) == OPEN)
            .count()
    };
    assert!(count(&g2) < count(&g), "{} {}", count(&g2), count(&g));
    // The padding past the edge, and the wrap: a box across 180 degrees is
    // one call.
    let wrap = whole((50.0, 179.875, 50.125, -179.875));
    let g = q.safety_mask(&wrap, 0.0625, &opts(0.0, 0.0)).unwrap();
    assert_eq!((g.columns, g.rows), (4, 2));
    assert_eq!(g.cells.len(), 2);
}

#[test]
fn ten_thousand_and_one_segments_refused() {
    let q = svc(Synth::new(vec![]));
    let one_seg = seg((50.0, 5.0), (50.0, 5.1));
    let ok = vec![one_seg; 10_000];
    // 10,000 is allowed (nothing is charted, so each is unknown).
    let r = q.check_segments(&ok, &opts(0.0, 0.0)).unwrap();
    assert_eq!(r.len(), 10_000);
    assert!(r.iter().all(|r| r.class == SegmentClass::Unknown));
    let too = vec![one_seg; 10_001];
    assert_eq!(
        q.check_segments(&too, &opts(0.0, 0.0)).unwrap_err(),
        HostError::TooLarge
    );
}

#[test]
fn mask_over_cap_refused() {
    let q = svc(Synth::new(vec![]));
    // 4,000,001 cells is over the cap, and is refused before any work.
    let big = whole((0.0, 0.0, 20.0, 20.002));
    assert_eq!(
        q.safety_mask(&big, 0.01, &opts(0.0, 0.0)).unwrap_err(),
        HostError::TooLarge
    );
    assert_eq!(q.tiles_built(), 0);
    // Bad numbers are invalid-input, and are told before the size.
    for (area, cell_deg) in [
        (whole((10.0, 0.0, 10.0, 1.0)), 0.1),
        (whole((10.0, 5.0, 11.0, 5.0)), 0.1),
        (whole((10.0, 179.0, 11.0, 181.0)), 0.1),
        (whole((10.0, 0.0, 11.0, 1.0)), 0.0),
        (whole((10.0, 0.0, 11.0, 1.0)), f64::NAN),
        (whole((10.0, 180.0, 11.0, -180.0)), 0.1),
    ] {
        assert!(
            matches!(
                q.safety_mask(&area, cell_deg, &opts(0.0, 0.0)),
                Err(HostError::InvalidInput(_))
            ),
            "{area:?} {cell_deg}"
        );
    }
    assert!(matches!(
        q.safety_mask(&whole((10.0, 0.0, 11.0, 1.0)), 0.1, &opts(-1.0, 0.0)),
        Err(HostError::InvalidInput(_))
    ));
}

#[test]
fn bad_numbers_are_invalid_input() {
    let q = svc(Synth::new(vec![]));
    for s in [
        seg((f64::NAN, 0.0), (1.0, 1.0)),
        seg((91.0, 0.0), (1.0, 1.0)),
        seg((1.0, 181.0), (1.0, 1.0)),
        seg((1.0, 0.0), (1.0, f64::INFINITY)),
        // Exactly opposite: no shorter arc.
        seg((0.0, 0.0), (0.0, 180.0)),
    ] {
        assert!(
            matches!(
                q.check_segments(&[s], &opts(0.0, 0.0)),
                Err(HostError::InvalidInput(_))
            ),
            "{s:?}"
        );
    }
    for o in [
        opts(-1.0, 0.0),
        opts(0.0, f64::NAN),
        opts(f64::INFINITY, 0.0),
    ] {
        assert!(matches!(
            q.check_segments(&[seg((1.0, 1.0), (1.0, 2.0))], &o),
            Err(HostError::InvalidInput(_))
        ));
    }
    // One result for each segment, in order, and a zero-length leg is one
    // point.
    let r = q
        .check_segments(
            &[seg((1.0, 1.0), (1.0, 1.0)), seg((1.0, 1.0), (1.0, 2.0))],
            &opts(0.0, 0.0),
        )
        .unwrap();
    assert_eq!(r.len(), 2);
}

#[test]
fn busy_budget_returns_busy_not_wrong() {
    let cells = || {
        vec![water_cell(
            "BUSY1",
            22_000,
            (50.00, 5.00, 50.20, 5.30),
            20.0,
            vec![lndare(50.10, 5.20, 50.12, 5.22)],
        )]
    };
    let mut slow = Synth::new(cells());
    slow.delay = Duration::from_millis(60);
    // A call over its time is told busy, never part of an answer.
    let limits = Limits {
        call_deadline: Duration::from_millis(100),
        ..Limits::default()
    };
    let q = ChartQuery::with_limits(slow.arc(), limits);
    let legs: Vec<_> = (0..30)
        .map(|i| {
            let lon = 5.01 + f64::from(i) * 0.0095;
            seg((50.05, lon), (50.15, lon + 0.004))
        })
        .collect();
    let first = q.check_segments(&legs, &opts(5.0, 0.0));
    assert_eq!(first.unwrap_err(), HostError::Busy);
    let built = q.tiles_built();
    assert!(built > 0, "the tiles it built are kept");
    // The same service answers right once its tiles are there (a few tries:
    // each keeps what it built).
    let mut answer = None;
    for _ in 0..40 {
        match q.check_segments(&legs, &opts(5.0, 0.0)) {
            Ok(r) => {
                answer = Some(r);
                break;
            }
            Err(HostError::Busy) => {}
            Err(e) => panic!("{e:?}"),
        }
    }
    let answer = answer.expect("it finishes with its tiles cached");
    let fresh = svc(Synth::new(cells()));
    assert_eq!(
        answer,
        fresh.check_segments(&legs, &opts(5.0, 0.0)).unwrap()
    );
    // The CPU budget: once spent, calls are refused before any work.
    let mut slow = Synth::new(cells());
    slow.delay = Duration::from_millis(40);
    let limits = Limits {
        call_deadline: Duration::from_secs(30),
        budget_burst_ms: 20.0,
        budget_refill_ms_per_s: 0.001,
        ..Limits::default()
    };
    let q = ChartQuery::with_limits(slow.arc(), limits);
    let r = q.check_segments(&legs[..3], &opts(5.0, 0.0)).unwrap();
    assert_eq!(r.len(), 3);
    assert!(q.budget().left_ms() < 0.0);
    let built = q.tiles_built();
    assert_eq!(
        q.check_segments(&legs[..3], &opts(5.0, 0.0)).unwrap_err(),
        HostError::Busy
    );
    assert_eq!(
        q.safety_mask(&whole((50.0, 5.0, 50.1, 5.1)), 0.05, &opts(0.0, 0.0))
            .unwrap_err(),
        HostError::Busy
    );
    assert_eq!(q.tiles_built(), built, "refused before any work");
}

#[test]
fn the_tile_cache_is_bounded() {
    let c = water_cell("BIG1", 22_000, (40.0, 0.0, 60.0, 20.0), 20.0, vec![]);
    let q = svc(Synth::new(vec![c]));
    // A long leg touches many tiles; the cache never holds more than its
    // entry bound or its byte bound.
    let r = one(&q, (45.0, 1.0), (45.0, 19.0), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Clear);
    assert!(q.tiles_held() <= 2048);
    assert!(q.tile_bytes() <= 96 << 20);
    assert!(q.tiles_built() > 100);
}

/// A line (one part) through the given points.
fn line_geom(pts: &[(f64, f64)]) -> dhruva_s57::Geometry {
    dhruva_s57::Geometry::Line(vec![pts.iter().map(|p| ll(p.0, p.1)).collect()])
}

#[test]
fn a_long_land_line_is_seen_far_from_its_middle() {
    // One 0.4 degree line of land along 50.10 N; its middle is 4 tiles away
    // from where the leg crosses it.
    let line = feature("LNDARE", line_geom(&[(50.10, 5.00), (50.10, 5.40)]), &[]);
    let c = water_cell(
        "LINE1",
        22_000,
        (50.00, 5.00, 50.20, 5.45),
        20.0,
        vec![line],
    );
    let q = svc(Synth::new(vec![c]));
    let r = one(&q, (50.05, 5.02), (50.15, 5.02), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
    assert!(near(r.first_fail, 50.10, 5.02, 2e-4), "{r:?}");
    // The clearance sees it too, from a leg that does not cross it.
    let r = one(&q, (50.05, 5.30), (50.07, 5.30), 5.0, 4000.0);
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
    // The mask never calls open a cell the line crosses.
    let area = whole((50.06, 5.00, 50.14, 5.12));
    let g = q.safety_mask(&area, 0.02, &opts(5.0, 0.0)).unwrap();
    for row in 0..g.rows {
        for col in 0..g.columns {
            let n = area.north_deg - f64::from(row) * 0.02;
            if n - 0.02 < 50.10 && 50.10 < n {
                assert_ne!(cell_value(&g, row, col), OPEN, "({row},{col})");
            }
        }
    }
}

#[test]
fn a_long_danger_line_is_seen_far_from_its_middle() {
    let line = feature(
        "OBSTRN",
        line_geom(&[(50.10, 5.00), (50.10, 5.40)]),
        &[("VALSOU", "1")],
    );
    let c = water_cell(
        "LINE2",
        22_000,
        (50.00, 5.00, 50.20, 5.45),
        20.0,
        vec![line],
    );
    let q = svc(Synth::new(vec![c]));
    let r = one(&q, (50.05, 5.02), (50.15, 5.02), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Shallow, "{r:?}");
    // Deep enough for it: clear.
    assert_eq!(
        one(&q, (50.05, 5.02), (50.15, 5.02), 0.5, 0.0).class,
        SegmentClass::Clear
    );
}

#[test]
fn a_long_thin_land_area_is_seen_far_from_its_middle() {
    let c = water_cell(
        "LINE3",
        22_000,
        (50.00, 5.00, 50.20, 5.45),
        20.0,
        vec![lndare(50.0999, 5.00, 50.1001, 5.40)],
    );
    let q = svc(Synth::new(vec![c]));
    let r = one(&q, (50.05, 5.02), (50.15, 5.02), 5.0, 0.0);
    assert_eq!(r.class, SegmentClass::Land, "{r:?}");
}

#[test]
fn a_long_line_is_cut_at_the_finer_charts_edge() {
    // The line runs under a finer chart: only the part outside it counts.
    let coarse = water_cell(
        "LINE4",
        90_000,
        (50.00, 5.00, 50.20, 5.45),
        20.0,
        vec![feature(
            "LNDARE",
            line_geom(&[(50.10, 5.00), (50.10, 5.40)]),
            &[],
        )],
    );
    let fine = water_cell("LINE5", 5_000, (50.08, 5.15, 50.12, 5.25), 12.0, vec![]);
    let q = svc(Synth::new(vec![coarse, fine]));
    assert_eq!(
        one(&q, (50.05, 5.20), (50.15, 5.20), 5.0, 0.0).class,
        SegmentClass::Clear
    );
    assert_eq!(
        one(&q, (50.05, 5.02), (50.15, 5.02), 5.0, 0.0).class,
        SegmentClass::Land
    );
    assert_eq!(
        one(&q, (50.05, 5.30), (50.15, 5.30), 5.0, 0.0).class,
        SegmentClass::Land
    );
}

#[test]
fn a_reach_past_85_degrees_is_unknown() {
    for (sign, name) in [(1.0, "POLAR1"), (-1.0, "POLAR2")] {
        let (s, n) = if sign > 0.0 {
            (84.0, 85.05)
        } else {
            (-85.05, -84.0)
        };
        let c = water_cell(name, 22_000, (s, -5.0, n, 5.0), 20.0, vec![]);
        let q = svc(Synth::new(vec![c]));
        let (a, b) = ((sign * 84.97, 0.0), (sign * 84.97, 0.1));
        // 1 km of clearance stays below 85 degrees.
        assert_eq!(one(&q, a, b, 5.0, 1000.0).class, SegmentClass::Clear);
        // 5 km (0.045 degrees) and 8 km reach past 85: not charted, however
        // deep the charted water is.
        for cl in [5000.0, 8000.0] {
            let r = one(&q, a, b, 5.0, cl);
            assert_eq!(r.class, SegmentClass::Unknown, "{sign} {cl} {r:?}");
        }
    }
}

#[test]
fn one_calls_tiles_are_held_within_its_cap() {
    let cells = || {
        vec![water_cell(
            "CAP1",
            22_000,
            (40.0, 0.0, 60.0, 20.0),
            20.0,
            vec![],
        )]
    };
    let leg = [seg((45.0, 1.0), (45.0, 4.0))];
    let full = ChartQuery::new(Synth::new(cells()).arc());
    let r_full = full.check_segments(&leg, &opts(5.0, 0.0)).unwrap();
    let peak_full = full.peak_call_tile_bytes();
    assert!(peak_full > 0);
    // A tiny cap: the same answer, never a partial one, with far less held.
    let cap = peak_full / 10;
    let limits = Limits {
        call_tile_bytes: cap,
        ..Limits::default()
    };
    let small = ChartQuery::with_limits(Synth::new(cells()).arc(), limits);
    let r_small = small.check_segments(&leg, &opts(5.0, 0.0)).unwrap();
    assert_eq!(r_small[0].class, r_full[0].class);
    assert!(
        small.peak_call_tile_bytes() * 3 < peak_full,
        "{} {peak_full}",
        small.peak_call_tile_bytes()
    );
}

/// A small, fast, repeatable random number generator (no dependency).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[(self.next() % xs.len() as u64) as usize]
    }
    fn rect(&mut self, lat: (f64, f64), lon: (f64, f64), max: f64) -> (f64, f64, f64, f64) {
        let (s, w) = (self.f(lat.0, lat.1), self.f(lon.0, lon.1));
        (s, w, s + self.f(0.001, max), w + self.f(0.001, max))
    }
}

/// Random charts: cells of several scales (equal ones too) that overlap and
/// leave gaps, depth areas with holes between them, land, islets, rocks,
/// wrecks, soundings, drying banks, and base-map coasts.
fn random_charts(rng: &mut Rng, lat0: f64, lon0: f64) -> Synth {
    let span = 0.30;
    let mut cells = Vec::new();
    for ci in 0..rng.pick(&[1usize, 2, 3, 3]) {
        let cover = rng.rect((lat0, lat0 + 0.1), (lon0, lon0 + 0.1), span);
        let cover = (
            cover.0,
            cover.1,
            cover.2.max(cover.0 + 0.08),
            cover.3.max(cover.1 + 0.08),
        );
        let scale = rng.pick(&[5_000u32, 22_000, 22_000, 90_000, 350_000]);
        let mut f = Vec::new();
        for _ in 0..rng.pick(&[1usize, 2, 4, 6]) {
            let r = rng.rect((cover.0, cover.2), (cover.1, cover.3), 0.12);
            let d = rng.pick(&[-1.5, 0.5, 2.0, 5.0, 12.0, 30.0]);
            f.push(depare(r.0, r.1, r.2, r.3, d));
        }
        if !rng.next().is_multiple_of(3) {
            f.push(depare(
                cover.0,
                cover.1,
                cover.2,
                cover.3,
                rng.pick(&[8.0, 20.0]),
            ));
        }
        for _ in 0..rng.pick(&[0usize, 1, 2]) {
            let r = rng.rect((cover.0, cover.2), (cover.1, cover.3), 0.03);
            f.push(lndare(r.0, r.1, r.2, r.3));
        }
        for _ in 0..rng.pick(&[0usize, 2, 5]) {
            let (la, lo) = (rng.f(cover.0, cover.2), rng.f(cover.1, cover.3));
            match rng.next() % 4 {
                0 => f.push(rock(la, lo, rng.pick(&[0.5, 3.0, 9.0]))),
                1 => f.push(wreck(la, lo, rng.pick(&[2.0, 6.0, 15.0]))),
                2 => f.push(islet(la, lo)),
                _ => f.push(sounding(la, lo, rng.pick(&[1.0, 4.0, 10.0]))),
            }
        }
        cells.push(cell(&format!("RND{ci}"), scale, cover, f));
    }
    let mut base = Vec::new();
    for _ in 0..rng.pick(&[0usize, 1, 2]) {
        base.push(rng.rect((lat0, lat0 + 0.2), (lon0, lon0 + 0.2), 0.08));
    }
    Synth::new(cells).with_base(base)
}

/// The mask is never more optimistic than `check-segments` (WIT
/// `safety-grid`): over random charts, a segment lying wholly in an `open`
/// cell checks `clear`, one in an `open-uncharted` cell never checks `land`
/// or `shallow` (and is never clear), one in a `land` cell checks `land`.
#[test]
fn mask_is_never_more_optimistic_than_check() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut seen = [0usize; 4];
    for round in 0..14 {
        let (lat0, lon0) = if round % 7 == 6 {
            // Across 180 degrees.
            (rng.f(-10.0, 10.0), 179.9)
        } else {
            (rng.f(-60.0, 60.0), rng.f(-170.0, 170.0))
        };
        let q = svc(random_charts(&mut rng, lat0, lon0));
        let cell_deg = rng.pick(&[0.01, 0.02, 0.04]);
        let min_depth = rng.pick(&[0.0, 3.0, 8.0]);
        let clearance = rng.pick(&[0.0, 60.0, 400.0, 2500.0]);
        let o = opts(min_depth, clearance);
        let west = lon0 - 0.04;
        let east = if west + 0.5 > 180.0 {
            west + 0.5 - 360.0
        } else {
            west + 0.5
        };
        let area = whole((lat0 - 0.04, west, lat0 + 0.46, east));
        let g = q.safety_mask(&area, cell_deg, &o).unwrap();
        for row in 0..g.rows {
            for col in 0..g.columns {
                let v = cell_value(&g, row, col);
                seen[v as usize] += 1;
                if v == 0 {
                    continue;
                }
                let n = area.north_deg - f64::from(row) * cell_deg;
                let s = n - cell_deg;
                let w = area.west_deg + f64::from(col) * cell_deg;
                let mut legs = Vec::new();
                for _ in 0..4 {
                    let p = |rng: &mut Rng| {
                        let lon = w + rng.f(0.0, cell_deg);
                        let lon = if lon > 180.0 { lon - 360.0 } else { lon };
                        (rng.f(s, n), lon)
                    };
                    let (a, b) = (p(&mut rng), p(&mut rng));
                    legs.push(seg(a, b));
                }
                // The corners and the centre as points.
                for (la, lo) in [(s, w), (n, w + cell_deg / 2.0), (s + cell_deg / 2.0, w)] {
                    let lo = if lo > 180.0 { lo - 360.0 } else { lo };
                    legs.push(seg((la, lo), (la, lo)));
                }
                let res = q.check_segments(&legs, &o).unwrap();
                for (leg, r) in legs.iter().zip(&res) {
                    match v {
                        OPEN => assert_eq!(
                            r.class,
                            SegmentClass::Clear,
                            "round {round} open cell ({row},{col}) {leg:?} {r:?} {o:?}"
                        ),
                        OPEN_UNCHARTED => assert_eq!(
                            r.class,
                            SegmentClass::Unknown,
                            "round {round} uncharted cell ({row},{col}) {leg:?} {r:?} {o:?}"
                        ),
                        LAND => assert_eq!(
                            r.class,
                            SegmentClass::Land,
                            "round {round} land cell ({row},{col}) {leg:?} {r:?} {o:?}"
                        ),
                        _ => unreachable!(),
                    }
                }
            }
        }
    }
    // The generator reaches every kind of cell.
    assert!(seen[OPEN as usize] > 0, "{seen:?}");
    assert!(seen[LAND as usize] > 0, "{seen:?}");
    assert!(seen[0] > 0, "{seen:?}");
    let _ = (Arc::new(0), seen[OPEN_UNCHARTED as usize]);
}

/// Finished masks kept for the next route. A kept answer must be the one a
/// fresh service would give: a stale one is worse than a slow one.
mod kept_masks {
    use super::*;
    use dhruva_plugin_protocol::{ChartOptions, SafetyGrid};
    use std::sync::atomic::Ordering;

    const BOX: (f64, f64, f64, f64) = (50.0, 5.0, 50.2, 5.3);
    const AREA: (f64, f64, f64, f64) = (50.04, 5.04, 50.16, 5.16);

    /// Water 10 m deep with a block of land in it.
    fn charts() -> Synth {
        Synth::new(vec![water_cell(
            "KEPT1",
            22_000,
            BOX,
            10.0,
            vec![lndare(50.10, 5.10, 50.11, 5.11)],
        )])
    }

    /// Limits whose CPU budget a test cannot spend.
    fn roomy() -> Limits {
        Limits {
            call_deadline: Duration::from_secs(60),
            budget_burst_ms: 1e9,
            ..Limits::default()
        }
    }

    /// Makes the service drop (nearly) every tile it holds: a long leg far
    /// away touches more tiles than the tile cache holds.
    fn evict_tiles(q: &ChartQuery) {
        let before = q.tiles_built();
        q.check_segments(&[seg((0.0, -170.0), (0.0, 30.0))], &opts(0.0, 0.0))
            .unwrap();
        assert!(q.tiles_built() - before > 2048);
    }

    fn ask(q: &ChartQuery, area: (f64, f64, f64, f64), cell: f64, o: ChartOptions) -> SafetyGrid {
        q.safety_mask(&whole(area), cell, &o).expect("a mask")
    }

    #[test]
    fn the_same_mask_again_reads_no_chart() {
        let q = ChartQuery::with_limits(charts().arc(), roomy());
        let o = opts(5.0, 100.0);
        let first = ask(&q, AREA, 0.01, o);
        assert_eq!(q.mask_answers_held(), 1);
        assert!(q.mask_answer_bytes() > first.cells.len());
        evict_tiles(&q);
        let built = q.tiles_built();
        assert_eq!(ask(&q, AREA, 0.01, o), first);
        assert_eq!(q.tiles_built(), built, "no tile was built");
        // The tiles of the area were indeed gone: another question about
        // it builds them again.
        ask(&q, AREA, 0.01, opts(5.0, 101.0));
        assert!(q.tiles_built() > built);
    }

    #[test]
    fn new_charts_give_the_new_answer() {
        let s = Arc::new(charts());
        let q = ChartQuery::new(s.clone());
        let o = opts(5.0, 0.0);
        let first = ask(&q, AREA, 0.01, o);
        s.added.lock().unwrap().push(water_cell(
            "NEW1",
            5_000,
            (50.05, 5.05, 50.07, 5.07),
            10.0,
            vec![lndare(50.055, 5.055, 50.065, 5.065)],
        ));
        s.generation.store(2, Ordering::Relaxed);
        let second = ask(&q, AREA, 0.01, o);
        assert_ne!(second, first);
        let mut fresh = charts();
        fresh.cells.extend(s.added.lock().unwrap().iter().cloned());
        assert_eq!(second, ask(&svc(fresh), AREA, 0.01, o));
        assert_eq!(q.mask_answers_held(), 1, "the old one is gone");
    }

    #[test]
    fn every_part_of_the_question_counts() {
        let q = ChartQuery::new(charts().arc());
        let (s, w, n, e) = AREA;
        let base = (AREA, 0.01, 5.0, 100.0);
        let first = ask(&q, base.0, base.1, opts(base.2, base.3));
        let others = [
            (AREA, 0.01, 15.0, 100.0),
            (AREA, 0.01, 5.0, 2000.0),
            (AREA, 0.02, 5.0, 100.0),
            ((s + 0.02, w, n, e), 0.01, 5.0, 100.0),
            ((s, w + 0.02, n, e), 0.01, 5.0, 100.0),
            ((s, w, n - 0.02, e), 0.01, 5.0, 100.0),
            ((s, w, n, e - 0.02), 0.01, 5.0, 100.0),
            // The smallest change there is is another question too.
            ((s, w, n, f64::from_bits(e.to_bits() + 1)), 0.01, 5.0, 100.0),
        ];
        for (i, (area, cell, depth, cl)) in others.into_iter().enumerate() {
            let got = ask(&q, area, cell, opts(depth, cl));
            assert_eq!(q.mask_answers_held(), i + 2, "question {i} is new");
            let fresh = svc(charts());
            assert_eq!(got, ask(&fresh, area, cell, opts(depth, cl)), "{i}");
            if i < 7 {
                assert_ne!(got, first, "question {i} has another answer");
            }
        }
        assert_eq!(ask(&q, base.0, base.1, opts(base.2, base.3)), first);
    }

    #[test]
    fn a_call_out_of_time_keeps_nothing() {
        let mut slow = charts();
        slow.delay = Duration::from_millis(30);
        let limits = Limits {
            call_deadline: Duration::from_millis(100),
            ..roomy()
        };
        let q = ChartQuery::with_limits(slow.arc(), limits);
        let (area, o) = (whole((50.0, 5.0, 50.2, 5.3)), opts(5.0, 0.0));
        assert_eq!(q.safety_mask(&area, 0.02, &o), Err(HostError::Busy));
        assert_eq!(q.mask_answers_held(), 0);
        assert_eq!(q.mask_answer_bytes(), 0);
        // Asked again, it gets on with the tiles it has and is right.
        let got = (0..40)
            .find_map(|_| match q.safety_mask(&area, 0.02, &o) {
                Ok(g) => Some(g),
                Err(HostError::Busy) => None,
                Err(e) => panic!("{e:?}"),
            })
            .expect("it finishes with its tiles cached");
        assert_eq!(got, svc(charts()).safety_mask(&area, 0.02, &o).unwrap());
        assert_eq!(q.mask_answers_held(), 1);
    }

    #[test]
    fn a_refused_or_failed_call_keeps_nothing() {
        let s = Arc::new(charts());
        let q = ChartQuery::new(s.clone());
        assert_eq!(
            q.safety_mask(&whole(AREA), 0.01, &opts(5.0, 2_000_000.0)),
            Err(HostError::TooLarge)
        );
        *s.hook.lock().unwrap() = Some(Box::new(|_| panic!("a bad chart")));
        assert!(matches!(
            q.safety_mask(&whole(AREA), 0.01, &opts(5.0, 0.0)),
            Err(HostError::Failed(_))
        ));
        assert_eq!(q.mask_answers_held(), 0);
        let got = ask(&q, AREA, 0.01, opts(5.0, 0.0));
        assert_eq!(got, ask(&svc(charts()), AREA, 0.01, opts(5.0, 0.0)));
    }

    #[test]
    fn charts_changed_in_the_middle_of_a_call_are_not_kept() {
        let s = Arc::new(charts());
        let q = ChartQuery::new(s.clone());
        let o = opts(5.0, 0.0);
        *s.hook.lock().unwrap() = Some(Box::new(|s| {
            s.generation.store(2, Ordering::Relaxed);
        }));
        ask(&q, AREA, 0.01, o);
        assert_eq!(s.generation.load(Ordering::Relaxed), 2, "the hook ran");
        assert_eq!(q.mask_answers_held(), 0);
        let again = ask(&q, AREA, 0.01, o);
        assert_eq!(q.mask_answers_held(), 1);
        assert_eq!(again, ask(&svc(charts()), AREA, 0.01, o));
    }

    /// The finer chart, with land the general one lacks, cannot be read at
    /// first. A mask made without it is more hopeful than it should be, so
    /// it is not kept, nor is one made later from the same cached tiles.
    #[test]
    fn a_mask_made_while_a_chart_could_not_be_read_is_not_kept() {
        let with_harbour = || {
            let mut s = charts();
            s.cells.push(water_cell(
                "HARBOUR",
                5_000,
                (50.05, 5.05, 50.07, 5.07),
                10.0,
                vec![lndare(50.055, 5.055, 50.065, 5.065)],
            ));
            s
        };
        let s = Arc::new(with_harbour());
        *s.broken.lock().unwrap() = vec!["HARBOUR".into()];
        let q = ChartQuery::with_limits(s.clone(), roomy());
        let o = opts(5.0, 0.0);
        let without = ask(&q, AREA, 0.01, o);
        assert_eq!(q.mask_answers_held(), 0);
        // It loads now, but the tiles built without it are still cached.
        s.broken.lock().unwrap().clear();
        let built = q.tiles_built();
        assert_eq!(ask(&q, AREA, 0.01, o), without);
        assert_eq!(q.tiles_built(), built, "from the cached tiles");
        assert_eq!(q.mask_answers_held(), 0);
        // Built again, the tiles are whole and the answer is kept.
        evict_tiles(&q);
        let whole = ask(&q, AREA, 0.01, o);
        assert_ne!(whole, without);
        assert_eq!(whole, ask(&svc(with_harbour()), AREA, 0.01, o));
        assert_eq!(q.mask_answers_held(), 1);
    }

    #[test]
    fn a_kept_mask_needs_no_budget() {
        let mut slow = charts();
        slow.delay = Duration::from_millis(5);
        let limits = Limits {
            call_deadline: Duration::from_secs(30),
            budget_burst_ms: 1.0,
            budget_refill_ms_per_s: 0.001,
            ..Limits::default()
        };
        let q = ChartQuery::with_limits(slow.arc(), limits);
        let o = opts(5.0, 0.0);
        let first = ask(&q, AREA, 0.01, o);
        let left = q.budget().left_ms();
        assert!(left < 0.0);
        assert_eq!(ask(&q, AREA, 0.01, o), first);
        assert!(q.budget().left_ms() - left < 1.0, "nothing was charged");
        assert!(q.budget().left_ms() >= left);
        assert_eq!(
            q.safety_mask(&whole(AREA), 0.01, &opts(6.0, 0.0)),
            Err(HostError::Busy)
        );
        // Bad input is refused as before.
        assert!(matches!(
            q.safety_mask(&whole(AREA), 0.01, &opts(-1.0, 0.0)),
            Err(HostError::InvalidInput(_))
        ));
    }

    #[test]
    fn kept_masks_are_bounded_and_the_last_used_stays() {
        let q = ChartQuery::with_limits(Synth::new(vec![]).arc(), roomy());
        let o = opts(0.0, 0.0);
        // One-cell masks, all different.
        let other = |i: usize| {
            let s = 20.0 + i as f64 * 1e-7;
            (s, 5.0, s + 0.001, 5.001)
        };
        let mine = (10.0, 5.0, 10.001, 5.001);
        let kept = ask(&q, mine, 0.001, o);
        let fill = MASK_CACHE_ENTRIES - 1;
        for i in 0..fill {
            ask(&q, other(i), 0.001, o);
        }
        assert_eq!(q.mask_answers_held(), MASK_CACHE_ENTRIES);
        // Used again, so it is not the next to go.
        ask(&q, mine, 0.001, o);
        for i in fill..fill + 100 {
            ask(&q, other(i), 0.001, o);
        }
        assert_eq!(q.mask_answers_held(), MASK_CACHE_ENTRIES);
        assert!(q.mask_answer_bytes() <= MASK_CACHE_BYTES);
        evict_tiles(&q);
        let built = q.tiles_built();
        assert_eq!(ask(&q, mine, 0.001, o), kept);
        assert_eq!(q.tiles_built(), built, "still held");
        ask(&q, other(0), 0.001, o);
        assert!(q.tiles_built() > built, "the oldest went");
    }

    /// Over random charts that change now and then, and questions asked
    /// again and slightly changed: every answer is that of a fresh service
    /// on the same charts.
    #[test]
    fn a_kept_mask_is_always_the_fresh_answer() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        let (mut hits, mut asked) = (0, 0);
        for round in 0..6 {
            let (lat0, lon0) = if round == 5 {
                (rng.f(-10.0, 10.0), 179.9)
            } else {
                (rng.f(-60.0, 60.0), rng.f(-170.0, 170.0))
            };
            let seed = rng.next() | 1;
            let charts = || random_charts(&mut Rng(seed), lat0, lon0);
            let s = Arc::new(charts());
            let q = ChartQuery::with_limits(s.clone(), roomy());
            let wrap = |l: f64| if l > 180.0 { l - 360.0 } else { l };
            let area = (lat0, lon0, lat0 + 0.2, wrap(lon0 + 0.2));
            let mut question = (area, 0.02, 3.0, 60.0);
            let mut past = vec![question];
            for step in 0..30 {
                match rng.next() % 8 {
                    0 => {
                        let c = rng.rect((lat0, lat0 + 0.15), (lon0, lon0 + 0.15), 0.05);
                        let c = (
                            c.0,
                            c.1,
                            c.2,
                            c.3.min(if lon0 > 179.0 { 180.0 } else { c.3 }),
                        );
                        if c.1 < c.3 {
                            s.added.lock().unwrap().push(water_cell(
                                &format!("ADD{step}"),
                                5_000,
                                c,
                                rng.pick(&[1.0, 30.0]),
                                vec![],
                            ));
                            s.generation.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    1 => question.1 = rng.pick(&[0.01, 0.02, 0.04]),
                    2 => question.2 = rng.pick(&[0.0, 3.0, 8.0]),
                    3 => question.3 = rng.pick(&[0.0, 60.0, 400.0, 2500.0]),
                    4 => question.0.0 = lat0 + rng.pick(&[0.0, 0.005]),
                    5 | 6 => question = rng.pick(&past),
                    _ => {}
                }
                past.push(question);
                let (a, cell, depth, cl) = question;
                let held = q.mask_answers_held();
                let got = ask(&q, a, cell, opts(depth, cl));
                asked += 1;
                hits += usize::from(q.mask_answers_held() == held);
                let mut fresh = charts();
                fresh.cells.extend(s.added.lock().unwrap().iter().cloned());
                let want = ask(&svc(fresh), a, cell, opts(depth, cl));
                assert_eq!(got, want, "round {round} step {step} {question:?}");
            }
        }
        assert!(hits > 20 && hits < asked, "{hits} of {asked}");
    }
}

/// Every `.000` file under `dir`, at any depth, sorted.
fn base_cells(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "000") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// On real ENCs (up to 12 cells of `DHRUVA_TEST_ENC`): the edge of every
/// land area is land; a batch of 2,000 legs inside the cells is answered
/// with one result each; the mask over a cell never claims what a check of
/// a leg in an open cell does not bear out. Timing is printed; in a
/// release build a batch of 2,000 legs must take under 10 s.
#[test]
#[ignore = "needs DHRUVA_TEST_ENC: a folder of S-57 cells (<CELL>/ENC_ROOT/<CELL>/<CELL>.000)"]
fn real_enc_land_is_land_and_the_mask_agrees() {
    let Some(root) = std::env::var_os("DHRUVA_TEST_ENC") else {
        panic!("set DHRUVA_TEST_ENC to a folder of ENC cells");
    };
    let cache = tempfile::tempdir().unwrap();
    let mut cells = Vec::new();
    for path in base_cells(std::path::Path::new(&root)).into_iter().take(12) {
        let Ok(c) = dhruva_s57::open_prepared(&path, cache.path()) else {
            continue;
        };
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let scale = c.cell.compilation_scale;
        cells.push(dhruva_engine::plugins::chart_query::CellRef {
            name,
            rank: dhruva_engine::plugins::chart_query::enc_rank(scale),
            cell: Arc::new(c),
        });
    }
    assert!(!cells.is_empty(), "no cell under the folder");
    let bounds: Vec<_> = cells.iter().map(|c| c.cell.cell.bounds).collect();
    let q = svc(Synth::new(cells.clone()));
    let mut rng = Rng(0x1234_5678_9abc_def1);
    for c in &cells {
        // The finest chart at a place decides: a land edge of a coarse cell
        // that a finer cell covers may be water there, so only edges no
        // finer cell covers are held to it.
        let finer_covers = |lat: f64, lon: f64| {
            cells.iter().any(|o| {
                o.rank > c.rank
                    && o.cell.cell.bounds.south <= lat
                    && lat <= o.cell.cell.bounds.north
                    && o.cell.cell.bounds.west <= lon
                    && lon <= o.cell.cell.bounds.east
            })
        };
        let mut checked = 0;
        for f in &c.cell.cell.features {
            if f.class != "LNDARE" {
                continue;
            }
            if let dhruva_s57::Geometry::Area(rings) = &f.geometry {
                for p in rings.iter().flatten().take(40) {
                    if finer_covers(p.lat, p.lon) {
                        continue;
                    }
                    let r = one(&q, (p.lat, p.lon), (p.lat, p.lon), 0.0, 0.0);
                    assert_eq!(r.class, SegmentClass::Land, "{}: {p:?} {r:?}", c.name);
                    checked += 1;
                }
            }
        }
        eprintln!("{}: {checked} land edge points are land", c.name);
    }
    let started = std::time::Instant::now();
    let mut legs = Vec::new();
    for i in 0..2000 {
        let b = bounds[i % bounds.len()];
        let (la, lo) = (rng.f(b.south, b.north), rng.f(b.west, b.east));
        legs.push(seg(
            (la, lo),
            (la + rng.f(-0.02, 0.02), lo + rng.f(-0.02, 0.02)),
        ));
    }
    let res = q.check_segments(&legs, &opts(5.0, 100.0)).unwrap();
    let took = started.elapsed();
    eprintln!("2000 legs in {took:?}");
    assert_eq!(res.len(), 2000);
    if !cfg!(debug_assertions) {
        assert!(took < Duration::from_secs(10), "{took:?}");
    }
    for b in bounds.iter().take(3) {
        let area = whole((
            b.south,
            b.west,
            b.north.min(b.south + 0.2),
            b.east.min(b.west + 0.2),
        ));
        let o = opts(5.0, 100.0);
        let g = q.safety_mask(&area, 0.002, &o).unwrap();
        let mut tested = 0;
        for row in 0..g.rows {
            for col in 0..g.columns {
                if cell_value(&g, row, col) != OPEN || tested >= 300 {
                    continue;
                }
                let n = area.north_deg - f64::from(row) * 0.002;
                let w = area.west_deg + f64::from(col) * 0.002;
                let r = one(
                    &q,
                    (n - 0.0001, w + 0.0001),
                    (n - 0.0019, w + 0.0019),
                    5.0,
                    100.0,
                );
                assert_eq!(r.class, SegmentClass::Clear, "({row},{col}) {r:?}");
                tested += 1;
            }
        }
        eprintln!("mask: {tested} open cells bear out");
    }
}

/// Faults that the tests above did not catch (found by breaking the code
/// on purpose): each test here fails if its fault is put back.
mod guards {
    use super::*;
    use SegmentClass as C;
    use dhruva_s57::{Feature, Geometry};
    use std::sync::atomic::Ordering;

    const BOX: (f64, f64, f64, f64) = (50.0, 5.0, 50.2, 5.3);

    fn with(f: Vec<Feature>) -> ChartQuery {
        ChartQuery::new(Synth::new(vec![water_cell("T", 22_000, BOX, 30.0, f)]).arc())
    }

    fn over(q: &ChartQuery, d: f64) -> C {
        one(q, (50.05, 5.1), (50.15, 5.1), d, 0.0).class
    }

    fn pt(class: &str, a: &[(&str, &str)]) -> Feature {
        feature(class, Geometry::Point(ll(50.1, 5.1)), a)
    }

    #[test]
    fn unknown_depth_danger() {
        assert_eq!(over(&with(vec![pt("OBSTRN", &[])]), 2.0), C::Shallow);
    }

    #[test]
    fn drying_danger_at_zero_depth() {
        let q = with(vec![pt("UWTROC", &[("WATLEV", "4")])]);
        assert_eq!(over(&q, 0.0), C::Shallow);
    }

    #[test]
    fn danger_area() {
        let f = area(
            "OBSTRN",
            vec![ring(50.09, 5.09, 50.11, 5.11)],
            &[("VALSOU", "1")],
        );
        assert_eq!(over(&with(vec![f]), 5.0), C::Shallow);
    }

    #[test]
    fn great_circle() {
        let cover = (59.0, 0.0, 63.0, 40.0);
        // The arc between two points at 60 N, 20 degrees apart, bulges
        // north of 60: a rock on the straight lat/lon line is not on it.
        let q = ChartQuery::new(
            Synth::new(vec![water_cell(
                "G",
                90_000,
                cover,
                50.0,
                vec![rock(60.0, 20.0, 1.0)],
            )])
            .arc(),
        );
        let r = one(&q, (60.0, 10.0), (60.0, 30.0), 5.0, 0.0);
        assert_eq!(r.class, C::Clear, "{r:?}");
        // The latitude of the arc at 20 E.
        let lat = {
            let (p, dl) = (60f64.to_radians(), 20f64.to_radians());
            let (bx, by) = (p.cos() * dl.cos(), p.cos() * dl.sin());
            (p.sin() + p.sin())
                .atan2(((p.cos() + bx).powi(2) + by * by).sqrt())
                .to_degrees()
        };
        let q = ChartQuery::new(
            Synth::new(vec![water_cell(
                "G",
                90_000,
                cover,
                50.0,
                vec![rock(lat, 20.0, 1.0)],
            )])
            .arc(),
        );
        assert_eq!(
            one(&q, (60.0, 10.0), (60.0, 30.0), 5.0, 5.0).class,
            C::Shallow
        );
    }

    #[test]
    fn across_180() {
        let w = water_cell("W", 22_000, (10.0, 179.8, 10.2, 180.0), 30.0, vec![]);
        let e = water_cell(
            "E",
            22_000,
            (10.0, -180.0, 10.2, -179.8),
            30.0,
            vec![rock(10.1, -179.95, 1.0)],
        );
        let q = ChartQuery::new(Synth::new(vec![w, e]).arc());
        let r = one(&q, (10.1, 179.9), (10.1, -179.9), 5.0, 50.0);
        assert_eq!(r.class, C::Shallow, "{r:?}");
        let r = one(&q, (10.05, 179.9), (10.05, -179.9), 5.0, 50.0);
        assert_eq!(r.class, C::Clear, "{r:?}");
        // Clearance from the west side reaches a rock just east of 180.
        let w = water_cell("W", 22_000, (10.0, 179.8, 10.2, 180.0), 30.0, vec![]);
        let e = water_cell(
            "E",
            22_000,
            (10.0, -180.0, 10.2, -179.8),
            30.0,
            vec![rock(10.1, -179.9999, 1.0)],
        );
        let q = ChartQuery::new(Synth::new(vec![w, e]).arc());
        assert_eq!(
            one(&q, (10.1, 179.9), (10.1, 179.999), 5.0, 500.0).class,
            C::Shallow
        );
    }

    #[test]
    fn new_generation_is_read() {
        let s = Arc::new(Synth::new(vec![water_cell("T", 22_000, BOX, 3.0, vec![])]));
        let q = ChartQuery::new(s.clone());
        assert_eq!(over(&q, 5.0), C::Shallow);
        let n = q.tiles_built();
        assert_eq!(over(&q, 5.0), C::Shallow);
        assert_eq!(q.tiles_built(), n);
        s.generation.store(2, Ordering::Relaxed);
        over(&q, 5.0);
        assert!(q.tiles_built() > n);
    }

    #[test]
    fn coarse_rock_under_finer_chart() {
        let c = water_cell("C", 90_000, BOX, 30.0, vec![rock(50.1, 5.1, 1.0)]);
        let f = water_cell("F", 5_000, (50.05, 5.05, 50.15, 5.15), 30.0, vec![]);
        let q = ChartQuery::new(Synth::new(vec![c, f]).arc());
        assert_eq!(over(&q, 5.0), C::Clear);
    }
}

/// Fixed structures a vessel can hit. A leg straight across one, in 30 m
/// water with 5 m asked for and no clearance, is never `clear`, and the
/// mask never calls the place `open`.
mod structures {
    use super::*;
    use SegmentClass as C;
    use dhruva_s57::{Feature, Geometry};

    const BOX: (f64, f64, f64, f64) = (50.0, 5.0, 50.2, 5.3);
    /// Middle of a mask cell (0.02 degrees from the box's north edge), so
    /// the structure is not on a cell's edge.
    const AT: (f64, f64) = (50.11, 5.11);

    /// The structure `class` as a point, a line (east-west through `AT`)
    /// and a small area round `AT`.
    fn shapes(class: &str, attrs: &[(&str, &str)]) -> [(&'static str, Feature); 3] {
        let (lat, lon) = AT;
        [
            (
                "point",
                feature(class, Geometry::Point(ll(lat, lon)), attrs),
            ),
            (
                "line",
                feature(
                    class,
                    Geometry::Line(vec![vec![ll(lat, lon - 0.03), ll(lat, lon + 0.03)]]),
                    attrs,
                ),
            ),
            (
                "area",
                area(
                    class,
                    vec![ring(lat - 0.004, lon - 0.004, lat + 0.004, lon + 0.004)],
                    attrs,
                ),
            ),
        ]
    }

    fn query(f: Feature) -> ChartQuery {
        ChartQuery::new(Synth::new(vec![water_cell("T", 22_000, BOX, 30.0, vec![f])]).arc())
    }

    /// A leg north through `AT`.
    fn leg(q: &ChartQuery) -> SegmentResult {
        one(q, (AT.0 - 0.05, AT.1), (AT.0 + 0.05, AT.1), 5.0, 0.0)
    }

    fn mask_at(q: &ChartQuery) -> u8 {
        let area = whole(BOX);
        let g = q.safety_mask(&area, 0.02, &opts(5.0, 0.0)).unwrap();
        let row = ((area.north_deg - AT.0) / 0.02).floor() as u32;
        let col = ((AT.1 - area.west_deg) / 0.02).floor() as u32;
        cell_value(&g, row, col)
    }

    /// Every geometry of `class` blocks the leg and the mask.
    fn blocks(class: &str, geometries: &[&str]) {
        for (kind, f) in shapes(class, &[]) {
            if !geometries.contains(&kind) {
                continue;
            }
            let q = query(f);
            let r = leg(&q);
            assert_ne!(r.class, C::Clear, "{class} {kind}: {r:?}");
            assert_ne!(mask_at(&q), OPEN, "{class} {kind}: mask");
        }
    }

    macro_rules! structure {
        ($name:ident, $class:literal) => {
            #[test]
            fn $name() {
                blocks($class, &["point", "line", "area"]);
            }
        };
    }

    structure!(offshore_platform, "OFSPLF");
    structure!(pile, "PILPNT");
    structure!(mooring_facility, "MORFAC");
    structure!(shoreline_construction, "SLCONS");
    structure!(dam, "DAMCON");
    structure!(fishing_facility, "FSHFAC");
    structure!(pontoon, "PONTON");
    structure!(pylon, "PYLONS");
    structure!(causeway, "CAUSWY");
    structure!(hulk, "HULKES");
    structure!(floating_dock, "FLODOC");
    structure!(gate, "GATCON");
    structure!(fortified_structure, "FORSTC");
    structure!(beacon_lateral, "BCNLAT");
    structure!(beacon_cardinal, "BCNCAR");
    structure!(beacon_isolated_danger, "BCNISD");
    structure!(beacon_safe_water, "BCNSAW");
    structure!(beacon_special, "BCNSPP");

    #[test]
    fn a_structure_without_levels_counts_as_land() {
        for (kind, f) in shapes("PILPNT", &[]) {
            let r = leg(&query(f));
            assert_eq!(r.class, C::Land, "{kind}: {r:?}");
        }
    }

    #[test]
    fn a_submerged_structure_uses_its_depth() {
        // Below the asked depth: shallow. Deeper than it: not in the way.
        for (kind, f) in shapes("OFSPLF", &[("WATLEV", "3"), ("VALSOU", "2")]) {
            let r = leg(&query(f));
            assert_eq!(r.class, C::Shallow, "{kind}: {r:?}");
        }
        for (kind, f) in shapes("OFSPLF", &[("WATLEV", "3"), ("VALSOU", "12")]) {
            let r = leg(&query(f));
            assert_eq!(r.class, C::Clear, "{kind}: {r:?}");
        }
    }

    #[test]
    fn a_structure_far_from_the_leg_is_not_in_the_way() {
        let f = feature("PILPNT", Geometry::Point(ll(50.11, 5.2)), &[]);
        let r = leg(&query(f));
        assert_eq!(r.class, C::Clear, "{r:?}");
    }
}

/// CM93 cuts an obstruction area out of the depth area round it (issue
/// 359): a route over it is never clear.
#[test]
fn an_obstruction_cut_out_of_its_depth_area_is_never_clear() {
    for attrs in [&[("VALSOU", "0.2")][..], &[]] {
        let hole = ring(50.09, 5.14, 50.11, 5.16);
        let c = cm93_cell(
            "CM93CUT",
            7,
            (50.00, 5.00, 50.20, 5.30),
            vec![
                area(
                    "DEPARE",
                    vec![ring(50.00, 5.00, 50.20, 5.30), hole.clone()],
                    &[("DRVAL1", "20"), ("DRVAL2", "100")],
                ),
                area("OBSTRN", vec![hole], attrs),
            ],
        );
        let q = svc(Synth::new(vec![c]));
        let r = one(&q, (50.10, 5.11), (50.10, 5.19), 5.0, 0.0);
        assert_ne!(r.class, SegmentClass::Clear, "{attrs:?}: {r:?}");
        if !attrs.is_empty() {
            assert_eq!(r.class, SegmentClass::Shallow, "{r:?}");
        }
    }
}
