// SPDX-License-Identifier: GPL-3.0-or-later

//! CM93 cuts an obstruction or wreck area out of the depth area round it
//! and expects the danger to fill the gap (issue 359). The danger is always
//! filled, and what is still a gap reads as "no data".

use dhruva_core::{Bounds, ColourMode, LatLon, TileId, lonlat_to_world_px, world_px_to_lonlat};
use dhruva_s52::{
    CellContext, DisplayCategory, DrawItem, DrawList, Instruction, LOGICAL_PX_PER_MM, Library,
    LineKind, PickRequest, S52Settings, VectorRequest, build_draw_list, paint, pick, portray,
    view_scale,
};
use dhruva_s57::{CellSource, Feature, Geometry, PreparedCell, Prim, S57Cell};
use std::collections::BTreeMap;
use tiny_skia::Pixmap;

const HOME: LatLon = LatLon {
    lat: 40.07,
    lon: -73.95,
};
const ALL_DETAILS: [DisplayCategory; 3] = [
    DisplayCategory::Base,
    DisplayCategory::Standard,
    DisplayCategory::Other,
];
/// A hole in the middle of the tile, in tile units.
const HOLE: [(f64, f64); 4] = [
    (1500.0, 1500.0),
    (1500.0, 2500.0),
    (2500.0, 2500.0),
    (2500.0, 1500.0),
];
/// A U round a notch that holds the middle of the U's bounds.
const U_SHAPE: [(f64, f64); 8] = [
    (1000.0, 1000.0),
    (1000.0, 3000.0),
    (3000.0, 3000.0),
    (3000.0, 1000.0),
    (2500.0, 1000.0),
    (2500.0, 2500.0),
    (1500.0, 2500.0),
    (1500.0, 1000.0),
];
const NOTCH: [(f64, f64); 4] = [
    (1500.0, 1000.0),
    (1500.0, 2500.0),
    (2500.0, 2500.0),
    (2500.0, 1000.0),
];
const COVER: [(f64, f64); 4] = [
    (-4000.0, -4000.0),
    (-4000.0, 8000.0),
    (8000.0, 8000.0),
    (8000.0, -4000.0),
];

fn lib() -> &'static Library {
    Library::builtin()
}

fn home_tile() -> TileId {
    tile_at(HOME, 14)
}

fn tile_at(p: LatLon, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(p, z);
    TileId {
        z,
        x: (x / 256.0).floor() as u32,
        y: (y / 256.0).floor() as u32,
    }
}

fn at_units(t: TileId, x: f64, y: f64) -> LatLon {
    world_px_to_lonlat(
        f64::from(t.x) * 256.0 + x / 16.0,
        f64::from(t.y) * 256.0 + y / 16.0,
        t.z,
    )
}

fn ring(t: TileId, pts: &[(f64, f64)]) -> Vec<LatLon> {
    pts.iter()
        .chain(pts.first())
        .map(|&(x, y)| at_units(t, x, y))
        .collect()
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
        Geometry::Area(a) => (Prim::Area, a.concat()),
        Geometry::Line(l) => (Prim::Line, l.concat()),
        _ => unreachable!(),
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

fn area(class: &str, rings: Vec<Vec<LatLon>>, attrs: &[(&str, &str)]) -> Feature {
    feature(class, Geometry::Area(rings), attrs)
}

fn cell(source: CellSource, coverage: Vec<Vec<LatLon>>, features: Vec<Feature>) -> PreparedCell {
    let all: Vec<LatLon> = if coverage.is_empty() {
        vec![ll(39.0, -75.0), ll(41.0, -73.0)]
    } else {
        coverage.concat()
    };
    PreparedCell::new(S57Cell {
        name: "CM93HOLE".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 7_500,
        bounds: bounds_of(&all),
        coverage,
        features,
        covers_nothing: false,
        update_issues: Vec::new(),
        source,
        areas: Vec::new(),
    })
}

fn ll(lat: f64, lon: f64) -> LatLon {
    LatLon { lat, lon }
}

/// The depth area round a hole of shape `hole`.
fn depare_round(t: TileId, hole: &[(f64, f64)], drval1: &str) -> Feature {
    area(
        "DEPARE",
        vec![ring(t, &COVER), ring(t, hole)],
        &[("DRVAL1", drval1), ("DRVAL2", "100")],
    )
}

/// A cell of depth area `drval1` with `danger` filling its hole.
fn holed(
    source: CellSource,
    t: TileId,
    drval1: &str,
    class: &str,
    attrs: &[(&str, &str)],
) -> PreparedCell {
    cell(
        source,
        vec![ring(t, &COVER)],
        vec![
            depare_round(t, &HOLE, drval1),
            area(class, vec![ring(t, &HOLE)], attrs),
        ],
    )
}

fn settings(category: DisplayCategory) -> S52Settings {
    S52Settings {
        category,
        ..S52Settings::default()
    }
}

fn list_at(cells: &[&PreparedCell], t: TileId, ppm: f32, s: S52Settings) -> DrawList {
    let req = VectorRequest {
        tile: t,
        settings: s,
        px_per_mm: ppm,
        clip_out: Vec::new(),
        cell_scales: Vec::new(),
    };
    build_draw_list(cells, &req, lib())
}

fn list(c: &PreparedCell, category: DisplayCategory) -> DrawList {
    list_at(&[c], home_tile(), LOGICAL_PX_PER_MM, settings(category))
}

fn colour(token: &str) -> u16 {
    lib()
        .colour_tokens()
        .iter()
        .position(|t| t == token)
        .unwrap() as u16
}

fn in_triangle(t: &[[f32; 2]], p: [f64; 2]) -> bool {
    let side = |a: [f32; 2], b: [f32; 2]| {
        (f64::from(b[0]) - f64::from(a[0])) * (p[1] - f64::from(a[1]))
            - (f64::from(b[1]) - f64::from(a[1])) * (p[0] - f64::from(a[0]))
    };
    let d = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
    d.iter().all(|v| *v >= 0.0) || d.iter().all(|v| *v <= 0.0)
}

/// The colours of the opaque fills at `p` (tile units) that are not the "no
/// data" grey, bottom first.
fn fills_at(list: &DrawList, p: [f64; 2]) -> Vec<u16> {
    let grey = colour("NODTA");
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Triangles {
                colour,
                alpha: 255,
                vertices,
            } if *colour != grey && vertices.chunks(3).any(|t| in_triangle(t, p)) => Some(*colour),
            _ => None,
        })
        .collect()
}

const MIDDLE: [f64; 2] = [2048.0, 2040.0];

fn has_symbol(list: &DrawList, name: &str) -> bool {
    let want = lib().symbol(name).unwrap().id;
    list.items
        .iter()
        .any(|i| matches!(i, DrawItem::Symbol { id, .. } if *id == want))
}

type Attrs = &'static [(&'static str, &'static str)];

#[test]
fn a_cm93_danger_area_is_filled_at_every_detail() {
    let cases: [(&str, Attrs, &str); 15] = [
        ("OBSTRN", &[("VALSOU", "-0.5"), ("CATOBS", "7")], "DEPIT"),
        ("OBSTRN", &[("VALSOU", "0.2")], "DEPVS"),
        ("OBSTRN", &[("VALSOU", "12")], "DEPDW"),
        ("OBSTRN", &[("VALSOU", "4")], "DEPMD"),
        ("OBSTRN", &[], "DEPVS"),
        ("OBSTRN", &[("CATOBS", "7")], "DEPVS"),
        ("OBSTRN", &[("CATOBS", "10"), ("WATLEV", "1")], "CHBRN"),
        ("OBSTRN", &[("WATLEV", "7")], "DEPVS"),
        // Also when OBSTRN04 gives an isolated danger a water fill.
        ("OBSTRN", &[("WATLEV", "4")], "DEPIT"),
        ("WRECKS", &[("CATWRK", "3"), ("WATLEV", "4")], "DEPIT"),
        ("WRECKS", &[("VALSOU", "0.2")], "DEPVS"),
        ("WRECKS", &[("CATWRK", "3")], "DEPVS"),
        ("WRECKS", &[("CATWRK", "3"), ("VALSOU", "12")], "DEPDW"),
        ("WRECKS", &[("QUASOU", "7"), ("VALSOU", "0.2")], "DEPVS"),
        ("UWTROC", &[("VALSOU", "0.2")], "DEPVS"),
    ];
    let t = home_tile();
    let mut bad = Vec::new();
    for (class, attrs, want) in cases {
        let c = holed(CellSource::Cm93, t, "5", class, attrs);
        for category in ALL_DETAILS {
            let got = fills_at(&list(&c, category), MIDDLE);
            if got.last() != Some(&colour(want)) {
                bad.push(format!(
                    "{class} {attrs:?} {category:?}: {got:?} not {want}"
                ));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_shallow_danger_in_a_cm93_hole_is_isolated() {
    let t = home_tile();
    let isolated: [(&str, Attrs); 3] = [
        ("OBSTRN", &[("VALSOU", "0.2")]),
        ("WRECKS", &[("VALSOU", "0.2")]),
        ("UWTROC", &[("VALSOU", "0.2")]),
    ];
    for (class, attrs) in isolated {
        for category in ALL_DETAILS {
            let deep = holed(CellSource::Cm93, t, "5", class, attrs);
            assert!(
                has_symbol(&list(&deep, category), "ISODGR01"),
                "{class} {category:?}"
            );
            let shoal = holed(CellSource::Cm93, t, "0", class, attrs);
            assert!(
                !has_symbol(&list(&shoal, category), "ISODGR01"),
                "{class} {category:?} in shoal water"
            );
        }
    }
    let none: [Attrs; 2] = [
        &[("CATWRK", "3"), ("VALSOU", "0.2")],
        &[("QUASOU", "7"), ("VALSOU", "0.2")],
    ];
    for attrs in none {
        let c = holed(CellSource::Cm93, t, "5", "WRECKS", attrs);
        assert!(!has_symbol(&list(&c, DisplayCategory::Other), "ISODGR01"));
    }
}

#[test]
fn any_deep_water_round_the_danger_makes_it_isolated() {
    let t = home_tile();
    let half = |x0: f64, x1: f64, drval1: &str| {
        area(
            "DEPARE",
            vec![ring(t, &[(x0, 0.0), (x0, 4096.0), (x1, 4096.0), (x1, 0.0)])],
            &[("DRVAL1", drval1)],
        )
    };
    // The two halves stop short of the middle, where nothing is charted.
    let c = cell(
        CellSource::Cm93,
        vec![ring(t, &COVER)],
        vec![
            half(0.0, 1500.0, "0"),
            half(2500.0, 4096.0, "5"),
            area("OBSTRN", vec![ring(t, &HOLE)], &[("VALSOU", "0.2")]),
        ],
    );
    assert!(has_symbol(&list(&c, DisplayCategory::Standard), "ISODGR01"));
}

#[test]
fn a_concave_danger_looks_at_the_water_round_it() {
    let t = home_tile();
    // The middle of the U's bounds is in the notch, in shoal water.
    let c = cell(
        CellSource::Cm93,
        vec![ring(t, &COVER)],
        vec![
            depare_round(
                t,
                &[
                    (1000.0, 1000.0),
                    (1000.0, 3000.0),
                    (3000.0, 3000.0),
                    (3000.0, 1000.0),
                ],
                "5",
            ),
            area("DEPARE", vec![ring(t, &NOTCH)], &[("DRVAL1", "0")]),
            area("OBSTRN", vec![ring(t, &U_SHAPE)], &[("VALSOU", "0.2")]),
        ],
    );
    assert!(has_symbol(&list(&c, DisplayCategory::Standard), "ISODGR01"));
}

#[test]
fn a_point_rock_in_a_danger_area_is_isolated() {
    let t = home_tile();
    let rock = feature(
        "UWTROC",
        Geometry::Point(at_units(t, 2048.0, 2048.0)),
        &[("VALSOU", "0.5")],
    );
    let c = cell(
        CellSource::Cm93,
        vec![ring(t, &COVER)],
        vec![
            depare_round(t, &HOLE, "5"),
            // Deep enough not to be isolated itself.
            area("OBSTRN", vec![ring(t, &HOLE)], &[("VALSOU", "12")]),
            rock,
        ],
    );
    assert!(has_symbol(&list(&c, DisplayCategory::Standard), "ISODGR01"));
}

/// A tile, and the pixels per millimetre that make its view scale `scale`.
fn view(scale: f64) -> (TileId, f32) {
    for z in 4..=16 {
        let t = tile_at(HOME, z);
        let ppm = scale / view_scale(t, 1.0);
        if (1.0..=30.0).contains(&ppm) {
            return (t, ppm as f32);
        }
    }
    panic!("no zoom for scale {scale}");
}

#[test]
fn zooming_out_and_scamin_keep_the_fill() {
    let (t, ppm) = view(2_500_000.0);
    // Deeper than 30 m: thinned like a buoy when zoomed out.
    let c = holed(CellSource::Cm93, t, "80", "OBSTRN", &[("VALSOU", "45")]);
    for category in [DisplayCategory::Base, DisplayCategory::Standard] {
        let l = list_at(&[&c], t, ppm, settings(category));
        assert_eq!(fills_at(&l, MIDDLE).last(), Some(&colour("DEPDW")));
        assert!(
            !l.items
                .iter()
                .any(|i| matches!(i, DrawItem::Symbol { .. } | DrawItem::Line { .. }))
        );
    }
    let (t, ppm) = view(50_000.0);
    let mut danger = area("OBSTRN", vec![ring(t, &HOLE)], &[("VALSOU", "12")]);
    danger.scamin = Some(1_000);
    let c = cell(
        CellSource::Cm93,
        vec![ring(t, &COVER)],
        vec![depare_round(t, &HOLE, "5"), danger],
    );
    let l = list_at(&[&c], t, ppm, settings(DisplayCategory::Standard));
    assert_eq!(fills_at(&l, MIDDLE).last(), Some(&colour("DEPDW")));
}

#[test]
fn a_tap_finds_the_danger_area() {
    let t = home_tile();
    for class in ["OBSTRN", "UWTROC"] {
        let c = holed(CellSource::Cm93, t, "5", class, &[("VALSOU", "12")]);
        let req = PickRequest {
            at: at_units(t, 2048.0, 2048.0),
            zoom: f64::from(t.z),
            radius_px: 10.0,
            px_per_mm: LOGICAL_PX_PER_MM,
            settings: settings(DisplayCategory::Standard),
            clip_out: Vec::new(),
            cell_scales: Vec::new(),
            cell_ranks: Vec::new(),
        };
        let got = pick(&[&c], &req, lib());
        assert!(
            got.iter()
                .any(|p| c.cell.features[p.feature].class == class),
            "{class}: {got:?}"
        );
    }
}

#[test]
fn an_enc_draws_a_danger_as_before() {
    let t = home_tile();
    for attrs in [&[("VALSOU", "0.2")][..], &[], &[("CATOBS", "7")]] {
        let c = holed(CellSource::S57, t, "5", "OBSTRN", attrs);
        let l = list(&c, DisplayCategory::Standard);
        assert!(fills_at(&l, MIDDLE).is_empty(), "{attrs:?}");
        assert!(!has_symbol(&l, "ISODGR01"), "{attrs:?}");
        assert!(
            !l.items.iter().any(
                |i| matches!(i, DrawItem::Triangles { colour: c, .. } if *c == colour("NODTA"))
            ),
            "an ENC has no underlay"
        );
    }
}

#[test]
fn bad_danger_rings_never_panic() {
    let t = home_tile();
    let p = at_units(t, 2048.0, 2048.0);
    let nan = ll(f64::NAN, f64::NAN);
    let shapes = [
        vec![],
        vec![vec![]],
        vec![vec![p]],
        vec![vec![p, p, p, p]],
        vec![vec![nan, nan, nan, nan]],
        vec![vec![p, nan, p]],
        vec![vec![ll(90.0, 180.0), ll(90.0, -180.0), ll(90.0, 180.0)]],
    ];
    for rings in shapes {
        let mut danger = area("OBSTRN", vec![ring(t, &HOLE)], &[("VALSOU", "0.2")]);
        danger.geometry = Geometry::Area(rings);
        let c = cell(CellSource::Cm93, vec![ring(t, &COVER)], vec![danger]);
        let ctx = CellContext::new(&c);
        let s = settings(DisplayCategory::Standard);
        portray(&c.cell.features[0], lib(), &s, &ctx);
        list(&c, DisplayCategory::Standard);
    }
}

#[test]
fn the_water_round_a_danger_is_found_across_180_degrees() {
    let square =
        |s: f64, w: f64, n: f64, e: f64| vec![ll(s, w), ll(n, w), ll(n, e), ll(s, e), ll(s, w)];
    let across = |mut f: Feature, s: f64, w: f64, n: f64, e: f64| {
        f.bounds = Bounds {
            south: s,
            west: w,
            north: n,
            east: e,
        };
        f
    };
    let hole = square(-0.001, 179.999, 0.001, -179.999);
    let depare = across(
        area(
            "DEPARE",
            vec![square(-0.01, 179.99, 0.01, -179.99), hole.clone()],
            &[("DRVAL1", "5")],
        ),
        -0.01,
        179.99,
        0.01,
        -179.99,
    );
    let danger = across(
        area("OBSTRN", vec![hole], &[("VALSOU", "0.2")]),
        -0.001,
        179.999,
        0.001,
        -179.999,
    );
    let mut c = cell(CellSource::Cm93, Vec::new(), vec![depare, danger]).cell;
    c.bounds = Bounds {
        south: -0.01,
        west: 179.99,
        north: 0.01,
        east: -179.99,
    };
    let c = PreparedCell::new(c);
    let got = portray(
        &c.cell.features[1],
        lib(),
        &settings(DisplayCategory::Standard),
        &CellContext::new(&c),
    );
    assert!(
        got.iter()
            .any(|(i, _)| matches!(i, Instruction::Symbol { name, .. } if name == "ISODGR01")),
        "{got:?}"
    );
}

// ---- Where the fill lies among the other items ----

/// A square of side 300 units with its corner at (x, y).
fn patch(t: TileId, x: f64, y: f64) -> Vec<LatLon> {
    ring(
        t,
        &[
            (x, y),
            (x, y + 300.0),
            (x + 300.0, y + 300.0),
            (x + 300.0, y),
        ],
    )
}

const IN_PATCH: [f64; 2] = [2250.0, 2250.0];

/// A cut-out obstruction with `extra` inside it, before or after it in the
/// file.
fn with_inside(t: TileId, extra: Feature, first: bool) -> PreparedCell {
    let danger = area("OBSTRN", vec![ring(t, &HOLE)], &[("VALSOU", "0.2")]);
    let mut features = vec![depare_round(t, &HOLE, "5")];
    if first {
        features.extend([extra, danger]);
    } else {
        features.extend([danger, extra]);
    }
    cell(CellSource::Cm93, vec![ring(t, &COVER)], features)
}

#[test]
fn an_islet_and_drying_ground_show_on_a_danger_area() {
    let t = home_tile();
    let islet = area("LNDARE", vec![patch(t, 2100.0, 2100.0)], &[]);
    let drying = area(
        "DEPARE",
        vec![patch(t, 2100.0, 2100.0)],
        &[("DRVAL1", "-1"), ("DRVAL2", "0")],
    );
    for (extra, want) in [(islet, "LANDA"), (drying, "DEPIT")] {
        for first in [true, false] {
            let c = with_inside(t, extra.clone(), first);
            for category in ALL_DETAILS {
                let l = list(&c, category);
                assert_eq!(
                    fills_at(&l, IN_PATCH).last(),
                    Some(&colour(want)),
                    "{want} first={first} {category:?}"
                );
                // Beside it, the danger's own fill.
                assert_eq!(fills_at(&l, MIDDLE).last(), Some(&colour("DEPVS")));
            }
        }
    }
}

#[test]
fn a_danger_on_drying_ground_is_not_painted_as_water() {
    let t = home_tile();
    for attrs in [&[("DRVAL1", "-1")][..], &[("WATLEV", "4")]] {
        for valsou in ["0.2", "12"] {
            let c = cell(
                CellSource::Cm93,
                vec![ring(t, &COVER)],
                vec![
                    area("DEPARE", vec![ring(t, &COVER)], attrs),
                    area("OBSTRN", vec![ring(t, &HOLE)], &[("VALSOU", valsou)]),
                ],
            );
            let l = list(&c, DisplayCategory::Standard);
            assert_eq!(
                fills_at(&l, MIDDLE).last(),
                Some(&colour("DEPIT")),
                "{attrs:?} {valsou}"
            );
        }
    }
}

#[test]
fn a_danger_over_an_uncut_depth_area_shows_its_fill() {
    let t = home_tile();
    let c = cell(
        CellSource::Cm93,
        vec![ring(t, &COVER)],
        vec![
            area("DEPARE", vec![ring(t, &COVER)], &[("DRVAL1", "5")]),
            area("OBSTRN", vec![ring(t, &HOLE)], &[("VALSOU", "0.2")]),
        ],
    );
    let l = list(&c, DisplayCategory::Standard);
    assert_eq!(fills_at(&l, MIDDLE).last(), Some(&colour("DEPVS")));
}

#[test]
fn lines_of_a_low_priority_are_drawn_over_the_fill() {
    let t = home_tile();
    // RIVERS lines are of display priority 2.
    let river = feature(
        "RIVERS",
        Geometry::Line(vec![vec![
            at_units(t, 1000.0, 2040.0),
            at_units(t, 3000.0, 2040.0),
        ]]),
        &[],
    );
    let c = with_inside(t, river, true);
    let l = list(&c, DisplayCategory::Other);
    let fill = l
        .items
        .iter()
        .position(|i| {
            matches!(i, DrawItem::Triangles { colour: c, vertices, .. }
                if *c == colour("DEPVS") && vertices.chunks(3).any(|v| in_triangle(v, MIDDLE)))
        })
        .expect("the danger's fill");
    let line = l
        .items
        .iter()
        .position(|i| {
            matches!(i, DrawItem::Line { points, .. }
                if points.iter().all(|p| (f64::from(p[1]) - 2040.0).abs() < 2.0))
        })
        .expect("the river");
    assert!(line > fill, "line {line}, fill {fill}");
}

// ---- What is still a gap reads as "no data" ----

fn painted_middle(list: &DrawList, mode: ColourMode) -> [u8; 4] {
    let mut p = Pixmap::new(256, 256).unwrap();
    paint(list, lib(), mode, LOGICAL_PX_PER_MM, &mut p);
    let c = p.pixel(128, 128).unwrap().demultiply();
    [c.red(), c.green(), c.blue(), c.alpha()]
}

#[test]
fn a_gap_in_a_cm93_cell_paints_as_no_data() {
    let t = home_tile();
    let gap = |source| {
        cell(
            source,
            vec![ring(t, &COVER)],
            vec![depare_round(t, &HOLE, "100")],
        )
    };
    let fine = gap(CellSource::Cm93);
    // A coarser cell with water everywhere, the gap too.
    let coarse = cell(
        CellSource::Cm93,
        vec![ring(t, &COVER)],
        vec![area(
            "DEPARE",
            vec![ring(t, &COVER)],
            &[("DRVAL1", "100"), ("DRVAL2", "200")],
        )],
    );
    for cells in [vec![&fine], vec![&coarse, &fine]] {
        let l = list_at(
            &cells,
            t,
            LOGICAL_PX_PER_MM,
            settings(DisplayCategory::Standard),
        );
        assert!(
            matches!(&l.items[0], DrawItem::Triangles { colour: c, alpha: 255, .. }
                if *c == colour("NODTA")),
            "the underlay is not first"
        );
        for mode in [ColourMode::Day, ColourMode::Dusk, ColourMode::Night] {
            let got = painted_middle(&l, mode);
            assert_eq!(got, lib().colour("NODTA", mode), "{mode:?}");
            assert_ne!(got, lib().colour("DEPDW", mode), "{mode:?}");
        }
    }
    let l = list(&gap(CellSource::S57), DisplayCategory::Standard);
    assert_eq!(painted_middle(&l, ColourMode::Day)[3], 0, "an ENC gap");
}

#[test]
fn a_cm93_cell_with_no_coverage_has_no_underlay() {
    let t = home_tile();
    let c = cell(
        CellSource::Cm93,
        Vec::new(),
        vec![depare_round(t, &HOLE, "5")],
    );
    let l = list(&c, DisplayCategory::Standard);
    assert!(
        !l.items
            .iter()
            .any(|i| matches!(i, DrawItem::Triangles { colour: c, .. } if *c == colour("NODTA")))
    );
}

// ---- Drying flats (CM93's ITDARE: a DEPARE with WATLEV 4) ----

const MODES: [ColourMode; 3] = [ColourMode::Day, ColourMode::Dusk, ColourMode::Night];

/// A cell of one depth area over the whole tile.
fn flat(source: CellSource, t: TileId, attrs: &[(&str, &str)]) -> PreparedCell {
    cell(
        source,
        vec![ring(t, &COVER)],
        vec![area("DEPARE", vec![ring(t, &COVER)], attrs)],
    )
}

#[test]
fn a_drying_flat_is_painted_as_drying() {
    let t = home_tile();
    let cases: [&[(&str, &str)]; 4] = [
        &[("WATLEV", "4")],
        &[("WATLEV", "4"), ("DRVAL2", "0")],
        &[("WATLEV", "4"), ("DRVAL1", "0")],
        &[("WATLEV", "4"), ("DRVAL1", "5"), ("DRVAL2", "10")],
    ];
    for attrs in cases {
        for category in ALL_DETAILS {
            let l = list(&flat(CellSource::Cm93, t, attrs), category);
            for mode in MODES {
                assert_eq!(
                    painted_middle(&l, mode),
                    lib().colour("DEPIT", mode),
                    "{attrs:?} {category:?} {mode:?}"
                );
            }
        }
    }
}

#[test]
fn a_cm93_depth_area_without_depths_that_does_not_dry_is_no_data() {
    let t = home_tile();
    let l = list(&flat(CellSource::Cm93, t, &[]), DisplayCategory::Standard);
    assert!(fills_at(&l, MIDDLE).is_empty(), "a fill that is not NODTA");
    // The area's own edge is off the tile: the lines are PRTSUR01's.
    assert!(
        l.items.iter().any(|i| matches!(i, DrawItem::Line { .. })),
        "no survey pattern"
    );
}

#[test]
fn an_enc_depth_area_is_not_changed_by_watlev() {
    let t = home_tile();
    let l = list(
        &flat(CellSource::S57, t, &[("WATLEV", "4")]),
        DisplayCategory::Standard,
    );
    assert!(fills_at(&l, MIDDLE).is_empty());
}

#[test]
fn an_itdare_as_the_reader_gives_it_is_painted_as_drying() {
    let t = home_tile();
    let mut attrs = BTreeMap::new();
    let class = dhruva_cm93::map_feature("ITDARE", 4, &mut attrs);
    let mut f = area(&class, vec![ring(t, &COVER)], &[]);
    f.attrs = attrs;
    let c = cell(CellSource::Cm93, vec![ring(t, &COVER)], vec![f]);
    let l = list(&c, DisplayCategory::Standard);
    for mode in MODES {
        assert_eq!(painted_middle(&l, mode), lib().colour("DEPIT", mode));
    }
}

// ---- The dotted edge ----

/// The lines of the danger in `c`: style, width and colour.
fn edges(c: &PreparedCell) -> Vec<(LineKind, f32, String)> {
    let ctx = CellContext::new(c);
    let danger = c
        .cell
        .features
        .iter()
        .find(|f| f.class != "DEPARE")
        .unwrap();
    portray(danger, lib(), &settings(DisplayCategory::Other), &ctx)
        .into_iter()
        .filter_map(|(i, _)| match i {
            Instruction::Line {
                style,
                width_units,
                colour,
            } => Some((style, width_units, colour)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_dotted_edge_of_a_cm93_danger_area_has_its_own_colour() {
    let t = home_tile();
    let cases: [(&str, Attrs, LineKind, &str); 5] = [
        ("OBSTRN", &[("VALSOU", "0.2")], LineKind::Dotted, "DNGED"),
        ("OBSTRN", &[("VALSOU", "12")], LineKind::Dotted, "DNGED"),
        ("OBSTRN", &[("CATOBS", "6")], LineKind::Dotted, "DNGED"),
        ("WRECKS", &[], LineKind::Dotted, "DNGED"),
        ("OBSTRN", &[("VALSOU", "25")], LineKind::Dashed, "CHBLK"),
    ];
    for (class, attrs, style, colour) in cases {
        let cm93 = holed(CellSource::Cm93, t, "5", class, attrs);
        assert_eq!(
            edges(&cm93),
            [(style, 2.0, colour.to_string())],
            "{class} {attrs:?}"
        );
        let enc = holed(CellSource::S57, t, "5", class, attrs);
        assert!(
            edges(&enc).iter().all(|(_, _, c)| c != "DNGED"),
            "ENC {class} {attrs:?}"
        );
    }
}

/// The edge changes at Night only, to the colour of the danger mark.
#[test]
fn the_danger_edge_stands_out_at_night_only() {
    let c = |t, m| lib().colour(t, m);
    for m in [ColourMode::Day, ColourMode::Dusk] {
        assert_eq!(c("DNGED", m), c("CHBLK", m));
    }
    let night = ColourMode::Night;
    assert_eq!(c("DNGED", night), c("ISDNG", night));
    assert_ne!(c("DNGED", night), c("CHBLK", night));
}

// ---- The chart's background ----

/// S-52's group 1, the areas that make up the chart's background, are cut
/// out of each other: one that is hidden leaves a hole that reads as no data
/// (CM93) or as the world map's sea (ENC). They show at every detail.
#[test]
fn background_areas_are_the_same_at_every_detail() {
    let t = home_tile();
    let cases: [(&str, Attrs); 7] = [
        ("DRGARE", &[("DRVAL1", "11"), ("DRVAL2", "11")]),
        ("DRGARE", &[]),
        ("DEPARE", &[("DRVAL1", "2"), ("DRVAL2", "5")]),
        ("LNDARE", &[]),
        ("UNSARE", &[]),
        ("PONTON", &[]),
        ("FLODOC", &[]),
    ];
    for source in [CellSource::Cm93, CellSource::S57] {
        for (class, attrs) in cases {
            let c = holed(source, t, "20", class, attrs);
            let standard = list(&c, DisplayCategory::Standard);
            let want = painted_middle(&standard, ColourMode::Day);
            for category in ALL_DETAILS {
                let l = list(&c, category);
                assert_eq!(
                    painted_middle(&l, ColourMode::Day),
                    want,
                    "{class} {attrs:?} {source:?} {category:?}"
                );
            }
        }
    }
}

#[test]
fn a_dredged_channel_has_its_depth_colour_at_least_detail() {
    let c = holed(
        CellSource::Cm93,
        home_tile(),
        "20",
        "DRGARE",
        &[("DRVAL1", "11"), ("DRVAL2", "11")],
    );
    let l = list(&c, DisplayCategory::Base);
    assert_eq!(fills_at(&l, MIDDLE), [colour("DEPDW")]);
}
