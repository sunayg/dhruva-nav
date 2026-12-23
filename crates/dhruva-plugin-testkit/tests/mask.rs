// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The fake `safety-mask`: its layout, and the rule that it is never more
//! optimistic than the fake `check-segments`.

mod common;

use common::*;
use dhruva_plugin_host::testkit::HostError;
use dhruva_plugin_testkit::ChartSet;
use dhruva_plugin_testkit::chart_query::SegmentClass::{Clear, Land, Shallow, Unknown};
use dhruva_plugin_testkit::chart_query::{MaskArea, SafetyGrid};
use dhruva_plugin_testkit::geo::wrap_lon;
use serde_json::{Value, json};

const CHECK: u8 = 0;
const LAND: u8 = 1;
const OPEN: u8 = 2;
const OPEN_UNCHARTED: u8 = 3;

fn cell(g: &SafetyGrid, row: u32, col: u32) -> u8 {
    let i = (row * g.columns + col) as usize;
    (g.cells[i / 4] >> ((i % 4) * 2)) & 3
}

fn area(south: f64, west: f64, north: f64, east: f64) -> MaskArea {
    MaskArea {
        south_deg: south,
        west_deg: west,
        north_deg: north,
        east_deg: east,
    }
}

#[test]
fn layout_row_zero_is_north_and_padding_cells_are_check() {
    // Area lat 59.0 to 60.0, lon 4.0 to 5.0 in 0.4° cells: 3 columns, 3 rows,
    // the last row and column stick out past the south and east edge.
    // The chart covers well beyond the area; water everywhere except an
    // island in the north-west cell.
    let c = ChartSet::from_geojson(&collection(vec![
        coverage("enc", 3, 3.0, 58.0, 6.0, 61.0),
        land("enc", 4.1, 59.7, 4.2, 59.8),
    ]))
    .unwrap();
    let g = c
        .safety_mask(area(59.0, 4.0, 60.0, 5.0), 0.4, opts(0.0, 0.0))
        .unwrap();
    assert_eq!((g.columns, g.rows), (3, 3));
    assert_eq!(g.cells.len(), 3, "9 cells in 4 a byte");
    assert_eq!(
        cell(&g, 0, 0),
        CHECK,
        "the island is in the north-west cell"
    );
    assert_eq!(cell(&g, 0, 1), OPEN);
    assert_eq!(cell(&g, 1, 0), OPEN);
    assert_eq!(cell(&g, 1, 1), OPEN);
    for i in 0..3 {
        assert_eq!(cell(&g, 2, i), CHECK, "south padding row, column {i}");
        assert_eq!(cell(&g, i, 2), CHECK, "east padding column, row {i}");
    }
}

#[test]
fn zero_is_the_cautious_value() {
    // 9 cells in 3 bytes: the 3 spare cells of the last byte are 0, and 0 is
    // `check`, the cautious value. A zeroed byte can never read as `open`.
    assert_eq!(CHECK, 0);
    let c = ChartSet::from_geojson(&collection(vec![coverage("enc", 3, 3.0, 58.0, 6.0, 61.0)]))
        .unwrap();
    let g = c
        .safety_mask(area(59.0, 4.0, 60.0, 5.0), 0.4, opts(0.0, 0.0))
        .unwrap();
    assert_eq!(g.cells.len(), 3);
    assert_eq!(g.cells[2] >> 2, 0, "the spare cells of the last byte are 0");
}

#[test]
fn cell_values_open_uncharted_land_and_check() {
    // A chart covers the west of the area (to lon 1.2), with a big island in
    // the south of it.
    let c = ChartSet::from_geojson(&collection(vec![
        coverage("enc", 3, -1.0, -1.0, 1.2, 3.0),
        land("enc", -1.0, -1.0, 1.2, 0.6),
    ]))
    .unwrap();
    let g = c
        .safety_mask(area(0.0, 0.0, 2.0, 2.0), 0.5, opts(0.0, 0.0))
        .unwrap();
    // Rows from the north (lat 2.0) down; columns from the west (lon 0.0).
    assert_eq!(cell(&g, 0, 0), OPEN);
    assert_eq!(cell(&g, 0, 1), OPEN);
    assert_eq!(cell(&g, 0, 2), CHECK, "the chart's edge crosses this cell");
    assert_eq!(cell(&g, 0, 3), OPEN_UNCHARTED);
    assert_eq!(cell(&g, 3, 0), LAND, "inside the island");
    assert_eq!(cell(&g, 3, 1), LAND);
    assert_eq!(
        cell(&g, 3, 3),
        OPEN_UNCHARTED,
        "no chart there, and no land"
    );
    // Clearance turns open cells next to the island into check.
    let g = c
        .safety_mask(area(0.0, 0.0, 2.0, 2.0), 0.5, opts(0.0, 20_000.0))
        .unwrap();
    assert_eq!(cell(&g, 2, 0), CHECK);
    assert_eq!(cell(&g, 0, 0), OPEN, "far from it still");
    // Shallow water: a cell is open only if it is deep enough.
    let c = ChartSet::from_geojson(&collection(vec![
        coverage("enc", 3, -1.0, -1.0, 3.0, 3.0),
        depth_area("enc", 4.0, 0.9, 0.9, 1.1, 1.1),
    ]))
    .unwrap();
    let g = c
        .safety_mask(area(0.0, 0.0, 2.0, 2.0), 0.5, opts(10.0, 0.0))
        .unwrap();
    assert_eq!(cell(&g, 2, 1), CHECK);
    assert_eq!(cell(&g, 0, 0), OPEN);
    let g = c
        .safety_mask(area(0.0, 0.0, 2.0, 2.0), 0.5, opts(3.0, 0.0))
        .unwrap();
    assert_eq!(cell(&g, 2, 1), OPEN);
}

#[test]
fn islet_smaller_than_a_cell_and_base_map_coast_make_check() {
    let c = ChartSet::from_geojson(&collection(vec![
        coverage("enc", 3, -1.0, -1.0, 2.5, 3.0),
        land("enc", 0.5, 1.5, 0.502, 1.502),
        base_land(3.0, -1.0, 4.0, 3.0),
    ]))
    .unwrap();
    let g = c
        .safety_mask(area(0.0, 0.0, 2.0, 4.0), 1.0, opts(0.0, 0.0))
        .unwrap();
    assert_eq!(cell(&g, 0, 0), CHECK, "the islet is smaller than the cell");
    assert_eq!(
        cell(&g, 1, 1),
        OPEN,
        "30 nm from the chart's edge and 60 nm from the coast"
    );
    assert_eq!(cell(&g, 0, 2), CHECK, "the chart's edge crosses it");
    assert_eq!(cell(&g, 0, 3), CHECK, "base-map coast");
    assert_eq!(cell(&g, 1, 3), CHECK, "base-map coast");
}

#[test]
fn a_wrapping_area_is_one_call() {
    let c = ChartSet::from_geojson(&collection(vec![
        coverage("enc", 3, 170.0, -10.0, 190.0, 10.0),
        land("enc", 179.95, -0.05, 180.05, 0.05),
    ]))
    .unwrap();
    let g = c
        .safety_mask(area(-1.0, 179.0, 1.0, -179.0), 0.5, opts(0.0, 0.0))
        .unwrap();
    assert_eq!((g.columns, g.rows), (4, 4));
    // Column 0 is lon 179.0 to 179.5, column 3 is 180.5 to 181.0 (-179.5 to -179).
    assert_eq!(cell(&g, 0, 0), OPEN);
    assert_eq!(cell(&g, 1, 1), CHECK);
    assert_eq!(cell(&g, 1, 2), CHECK);
    assert_eq!(cell(&g, 0, 3), OPEN);
}

#[test]
fn bad_areas_are_refused() {
    let c = ChartSet::empty();
    let o = opts(0.0, 0.0);
    let invalid = |r: Result<_, HostError>| matches!(r, Err(HostError::InvalidInput(_)));
    assert!(
        invalid(c.safety_mask(area(1.0, 0.0, 1.0, 1.0), 0.1, o)),
        "south = north"
    );
    assert!(
        invalid(c.safety_mask(area(2.0, 0.0, 1.0, 1.0), 0.1, o)),
        "south above north"
    );
    assert!(
        invalid(c.safety_mask(area(0.0, 5.0, 1.0, 5.0), 0.1, o)),
        "west = east"
    );
    assert!(
        invalid(c.safety_mask(area(0.0, 180.0, 1.0, -180.0), 0.1, o)),
        "no width"
    );
    assert!(
        invalid(c.safety_mask(area(0.0, 0.0, 1.0, 1.0), 0.0, o)),
        "cell 0"
    );
    assert!(invalid(c.safety_mask(
        area(0.0, 0.0, 1.0, 1.0),
        f64::NAN,
        o
    )));
    assert!(invalid(c.safety_mask(area(0.0, 0.0, 91.0, 1.0), 0.1, o)));
    assert!(invalid(c.safety_mask(
        area(0.0, 0.0, 1.0, 1.0),
        0.1,
        opts(-1.0, 0.0)
    )));
    assert!(matches!(
        c.safety_mask(area(-90.0, -180.0, 90.0, 180.0), 0.05, o),
        Err(HostError::TooLarge)
    ));
    // A whole-globe mask is west -180, east 180.
    assert!(
        c.safety_mask(area(-90.0, -180.0, 90.0, 180.0), 30.0, o)
            .is_ok()
    );
}

// ------------------------------------------------------------ the property test

/// A small seeded generator (SplitMix64), so a failing chart can be replayed
/// from its seed with no extra dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0 to 1.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn between(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.unit()
    }

    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[(self.next() % v.len() as u64) as usize]
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// A random convex-ish polygon (a triangle to a hexagon) around a centre.
fn blob(r: &mut Rng, lon: f64, lat: f64, radius: f64) -> Value {
    let n = 3 + r.below(4) as usize;
    let phase = r.between(0.0, std::f64::consts::TAU);
    let mut ring: Vec<Value> = (0..n)
        .map(|i| {
            let a = phase + std::f64::consts::TAU * i as f64 / n as f64;
            let rad = radius * r.between(0.6, 1.0);
            json!([lon + rad * a.cos(), lat + rad * a.sin()])
        })
        .collect();
    ring.push(ring[0].clone());
    polygon(json!([ring]))
}

struct Scene {
    geojson: String,
    area: MaskArea,
    cell_deg: f64,
    clearance_m: f64,
    min_depth_m: f64,
}

fn random_scene(seed: u64) -> Scene {
    let mut r = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ 0xD1B5_4A32_D192_ED03);
    // Latitudes from the tropics to 60°N and south of the equator; and
    // boxes that cross 180°.
    let lat0 = r.pick(&[0.0, 10.0, 35.0, 60.0, -45.0, 70.0]);
    let crosses = r.below(4) == 0;
    let lon0 = if crosses {
        179.6
    } else {
        r.pick(&[0.0, 12.3, -70.0, 100.0])
    };
    let size = 0.8;
    let cell_deg = r.pick(&[0.04, 0.05, 0.1]);
    let (west, east) = (wrap_lon(lon0), wrap_lon(lon0 + size));
    let area = MaskArea {
        south_deg: lat0,
        west_deg: west,
        north_deg: lat0 + size,
        east_deg: east,
    };
    let mut features = Vec::new();
    // Up to three charts, each covering part of the area (the edges of the
    // coverage are inside it), sometimes more than one of the same rank.
    let n_charts = 1 + r.below(3);
    let mut rects = Vec::new();
    for c in 0..n_charts {
        let name = format!("chart{c}");
        let (w0, w1) = (r.between(-0.2, 0.6), r.between(0.3, 1.1));
        let (s0, s1) = (r.between(-0.2, 0.6), r.between(0.3, 1.1));
        let (cw, ce) = (lon0 + w0.min(w1 - 0.1), lon0 + w1);
        let (cs, cn) = (lat0 + s0.min(s1 - 0.1), lat0 + s1);
        features.push(coverage(&name, 1 + r.below(3) as i64, cw, cs, ce, cn));
        rects.push((name, cw, cs, ce, cn));
    }
    // Charts that meet exactly: flush against an edge, side by side, on the
    // same ground, or touching at a corner. Cuts the chart edges shared by
    // several charts of one union.
    let (_, w, s_, e, n) = rects[0].clone();
    let extra = match r.below(5) {
        0 => None,
        1 => Some((w, s_, (w + e) / 2.0, n)),
        2 => Some((e, s_, e + 0.3, n)),
        3 => Some((w, s_, e, n)),
        _ => Some((e, n, e + 0.3, n + 0.3)),
    };
    if let Some((cw, cs, ce, cn)) = extra {
        let name = "chart-flush".to_string();
        features.push(coverage(&name, 1 + r.below(3) as i64, cw, cs, ce, cn));
        rects.push((name, cw, cs, ce, cn));
    }
    // A diagonal T-junction: a triangle chart whose edge lies along part of
    // another triangle's sloped edge, with no vertex of one at a vertex of
    // the other (the corner of the second touches the first's edge).
    if r.below(2) == 0 {
        let p = |r: &mut Rng| [lon0 + r.between(-0.1, 0.9), lat0 + r.between(-0.1, 0.9)];
        let (p0, p1, p2) = (p(&mut r), p(&mut r), p(&mut r));
        let (t0, t1) = (r.between(0.1, 0.45), r.between(0.55, 0.9));
        let at = |t: f64| [p0[0] + t * (p1[0] - p0[0]), p0[1] + t * (p1[1] - p0[1])];
        let (q0, q1) = (at(t0), at(t1));
        // The third corner of the second chart is on the far side from `p2`.
        let (dx, dy) = (p1[0] - p0[0], p1[1] - p0[1]);
        let side = dx * (p2[1] - p0[1]) - dy * (p2[0] - p0[0]);
        let away = if side > 0.0 { -1.0 } else { 1.0 };
        let h = r.between(0.05, 0.4) / dx.hypot(dy);
        let mid = [(q0[0] + q1[0]) / 2.0, (q0[1] + q1[1]) / 2.0];
        let apex = [mid[0] - away * dy * h, mid[1] + away * dx * h];
        // Half the time the layout is only nearly touching: the second chart
        // moved off the first's edge, one end tilted off it, or crossing it
        // at a small angle, by 1e-10 to 1e-6 degrees either way.
        let len = dx.hypot(dy);
        let nrm = [-dy / len, dx / len];
        let off = r.pick(&[-1.0, 1.0]) * 10f64.powf(r.between(-10.0, -6.0));
        let nudge = |p: [f64; 2], by: f64| [p[0] + nrm[0] * by, p[1] + nrm[1] * by];
        let (q0, q1, apex) = match r.below(8) {
            0 => (nudge(q0, off), nudge(q1, off), nudge(apex, off)),
            1 => (nudge(q0, off), q1, apex),
            2 => (q0, nudge(q1, off), apex),
            3 => (nudge(q0, off), nudge(q1, -off), apex),
            4 => (q0, q1, nudge(apex, off)),
            _ => (q0, q1, apex),
        };
        let ring = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| json!([[a, b, c, a]]);
        features.push(feature(
            json!({"kind": "coverage", "chart": "tri-a", "finest": 1 + r.below(3)}),
            polygon(ring(p0, p1, p2)),
        ));
        features.push(feature(
            json!({"kind": "coverage", "chart": "tri-b", "finest": 1 + r.below(3)}),
            polygon(ring(q1, q0, apex)),
        ));
    }
    for (name, cw, cs, ce, cn) in &rects {
        for _ in 0..r.below(4) {
            // Land: islets smaller than a cell, and big ones.
            let radius = if r.below(2) == 0 {
                r.between(0.002, cell_deg * 0.4)
            } else {
                r.between(0.05, 0.25)
            };
            let (x, y) = (r.between(*cw, *ce), r.between(*cs, *cn));
            features.push(feature(
                json!({"kind": "land", "chart": name}),
                blob(&mut r, x, y, radius),
            ));
        }
        for _ in 0..r.below(4) {
            let d = r.pick(&[1.0, 2.0, 5.0, 10.0, 20.0, 50.0]);
            let (x, y) = (r.between(*cw, *ce), r.between(*cs, *cn));
            let radius = r.between(0.03, 0.3);
            features.push(feature(
                json!({"kind": "depth-area", "chart": name, "depth_m": d}),
                blob(&mut r, x, y, radius),
            ));
        }
        for _ in 0..r.below(5) {
            let d = r.pick(&[-1.0, 0.0, 1.0, 3.0, 8.0, 20.0]);
            features.push(danger(name, d, r.between(*cw, *ce), r.between(*cs, *cn)));
        }
    }
    // Base-map coasts, anywhere, mostly outside the charts.
    for _ in 0..r.below(3) {
        let (x, y) = (lon0 + r.between(-0.3, 1.1), lat0 + r.between(-0.3, 1.1));
        let radius = r.between(0.02, 0.3);
        features.push(feature(
            json!({"kind": "base-land"}),
            blob(&mut r, x, y, radius),
        ));
    }
    Scene {
        geojson: collection(features),
        area,
        cell_deg,
        clearance_m: r.pick(&[0.0, 50.0, 185.2, 1000.0, 3000.0]),
        min_depth_m: r.pick(&[0.0, 5.0, 10.0, 30.0]),
    }
}

/// `mask_open_cells_never_check_land_or_shallow`: over random GeoJSON charts
/// (chart edges, base-map-only coasts, islets smaller than a cell, boxes
/// across 180°, several depths and clearances) every segment inside an
/// `open` cell checks `clear`, and inside an `open-uncharted` cell `unknown`:
/// neither ever `land` nor `shallow`.
#[test]
fn mask_open_cells_never_check_land_or_shallow() {
    let (mut open, mut uncharted, mut checks) = (0u32, 0u32, 0u32);
    for seed in 0..120u64 {
        let sc = random_scene(seed);
        let charts = ChartSet::from_geojson(&sc.geojson)
            .unwrap_or_else(|e| panic!("seed {seed}: {e}\n{}", sc.geojson));
        let o = opts(sc.min_depth_m, sc.clearance_m);
        let g = charts.safety_mask(sc.area, sc.cell_deg, o).unwrap();
        let mut r = Rng(seed ^ 0xABCD_EF01);
        for row in 0..g.rows {
            for col in 0..g.columns {
                let v = cell(&g, row, col);
                if v != OPEN && v != OPEN_UNCHARTED {
                    continue;
                }
                if v == OPEN {
                    open += 1
                } else {
                    uncharted += 1
                }
                let north = sc.area.north_deg - f64::from(row) * sc.cell_deg;
                let west = sc.area.west_deg + f64::from(col) * sc.cell_deg;
                let at = |r: &mut Rng| {
                    (
                        north - r.unit() * sc.cell_deg,
                        wrap_lon(west + r.unit() * sc.cell_deg),
                    )
                };
                let mut segs = Vec::new();
                for _ in 0..8 {
                    let (a, b) = (at(&mut r), at(&mut r));
                    segs.push(seg(a, b));
                }
                let p = at(&mut r);
                segs.push(seg(p, p));
                // The corners of the cell, along its diagonals.
                let (n, s) = (north, north - sc.cell_deg);
                let (w, e) = (wrap_lon(west), wrap_lon(west + sc.cell_deg));
                segs.push(seg((n, w), (s, e)));
                segs.push(seg((s, w), (n, e)));
                // Along the four sides of the cell, and its corners alone.
                segs.push(seg((n, w), (n, e)));
                segs.push(seg((s, w), (s, e)));
                segs.push(seg((n, w), (s, w)));
                segs.push(seg((n, e), (s, e)));
                for corner in [(n, w), (n, e), (s, w), (s, e)] {
                    segs.push(seg(corner, corner));
                }
                let results = charts.check_segments(&segs, o).unwrap();
                for (sg, res) in segs.iter().zip(&results) {
                    checks += 1;
                    let want = if v == OPEN { Clear } else { Unknown };
                    assert_eq!(
                        res.class,
                        want,
                        "seed {seed}: a segment in the {} cell (row {row}, column {col}) checks \
                         {:?}; options {o:?}, segment {sg:?}, first fail {:?}\n{}",
                        if v == OPEN { "open" } else { "open-uncharted" },
                        res.class,
                        res.first_fail,
                        sc.geojson
                    );
                    assert!(!matches!(res.class, Land | Shallow));
                }
            }
        }
    }
    // The test is not vacuous.
    assert!(
        open > 100 && uncharted > 100,
        "open {open}, uncharted {uncharted}"
    );
    assert!(checks > 2000, "{checks} checks");
}
