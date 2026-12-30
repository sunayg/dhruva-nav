// SPDX-License-Identifier: GPL-3.0-or-later

//! Thinning of a zoomed-out CM93 chart: what is drawn at which view scale,
//! and that a tap still finds what is not drawn.

use dhruva_core::{Bounds, LatLon, TileId, lonlat_to_world_px, world_px_to_lonlat};
use dhruva_s52::{
    DisplayCategory, DrawItem, DrawList, LOGICAL_PX_PER_MM, Library, PickRequest, S52Settings,
    VectorRequest, build_draw_list, pick, view_scale,
};
use dhruva_s57::{CellSource, Feature, Geometry, PreparedCell, Prim, S57Cell};
use std::collections::BTreeMap;

fn lib() -> &'static Library {
    Library::builtin()
}

const HOME: LatLon = LatLon {
    lat: 40.07,
    lon: -73.95,
};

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

#[derive(Clone, Copy, Debug)]
enum Kind {
    Point,
    Line,
    Area,
}
use Kind::{Area, Line, Point};

fn feature(class: &str, kind: Kind, attrs: &[(&str, &str)], t: TileId) -> Feature {
    let geometry = match kind {
        Point => Geometry::Point(at_units(t, 2048.0, 2048.0)),
        Line => Geometry::Line(vec![vec![
            at_units(t, 600.0, 2048.0),
            at_units(t, 3500.0, 2048.0),
        ]]),
        Area => Geometry::Area(vec![vec![
            at_units(t, 1000.0, 1000.0),
            at_units(t, 1000.0, 3000.0),
            at_units(t, 3000.0, 3000.0),
            at_units(t, 3000.0, 1000.0),
            at_units(t, 1000.0, 1000.0),
        ]]),
    };
    let (prim, points): (Prim, Vec<LatLon>) = match &geometry {
        Geometry::Point(p) => (Prim::Point, vec![*p]),
        Geometry::Line(l) => (Prim::Line, l.concat()),
        Geometry::Area(a) => (Prim::Area, a.concat()),
        Geometry::Soundings(_) => unreachable!(),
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

fn cell(source: CellSource, t: TileId, features: Vec<Feature>) -> PreparedCell {
    let coverage = vec![
        at_units(t, -4000.0, -4000.0),
        at_units(t, -4000.0, 8000.0),
        at_units(t, 8000.0, 8000.0),
        at_units(t, 8000.0, -4000.0),
        at_units(t, -4000.0, -4000.0),
    ];
    PreparedCell::new(S57Cell {
        name: "THINTEST".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 7_500,
        bounds: bounds_of(&coverage),
        coverage: vec![coverage],
        features,
        covers_nothing: false,
        update_issues: Vec::new(),
        source,
        areas: Vec::new(),
    })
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

/// Deep water round the object, so a wreck or rock in it is an isolated
/// danger and shows at the standard detail.
fn backdrop(t: TileId) -> Feature {
    feature("DEPARE", Area, &[("DRVAL1", "80"), ("DRVAL2", "200")], t)
}

/// The default settings with a deep safety contour (a mariner may set one),
/// so dangers down to 60 m are drawn at the standard detail.
fn standard() -> S52Settings {
    S52Settings {
        shallow_m: 10.0,
        safety_m: 60.0,
        deep_m: 100.0,
        ..S52Settings::default()
    }
}

fn list_of(
    source: CellSource,
    class: &str,
    kind: Kind,
    attrs: &[(&str, &str)],
    settings: &S52Settings,
    scale: f64,
) -> DrawList {
    let (t, ppm) = view(scale);
    let c = cell(source, t, vec![backdrop(t), feature(class, kind, attrs, t)]);
    let req = VectorRequest {
        tile: t,
        settings: settings.clone(),
        px_per_mm: ppm,
        clip_out: Vec::new(),
        cell_scales: Vec::new(),
    };
    build_draw_list(&[&c], &req, lib())
}

fn empty_list(source: CellSource, settings: &S52Settings, scale: f64) -> DrawList {
    let (t, ppm) = view(scale);
    let c = cell(source, t, vec![backdrop(t)]);
    let req = VectorRequest {
        tile: t,
        settings: settings.clone(),
        px_per_mm: ppm,
        clip_out: Vec::new(),
        cell_scales: Vec::new(),
    };
    build_draw_list(&[&c], &req, lib())
}

/// Whether the object adds anything to the empty cell's list.
fn drawn_with(
    source: CellSource,
    class: &str,
    kind: Kind,
    attrs: &[(&str, &str)],
    settings: &S52Settings,
    scale: f64,
) -> bool {
    let with = list_of(source, class, kind, attrs, settings, scale);
    let without = empty_list(source, settings, scale);
    with.items.len() > without.items.len()
}

fn drawn(class: &str, kind: Kind, attrs: &[(&str, &str)], scale: f64) -> bool {
    drawn_with(CellSource::Cm93, class, kind, attrs, &standard(), scale)
}

type Row = (&'static str, Kind, &'static [(&'static str, &'static str)]);

const BUOY: Row = ("BOYLAT", Point, &[("CATLAM", "1"), ("COLOUR", "3")]);
const BEACON: Row = ("BCNLAT", Point, &[("CATLAM", "1"), ("COLOUR", "3")]);
const SHORT_LIGHT: Row = (
    "LIGHTS",
    Point,
    &[("VALNMR", "6"), ("COLOUR", "1"), ("LITCHR", "2")],
);
const RESTRICTED: Row = ("RESARE", Area, &[("RESTRN", "1")]);
const DEEP_WRECK: Row = ("WRECKS", Point, &[("VALSOU", "45"), ("CATWRK", "1")]);
const DEEP_OBSTRUCTION: Row = ("OBSTRN", Point, &[("VALSOU", "31"), ("CATOBS", "1")]);

const SPECIAL_BEACON: Row = ("BCNSPP", Point, &[("COLOUR", "6")]);
const LANDMARK: Row = ("LNDMRK", Point, &[("CONVIS", "1"), ("CATLMK", "3")]);
const FOG: Row = ("FOGSIG", Point, &[("CATFOG", "1")]);
const ANCHORAGE: Row = ("ACHARE", Area, &[("CATACH", "1")]);
const PILOT: Row = ("PILBOP", Point, &[("CATPIL", "1")]);
const CABLE: Row = ("CBLARE", Area, &[]);
const PIPE: Row = ("PIPARE", Area, &[]);
const CAUTION: Row = ("CTNARE", Area, &[("CATCTN", "1")]);
const FISH_FARM: Row = ("MARCUL", Area, &[("CATMFA", "1")]);

const NOTICE: Row = ("CTNARE", Point, &[("CATCTN", "1")]);
const BUILDING: Row = ("TOWERS", Point, &[("CATTOW", "1")]);
const SIGNAL_STATION: Row = ("SISTAT", Point, &[("CATSIT", "1")]);
const PLAIN_LANDMARK: Row = ("LNDMRK", Point, &[("CATLMK", "3")]);
const TOWN_PLACE: Row = ("BUAARE", Point, &[("CATBUA", "1")]);

const GROUPS: [(f64, &[Row]); 3] = [
    (
        650_000.0,
        &[
            BUOY,
            BEACON,
            SHORT_LIGHT,
            RESTRICTED,
            DEEP_WRECK,
            DEEP_OBSTRUCTION,
        ],
    ),
    (
        160_000.0,
        &[
            SPECIAL_BEACON,
            LANDMARK,
            FOG,
            ANCHORAGE,
            PILOT,
            CABLE,
            PIPE,
            CAUTION,
            FISH_FARM,
        ],
    ),
    (
        80_000.0,
        &[NOTICE, BUILDING, SIGNAL_STATION, PLAIN_LANDMARK, TOWN_PLACE],
    ),
];

#[test]
fn each_group_is_drawn_at_its_limit() {
    let mut missing = Vec::new();
    for (limit, rows) in GROUPS {
        for (class, kind, attrs) in rows {
            if !drawn(class, *kind, attrs, limit * 0.98) {
                missing.push(format!("{class} {attrs:?} at {limit}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "not drawn inside the limit: {missing:?}"
    );
}

#[test]
fn each_group_is_left_out_beyond_its_limit() {
    let mut shown = Vec::new();
    for (limit, rows) in GROUPS {
        for (class, kind, attrs) in rows {
            if drawn(class, *kind, attrs, limit * 1.02) {
                shown.push(format!("{class} {attrs:?} at {limit}"));
            }
        }
    }
    assert!(shown.is_empty(), "drawn beyond the limit: {shown:?}");
}

#[test]
fn always_shown_stay_at_the_coarsest_scale() {
    let rows: &[Row] = &[
        ("LNDARE", Area, &[]),
        ("DEPARE", Area, &[("DRVAL1", "0"), ("DRVAL2", "5")]),
        ("COALNE", Line, &[]),
        ("WRECKS", Point, &[("CATWRK", "1")]),
        ("WRECKS", Point, &[("VALSOU", "30"), ("CATWRK", "1")]),
        ("WRECKS", Point, &[("VALSOU", "12.5"), ("CATWRK", "1")]),
        ("WRECKS", Point, &[("VALSOU", "abc"), ("CATWRK", "1")]),
        ("WRECKS", Point, &[("VALSOU", "NaN"), ("CATWRK", "1")]),
        ("WRECKS", Point, &[("VALSOU", "inf"), ("CATWRK", "1")]),
        ("UWTROC", Point, &[("VALSOU", "-2")]),
        ("UWTROC", Point, &[("WATLEV", "3")]),
        ("OBSTRN", Point, &[("CATOBS", "1")]),
        ("OBSTRN", Point, &[("VALSOU", "29.9"), ("CATOBS", "1")]),
        ("LIGHTS", Point, &[("VALNMR", "12"), ("COLOUR", "1")]),
        ("LIGHTS", Point, &[("COLOUR", "1"), ("LITCHR", "2")]),
        ("LIGHTS", Point, &[("VALNMR", "far"), ("COLOUR", "1")]),
        ("OFSPLF", Point, &[("CATOFP", "1")]),
        ("BOYISD", Point, &[]),
        ("LITVES", Point, &[]),
        ("LITFLT", Point, &[]),
        ("TSSLPT", Area, &[("ORIENT", "90")]),
        ("FAIRWY", Area, &[]),
        ("NAVLNE", Line, &[("CATNAV", "1")]),
        ("RECTRC", Line, &[("CATTRK", "1")]),
        ("BRIDGE", Line, &[("CATBRG", "1")]),
        ("NEWOBJ", Point, &[]),
        ("LOGPON", Area, &[]),
        ("OILBAR", Line, &[]),
        ("ICEARE", Area, &[]),
    ];
    let mut missing = Vec::new();
    for (class, kind, attrs) in rows {
        // The row must draw at all at a fine scale, or the check proves
        // nothing.
        assert!(
            drawn(class, *kind, attrs, 20_000.0),
            "{class} {attrs:?} not drawn at 1:20 000"
        );
        if !drawn(class, *kind, attrs, 2_500_000.0) {
            missing.push(format!("{class} {attrs:?}"));
        }
    }
    assert!(missing.is_empty(), "not drawn at 1:2 500 000: {missing:?}");
}

#[test]
fn category_other_turns_the_groups_off() {
    let all = S52Settings {
        category: DisplayCategory::Other,
        ..standard()
    };
    for (class, kind, attrs) in [BUOY, NOTICE, DEEP_WRECK, ANCHORAGE] {
        assert!(
            drawn_with(CellSource::Cm93, class, kind, attrs, &all, 2_500_000.0),
            "{class} hidden with detail All"
        );
    }
}

#[test]
fn an_enc_is_not_thinned() {
    for (class, kind, attrs) in [BUOY, NOTICE, DEEP_WRECK, ANCHORAGE] {
        assert!(
            drawn_with(
                CellSource::S57,
                class,
                kind,
                attrs,
                &standard(),
                2_500_000.0
            ),
            "ENC {class} thinned"
        );
    }
}

fn lines(list: &DrawList) -> usize {
    list.items
        .iter()
        .filter(|i| matches!(i, DrawItem::Line { .. }))
        .count()
}

fn symbol_ids(list: &DrawList) -> Vec<u16> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Symbol { id, .. } => Some(*id),
            _ => None,
        })
        .collect()
}

#[test]
fn a_minor_sectored_light_is_a_flare_above_160000() {
    let attrs: &[(&str, &str)] = &[
        ("VALNMR", "9"),
        ("COLOUR", "1"),
        ("LITCHR", "2"),
        ("SECTR1", "30"),
        ("SECTR2", "120"),
    ];
    let s = standard();
    let fine = list_of(CellSource::Cm93, "LIGHTS", Point, attrs, &s, 100_000.0);
    assert!(lines(&fine) > 0, "no sector rings at 1:100 000");
    let coarse = list_of(CellSource::Cm93, "LIGHTS", Point, attrs, &s, 300_000.0);
    assert_eq!(lines(&coarse), 0, "rings still drawn at 1:300 000");
    let flare = lib().symbol("LIGHTS13").unwrap().id;
    assert!(symbol_ids(&coarse).contains(&flare), "no plain flare");
}

/// Draws nothing in the tile at `scale`, but a tap finds it.
fn tap_finds_the_hidden(row: Row) {
    let (class, kind, attrs) = row;
    let scale = 2_500_000.0;
    assert!(!drawn(class, kind, attrs, scale), "{class} is drawn");
    let (t, ppm) = view(scale);
    let c = cell(
        CellSource::Cm93,
        t,
        vec![backdrop(t), feature(class, kind, attrs, t)],
    );
    let req = PickRequest {
        at: at_units(t, 2048.0, 2048.0),
        zoom: f64::from(t.z),
        radius_px: 20.0,
        px_per_mm: ppm,
        settings: standard(),
        clip_out: Vec::new(),
        cell_scales: Vec::new(),
        cell_ranks: Vec::new(),
    };
    let got = pick(&[&c], &req, lib());
    assert!(!got.is_empty(), "a tap found no {class}");
}

#[test]
fn a_tap_finds_what_is_not_drawn() {
    tap_finds_the_hidden(NOTICE);
    tap_finds_the_hidden(BUOY);
    tap_finds_the_hidden(DEEP_WRECK);
}

#[test]
fn symbols_in_the_middle_of_areas_wait_for_80000() {
    let attrs: &[(&str, &str)] = &[("RESTRN", "1")];
    let s = standard();
    let near = list_of(CellSource::Cm93, "RESARE", Area, attrs, &s, 70_000.0);
    let far = list_of(CellSource::Cm93, "RESARE", Area, attrs, &s, 90_000.0);
    let none = empty_list(CellSource::Cm93, &s, 90_000.0);
    assert!(
        !symbol_ids(&near).is_empty(),
        "no centre symbol at 1:70 000"
    );
    assert!(symbol_ids(&far).is_empty(), "centre symbol at 1:90 000");
    // The area itself is still drawn.
    assert!(far.items.len() > none.items.len(), "the area is gone");
}

#[test]
fn a_danger_area_keeps_its_centre_symbol() {
    let attrs: &[(&str, &str)] = &[("VALSOU", "10"), ("CATOBS", "1")];
    let list = list_of(
        CellSource::Cm93,
        "OBSTRN",
        Area,
        attrs,
        &standard(),
        400_000.0,
    );
    assert!(
        !symbol_ids(&list).is_empty(),
        "the obstruction lost its symbol"
    );
}

/// The sizes of the symbols drawn.
fn sizes(list: &DrawList) -> Vec<f32> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Symbol { size, .. } => Some(*size),
            _ => None,
        })
        .collect()
}

fn longest_mm(list: &DrawList) -> f64 {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Symbol { id, .. } => lib().symbols().get(usize::from(*id)),
            _ => None,
        })
        .map(|d| f64::from(d.size_mm[0]).max(f64::from(d.size_mm[1])))
        .fold(0.0, f64::max)
}

#[test]
fn symbols_are_full_size_up_to_1_in_160000() {
    let s = standard();
    for source in [CellSource::Cm93, CellSource::S57] {
        for scale in [20_000.0, 159_000.0] {
            let list = list_of(source, "BOYLAT", Point, BUOY.2, &s, scale);
            assert!(!sizes(&list).is_empty());
            assert!(sizes(&list).iter().all(|&k| k == 1.0), "{source:?} {scale}");
        }
    }
}

#[test]
fn symbols_are_smaller_above_1_in_160000_in_every_vector_chart() {
    let s = standard();
    for source in [CellSource::Cm93, CellSource::S57] {
        let list = list_of(source, "BOYLAT", Point, BUOY.2, &s, 161_000.0);
        let got = sizes(&list);
        assert!(!got.is_empty(), "{source:?}");
        let floor = (3.0 / longest_mm(&list)).min(1.0);
        let want = 0.65f64.max(floor);
        for k in got {
            assert!((f64::from(k) - want).abs() < 1e-6, "{source:?} {k} {want}");
        }
    }
}

#[test]
fn a_danger_is_drawn_at_half_size_but_never_under_3_mm() {
    let s = standard();
    let list = list_of(
        CellSource::S57,
        "WRECKS",
        Point,
        &[("CATWRK", "1")],
        &s,
        400_000.0,
    );
    let got = sizes(&list);
    assert!(!got.is_empty());
    let mm = longest_mm(&list);
    let want = 0.5f64.max(3.0 / mm).min(1.0);
    for k in got {
        assert!((f64::from(k) - want).abs() < 1e-6, "{k}, want {want}");
        assert!(f64::from(k) * mm >= 3.0 - 1e-6 || k == 1.0);
    }
}

#[test]
fn depth_figures_stay_full_size() {
    let t = view(400_000.0);
    let (tile, ppm) = t;
    let f = feature("SOUNDG", Point, &[], tile);
    let at = at_units(tile, 2048.0, 2048.0);
    let sounding = Feature {
        geometry: Geometry::Soundings(vec![(at, 12.4)]),
        ..f
    };
    let c = cell(CellSource::S57, tile, vec![sounding]);
    let req = VectorRequest {
        tile,
        // Soundings are shown at the detail "All".
        settings: S52Settings {
            category: DisplayCategory::Other,
            ..standard()
        },
        px_per_mm: ppm,
        clip_out: Vec::new(),
        cell_scales: Vec::new(),
    };
    let list = build_draw_list(&[&c], &req, lib());
    let got = sizes(&list);
    assert!(!got.is_empty(), "no sounding drawn");
    assert!(got.iter().all(|&k| k == 1.0), "{got:?}");
}

#[test]
fn a_tap_gives_the_same_hits_whatever_the_symbol_size() {
    // 1:160 000 is where symbols change size; a tap does not know of it.
    let hits = |ppm_scale: f64| {
        let (t, ppm) = view(ppm_scale);
        let c = cell(
            CellSource::Cm93,
            t,
            vec![
                backdrop(t),
                feature("BOYLAT", Point, BUOY.2, t),
                feature("WRECKS", Point, &[("CATWRK", "1")], t),
            ],
        );
        // The tap is 12 px beside the buoy, at the same pixel radius.
        let at = at_units(t, 2048.0 + 12.0 * 16.0, 2048.0);
        let req = PickRequest {
            at,
            zoom: f64::from(t.z),
            radius_px: 20.0,
            px_per_mm: ppm,
            settings: standard(),
            clip_out: Vec::new(),
            cell_scales: Vec::new(),
            cell_ranks: Vec::new(),
        };
        pick(&[&c], &req, lib())
            .iter()
            .map(|p| c.cell.features[p.feature].class.clone())
            .collect::<Vec<_>>()
    };
    let (small, full) = (hits(150_000.0), hits(170_000.0));
    assert!(!small.is_empty());
    assert_eq!(small, full);
}

/// A light of `range` nm with a sector, on a tower that is not said to be
/// conspicuous, with a row of buoys where its text goes.
fn lighthouse(source: CellSource, range: &str, s: &S52Settings, scale: f64) -> DrawList {
    lighthouse_in(view(scale), source, range, s)
}

fn lighthouse_in(
    (t, ppm): (TileId, f32),
    source: CellSource,
    range: &str,
    s: &S52Settings,
) -> DrawList {
    let mut features = vec![
        backdrop(t),
        feature("TOWERS", Point, &[("CATTOW", "1")], t),
        feature(
            "LIGHTS",
            Point,
            &[
                ("VALNMR", range),
                ("COLOUR", "1"),
                ("LITCHR", "2"),
                ("SIGPER", "10"),
                ("SECTR1", "30"),
                ("SECTR2", "120"),
            ],
            t,
        ),
    ];
    for i in 0..40 {
        let mut b = feature("BOYLAT", Point, BUOY.2, t);
        let p = at_units(t, 2100.0 + 30.0 * f64::from(i), 2048.0);
        b.geometry = Geometry::Point(p);
        b.bounds = bounds_of(&[p]);
        features.push(b);
    }
    let c = cell(source, t, features);
    let req = VectorRequest {
        tile: t,
        settings: s.clone(),
        px_per_mm: ppm,
        clip_out: Vec::new(),
        cell_scales: Vec::new(),
    };
    build_draw_list(&[&c], &req, lib())
}

fn with_light_text(category: DisplayCategory) -> S52Settings {
    S52Settings {
        category,
        text: true,
        show_light_descriptions: true,
        ..standard()
    }
}

fn light_texts(list: &DrawList) -> usize {
    list.items
        .iter()
        .filter(|i| matches!(i, DrawItem::Text { text, .. } if text.starts_with("Fl")))
        .count()
}

#[test]
fn a_major_light_keeps_its_tower_and_sectors_at_every_scale() {
    let s = standard();
    let tower = {
        let one = list_of(
            CellSource::Cm93,
            "TOWERS",
            Point,
            &[("CATTOW", "1")],
            &s,
            50_000.0,
        );
        symbol_ids(&one)[0]
    };
    for scale in [100_000.0, 161_000.0, 651_000.0, 3_000_000.0] {
        let major = lighthouse(CellSource::Cm93, "10", &s, scale);
        assert!(symbol_ids(&major).contains(&tower), "no tower, 1:{scale}");
        assert!(lines(&major) > 0, "no sectors, 1:{scale}");
    }
    // Under 10 nm, or a range that is not known: as before.
    for range in ["9.9", "", "x"] {
        let minor = lighthouse(CellSource::Cm93, range, &s, 300_000.0);
        assert!(!symbol_ids(&minor).contains(&tower), "tower, {range:?}");
        assert_eq!(lines(&minor), 0, "sectors, {range:?}");
    }
}

#[test]
fn a_major_lights_text_is_not_dropped_for_the_marks_round_it() {
    let s = with_light_text(DisplayCategory::Other);
    for scale in [50_000.0, 300_000.0] {
        let major = lighthouse(CellSource::Cm93, "23", &s, scale);
        assert_eq!(light_texts(&major), 1, "1:{scale}");
        let minor = lighthouse(CellSource::Cm93, "5", &s, scale);
        assert_eq!(light_texts(&minor), 0, "1:{scale}");
    }
    // Light descriptions switched off stay off.
    let off = S52Settings {
        show_light_descriptions: false,
        ..s
    };
    assert_eq!(
        light_texts(&lighthouse(CellSource::Cm93, "23", &off, 50_000.0)),
        0
    );
}

#[test]
fn a_major_light_without_a_tower_has_a_flare_in_its_ring() {
    let s = standard();
    let flare = lib().symbol("LIGHTS13").unwrap().id;
    let attrs: &[(&str, &str)] = &[("VALNMR", "20"), ("COLOUR", "1"), ("LITCHR", "2")];
    let bare = list_of(CellSource::Cm93, "LIGHTS", Point, attrs, &s, 300_000.0);
    assert!(symbol_ids(&bare).contains(&flare), "an empty ring");
    assert!(lines(&bare) > 0, "no ring");
    let towered = lighthouse(CellSource::Cm93, "20", &s, 300_000.0);
    assert!(!symbol_ids(&towered).contains(&flare));
}

#[test]
fn a_major_lights_text_gives_way_to_other_texts() {
    let s = with_light_text(DisplayCategory::Other);
    let (t, ppm) = view(300_000.0);
    let light = |dx: f64| {
        let mut f = feature(
            "LIGHTS",
            Point,
            &[
                ("VALNMR", "20"),
                ("COLOUR", "1"),
                ("LITCHR", "2"),
                ("SIGPER", "10"),
            ],
            t,
        );
        let p = at_units(t, 1500.0 + dx, 2048.0);
        f.geometry = Geometry::Point(p);
        f.bounds = bounds_of(&[p]);
        f
    };
    let texts = |features: Vec<Feature>| {
        let c = cell(CellSource::Cm93, t, features);
        let req = VectorRequest {
            tile: t,
            settings: s.clone(),
            px_per_mm: ppm,
            clip_out: Vec::new(),
            cell_scales: Vec::new(),
        };
        light_texts(&build_draw_list(&[&c], &req, lib()))
    };
    assert_eq!(texts(vec![backdrop(t), light(0.0)]), 1);
    // Two so close that their texts would print over each other.
    assert_eq!(texts(vec![backdrop(t), light(0.0), light(40.0)]), 1);
}

#[test]
fn a_bridge_clearance_comes_before_a_major_lights_text() {
    let s = with_light_text(DisplayCategory::Other);
    let (t, ppm) = view(50_000.0);
    let bridge = || feature("BRIDGE", Line, &[("VERCLR", "12.0"), ("CATBRG", "1")], t);
    let clearances = |features: Vec<Feature>| {
        let c = cell(CellSource::S57, t, features);
        let req = VectorRequest {
            tile: t,
            settings: s.clone(),
            px_per_mm: ppm,
            clip_out: Vec::new(),
            cell_scales: Vec::new(),
        };
        build_draw_list(&[&c], &req, lib())
            .items
            .iter()
            .filter(|i| matches!(i, DrawItem::Text { text, .. } if text.starts_with("clr")))
            .count()
    };
    let alone = clearances(vec![backdrop(t), bridge()]);
    assert!(alone > 0, "no clearance to test with");
    // Lights all round the bridge, so one text is sure to be in the way.
    let mut features = vec![backdrop(t), bridge()];
    for x in (1000..3200).step_by(100) {
        for y in (1800..2300).step_by(100) {
            let mut f = feature(
                "LIGHTS",
                Point,
                &[
                    ("VALNMR", "20"),
                    ("COLOUR", "1"),
                    ("LITCHR", "2"),
                    ("SIGPER", "10"),
                ],
                t,
            );
            let p = at_units(t, f64::from(x), f64::from(y));
            f.geometry = Geometry::Point(p);
            f.bounds = bounds_of(&[p]);
            features.push(f);
        }
    }
    assert_eq!(clearances(features), alone);
}

#[test]
fn a_major_lights_sector_keeps_its_dark_edge() {
    for range in ["10", "14", "20"] {
        // Zoom 10 at an ordinary pixel size, about 1:440 000.
        let v = (tile_at(HOME, 10), LOGICAL_PX_PER_MM);
        let list = lighthouse_in(v, CellSource::Cm93, range, &standard());
        let mut widths: Vec<f32> = list
            .items
            .iter()
            .filter_map(|i| match i {
                DrawItem::Line {
                    width_px,
                    dash: dhruva_s52::drawlist::LineKind::Solid,
                    ..
                } => Some(*width_px),
                _ => None,
            })
            .collect();
        widths.sort_by(f32::total_cmp);
        let (thin, wide) = (widths[0], widths[widths.len() - 1]);
        assert!(wide > thin * 1.5, "{range} nm: {widths:?}");
    }
}
