// SPDX-License-Identifier: GPL-3.0-or-later

//! The draw-list builder: S-57 cells to one tile's draw list.

// The S-57 test cell writer of dhruva-s57, shared rather than copied.
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use dhruva_core::{Bounds, LatLon, TileId, lonlat_to_world_px, tile_bounds, world_px_to_lonlat};
use dhruva_s52::{
    CacheKey, CellContext, DRAW_LIST_CACHE_BYTES, DRAW_LIST_CACHE_ENTRIES, DisplayCategory,
    DrawItem, DrawList, DrawListCache, LOGICAL_PX_PER_MM, Library, RasterClip, S52Settings,
    VectorRequest, build_draw_list, build_draw_list_ranked, view_scale,
};
use dhruva_s57::{
    CellSource, EdgeSpan, Feature, Geometry, PACK_OVER_CM93_RANK, PreparedCell, Prim, S57Cell,
    StrokePart, open_prepared,
};
use s57_writer::{BUOY, CellSpec, HOLE, SOUNDINGS, SQUARE, write_cell};
use std::collections::BTreeMap;
use std::sync::Arc;

const TILE_UNITS: f64 = 4096.0;

fn lib() -> &'static Library {
    Library::builtin()
}

fn ll(lat: f64, lon: f64) -> LatLon {
    LatLon { lat, lon }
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

/// `p` in the tile units of `t`.
fn units(p: LatLon, t: TileId) -> [f64; 2] {
    let (x, y) = lonlat_to_world_px(p, t.z);
    [
        (x - f64::from(t.x) * 256.0) * 16.0,
        (y - f64::from(t.y) * 256.0) * 16.0,
    ]
}

fn request(tile: TileId) -> VectorRequest {
    VectorRequest {
        tile,
        settings: S52Settings::default(),
        px_per_mm: LOGICAL_PX_PER_MM,
        clip_out: Vec::new(),
        cell_scales: Vec::new(),
    }
}

/// A request for `tile` with buoy and beacon names on (they are off by
/// default, ruling R32).
fn named(tile: TileId) -> VectorRequest {
    VectorRequest {
        settings: S52Settings {
            show_names: true,
            ..S52Settings::default()
        },
        ..request(tile)
    }
}

fn other() -> S52Settings {
    S52Settings {
        category: DisplayCategory::Other,
        ..S52Settings::default()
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
    hand_cell_rings(scale, vec![coverage], features)
}

/// A cell built by hand whose coverage is `rings`, read even-odd (the
/// first is the outer ring).
fn hand_cell_rings(scale: u32, rings: Vec<Vec<LatLon>>, features: Vec<Feature>) -> PreparedCell {
    PreparedCell::new(S57Cell {
        name: "DH5HAND1".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: scale,
        bounds: bounds_of(&rings[0]),
        coverage: rings,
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

fn colour(token: &str) -> u16 {
    lib()
        .colour_tokens()
        .iter()
        .position(|t| t == token)
        .unwrap() as u16
}

fn symbol_id(name: &str) -> u16 {
    lib().symbol(name).unwrap().id
}

fn tri_area(v: &[[f32; 2]]) -> f64 {
    v.chunks(3)
        .map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|p| [f64::from(p[0]), f64::from(p[1])]);
            ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
        })
        .sum()
}

fn triangle_area(list: &DrawList, colour: u16) -> f64 {
    list.items
        .iter()
        .map(|i| match i {
            DrawItem::Triangles {
                colour: c,
                vertices,
                ..
            } if *c == colour => tri_area(vertices),
            _ => 0.0,
        })
        .sum()
}

/// Shoelace area of a ring in tile units of `t` (not clipped).
fn ring_area(ring: &[LatLon], t: TileId) -> f64 {
    let p: Vec<[f64; 2]> = ring.iter().map(|q| units(*q, t)).collect();
    p.windows(2)
        .map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1])
        .sum::<f64>()
        .abs()
        / 2.0
}

fn to_ll(v: &[(f64, f64)]) -> Vec<LatLon> {
    v.iter().map(|&(lat, lon)| ll(lat, lon)).collect()
}

fn inside(ring: &[[f32; 2]], p: [f64; 2]) -> bool {
    let mut odd = false;
    let n = ring.len();
    for i in 0..n {
        let a = ring[i].map(f64::from);
        let b = ring[(i + 1) % n].map(f64::from);
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                odd = !odd;
            }
        }
    }
    odd
}

fn in_triangles(v: &[[f32; 2]], p: [f64; 2]) -> bool {
    v.chunks(3).any(|t| {
        let ring = [t[0], t[1], t[2]];
        inside(&ring, p)
    })
}

/// What a painter shows at `p`: the Triangles items covering it that no
/// earlier ClipOut removes there (a ClipOut cuts its rings read
/// even-odd, so a ring inside a ring is a hole that is not cut).
fn visible_triangles_at(list: &DrawList, p: [f64; 2]) -> Vec<(usize, u16)> {
    let mut clipped = false;
    let mut out = Vec::new();
    for (n, item) in list.items.iter().enumerate() {
        match item {
            DrawItem::ClipOut { rings } => {
                clipped |= rings.iter().filter(|r| inside(r, p)).count() % 2 == 1;
            }
            DrawItem::ClipReset => clipped = false,
            DrawItem::Triangles {
                colour, vertices, ..
            } if !clipped && in_triangles(vertices, p) => out.push((n, *colour)),
            _ => {}
        }
    }
    out
}

fn symbols(list: &DrawList) -> Vec<(u16, [f32; 2])> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Symbol { id, at, .. } => Some((*id, *at)),
            _ => None,
        })
        .collect()
}

/// Bitmap area-pattern marks: (symbol id, pivot point).
fn pattern_marks(list: &DrawList) -> Vec<(u16, [f32; 2])> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::PatternMark { id, at } => Some((*id, *at)),
            _ => None,
        })
        .collect()
}

fn near(a: [f32; 2], b: [f64; 2], eps: f64) -> bool {
    (f64::from(a[0]) - b[0]).abs() < eps && (f64::from(a[1]) - b[1]).abs() < eps
}

#[test]
fn depare_becomes_triangles_covering_area() {
    let w = written(CellSpec::default());
    let t = tile_at(ll(40.05, -73.95), 10);
    let tb = tile_bounds(t);
    assert!(tb.west < -74.0 && tb.east > -73.9 && tb.south < 40.0 && tb.north > 40.1);
    let list = build_draw_list(&[&w.cell], &request(t), lib());
    // DEPARE 0..5 m with the default contours is DEPVS.
    let got = triangle_area(&list, colour("DEPVS"));
    let want = ring_area(&to_ll(&SQUARE), t) - ring_area(&to_ll(&HOLE), t);
    assert!(
        (got - want).abs() / want < 0.005,
        "triangles {got}, area {want}"
    );
}

/// How far past the tile an area fill reaches, in tile units (#87).
const FILL_MARGIN: f64 = 64.0;

/// A triangle cut to the tile square (Sutherland-Hodgman).
fn cut_to_tile(t: [[f64; 2]; 3]) -> Vec<[f64; 2]> {
    let mut poly = t.to_vec();
    // Each edge: (axis, bound, keep below).
    for (axis, bound, below) in [
        (0, 0.0, false),
        (0, TILE_UNITS, true),
        (1, 0.0, false),
        (1, TILE_UNITS, true),
    ] {
        let keep = |p: &[f64; 2]| {
            if below {
                p[axis] <= bound
            } else {
                p[axis] >= bound
            }
        };
        let mut out = Vec::new();
        for i in 0..poly.len() {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            if keep(&a) {
                out.push(a);
            }
            if keep(&a) != keep(&b) {
                let k = (bound - a[axis]) / (b[axis] - a[axis]);
                out.push([a[0] + k * (b[0] - a[0]), a[1] + k * (b[1] - a[1])]);
            }
        }
        poly = out;
        if poly.is_empty() {
            break;
        }
    }
    poly
}

/// Area of a colour's triangles inside the tile square.
fn triangle_area_in_tile(list: &DrawList, colour: u16) -> f64 {
    let mut total = 0.0;
    for item in &list.items {
        let DrawItem::Triangles {
            colour: c,
            vertices,
            ..
        } = item
        else {
            continue;
        };
        if *c != colour {
            continue;
        }
        for t in vertices.chunks(3) {
            let p = cut_to_tile([t[0], t[1], t[2]].map(|q| q.map(f64::from)));
            let n = p.len();
            total += (0..n)
                .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
                .sum::<f64>()
                .abs()
                / 2.0;
        }
    }
    total
}

/// Issue #87: an area fill reaches past the tile edge, so the painter's
/// cut at the tile's whole-pixel edge, not the fill's own edge, decides
/// where it stops. A fill that stopped exactly at the edge left a hairline
/// of background between tiles at a fractional zoom or pixel ratio.
#[test]
fn area_fill_reaches_past_the_tile_edge() {
    let w = written(CellSpec::default());
    let t = tile_at(ll(40.02, -73.975), 15);
    let tb = tile_bounds(t);
    // The tile and its margin lie inside the DEPARE square, south of its
    // hole (both from the s57_writer fixture).
    let (south, west, north, east) = (SQUARE[0].0, SQUARE[0].1, SQUARE[2].0, SQUARE[2].1);
    let hole_south = HOLE[0].0;
    let pad = (tb.east - tb.west) * 0.1;
    assert!(
        tb.west - pad > west
            && tb.east + pad < east
            && tb.south - pad > south
            && tb.north + pad < north.min(hole_south),
        "tile {t:?} {tb:?} is not clear inside the square"
    );
    let list = build_draw_list(&[&w.cell], &request(t), lib());
    let depvs = colour("DEPVS");
    let half = FILL_MARGIN / 2.0;
    for p in [
        [-half, 2048.0],
        [TILE_UNITS + half, 2048.0],
        [2048.0, -half],
        [2048.0, TILE_UNITS + half],
        [-half, -half],
        [TILE_UNITS + half, TILE_UNITS + half],
    ] {
        assert!(
            visible_triangles_at(&list, p)
                .iter()
                .any(|(_, c)| *c == depvs),
            "no fill at {p:?}"
        );
    }
}

#[test]
fn area_split_across_tiles_has_no_gap() {
    let w = written(CellSpec::default());
    let z = 12;
    let (sw, ne) = (tile_at(ll(40.0, -74.0), z), tile_at(ll(40.1, -73.9), z));
    let mut tiles = Vec::new();
    for x in sw.x..=ne.x {
        for y in ne.y..=sw.y {
            tiles.push(TileId { z, x, y });
        }
    }
    assert!(tiles.len() >= 2, "the square must span tiles");
    let depvs = colour("DEPVS");
    // Each tile's triangles within the tile (fills reach a little past it,
    // where the painter cuts them), in one frame: the first tile's units.
    let mut total = 0.0;
    for t in &tiles {
        let list = build_draw_list(&[&w.cell], &request(*t), lib());
        total += triangle_area_in_tile(&list, depvs);
        // Nothing past the fill margin.
        for item in &list.items {
            if let DrawItem::Triangles { vertices, .. } = item {
                for v in vertices {
                    let ok = -FILL_MARGIN..=TILE_UNITS + FILL_MARGIN;
                    assert!(ok.contains(&f64::from(v[0])) && ok.contains(&f64::from(v[1])));
                }
            }
        }
    }
    let whole = ring_area(&to_ll(&SQUARE), sw) - ring_area(&to_ll(&HOLE), sw);
    assert!(
        (total - whole).abs() / whole < 0.005,
        "tiles {total}, whole {whole}"
    );
}

#[test]
fn label_on_tile_edge_drawn_once() {
    let z = 17;
    let left = tile_at(ll(40.07, -73.95), z);
    let right = TileId {
        x: left.x + 1,
        ..left
    };
    // On the edge between the two tiles.
    let edge = tile_bounds(right).west;
    let at = ll(40.07, edge);
    let buoy = feature(
        "BOYLAT",
        Geometry::Point(at),
        &[("CATLAM", "1"), ("COLOUR", "3")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![buoy]);
    let a = build_draw_list(&[&cell], &request(left), lib());
    let b = build_draw_list(&[&cell], &request(right), lib());
    let (na, nb) = (symbols(&a).len(), symbols(&b).len());
    assert!(na + nb > 0, "the buoy is drawn");
    assert!(na == 0 || nb == 0, "drawn in both tiles: {na} and {nb}");
}

#[test]
fn label_near_tile_edge_drawn_once() {
    // A little inside the left tile: within the buffer of the right one.
    let z = 17;
    let left = tile_at(ll(40.07, -73.95), z);
    let right = TileId {
        x: left.x + 1,
        ..left
    };
    let edge = tile_bounds(right).west;
    let lon_per_unit = (tile_bounds(right).east - edge) / TILE_UNITS;
    let at = ll(40.07, edge - 10.0 * lon_per_unit);
    let buoy = feature(
        "BOYLAT",
        Geometry::Point(at),
        &[("CATLAM", "1"), ("COLOUR", "3"), ("OBJNAM", "Edge")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![buoy]);
    let a = build_draw_list(&[&cell], &named(left), lib());
    let b = build_draw_list(&[&cell], &named(right), lib());
    assert!(!symbols(&a).is_empty());
    assert!(symbols(&b).is_empty());
    let texts = |l: &DrawList| {
        l.items
            .iter()
            .filter(|i| matches!(i, DrawItem::Text { .. }))
            .count()
    };
    assert_eq!((texts(&a), texts(&b)), (1, 0));
}

#[test]
fn overlapping_labels_keep_higher_priority() {
    let z = 15;
    let at = ll(40.07, -73.95);
    let t = tile_at(at, z);
    // A lateral buoy (display priority "Hazards") and a pile ("Line
    // symbol"), 1 m apart: their symbols overlap.
    let buoy = feature(
        "BOYLAT",
        Geometry::Point(at),
        &[("CATLAM", "1"), ("COLOUR", "3")],
    );
    let pile = feature("PILPNT", Geometry::Point(ll(40.07001, -73.95)), &[]);
    let lb = dhruva_s52::select_lookup(&buoy, lib()).unwrap();
    let lp = dhruva_s52::select_lookup(&pile, lib()).unwrap();
    assert!(lb.priority > lp.priority);
    // Ruling R17: symbols are never dropped, so both stay, the higher
    // priority drawn last (on top).
    let buoy_symbol = match &dhruva_s52::portray(
        &buoy,
        lib(),
        &S52Settings::default(),
        &dhruva_s52::CellContext::empty(),
    )[..]
    {
        [(dhruva_s52::Instruction::Symbol { name, .. }, _)] => symbol_id(name),
        other => panic!("{other:?}"),
    };
    let cell = hand_cell(10_000, square(at, 0.05), vec![pile, buoy]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let ids: Vec<u16> = symbols(&list).iter().map(|s| s.0).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert_eq!(ids.last(), Some(&buoy_symbol));
}

#[test]
fn overlapping_symbols_are_all_kept() {
    // A lit beacon: the beacon and its light flare at one point. Placement
    // used to drop one under the other; under R17 both are drawn.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let beacon = feature(
        "BCNLAT",
        Geometry::Point(at),
        &[("CATLAM", "1"), ("COLOUR", "3"), ("BCNSHP", "1")],
    );
    let light = feature(
        "LIGHTS",
        Geometry::Point(at),
        &[("COLOUR", "3"), ("LITCHR", "2")],
    );
    let req = VectorRequest {
        settings: other(),
        ..request(t)
    };
    let ids_of = |fs: Vec<Feature>| -> Vec<u16> {
        let c = hand_cell(10_000, square(at, 0.05), fs);
        symbols(&build_draw_list(&[&c], &req, lib()))
            .iter()
            .map(|s| s.0)
            .collect()
    };
    let b = ids_of(vec![beacon.clone()]);
    let l = ids_of(vec![light.clone()]);
    assert!(!b.is_empty(), "{b:?}");
    assert!(l.contains(&symbol_id("LIGHTS11")), "{l:?}");
    let lb = dhruva_s52::select_lookup(&beacon, lib()).unwrap();
    let ll_ = dhruva_s52::select_lookup(&light, lib()).unwrap();
    assert_eq!(lb.priority, ll_.priority, "same display priority");
    let both = ids_of(vec![beacon, light]);
    for id in b.iter().chain(&l) {
        assert!(both.contains(id), "{id} missing from {both:?}");
    }
}

/// The texts of a list, with their reference points in tile units.
fn texts_at(list: &DrawList) -> Vec<(String, [f64; 2])> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Text {
                text,
                at,
                offset_px,
                ..
            } => Some((
                text.clone(),
                [
                    f64::from(at[0]) + f64::from(offset_px[0]) * 16.0,
                    f64::from(at[1]) + f64::from(offset_px[1]) * 16.0,
                ],
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn text_still_gives_way_to_symbols() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let named = feature(
        "BOYLAT",
        Geometry::Point(at),
        &[("CATLAM", "1"), ("COLOUR", "3"), ("OBJNAM", "Outer")],
    );
    let req = VectorRequest {
        settings: with_text(true, false),
        ..request(t)
    };
    let alone = build_draw_list(
        &[&hand_cell(10_000, square(at, 0.05), vec![named.clone()])],
        &req,
        lib(),
    );
    let name = texts_at(&alone);
    let [(text, p)] = &name[..] else {
        panic!("{name:?}")
    };
    assert!(text.contains("Outer"), "{text}");
    // A pile of another feature just inside the name's box.
    let pile_at = world_px_to_lonlat(
        f64::from(t.x) * 256.0 + (p[0] + 16.0) / 16.0,
        f64::from(t.y) * 256.0 + p[1] / 16.0,
        t.z,
    );
    let pile = feature("PILPNT", Geometry::Point(pile_at), &[]);
    let list = build_draw_list(
        &[&hand_cell(10_000, square(at, 0.05), vec![named, pile])],
        &req,
        lib(),
    );
    assert!(texts_at(&list).is_empty(), "{:?}", texts_at(&list));
    assert_eq!(symbols(&list).len(), 2, "{:?}", symbols(&list));
}

/// The (id, rotation) of every symbol in a list.
fn rotations(list: &DrawList) -> Vec<(u16, f32)> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Symbol {
                id, rotation_deg, ..
            } => Some((*id, *rotation_deg)),
            _ => None,
        })
        .collect()
}

#[test]
fn flare_points_as_charted() {
    // LIGHTS05 gives SY(LIGHTS11,135). The bitmap is drawn already turned
    // to 135 degrees, so the item turns it by 0.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let light = feature(
        "LIGHTS",
        Geometry::Point(at),
        &[("COLOUR", "3"), ("LITCHR", "2")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![light]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let r = rotations(&list);
    assert!(r.contains(&(symbol_id("LIGHTS11"), 0.0)), "{r:?}");
}

#[test]
fn directional_symbol_follows_orient() {
    // TSSLPT51 is definition V: OpenCPN turns its vector by ORIENT.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 15);
    let lane = feature(
        "TSSLPT",
        Geometry::Area(vec![square(at, 0.002)]),
        &[("ORIENT", "90")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![lane]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let r = rotations(&list);
    assert!(r.contains(&(symbol_id("TSSLPT51"), 90.0)), "{r:?}");
}

#[test]
fn soundings_of_one_feature_are_all_drawn() {
    // Two soundings of one SOUNDG feature, 1 m apart: both are drawn
    // (ruling R17: placement never drops a symbol).
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let soundg = feature(
        "SOUNDG",
        Geometry::Soundings(vec![(at, 4.2), (ll(40.07001, -73.95), 7.5)]),
        &[],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![soundg]);
    let list = build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: other(),
            ..request(t)
        },
        lib(),
    );
    let ids: Vec<u16> = symbols(&list).iter().map(|s| s.0).collect();
    assert_eq!(ids.len(), 4, "two digits each: {ids:?}");
    assert_eq!(ids[..2], [symbol_id("SOUNDG14"), symbol_id("SOUNDG52")]);
}

#[test]
fn obstruction_that_is_no_danger_is_not_isolated_danger() {
    // An obstruction deeper than the safety depth is not an isolated
    // danger, and the buoy beside it stays.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 15);
    let deep = feature(
        "DEPARE",
        Geometry::Area(vec![square(at, 0.01)]),
        &[("DRVAL1", "20"), ("DRVAL2", "30")],
    );
    let rock = feature(
        "OBSTRN",
        Geometry::Point(at),
        &[("VALSOU", "15"), ("WATLEV", "3")],
    );
    let buoy = feature(
        "BOYLAT",
        Geometry::Point(ll(40.07001, -73.95)),
        &[("CATLAM", "1"), ("COLOUR", "3")],
    );
    let buoy_symbol = match &dhruva_s52::portray(
        &buoy,
        lib(),
        &S52Settings::default(),
        &dhruva_s52::CellContext::empty(),
    )[..]
    {
        [(dhruva_s52::Instruction::Symbol { name, .. }, _)] => symbol_id(name),
        other => panic!("{other:?}"),
    };
    let cell = hand_cell(10_000, square(at, 0.05), vec![deep, rock, buoy]);
    let list = build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: other(),
            ..request(t)
        },
        lib(),
    );
    let ids: Vec<u16> = symbols(&list).iter().map(|s| s.0).collect();
    assert!(!ids.contains(&symbol_id("ISODGR01")), "{ids:?}");
    assert!(ids.contains(&buoy_symbol), "{ids:?}");
}

#[test]
fn isolated_danger_is_never_dropped() {
    let z = 15;
    let at = ll(40.07, -73.95);
    let t = tile_at(at, z);
    let deep = feature(
        "DEPARE",
        Geometry::Area(vec![square(at, 0.01)]),
        &[("DRVAL1", "20"), ("DRVAL2", "30")],
    );
    let rock = feature(
        "OBSTRN",
        Geometry::Point(at),
        &[("VALSOU", "1"), ("WATLEV", "3")],
    );
    let buoy = feature(
        "BOYLAT",
        Geometry::Point(ll(40.07001, -73.95)),
        &[("CATLAM", "1"), ("COLOUR", "3")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![deep, buoy, rock]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let ids: Vec<u16> = symbols(&list).iter().map(|s| s.0).collect();
    assert!(ids.contains(&symbol_id("ISODGR01")), "{ids:?}");
}

/// The depth numbers switch: soundings below the detail All, and nothing
/// else of that category.
#[test]
fn depth_numbers_can_be_drawn_at_every_detail() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let count = |category, show_soundings, scamin: Option<u32>| {
        let mut soundg = feature("SOUNDG", Geometry::Soundings(vec![(at, 4.2)]), &[]);
        soundg.scamin = scamin;
        // A seabed point is in the Other category too.
        let seabed = feature(
            "SBDARE",
            Geometry::Point(ll(40.0705, -73.95)),
            &[("NATSUR", "4")],
        );
        let cell = hand_cell(10_000, square(at, 0.05), vec![soundg, seabed]);
        let settings = S52Settings {
            category,
            show_soundings,
            ..S52Settings::default()
        };
        let list = build_draw_list(
            &[&cell],
            &VectorRequest {
                settings,
                ..request(t)
            },
            lib(),
        );
        let ids: Vec<u16> = symbols(&list).iter().map(|s| s.0).collect();
        let soundings = [symbol_id("SOUNDG14"), symbol_id("SOUNDG52")];
        let drawn = ids.iter().filter(|i| soundings.contains(i)).count();
        if category != DisplayCategory::Other {
            assert_eq!(ids.len(), drawn, "only depth numbers: {ids:?}");
        }
        drawn
    };
    for category in [DisplayCategory::Base, DisplayCategory::Standard] {
        assert_eq!(count(category, false, None), 0, "{category:?}");
        assert_eq!(count(category, true, None), 2, "{category:?}");
        // SCAMIN still thins them.
        assert_eq!(count(category, true, Some(1_000)), 0, "{category:?}");
    }
    assert_eq!(count(DisplayCategory::Other, false, None), 2);
    assert_eq!(count(DisplayCategory::Other, true, None), 2);
}

#[test]
fn scamin_hides_feature_when_zoomed_out() {
    // The writer's buoy has SCAMIN 22 000.
    let w = written(CellSpec::default());
    let buoy = ll(BUOY.0, BUOY.1);
    let far = tile_at(buoy, 13);
    let close = tile_at(buoy, 17);
    assert!(view_scale(far, LOGICAL_PX_PER_MM) > 22_000.0);
    assert!(view_scale(close, LOGICAL_PX_PER_MM) < 22_000.0);
    let has_buoy = |t: TileId| {
        let list = build_draw_list(&[&w.cell], &request(t), lib());
        symbols(&list)
            .iter()
            .any(|(_, at)| near(*at, units(buoy, t), 1.0))
    };
    assert!(!has_buoy(far));
    assert!(has_buoy(close));
}

#[test]
fn view_scale_follows_zoom_latitude_and_density() {
    let t = tile_at(ll(0.0, 0.0), 10);
    let s = view_scale(t, 1.0);
    // 156 543 m per pixel at zoom 0 on the equator.
    let want = 156_543.034 / 1024.0 * 1000.0;
    assert!((s - want).abs() / want < 0.01, "{s} vs {want}");
    assert!((view_scale(t, 2.0) - 2.0 * s).abs() < 1.0);
    let north = tile_at(ll(60.0, 0.0), 10);
    assert!(view_scale(north, 1.0) < 0.6 * s);
}

#[test]
fn scamin_never_hides_the_safety_contour() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 12);
    assert!(view_scale(t, LOGICAL_PX_PER_MM) > 10_000.0);
    let line = |lat: f64| Geometry::Line(vec![vec![ll(lat, -73.96), ll(lat, -73.94)]]);
    let mut safety = feature("DEPCNT", line(40.07), &[("VALDCO", "5")]);
    let mut other_contour = feature("DEPCNT", line(40.072), &[("VALDCO", "10")]);
    safety.scamin = Some(10_000);
    other_contour.scamin = Some(10_000);
    let cell = hand_cell(10_000, square(at, 0.05), vec![safety, other_contour]);
    let s = other();
    let list = build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: s,
            ..request(t)
        },
        lib(),
    );
    let lines: Vec<u16> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Line { colour, .. } => Some(*colour),
            _ => None,
        })
        .collect();
    // The 5 m contour is the safety contour (next deeper than 3 m).
    assert_eq!(lines, [colour("DEPSC")]);
}

#[test]
fn scamin_never_hides_isolated_dangers() {
    // A CSP moves an isolated danger to Display Base (ruling R6), so
    // SCAMIN must not hide it.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 12);
    assert!(view_scale(t, LOGICAL_PX_PER_MM) > 10_000.0);
    let deep = feature(
        "DEPARE",
        Geometry::Area(vec![square(at, 0.01)]),
        &[("DRVAL1", "20"), ("DRVAL2", "30")],
    );
    let mut rock = feature(
        "OBSTRN",
        Geometry::Point(at),
        &[("VALSOU", "1"), ("WATLEV", "3")],
    );
    rock.scamin = Some(10_000);
    let cell = hand_cell(10_000, square(at, 0.05), vec![deep, rock]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let ids: Vec<u16> = symbols(&list).iter().map(|s| s.0).collect();
    assert!(ids.contains(&symbol_id("ISODGR01")), "{ids:?}");
}

fn line_colours(list: &DrawList) -> Vec<u16> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Line { colour, .. } => Some(*colour),
            _ => None,
        })
        .collect()
}

#[test]
fn scamin_never_hides_display_base_objects() {
    // S-52 (and OpenCPN, s52plib.cpp): SCAMIN does not apply to Display
    // Base. An overhead cable and a bridge carry a tiny SCAMIN; zoomed
    // out, both still draw.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 12);
    assert!(view_scale(t, LOGICAL_PX_PER_MM) > 10_000.0);
    let line = |lat: f64| Geometry::Line(vec![vec![ll(lat, -73.96), ll(lat, -73.94)]]);
    let mut cable = feature("CBLOHD", line(40.068), &[]);
    let mut bridge = feature("BRIDGE", line(40.072), &[]);
    for f in [&cable, &bridge] {
        let l = dhruva_s52::select_lookup(f, lib()).unwrap();
        assert_eq!(l.category, DisplayCategory::Base, "{}", f.class);
    }
    cable.scamin = Some(10_000);
    bridge.scamin = Some(10_000);
    let cell = hand_cell(10_000, square(at, 0.05), vec![cable, bridge]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let lines = line_colours(&list);
    // The cable's dashed line and the bridge's solid one, both CHGRD.
    assert_eq!(lines, [colour("CHGRD"), colour("CHGRD")], "{lines:?}");
}

#[test]
fn scamin_never_hides_group_1_areas() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 12);
    let mut land = feature("LNDARE", Geometry::Area(vec![square(at, 0.01)]), &[]);
    let mut shoal = feature(
        "DEPARE",
        Geometry::Area(vec![square(ll(40.09, -73.95), 0.01)]),
        &[("DRVAL1", "0"), ("DRVAL2", "2")],
    );
    let mut pontoon = feature(
        "PONTON",
        Geometry::Area(vec![square(ll(40.05, -73.95), 0.005)]),
        &[],
    );
    land.scamin = Some(10_000);
    shoal.scamin = Some(10_000);
    pontoon.scamin = Some(10_000);
    let cell = hand_cell(10_000, square(at, 0.05), vec![land, shoal, pontoon]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    assert!(triangle_area(&list, colour("LANDA")) > 0.0);
    assert!(triangle_area(&list, colour("DEPVS")) > 0.0);
    assert!(triangle_area(&list, colour("CHBRN")) > 0.0);
}

#[test]
fn scamin_still_hides_standard_objects() {
    // The control: a Standard buoy with the same SCAMIN is hidden.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 12);
    let mut buoy = feature(
        "BOYLAT",
        Geometry::Point(at),
        &[("CATLAM", "1"), ("COLOUR", "3")],
    );
    let l = dhruva_s52::select_lookup(&buoy, lib()).unwrap();
    assert_eq!(l.category, DisplayCategory::Standard);
    let shown = |b: &Feature| {
        let cell = hand_cell(10_000, square(at, 0.05), vec![b.clone()]);
        !symbols(&build_draw_list(&[&cell], &request(t), lib())).is_empty()
    };
    assert!(shown(&buoy));
    buoy.scamin = Some(10_000);
    assert!(!shown(&buoy));
}

#[test]
fn scamin_exempts_meta_objects() {
    let at = ll(40.07, -73.95);
    let meta = feature("M_QUAL", Geometry::Area(vec![square(at, 0.01)]), &[]);
    let plain = feature("RESARE", Geometry::Area(vec![square(at, 0.01)]), &[]);
    let l = dhruva_s52::Lookup {
        class: "M_QUAL".into(),
        prim: Prim::Area,
        table: dhruva_s52::LookupTable::PlainBoundaries,
        attr_match: Vec::new(),
        instruction: "LS(SOLD,1,CHGRD)".into(),
        priority: 5,
        radar: false,
        category: DisplayCategory::Other,
        group: 0,
    };
    let s = S52Settings::default();
    let ctx = CellContext::empty();
    assert!(dhruva_s52::scamin_exempt(&meta, &l, &s, &ctx));
    assert!(!dhruva_s52::scamin_exempt(&plain, &l, &s, &ctx));
}

#[test]
fn finer_cell_clips_coarser() {
    let coarse = written(CellSpec {
        name: "DH3COARS".into(),
        compilation_scale: 50_000,
        ..CellSpec::default()
    });
    let fine = written(CellSpec {
        name: "DH5FINE1".into(),
        compilation_scale: 10_000,
        shift_deg: (0.05, 0.05),
        ..CellSpec::default()
    });
    let t = tile_at(ll(40.07, -73.93), 10);
    let tb = tile_bounds(t);
    assert!(tb.west < -74.0 && tb.east > -73.85 && tb.south < 40.0 && tb.north > 40.15);
    let list = build_draw_list(&[&coarse.cell, &fine.cell], &request(t), lib());
    let depvs = colour("DEPVS");
    let shown = |p: LatLon| -> Vec<usize> {
        visible_triangles_at(&list, units(p, t))
            .into_iter()
            .filter(|(_, c)| *c == depvs)
            .map(|(n, _)| n)
            .collect()
    };
    // In the overlap: one depth area, the fine cell's.
    let overlap = shown(ll(40.08, -73.92));
    assert_eq!(overlap.len(), 1, "{overlap:?}");
    let fine_only = shown(ll(40.13, -73.87));
    assert_eq!(fine_only.len(), 1);
    // Coarse only: still drawn.
    let coarse_only = shown(ll(40.02, -73.98));
    assert_eq!(coarse_only.len(), 1);
    // The fine cell's items come first, before the ClipOut of its
    // coverage; the overlap shows a fine-cell item.
    let first_clip = list
        .items
        .iter()
        .position(|i| matches!(i, DrawItem::ClipOut { .. }))
        .unwrap();
    assert!(overlap[0] < first_clip);
    assert!(fine_only[0] < first_clip);
    assert!(coarse_only[0] > first_clip);
}

#[test]
fn coarse_cell_draws_in_finer_cell_hole() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    // The fine cell's coverage covers the whole tile but for a hole in
    // its middle; the coarse cell has a depth area and a buoy there.
    let hole_at = at_units(t, 2048.0, 2048.0);
    let hole = square(hole_at, 0.0005);
    let coarse = hand_cell(
        50_000,
        square(at, 0.05),
        vec![
            feature(
                "DEPARE",
                Geometry::Area(vec![square(at, 0.05)]),
                &[("DRVAL1", "0"), ("DRVAL2", "5")],
            ),
            feature(
                "BOYLAT",
                Geometry::Point(hole_at),
                &[("CATLAM", "1"), ("COLOUR", "3")],
            ),
        ],
    );
    let fine = hand_cell_rings(
        10_000,
        vec![square(at, 0.05), hole.clone()],
        vec![feature(
            "DEPARE",
            Geometry::Area(vec![square(at, 0.05), hole]),
            &[("DRVAL1", "10"), ("DRVAL2", "20")],
        )],
    );
    let in_hole = units(hole_at, t);
    let outside = units(at_units(t, 400.0, 400.0), t);
    let colours_at = |list: &DrawList, p: [f64; 2]| -> Vec<u16> {
        visible_triangles_at(list, p)
            .into_iter()
            .map(|(_, c)| c)
            .collect()
    };
    let coarse_colour = colours_at(&build_draw_list(&[&coarse], &request(t), lib()), in_hole);
    let fine_colour = colours_at(&build_draw_list(&[&fine], &request(t), lib()), outside);
    assert_eq!(coarse_colour.len(), 1);
    assert_eq!(fine_colour.len(), 1);
    assert_ne!(coarse_colour, fine_colour);

    let both = build_draw_list(&[&coarse, &fine], &request(t), lib());
    // In the hole the coarse depth area shows; elsewhere only the fine one.
    assert_eq!(colours_at(&both, in_hole), coarse_colour);
    assert_eq!(colours_at(&both, outside), fine_colour);
    // The coarse buoy in the hole is not under the fine coverage.
    assert!(
        symbols(&both).iter().any(|(_, p)| near(*p, in_hole, 1.0)),
        "the coarse buoy in the hole is drawn"
    );
}

#[test]
fn overlapping_finer_cells_both_cover() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let p = at_units(t, 2048.0, 2048.0);
    let coarse = hand_cell(
        50_000,
        square(at, 0.05),
        vec![feature(
            "BOYLAT",
            Geometry::Point(p),
            &[("CATLAM", "1"), ("COLOUR", "3")],
        )],
    );
    // Two finer cells, each a small square holding `p`: they overlap there.
    let a = hand_cell(10_000, square(ll(p.lat, p.lon - 0.0005), 0.001), Vec::new());
    let b = hand_cell(12_000, square(ll(p.lat, p.lon + 0.0005), 0.001), Vec::new());
    let u = units(p, t);
    let has_buoy = |list: &DrawList| symbols(list).iter().any(|(_, q)| near(*q, u, 1.0));
    assert!(has_buoy(&build_draw_list(&[&coarse], &request(t), lib())));
    // Under both finer cells: the coarse buoy is left out.
    let list = build_draw_list(&[&coarse, &b, &a], &request(t), lib());
    assert!(!has_buoy(&list), "{:?}", symbols(&list));
}

#[test]
fn tile_inside_finer_cell_skips_coarser_cell() {
    let coarse = written(CellSpec {
        name: "DH3COARS".into(),
        compilation_scale: 50_000,
        ..CellSpec::default()
    });
    let fine = written(CellSpec {
        name: "DH5FINE1".into(),
        compilation_scale: 10_000,
        ..CellSpec::default()
    });
    // A z16 tile well inside both: only the fine cell is drawn.
    let t = tile_at(ll(40.08, -73.92), 16);
    let both = build_draw_list(&[&coarse.cell, &fine.cell], &request(t), lib());
    let alone = build_draw_list(&[&fine.cell], &request(t), lib());
    assert_eq!(both, alone);
}

#[test]
fn scale_zero_cell_is_cut_by_finer_raster() {
    // A cell without a compilation scale counts as 1:100 000 000 (ruling
    // R23), as in the quilt: any raster is more detailed and cuts it.
    let w = written(CellSpec {
        compilation_scale: 0,
        ..CellSpec::default()
    });
    assert_eq!(w.cell.cell.compilation_scale, 0);
    let t = tile_at(ll(40.05, -73.95), 10);
    let ring = square(ll(40.02, -73.98), 0.01);
    let list = build_draw_list(
        &[&w.cell],
        &VectorRequest {
            clip_out: vec![RasterClip {
                rank: 0,
                scale: 5_000_000,
                chart_scale: 5_000_000,
                rough: false,
                rings: vec![ring],
            }],
            ..request(t)
        },
        lib(),
    );
    assert!(
        matches!(list.items[0], DrawItem::ClipOut { .. }),
        "first item is {:?}",
        list.items[0]
    );
    assert!(visible_triangles_at(&list, units(ll(40.02, -73.98), t)).is_empty());
    assert!(!visible_triangles_at(&list, units(ll(40.08, -73.92), t)).is_empty());
}

#[test]
fn raster_clip_out_cuts_only_coarser_cells() {
    let w = written(CellSpec::default()); // 1:22 000
    // z16 over the buoy, so its SCAMIN (22 000) lets it show.
    let t = tile_at(ll(BUOY.0, BUOY.1), 16);
    let ring = square(ll(BUOY.0, BUOY.1), 0.0005);
    let with_raster = |scale: u32| {
        build_draw_list(
            &[&w.cell],
            &VectorRequest {
                clip_out: vec![RasterClip {
                    rank: 0,
                    scale,
                    chart_scale: scale,
                    rough: false,
                    rings: vec![ring.clone()],
                }],
                ..request(t)
            },
            lib(),
        )
    };
    let buoy = units(ll(BUOY.0, BUOY.1), t);
    let has_buoy = |list: &DrawList| symbols(list).iter().any(|(_, at)| near(*at, buoy, 1.0));

    // A finer raster: its ClipOut comes before the (coarser) cell.
    let list = with_raster(10_000);
    let DrawItem::ClipOut { rings } = &list.items[0] else {
        panic!("first item is {:?}", list.items[0]);
    };
    assert_eq!(rings.len(), 1);
    let r = &rings[0];
    assert_eq!(r.first(), r.last(), "ring closed");
    for p in &ring {
        let u = units(*p, t);
        assert!(r.iter().any(|q| near(*q, u, 0.01)), "{u:?} not in {r:?}");
    }
    assert!(visible_triangles_at(&list, buoy).is_empty());
    // Labels follow a ClipReset and no raster ClipOut comes again: a label
    // under the finer raster is left out instead.
    let reset = list
        .items
        .iter()
        .position(|i| matches!(i, DrawItem::ClipReset))
        .expect("a ClipReset");
    assert!(
        list.items[reset + 1..]
            .iter()
            .all(|i| matches!(i, DrawItem::Symbol { .. } | DrawItem::Text { .. }))
    );
    assert!(!has_buoy(&list));

    // An equal-scale raster loses to the cell: no ClipOut, buoy drawn.
    let list = with_raster(22_000);
    assert!(
        list.items
            .iter()
            .all(|i| !matches!(i, DrawItem::ClipOut { .. } | DrawItem::ClipReset))
    );
    assert!(!visible_triangles_at(&list, buoy).is_empty());
    assert!(has_buoy(&list));
    // No raster at all: the same.
    assert_eq!(build_draw_list(&[&w.cell], &request(t), lib()), list);
}

#[test]
fn ranked_clip_cuts_only_cells_of_its_rank_or_lower() {
    let w = written(CellSpec::default()); // 1:22 000
    let t = tile_at(ll(BUOY.0, BUOY.1), 16);
    let buoy = units(ll(BUOY.0, BUOY.1), t);
    let build = |clip_rank: u32, cell_rank: u32| {
        build_draw_list_ranked(
            &[&w.cell],
            &[cell_rank],
            &VectorRequest {
                clip_out: vec![RasterClip {
                    rank: clip_rank,
                    scale: 10_000, // finer than the cell
                    chart_scale: 10_000,
                    rough: false,
                    rings: vec![square(ll(BUOY.0, BUOY.1), 0.0005)],
                }],
                ..request(t)
            },
            lib(),
        )
    };
    // The clip's folder is below the cell's (rank 5 under rank 3): no cut.
    let below = build(5, 3);
    assert!(
        below
            .items
            .iter()
            .all(|i| !matches!(i, DrawItem::ClipOut { .. }))
    );
    assert!(!visible_triangles_at(&below, buoy).is_empty());
    // The same folder (same rank) and finer: it cuts the cell.
    let same = build(3, 3);
    assert!(matches!(same.items[0], DrawItem::ClipOut { .. }));
    assert!(visible_triangles_at(&same, buoy).is_empty());
    // A folder above the cell cuts it too.
    assert!(visible_triangles_at(&build(1, 3), buoy).is_empty());
}

#[test]
fn middle_kap_between_two_encs_leaves_no_hole() {
    let coarse = written(CellSpec {
        name: "DH3COARS".into(),
        compilation_scale: 80_000,
        ..CellSpec::default()
    });
    let fine = written(CellSpec {
        name: "DH5FINE1".into(),
        compilation_scale: 10_000,
        shift_deg: (0.05, 0.05),
        ..CellSpec::default()
    });
    let t = tile_at(ll(40.07, -73.93), 10);
    // The KAP (1:20 000) overlaps both cells.
    let kap = RasterClip {
        rank: 0,
        scale: 20_000,
        chart_scale: 20_000,
        rough: false,
        rings: vec![square(ll(40.05, -73.95), 0.02)],
    };
    let list = build_draw_list(
        &[&coarse.cell, &fine.cell],
        &VectorRequest {
            clip_out: vec![kap],
            ..request(t)
        },
        lib(),
    );
    let depvs = colour("DEPVS");
    let shown = |p: LatLon| -> Vec<usize> {
        visible_triangles_at(&list, units(p, t))
            .into_iter()
            .filter(|(_, c)| *c == depvs)
            .map(|(n, _)| n)
            .collect()
    };
    let first_clip = list
        .items
        .iter()
        .position(|i| matches!(i, DrawItem::ClipOut { .. }))
        .unwrap();
    // KAP and fine cell overlap: the fine cell's depth area survives.
    let fine_here = shown(ll(40.06, -73.935));
    assert!(!fine_here.is_empty(), "hole under the KAP");
    assert!(fine_here.iter().all(|&n| n < first_clip));
    // KAP over the coarse cell only: the coarse cell is cut.
    assert!(shown(ll(40.035, -73.965)).is_empty());
    // Away from the KAP and the fine cell: the coarse cell draws.
    let coarse_here = shown(ll(40.02, -73.98));
    assert_eq!(coarse_here.len(), 1);
    assert!(coarse_here[0] > first_clip);
}

#[test]
fn soundings_drawn_per_point() {
    let w = written(CellSpec::default());
    let z = 16;
    let q = lib().symbol("QUESMRK1").unwrap().id;
    for &(lat, lon, _) in &SOUNDINGS {
        let p = ll(lat, lon);
        let t = tile_at(p, z);
        let list = build_draw_list(
            &[&w.cell],
            &VectorRequest {
                settings: other(),
                ..request(t)
            },
            lib(),
        );
        let here: Vec<u16> = symbols(&list)
            .iter()
            .filter(|(_, at)| near(*at, units(p, t), 1.0))
            .map(|s| s.0)
            .collect();
        assert!(!here.is_empty(), "no sounding at {p:?}");
        assert!(!here.contains(&q), "question mark at {p:?}");
    }
    // 4.2 m is deeper than the 3 m safety depth: SOUNDG digits, a 4 and a
    // 2 after the point.
    let p = ll(SOUNDINGS[0].0, SOUNDINGS[0].1);
    let t = tile_at(p, z);
    let list = build_draw_list(
        &[&w.cell],
        &VectorRequest {
            settings: other(),
            ..request(t)
        },
        lib(),
    );
    let ids: Vec<u16> = symbols(&list)
        .iter()
        .filter(|(_, at)| near(*at, units(p, t), 1.0))
        .map(|s| s.0)
        .collect();
    assert_eq!(ids, [symbol_id("SOUNDG14"), symbol_id("SOUNDG52")]);
}

#[test]
fn light_sector_drawn_from_the_light() {
    let t = tile_at(ll(40.07, -73.95), 15);
    // Near the tile's top right corner, so the arc and the 25 mm legs (down
    // and left) stay inside the tile.
    let at = world_px_to_lonlat(
        f64::from(t.x) * 256.0 + 3000.0 / 16.0,
        f64::from(t.y) * 256.0 + 1000.0 / 16.0,
        t.z,
    );
    // A red sector from 0 to 90 degrees, as seen from seaward: from the
    // light it covers bearings 180 to 270 (south-west).
    let light = feature(
        "LIGHTS",
        Geometry::Point(at),
        &[("SECTR1", "0"), ("SECTR2", "90"), ("COLOUR", "3")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![light]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let c = units(at, t);
    let lines: Vec<(u16, dhruva_s52::drawlist::LineKind, &Vec<[f32; 2]>)> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Line {
                colour,
                dash,
                points,
                ..
            } => Some((*colour, *dash, points)),
            _ => None,
        })
        .collect();
    let red: Vec<_> = lines.iter().filter(|l| l.0 == colour("LITRD")).collect();
    assert_eq!(red.len(), 1);
    // VALNMR absent (9): radius 10 mm.
    let r = 10.0 * f64::from(LOGICAL_PX_PER_MM) * 16.0;
    for p in red[0].2 {
        let (dx, dy) = (f64::from(p[0]) - c[0], f64::from(p[1]) - c[1]);
        assert!(((dx * dx + dy * dy).sqrt() - r).abs() < 1.0);
        // South-west quadrant (y down): left of and below the light.
        assert!(dx <= 0.5 && dy >= -0.5, "({dx}, {dy})");
    }
    // Ends at bearings 180 (straight down) and 270 (straight left).
    let (first, last) = (red[0].2[0], *red[0].2.last().unwrap());
    assert!(near(first, [c[0], c[1] + r], 1.0), "{first:?}");
    assert!(near(last, [c[0] - r, c[1]], 1.0), "{last:?}");
    // Two dashed black legs of 25 mm, drawn once, along the same bearings.
    let legs: Vec<_> = lines.iter().filter(|l| l.0 == colour("CHBLK")).collect();
    assert_eq!(legs.len(), 2, "{legs:?}");
    let leg = 25.0 * f64::from(LOGICAL_PX_PER_MM) * 16.0;
    for l in &legs {
        assert_eq!(l.1, dhruva_s52::drawlist::LineKind::Dash);
        assert!(near(l.2[0], c, 0.5));
    }
    let ends: Vec<[f32; 2]> = legs.iter().map(|l| *l.2.last().unwrap()).collect();
    assert!(
        ends.iter().any(|e| near(*e, [c[0], c[1] + leg], 1.0)),
        "{ends:?}"
    );
    assert!(
        ends.iter().any(|e| near(*e, [c[0] - leg, c[1]], 1.0)),
        "{ends:?}"
    );
}

#[test]
fn light_arc_reaches_into_the_next_tile() {
    // The light sits in the left tile, close to its edge; its all-round
    // circle (20 mm) also shows in the right tile.
    let z = 17;
    let left = tile_at(ll(40.07, -73.95), z);
    let right = TileId {
        x: left.x + 1,
        ..left
    };
    let edge = tile_bounds(right).west;
    let lon_per_unit = (tile_bounds(right).east - edge) / TILE_UNITS;
    let at = ll(40.07, edge - 300.0 * lon_per_unit);
    let light = feature(
        "LIGHTS",
        Geometry::Point(at),
        &[("COLOUR", "3"), ("VALNMR", "20")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![light]);
    let b = build_draw_list(&[&cell], &request(right), lib());
    assert!(
        b.items
            .iter()
            .any(|i| matches!(i, DrawItem::Line { colour, .. } if *colour == colour_of("LITRD"))),
        "{:?}",
        b.items
    );
}

fn colour_of(t: &str) -> u16 {
    colour(t)
}

#[test]
fn unknown_names_draw_a_question_mark() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 15);
    let q = symbol_id("QUESMRK1");
    // QUAPOS 2 on an obstruction asks for SY(LOWACC03), which the library
    // lacks.
    assert!(lib().symbol("LOWACC03").is_none());
    let rock = feature(
        "OBSTRN",
        Geometry::Point(at),
        &[("VALSOU", "1"), ("QUAPOS", "2")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![rock]);
    let list = build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: other(),
            ..request(t)
        },
        lib(),
    );
    assert!(symbols(&list).iter().any(|s| s.0 == q), "{:?}", list.items);
    // LC(ARCSLN01) (an area's edge) names a line style the library lacks:
    // one question mark inside the area.
    assert!(lib().line_style("ARCSLN01").is_none());
    let arc = feature("ARCSLN", Geometry::Area(vec![square(at, 0.001)]), &[]);
    let cell = hand_cell(10_000, square(at, 0.05), vec![arc]);
    let list = build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: other(),
            ..request(t)
        },
        lib(),
    );
    let ids: Vec<u16> = symbols(&list).iter().map(|s| s.0).collect();
    assert_eq!(ids, [q]);
}

#[test]
fn area_fill_transparency_is_opacity() {
    // AC(colour,code): the code is 25 % steps of transparency.
    assert_eq!(dhruva_s52::fill_alpha(0), 255);
    assert_eq!(dhruva_s52::fill_alpha(25), 191);
    assert_eq!(dhruva_s52::fill_alpha(50), 128);
    assert_eq!(dhruva_s52::fill_alpha(75), 64);
    assert_eq!(dhruva_s52::fill_alpha(100), 0);
    assert_eq!(dhruva_s52::fill_alpha(200), 0);
}

#[test]
fn symbol_on_area_inside_the_area() {
    let z = 15;
    let at = ll(40.07, -73.95);
    let t = tile_at(at, z);
    // A U-shaped anchorage: its centroid falls in the notch, outside.
    let d = 0.002;
    let u = vec![
        ll(at.lat - d, at.lon - d),
        ll(at.lat + d, at.lon - d),
        ll(at.lat + d, at.lon - d / 3.0),
        ll(at.lat - d / 2.0, at.lon - d / 3.0),
        ll(at.lat - d / 2.0, at.lon + d / 3.0),
        ll(at.lat + d, at.lon + d / 3.0),
        ll(at.lat + d, at.lon + d),
        ll(at.lat - d, at.lon + d),
        ll(at.lat - d, at.lon - d),
    ];
    let ach = feature("ACHARE", Geometry::Area(vec![u.clone()]), &[]);
    let cell = hand_cell(10_000, square(at, 0.05), vec![ach]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let ring: Vec<[f32; 2]> = u.iter().map(|p| units(*p, t).map(|v| v as f32)).collect();
    let syms: Vec<_> = symbols(&list)
        .into_iter()
        .filter(|s| s.0 == symbol_id("ACHARE51"))
        .collect();
    assert_eq!(syms.len(), 1, "{:?}", list.items);
    let p = syms[0].1;
    assert!(
        inside(&ring, [f64::from(p[0]), f64::from(p[1])]),
        "{p:?} outside"
    );
}

#[test]
fn text_off_drops_text() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 15);
    let buoy = feature(
        "BOYLAT",
        Geometry::Point(at),
        &[("CATLAM", "1"), ("COLOUR", "3"), ("OBJNAM", "Nine")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![buoy]);
    let on = build_draw_list(&[&cell], &named(t), lib());
    let text: Vec<_> = on
        .items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Text {
                text,
                offset_px,
                size_px,
                hjust,
                vjust,
                ..
            } => Some((text.clone(), *offset_px, *size_px, *hjust, *vjust)),
            _ => None,
        })
        .collect();
    // TE('%s','OBJNAM',2,1,2,'15110',-1,-1,CHBLK,21): body 10 is drawn,
    // as OpenCPN does, at 10 + 10/20*4 = 12 pt (ruling R31), so 16 logical
    // px; offset (-1, -1) text sizes.
    assert_eq!(text.len(), 1, "{:?}", on.items);
    let (s, off, size, hj, vj) = &text[0];
    assert_eq!(s, "Nine");
    let size_want = 12.0 * 25.4 / 72.0 * LOGICAL_PX_PER_MM;
    assert!((size_want - 16.0).abs() < 1e-3);
    assert!((size - size_want).abs() < 0.01);
    assert!((off[0] + size_want).abs() < 0.01 && (off[1] + size_want).abs() < 0.01);
    assert_eq!((*hj, *vj), (2, 1));
    let off = build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: S52Settings {
                text: false,
                ..S52Settings::default()
            },
            ..request(t)
        },
        lib(),
    );
    assert!(!off.items.iter().any(|i| matches!(i, DrawItem::Text { .. })));
    assert!(!symbols(&off).is_empty());
}

#[test]
fn complex_line_draws_hpgl_repeats_not_a_symbol() {
    // LC(FSHFAC02): the style's own HPGL drawing, repeated along the line
    // (it used to be a solid line plus the same-named symbol).
    let z = 16;
    let at = ll(40.07, -73.95);
    let t = tile_at(at, z);
    let style = lib().line_style("FSHFAC02").unwrap();
    let in_tile = |x: f64, y: f64| {
        world_px_to_lonlat(
            f64::from(t.x) * 256.0 + x / 16.0,
            f64::from(t.y) * 256.0 + y / 16.0,
            t.z,
        )
    };
    let (start, end) = (in_tile(300.0, 2000.0), in_tile(3800.0, 2000.0));
    let fence = feature(
        "FSHFAC",
        Geometry::Line(vec![vec![start, end]]),
        &[("CATFIF", "1")],
    );
    let lookup = dhruva_s52::select_lookup(&fence, lib()).unwrap();
    assert!(lookup.instruction.contains("LC(FSHFAC02)"), "{lookup:?}");
    let cell = hand_cell(10_000, square(at, 0.05), vec![fence]);
    let list = build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: other(),
            ..request(t)
        },
        lib(),
    );
    assert!(
        !symbols(&list).iter().any(|s| s.0 == symbol_id("FSHFAC02")),
        "{:?}",
        list.items
    );
    let token = style.colours[0].clone();
    assert!(line_colours(&list).iter().all(|c| *c == colour_of(&token)));
    // One drawing per repeat, then the plain tail.
    let repeat = f64::from(style.repeat_mm) * f64::from(LOGICAL_PX_PER_MM) * 16.0;
    let repeats = (3500.0 / repeat).ceil() as usize - 1;
    assert_eq!(
        all_lines(&list).len(),
        repeats * style.drawing.strokes.len() + 1,
        "{repeats} repeats"
    );
}

#[test]
fn complex_line_of_a_style_without_a_symbol_still_draws() {
    // CBLSUB06 has no symbol of its own: lines only, no symbol.
    assert!(lib().symbol("CBLSUB06").is_none());
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let cable = feature(
        "CBLSUB",
        Geometry::Line(vec![vec![ll(40.07, -73.953), ll(40.07, -73.947)]]),
        &[],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![cable]);
    let list = build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: other(),
            ..request(t)
        },
        lib(),
    );
    assert!(symbols(&list).is_empty(), "{:?}", list.items);
    assert!(
        list.items
            .iter()
            .any(|i| matches!(i, DrawItem::Line { .. }))
    );
}

#[test]
fn draw_list_cache_is_bounded() {
    let mut cache = DrawListCache::new(DRAW_LIST_CACHE_BYTES);
    assert_eq!(DRAW_LIST_CACHE_BYTES, 64 * 1024 * 1024);
    let mib = 1024 * 1024;
    for i in 0..200u32 {
        let key = CacheKey::new(
            TileId { z: 15, x: i, y: 0 },
            &S52Settings::default(),
            LOGICAL_PX_PER_MM,
            1,
        );
        cache.insert(key, Arc::from(vec![0u8; mib]));
        assert!(cache.held_bytes() <= DRAW_LIST_CACHE_BYTES);
    }
    assert!(cache.held_bytes() <= DRAW_LIST_CACHE_BYTES);
    assert!(cache.held_bytes() >= DRAW_LIST_CACHE_BYTES - mib);
    // The newest is kept, the oldest gone.
    let key = |x| {
        CacheKey::new(
            TileId { z: 15, x, y: 0 },
            &S52Settings::default(),
            LOGICAL_PX_PER_MM,
            1,
        )
    };
    assert!(cache.get(&key(199)).is_some());
    assert!(cache.get(&key(0)).is_none());
    // An entry larger than the bound is not held.
    cache.insert(key(500), Arc::from(vec![0u8; 65 * mib]));
    assert!(cache.get(&key(500)).is_none());
    assert!(cache.held_bytes() <= DRAW_LIST_CACHE_BYTES);
}

#[test]
fn cache_key_changes_with_settings_density_and_generation() {
    let t = TileId { z: 15, x: 1, y: 2 };
    let s = S52Settings::default();
    let base = CacheKey::new(t, &s, LOGICAL_PX_PER_MM, 1);
    assert_eq!(base, CacheKey::new(t, &s, LOGICAL_PX_PER_MM, 1));
    let deeper = S52Settings {
        safety_m: 5.0,
        ..s.clone()
    };
    assert_ne!(base, CacheKey::new(t, &deeper, LOGICAL_PX_PER_MM, 1));
    // Each text switch draws differently, so each is in the key.
    let names = S52Settings {
        show_names: true,
        ..s.clone()
    };
    let lights = S52Settings {
        show_light_descriptions: true,
        ..s.clone()
    };
    let names_key = CacheKey::new(t, &names, LOGICAL_PX_PER_MM, 1);
    let lights_key = CacheKey::new(t, &lights, LOGICAL_PX_PER_MM, 1);
    assert_ne!(base, names_key);
    assert_ne!(base, lights_key);
    assert_ne!(names_key, lights_key);
    let soundings = S52Settings {
        show_soundings: true,
        ..s.clone()
    };
    assert_ne!(base, CacheKey::new(t, &soundings, LOGICAL_PX_PER_MM, 1));
    assert_ne!(base, CacheKey::new(t, &s, 1.0, 1));
    assert_ne!(base, CacheKey::new(t, &s, LOGICAL_PX_PER_MM, 2));
}

#[test]
fn empty_tiles_do_not_grow_cache_without_bound() {
    // "No ENC here" is cached as an empty list: it must still count.
    let mut cache = DrawListCache::new(DRAW_LIST_CACHE_BYTES);
    let s = S52Settings::default();
    for i in 0..200_000u32 {
        let key = CacheKey::new(TileId { z: 18, x: i, y: 0 }, &s, LOGICAL_PX_PER_MM, 1);
        cache.insert(key, Arc::new(Vec::new()));
    }
    assert!(cache.len() <= DRAW_LIST_CACHE_ENTRIES, "{}", cache.len());
    assert!(cache.held_bytes() <= DRAW_LIST_CACHE_BYTES);
    assert!(cache.held_bytes() > 0, "empty entries are charged");
    // A small byte cap is reached by empty entries alone.
    let mut small = DrawListCache::new(64 * 1024);
    for i in 0..10_000u32 {
        let key = CacheKey::new(TileId { z: 18, x: i, y: 0 }, &s, LOGICAL_PX_PER_MM, 1);
        small.insert(key, Arc::new(Vec::new()));
    }
    assert!(small.len() < 10_000, "{}", small.len());
    assert!(small.held_bytes() <= 64 * 1024);
    // The newest is kept.
    let newest = CacheKey::new(
        TileId {
            z: 18,
            x: 9_999,
            y: 0,
        },
        &s,
        LOGICAL_PX_PER_MM,
        1,
    );
    assert!(small.get(&newest).is_some());
}

#[test]
fn cache_key_uses_the_density_the_builder_uses() {
    let t = TileId { z: 15, x: 1, y: 2 };
    let s = S52Settings::default();
    let app = CacheKey::new(t, &s, LOGICAL_PX_PER_MM, 1);
    // Bad values are drawn at the app's density: one entry, not several.
    for bad in [f32::NAN, 0.0, -3.0, f32::INFINITY] {
        assert_eq!(CacheKey::new(t, &s, bad, 1), app, "{bad}");
    }
    // Out-of-range values are clamped to 0.5..=50 by the builder.
    assert_eq!(
        CacheKey::new(t, &s, 1000.0, 1),
        CacheKey::new(t, &s, 50.0, 1)
    );
    assert_eq!(CacheKey::new(t, &s, 0.01, 1), CacheKey::new(t, &s, 0.5, 1));
}

#[test]
fn draw_list_encodes_and_is_finite() {
    // Everything the builder makes survives the format's own checks.
    let w = written(CellSpec::default());
    for z in [8, 10, 12, 14, 16] {
        let t = tile_at(ll(40.05, -73.95), z);
        let list = build_draw_list(
            &[&w.cell],
            &VectorRequest {
                settings: other(),
                ..request(t)
            },
            lib(),
        );
        assert_eq!(DrawList::decode(&list.encode()).unwrap(), list);
    }
}

#[test]
fn bad_geometry_never_panics() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 15);
    let nan = ll(f64::NAN, -73.95);
    let features = vec![
        feature("DEPARE", Geometry::Area(vec![vec![at, nan, at]]), &[]),
        feature("DEPARE", Geometry::Area(vec![vec![]]), &[]),
        feature("DEPARE", Geometry::Area(vec![vec![at, at, at, at]]), &[]),
        feature("DEPCNT", Geometry::Line(vec![vec![at]]), &[("VALDCO", "5")]),
        feature("DEPCNT", Geometry::Line(vec![vec![nan, at]]), &[]),
        feature("BOYLAT", Geometry::Point(nan), &[]),
        feature(
            "SOUNDG",
            Geometry::Soundings(vec![(nan, 3.0), (at, f64::NAN)]),
            &[],
        ),
        feature(
            "LIGHTS",
            Geometry::Point(at),
            &[("SECTR1", "1e39"), ("SECTR2", "-1e39")],
        ),
        feature(
            "ACHARE",
            Geometry::Area(vec![vec![at, ll(91.0, 400.0), at]]),
            &[],
        ),
    ];
    let cell = hand_cell(10_000, square(at, 0.05), features);
    for px_per_mm in [LOGICAL_PX_PER_MM, 0.0, -1.0, f32::NAN, 1e9] {
        let list = build_draw_list(
            &[&cell],
            &VectorRequest {
                settings: other(),
                px_per_mm,
                ..request(t)
            },
            lib(),
        );
        assert_eq!(DrawList::decode(&list.encode()).unwrap(), list);
    }
}

/// Real cells: `DHRUVA_TEST_ENC` holds `<CELL>/ENC_ROOT/<CELL>/<CELL>.000`.
/// Prints how long the densest tile of US5NY1DE takes at zooms 12 to 16
/// (run with `--release` for real numbers), and checks that no sounding
/// is drawn as a question mark.
#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn real_cell_densest_tiles() {
    let Ok(root) = std::env::var("DHRUVA_TEST_ENC") else {
        panic!("set DHRUVA_TEST_ENC to a folder of ENC cells");
    };
    let name = "US5NY1DE";
    let path = std::path::Path::new(&root)
        .join(name)
        .join("ENC_ROOT")
        .join(name)
        .join(format!("{name}.000"));
    let cache = tempfile::tempdir().unwrap();
    let cell = open_prepared(&path, cache.path()).unwrap();
    // The builder makes one context per cell per tile: time that alone.
    let runs = 1000;
    let start = std::time::Instant::now();
    for _ in 0..runs {
        std::hint::black_box(CellContext::new(std::hint::black_box(&cell)));
    }
    println!(
        "CellContext::new on {name} ({} features): {:.0} ns",
        cell.cell.features.len(),
        start.elapsed().as_secs_f64() * 1e9 / f64::from(runs)
    );
    let q = symbol_id("QUESMRK1");
    let settings = other();
    let mut all_soundings = 0;
    // The app's density, and 1 px/mm (headless images' default), which
    // lets SCAMIN show far more at each zoom.
    for (z, px_per_mm) in (12..=16u8)
        .map(|z| (z, LOGICAL_PX_PER_MM))
        .chain((12..=16u8).map(|z| (z, 1.0)))
    {
        // The densest tile: most feature anchors (each sounding counts).
        let mut counts: std::collections::HashMap<(u32, u32), usize> = Default::default();
        for f in &cell.cell.features {
            let points: Vec<LatLon> = match &f.geometry {
                Geometry::Soundings(v) => v.iter().map(|(p, _)| *p).collect(),
                _ => vec![ll(
                    (f.bounds.south + f.bounds.north) / 2.0,
                    (f.bounds.west + f.bounds.east) / 2.0,
                )],
            };
            for p in points {
                let t = tile_at(p, z);
                *counts.entry((t.x, t.y)).or_default() += 1;
            }
        }
        let (&(x, y), &n) = counts.iter().max_by_key(|(k, v)| (**v, **k)).unwrap();
        let t = TileId { z, x, y };
        let req = VectorRequest {
            settings: settings.clone(),
            px_per_mm,
            ..request(t)
        };
        let start = std::time::Instant::now();
        let list = build_draw_list(&[&cell], &req, lib());
        let took = start.elapsed();
        let bytes = list.encode().len();
        let count = |k: fn(&DrawItem) -> bool| list.items.iter().filter(|i| k(i)).count();
        println!(
            "z{z} {px_per_mm:.2} px/mm, tile {x}/{y}: {n} anchors, {:.1} ms, {} items ({} triangles, {} lines, \
             {} symbols, {} texts, {} clip-outs), {bytes} bytes",
            took.as_secs_f64() * 1000.0,
            list.items.len(),
            count(|i| matches!(i, DrawItem::Triangles { .. })),
            count(|i| matches!(i, DrawItem::Line { .. })),
            count(|i| matches!(i, DrawItem::Symbol { .. })),
            count(|i| matches!(i, DrawItem::Text { .. })),
            count(|i| matches!(i, DrawItem::ClipOut { .. })),
        );
        // Soundings in this tile: none a question mark, and some drawn
        // when SCAMIN lets any show.
        let scale = view_scale(t, px_per_mm);
        let (mut at_soundings, mut shown, mut inside_tile) = (0, 0, 0);
        let mut scamins = std::collections::BTreeSet::new();
        for f in &cell.cell.features {
            let Geometry::Soundings(v) = &f.geometry else {
                continue;
            };
            let visible = f.scamin.is_none_or(|m| scale <= f64::from(m));
            for (p, _) in v {
                let u = units(*p, t);
                if (0.0..TILE_UNITS).contains(&u[0]) && (0.0..TILE_UNITS).contains(&u[1]) {
                    inside_tile += 1;
                    scamins.insert(f.scamin);
                    if visible {
                        shown += 1;
                    }
                }
                for (id, at) in symbols(&list) {
                    if near(at, u, 0.5) {
                        assert_ne!(id, q, "question mark at sounding {p:?}");
                        at_soundings += 1;
                    }
                }
            }
        }
        println!(
            "z{z}: scale 1:{scale:.0}, {inside_tile} soundings (SCAMIN {scamins:?}), \
             {shown} within SCAMIN, {at_soundings} sounding symbols drawn"
        );
        all_soundings += at_soundings;
        assert!(shown == 0 || at_soundings > 0, "no soundings drawn at z{z}");
        assert_eq!(DrawList::decode(&list.encode()).unwrap(), list);
    }
    assert!(all_soundings > 0, "no soundings drawn at any zoom");
}

/// A point of tile `t` given in its tile units.
fn at_units(t: TileId, x: f64, y: f64) -> LatLon {
    world_px_to_lonlat(
        f64::from(t.x) * 256.0 + x / 16.0,
        f64::from(t.y) * 256.0 + y / 16.0,
        t.z,
    )
}

/// The width of every line in `t` built at `px_per_mm`.
fn line_widths(cell: &PreparedCell, t: TileId, px_per_mm: f32) -> Vec<f32> {
    let req = VectorRequest {
        settings: other(),
        px_per_mm,
        ..request(t)
    };
    build_draw_list(&[cell], &req, lib())
        .items
        .into_iter()
        .filter_map(|i| match i {
            DrawItem::Line { width_px, .. } => Some(width_px),
            _ => None,
        })
        .collect()
}

#[test]
fn line_width_is_logical_pixels_with_a_floor_of_one() {
    // Ruling R30: an S-52 width w draws w logical px, as in OpenCPN; at
    // another density it scales with px_per_mm, but never below 1 px.
    let t = tile_at(ll(40.07, -73.95), 16);
    let a = at_units(t, 500.0, 1000.0);
    let b = at_units(t, 3500.0, 3000.0);
    // The only contour, so the safety contour: DEPCNT02 draws it
    // LS(SOLD,2,DEPSC).
    let contour = feature(
        "DEPCNT",
        Geometry::Line(vec![vec![a, b]]),
        &[("VALDCO", "10")],
    );
    let cell = hand_cell(10_000, square(a, 0.05), vec![contour]);
    let at = |ppm: f32| line_widths(&cell, t, ppm);
    let check = |ppm: f32, want: f32| {
        let w = at(ppm);
        assert!(!w.is_empty());
        assert!(w.iter().all(|w| (w - want).abs() < 1e-4), "{ppm}: {w:?}");
    };
    check(LOGICAL_PX_PER_MM, 2.0);
    check(2.0 * LOGICAL_PX_PER_MM, 4.0);
    // A quarter of the density would be 0.5 px: never under 1 px.
    check(LOGICAL_PX_PER_MM / 4.0, 1.0);
}

#[test]
fn line_crossing_tile_edge_extends_into_buffer() {
    let z = 16;
    let left = tile_at(ll(40.07, -73.95), z);
    let right = TileId {
        x: left.x + 1,
        ..left
    };
    // A diagonal contour from the left tile into the right one.
    let a = at_units(left, 3500.0, 1000.0);
    let b = at_units(right, 600.0, 3000.0);
    let contour = feature(
        "DEPCNT",
        Geometry::Line(vec![vec![a, b]]),
        &[("VALDCO", "10")],
    );
    let cell = hand_cell(10_000, square(a, 0.05), vec![contour]);
    let lines = |t: TileId| -> Vec<(f32, Vec<[f32; 2]>)> {
        let req = VectorRequest {
            settings: other(),
            ..request(t)
        };
        build_draw_list(&[&cell], &req, lib())
            .items
            .into_iter()
            .filter_map(|i| match i {
                DrawItem::Line {
                    width_px, points, ..
                } => Some((width_px, points)),
                _ => None,
            })
            .collect()
    };
    let (l, r) = (lines(left), lines(right));
    assert!(!l.is_empty() && !r.is_empty());
    // Half the stroke width, in tile units, past the shared edge.
    let reach = |w: f32| f64::from(w) / 2.0 * 16.0;
    assert!(
        l.iter()
            .any(|(w, pts)| pts.iter().any(|p| f64::from(p[0]) >= 4096.0 + reach(*w))),
        "{l:?}"
    );
    assert!(
        r.iter()
            .any(|(w, pts)| pts.iter().any(|p| f64::from(p[0]) <= -reach(*w))),
        "{r:?}"
    );
}

/// A coarse cell with a depth area and land over `at`, and a fine cell
/// covering a small square that ends just east of `buoy_at`, holding a
/// buoy there.
fn coarse_and_fine(at: LatLon, buoy_at: LatLon, coarse_buoy: bool) -> (PreparedCell, PreparedCell) {
    let mut coarse_features = vec![feature(
        "DEPARE",
        Geometry::Area(vec![square(at, 0.05)]),
        &[("DRVAL1", "0"), ("DRVAL2", "5")],
    )];
    if coarse_buoy {
        coarse_features.push(feature(
            "BOYLAT",
            Geometry::Point(buoy_at),
            &[("CATLAM", "1"), ("COLOUR", "3")],
        ));
    }
    let coarse = hand_cell(50_000, square(at, 0.05), coarse_features);
    let fine_cover = vec![
        ll(buoy_at.lat - 0.002, buoy_at.lon - 0.004),
        ll(buoy_at.lat + 0.002, buoy_at.lon - 0.004),
        ll(buoy_at.lat + 0.002, buoy_at.lon + 0.00002),
        ll(buoy_at.lat - 0.002, buoy_at.lon + 0.00002),
        ll(buoy_at.lat - 0.002, buoy_at.lon - 0.004),
    ];
    let fine_features = vec![
        feature(
            "DEPARE",
            Geometry::Area(vec![fine_cover.clone()]),
            &[("DRVAL1", "10"), ("DRVAL2", "20")],
        ),
        feature(
            "BOYLAT",
            Geometry::Point(buoy_at),
            &[("CATLAM", "2"), ("COLOUR", "4")],
        ),
    ];
    let fine = hand_cell(10_000, fine_cover, fine_features);
    (coarse, fine)
}

#[test]
fn fine_label_at_coverage_edge_not_overdrawn() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let buoy_at = at_units(t, 2000.0, 2000.0);
    let (coarse, fine) = coarse_and_fine(at, buoy_at, false);
    let list = build_draw_list(&[&coarse, &fine], &request(t), lib());
    let resets: Vec<usize> = list
        .items
        .iter()
        .enumerate()
        .filter(|(_, i)| matches!(i, DrawItem::ClipReset))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(resets.len(), 1, "{:?}", list.items);
    let reset = resets[0];
    // A fine-cell ClipOut comes before the coarse cell's geometry.
    assert!(
        list.items[..reset]
            .iter()
            .any(|i| matches!(i, DrawItem::ClipOut { .. }))
    );
    for (n, item) in list.items.iter().enumerate() {
        match item {
            DrawItem::Triangles { .. } | DrawItem::Line { .. } => assert!(n < reset),
            DrawItem::Symbol { .. } | DrawItem::Text { .. } => assert!(n > reset),
            _ => {}
        }
    }
    let u = units(buoy_at, t);
    assert!(
        symbols(&list).iter().any(|(_, p)| near(*p, u, 1.0)),
        "the fine buoy is drawn"
    );
}

#[test]
fn coarse_label_inside_fine_coverage_dropped() {
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let buoy_at = at_units(t, 2000.0, 2000.0);
    let (coarse, fine) = coarse_and_fine(at, buoy_at, true);
    let fine_only = build_draw_list(&[&fine], &request(t), lib());
    let both = build_draw_list(&[&coarse, &fine], &request(t), lib());
    let syms = |l: &DrawList| symbols(l).into_iter().map(|s| s.0).collect::<Vec<u16>>();
    // Only the fine buoy: the coarse one at the same place is left out.
    assert_eq!(syms(&both), syms(&fine_only));
    assert_eq!(syms(&both).len(), 1);
}

/// The texts of every item in a list.
fn text_strings(list: &DrawList) -> Vec<String> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// Settings with the given name and light description switches.
fn with_text(show_names: bool, show_light_descriptions: bool) -> S52Settings {
    S52Settings {
        category: DisplayCategory::Other,
        show_names,
        show_light_descriptions,
        ..S52Settings::default()
    }
}

#[test]
fn aton_names_and_light_descriptions_are_off_by_default() {
    // Ruling R32, as OpenCPN's TextRenderCheck (s52plib.cpp 2375-2394):
    // LIGHTS text only with light descriptions on; other aids to
    // navigation (point BCN*, BOY*, LIT*; s57chart.cpp 4277-4284) only
    // with names on. Other text is not touched.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let buoy = feature(
        "BOYLAT",
        Geometry::Point(at),
        &[("CATLAM", "1"), ("COLOUR", "3"), ("OBJNAM", "Outer")],
    );
    let beacon_at = at_units(t, 600.0, 600.0);
    let beacon = feature(
        "BCNLAT",
        Geometry::Point(beacon_at),
        &[("CATLAM", "2"), ("COLOUR", "4"), ("OBJNAM", "Inner")],
    );
    let light_at = at_units(t, 3400.0, 3400.0);
    let light = feature(
        "LIGHTS",
        Geometry::Point(light_at),
        &[("LITCHR", "2"), ("SIGPER", "4"), ("COLOUR", "4")],
    );
    let region = feature(
        "LNDRGN",
        Geometry::Area(vec![square(at_units(t, 3400.0, 600.0), 0.0005)]),
        &[("OBJNAM", "Point Lookout")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![buoy, beacon, light, region]);
    let texts = |s: S52Settings| {
        let req = VectorRequest {
            settings: s,
            ..request(t)
        };
        text_strings(&build_draw_list(&[&cell], &req, lib()))
    };
    let has = |v: &[String], s: &str| v.iter().any(|t| t.contains(s));
    let is_light = |v: &[String]| v.iter().any(|t| t.contains("Fl"));

    // The defaults: names and light descriptions off; other text stays.
    let d = S52Settings::default();
    assert!(!d.show_names && !d.show_light_descriptions);
    let v = texts(with_text(false, false));
    assert!(!has(&v, "Outer") && !has(&v, "Inner"), "{v:?}");
    assert!(!is_light(&v), "{v:?}");
    assert!(has(&v, "Point Lookout"), "{v:?}");

    // Names on: buoy and beacon names, still no light description.
    let v = texts(with_text(true, false));
    assert!(has(&v, "Outer") && has(&v, "Inner"), "{v:?}");
    assert!(!is_light(&v), "{v:?}");
    assert!(has(&v, "Point Lookout"), "{v:?}");

    // Light descriptions on: the light's, no names.
    let v = texts(with_text(false, true));
    assert!(!has(&v, "Outer") && !has(&v, "Inner"), "{v:?}");
    assert!(is_light(&v), "{v:?}");

    // The master switch still turns all text off.
    let v = texts(S52Settings {
        text: false,
        ..with_text(true, true)
    });
    assert!(v.is_empty(), "{v:?}");
}

#[test]
fn only_the_first_light_at_a_position_gets_text() {
    // OpenCPN, s52plib.cpp 2386-2394: two lights on one structure have one
    // description between them.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let green = feature(
        "LIGHTS",
        Geometry::Point(at),
        &[("LITCHR", "2"), ("SIGPER", "4"), ("COLOUR", "4")],
    );
    let red = feature(
        "LIGHTS",
        Geometry::Point(at),
        &[("LITCHR", "2"), ("SIGPER", "6"), ("COLOUR", "3")],
    );
    let elsewhere = feature(
        "LIGHTS",
        Geometry::Point(at_units(t, 3400.0, 3400.0)),
        &[("LITCHR", "2"), ("SIGPER", "6"), ("COLOUR", "3")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![green, red, elsewhere]);
    let req = VectorRequest {
        settings: with_text(false, true),
        ..request(t)
    };
    let v = text_strings(&build_draw_list(&[&cell], &req, lib()));
    assert_eq!(v.len(), 2, "one text here, one there: {v:?}");
    assert!(v.iter().any(|t| t.contains("4s")), "the first: {v:?}");
}

/// Each text's string and important flag.
fn text_flags(list: &DrawList) -> Vec<(String, bool)> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Text {
                text, important, ..
            } => Some((text.clone(), *important)),
            _ => None,
        })
        .collect()
}

#[test]
fn text_group_under_20_is_important() {
    // Ruling R35: TE('clr %4.1lf','VERCLR',..,11) is important, the
    // bridge's TX(OBJNAM,..,21) is not.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 16);
    let bridge = feature(
        "BRIDGE",
        Geometry::Area(vec![square(at, 0.0003)]),
        &[("OBJNAM", "High Bridge"), ("VERCLR", "12")],
    );
    let cell = hand_cell(10_000, square(at, 0.05), vec![bridge]);
    let v = text_flags(&build_draw_list(&[&cell], &request(t), lib()));
    assert!(v.contains(&("clr 12.0".to_string(), true)), "{v:?}");
    assert!(v.contains(&("High Bridge".to_string(), false)), "{v:?}");
}

#[test]
fn important_text_wins_placement_over_a_name() {
    // Ruling R35: the engine places important text before other text of
    // any priority, so a buoy name drawn first in file order gives way to
    // a bridge clearance it overlaps.
    let b = ll(40.07, -73.95);
    let t = tile_at(b, 16);
    let buoy = feature(
        "BOYLAT",
        Geometry::Point(b),
        &[
            ("CATLAM", "1"),
            ("COLOUR", "3"),
            ("OBJNAM", "Outer Harbour Entrance"),
        ],
    );
    let req = VectorRequest {
        settings: with_text(true, false),
        ..request(t)
    };
    let alone = build_draw_list(
        &[&hand_cell(10_000, square(b, 0.05), vec![buoy.clone()])],
        &req,
        lib(),
    );
    let name = texts_at(&alone);
    let [(_, p)] = &name[..] else {
        panic!("{name:?}")
    };
    // The name box (right, bottom justified) ends at p. Put the clearance
    // text (left, bottom; offset one text size right and down) on the
    // same line, starting halfway along the name, well clear of the buoy.
    let size = 16.0 * 16.0;
    let name_w = 0.6 * size * 22.0;
    let anchor = [p[0] - name_w / 2.0 - size, p[1] - size];
    let a = world_px_to_lonlat(
        f64::from(t.x) * 256.0 + anchor[0] / 16.0,
        f64::from(t.y) * 256.0 + anchor[1] / 16.0,
        t.z,
    );
    let half = 30.0 / 16.0 / 256.0 / 2f64.powi(16) * 360.0;
    let bridge = feature(
        "BRIDGE",
        Geometry::Area(vec![square(a, half)]),
        &[("VERCLR", "12")],
    );
    let list = build_draw_list(
        &[&hand_cell(10_000, square(b, 0.05), vec![buoy, bridge])],
        &req,
        lib(),
    );
    let v = text_flags(&list);
    assert_eq!(v, vec![("clr 12.0".to_string(), true)], "{v:?}");
}

/// The `Line` items of `list` in `colour`: (dash, points).
fn lines_in(list: &DrawList, colour: u16) -> Vec<(dhruva_s52::drawlist::LineKind, Vec<[f32; 2]>)> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Line {
                colour: c,
                dash,
                points,
                ..
            } if *c == colour => Some((*dash, points.clone())),
            _ => None,
        })
        .collect()
}

/// Whether `p` lies on the segment `a`-`b`, within 1 tile unit.
fn on_segment(p: [f32; 2], a: [f64; 2], b: [f64; 2]) -> bool {
    let p = [f64::from(p[0]), f64::from(p[1])];
    let d = [b[0] - a[0], b[1] - a[1]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0);
    let q = [a[0] + t * d[0], a[1] + t * d[1]];
    (p[0] - q[0]).hypot(p[1] - q[1]) < 1.0
}

/// Whether some step of `points` runs along the segment `a`-`b`.
fn runs_along(points: &[[f32; 2]], a: [f64; 2], b: [f64; 2]) -> bool {
    points
        .windows(2)
        .any(|w| on_segment(w[0], a, b) && on_segment(w[1], a, b))
}

/// The tile that holds the whole writer square, and the square's corners
/// (SW, NW, NE, SE) in its units.
fn square_tile() -> (TileId, [[f64; 2]; 4]) {
    let t = tile_at(ll(40.05, -73.95), 10);
    let c = [0, 1, 2, 3].map(|i| units(ll(SQUARE[i].0, SQUARE[i].1), t));
    assert!(c.iter().flatten().all(|v| (0.0..TILE_UNITS).contains(v)));
    (t, c)
}

#[test]
fn cell_limit_edge_draws_no_line() {
    // A DEPARE without depths is outlined in CHGRD. Edge 1 is the
    // square's west side, SW to NW.
    let (t, c) = square_tile();
    let outline = |cell_limit_edge| {
        let w = written(CellSpec {
            depare_no_depths: true,
            cell_limit_edge,
            ..CellSpec::default()
        });
        lines_in(
            &build_draw_list(&[&w.cell], &request(t), lib()),
            colour("CHGRD"),
        )
    };
    let along = |lines: &[(_, Vec<[f32; 2]>)], a, b| lines.iter().any(|l| runs_along(&l.1, a, b));

    // Without USAG 3 every side is drawn.
    let plain = outline(None);
    for i in 0..4 {
        assert!(along(&plain, c[i], c[(i + 1) % 4]), "side {i}: {plain:?}");
    }
    // With it, the west side is not; the other three still are.
    let limited = outline(Some(1));
    assert!(!along(&limited, c[0], c[1]), "{limited:?}");
    for i in 1..4 {
        assert!(
            along(&limited, c[i], c[(i + 1) % 4]),
            "side {i}: {limited:?}"
        );
    }
}

/// The writer's COALNE along edges 2 (north side, NW to NE, QUAPOS 4) and
/// 3 (east side, NE to SE, no QUAPOS), read through the reader, made a
/// `class` with `attrs`.
fn two_edge_line(class: &str, attrs: &[(&str, &str)]) -> PreparedCell {
    let w = written(CellSpec {
        coastline: true,
        edge_quapos: vec![(2, 4)],
        ..CellSpec::default()
    });
    let mut cell = w.cell.cell.clone();
    let f = cell
        .features
        .iter_mut()
        .find(|f| f.class == "COALNE")
        .unwrap();
    assert!(f.strokes.is_some());
    f.class = class.into();
    for (k, v) in attrs {
        f.attrs.insert(k.to_string(), v.to_string());
    }
    PreparedCell::new(cell)
}

/// SLCONS03 draws a low-accuracy shoreline construction `LC(LOWACC01)`
/// (a thin DEPSC line with small boxes, LOWACC01's HPGL, along it) and a normal one
/// `LS(SOLD,2,CSTLN)`: each part by its own edge's QUAPOS.
#[test]
fn low_accuracy_shoreline_part_uses_lowacc_line() {
    let (t, c) = square_tile();
    let cell = two_edge_line("SLCONS", &[]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let (low, normal) = (
        lines_in(&list, colour("DEPSC")),
        lines_in(&list, colour("CSTLN")),
    );
    let along = |lines: &[(_, Vec<[f32; 2]>)], a, b| lines.iter().any(|l| runs_along(&l.1, a, b));
    assert!(along(&low, c[1], c[2]), "{low:?}");
    assert!(!along(&low, c[2], c[3]), "{low:?}");
    assert!(along(&normal, c[2], c[3]), "{normal:?}");
    assert!(!along(&normal, c[1], c[2]), "{normal:?}");
    // LOWACC01 is a line style now, not a symbol: its repeats are small
    // boxes (five-point lines in its colour), all on the low-accuracy edge.
    assert!(
        !symbols(&list).iter().any(|s| s.0 == symbol_id("LOWACC01")),
        "{:?}",
        list.items
    );
    let reach = 2.0 * f64::from(LOGICAL_PX_PER_MM) * 16.0;
    let boxes: Vec<_> = low.iter().filter(|l| l.1.len() == 5).collect();
    assert!(!boxes.is_empty(), "{low:?}");
    for (_, pts) in boxes {
        for p in pts {
            let p = [f64::from(p[0]), f64::from(p[1])];
            let (a, b) = (c[1], c[2]);
            let (e, f) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
            let t = ((e[0] * f[0] + e[1] * f[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
            let d = (a[0] + t * e[0] - p[0]).hypot(a[1] + t * e[1] - p[1]);
            assert!(d < reach, "{p:?} is {d} from the edge");
        }
    }
}

/// A depth contour along two edges, one with QUAPOS 4: DEPCNT02 dashes
/// the low-accuracy part only (ruling R10: QUAPOS is read from the edges).
///
/// The plan's test of this used the coastline, but QUALIN01's
/// `LC(LOWACC21)` draws exactly as the normal `LS(SOLD,1,CSTLN)` here (a
/// complex line is drawn solid in its style's colour, and LOWACC21 has
/// no symbol), so the coastline cannot show the difference.
#[test]
fn low_accuracy_contour_part_is_dashed() {
    use dhruva_s52::drawlist::LineKind;
    let (t, c) = square_tile();
    let cell = two_edge_line("DEPCNT", &[("VALDCO", "10")]);
    let req = VectorRequest {
        settings: other(),
        ..request(t)
    };
    let list = build_draw_list(&[&cell], &req, lib());
    let lines = lines_in(&list, colour("DEPCN"));
    let kinds = |a, b| -> Vec<LineKind> {
        lines
            .iter()
            .filter(|l| runs_along(&l.1, a, b))
            .map(|l| l.0)
            .collect()
    };
    assert_eq!(kinds(c[1], c[2]), [LineKind::Dash], "{lines:?}");
    assert_eq!(kinds(c[2], c[3]), [LineKind::Solid], "{lines:?}");
}

// ---- complex lines (LC) drawn from HPGL ----

fn cable_list(t: TileId, pts: Vec<LatLon>) -> DrawList {
    let cable = feature("CBLSUB", Geometry::Line(vec![pts]), &[]);
    let lookup = dhruva_s52::select_lookup(&cable, lib()).unwrap();
    assert!(lookup.instruction.contains("LC(CBLSUB06)"), "{lookup:?}");
    let cell = hand_cell(
        10_000,
        square(at_units(t, 2048.0, 2048.0), 0.05),
        vec![cable],
    );
    build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: other(),
            ..request(t)
        },
        lib(),
    )
}

fn all_lines(list: &DrawList) -> Vec<(f32, Vec<[f32; 2]>)> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Line {
                width_px, points, ..
            } => Some((*width_px, points.clone())),
            _ => None,
        })
        .collect()
}

/// CBLSUB06's repeat in tile units at the default density, and its
/// drawing's x extent about the pivot, in tile units.
fn cable_style() -> (f64, f64, f64) {
    let d = lib().line_style("CBLSUB06").unwrap();
    let s = f64::from(LOGICAL_PX_PER_MM) * 16.0;
    let bb = d.drawing.bbox_units().unwrap();
    let pivot = f64::from(d.pivot[0]);
    (
        f64::from(d.repeat_mm) * s,
        (f64::from(bb[0]) - pivot) * s / 100.0,
        (f64::from(bb[2]) - pivot) * s / 100.0,
    )
}

#[test]
fn lc_has_no_solid_underline() {
    // 100 mm of CBLSUB06 across a z16 tile: short strokes only, and some
    // leave the line by more than 0.5 mm (the wave).
    let t = tile_at(ll(40.07, -73.95), 16);
    let mm = f64::from(LOGICAL_PX_PER_MM) * 16.0;
    let (x0, x1, y) = (-1000.0, -1000.0 + 100.0 * mm, 2000.0);
    let list = cable_list(t, vec![at_units(t, x0, y), at_units(t, x1, y)]);
    let (repeat, _, _) = cable_style();
    let lines = all_lines(&list);
    assert!(lines.len() >= 10, "{} lines", lines.len());
    for (_, pts) in &lines {
        let xs = pts.iter().map(|p| f64::from(p[0]));
        let span = xs.clone().fold(f64::MIN, f64::max) - xs.fold(f64::MAX, f64::min);
        assert!(span < repeat, "a line {span} units long: {pts:?}");
    }
    let wave = lines
        .iter()
        .flat_map(|l| &l.1)
        .any(|p| (f64::from(p[1]) - y).abs() > 0.5 * mm);
    assert!(wave, "no point leaves the line");
}

#[test]
fn lc_line_just_outside_tile_still_drawn_by_neighbour() {
    // A cable 96 units inside the bottom tile: past the 64-unit margin of
    // the top tile, but its waves reach 100+ units up into it. The top
    // tile draws the strokes that fall in it, the same as the bottom one.
    let top = tile_at(ll(40.07, -73.95), 16);
    let bottom = TileId {
        y: top.y + 1,
        ..top
    };
    let build =
        |t: TileId, y: f64| cable_list(t, vec![at_units(t, -500.0, y), at_units(t, 4600.0, y)]);
    let up = all_lines(&build(top, TILE_UNITS + 96.0));
    let down = all_lines(&build(bottom, 96.0));
    // The bottom tile's items in the top tile's units that reach into it.
    let reaching: Vec<Vec<[f32; 2]>> = down
        .iter()
        .map(|l| {
            l.1.iter()
                .map(|p| [p[0], p[1] + TILE_UNITS as f32])
                .collect::<Vec<_>>()
        })
        .filter(|pts| pts.iter().any(|p| f64::from(p[1]) < TILE_UNITS))
        .collect();
    assert!(!reaching.is_empty(), "no wave reaches the top tile");
    for pts in &reaching {
        assert!(
            up.iter().any(|(_, u)| u.len() == pts.len()
                && u.iter()
                    .zip(pts)
                    .all(|(a, b)| (a[0] - b[0]).abs() < 0.5 && (a[1] - b[1]).abs() < 0.5)),
            "the top tile lacks {pts:?}"
        );
    }
}

#[test]
fn lc_colours_are_tokens() {
    let t = tile_at(ll(40.07, -73.95), 16);
    let list = cable_list(
        t,
        vec![at_units(t, 100.0, 2000.0), at_units(t, 3900.0, 2000.0)],
    );
    let token = &lib().line_style("CBLSUB06").unwrap().colours[0];
    let want = colour(token);
    let cols: Vec<u16> = line_colours(&list);
    assert!(
        cols.len() > 5 && cols.iter().all(|c| *c == want),
        "{cols:?}"
    );
}

#[test]
fn lc_densely_digitised_line_gets_repeats() {
    let t = tile_at(ll(40.07, -73.95), 16);
    let mm = f64::from(LOGICAL_PX_PER_MM) * 16.0;
    let (x0, x1, y) = (-1000.0, -1000.0 + 100.0 * mm, 2000.0);
    let two = cable_list(t, vec![at_units(t, x0, y), at_units(t, x1, y)]);
    let dense: Vec<LatLon> = (0..=200)
        .map(|i| at_units(t, x0 + (x1 - x0) * f64::from(i) / 200.0, y))
        .collect();
    let many = cable_list(t, dense);
    let (a, b) = (all_lines(&two), all_lines(&many));
    assert!(a.len() >= 10, "{} lines", a.len());
    assert_eq!(a.len(), b.len());
    for (p, q) in a.iter().zip(&b) {
        assert_eq!(p.1.len(), q.1.len());
        for (u, v) in p.1.iter().zip(&q.1) {
            assert!(
                (u[0] - v[0]).abs() < 0.5 && (u[1] - v[1]).abs() < 0.5,
                "{u:?} {v:?}"
            );
        }
    }
}

/// The segments of `lines` (in A units, shifted by `dx`) cut to the band
/// `lo..hi` in x, rounded, sorted.
fn band(lines: &[(f32, Vec<[f32; 2]>)], dx: f64, lo: f64, hi: f64) -> Vec<[i64; 4]> {
    let mut out = Vec::new();
    for (_, pts) in lines {
        for w in pts.windows(2) {
            let a = [f64::from(w[0][0]) + dx, f64::from(w[0][1])];
            let b = [f64::from(w[1][0]) + dx, f64::from(w[1][1])];
            let (mut t0, mut t1) = (0.0f64, 1.0f64);
            let d = b[0] - a[0];
            if d.abs() < 1e-9 {
                if a[0] < lo || a[0] > hi {
                    continue;
                }
            } else {
                let (u, v) = ((lo - a[0]) / d, (hi - a[0]) / d);
                t0 = t0.max(u.min(v));
                t1 = t1.min(u.max(v));
            }
            if t0 >= t1 && d.abs() >= 1e-9 {
                continue;
            }
            let at = |t: f64| [a[0] + t * d, a[1] + t * (b[1] - a[1])];
            let (p, q) = (at(t0), at(t1));
            let r = |v: f64| (v * 2.0).round() as i64;
            out.push([r(p[0]), r(p[1]), r(q[0]), r(q[1])]);
        }
    }
    out.sort();
    out
}

#[test]
fn lc_repeat_across_tile_edge_drawn_by_both() {
    // A repeat whose drawing straddles the edge between two tiles is
    // drawn by both, and the repeats before it keep their phase: the
    // line's start is in the left tile, far from the edge.
    let z = 16;
    let left = tile_at(ll(40.07, -73.95), z);
    let right = TileId {
        x: left.x + 1,
        ..left
    };
    let (repeat, lo, hi) = cable_style();
    // The repeat k = 3 is centred on the edge.
    let anchor = TILE_UNITS - (lo + hi) / 2.0;
    let y = 2000.0;
    let start = anchor - 3.0 * repeat;
    let end = TILE_UNITS + 3.0 * TILE_UNITS / 2.0;
    let pts = |t: TileId, dx: f64| vec![at_units(t, start - dx, y), at_units(t, end - dx, y)];
    let build = |t: TileId, dx: f64| {
        let cell = hand_cell(
            10_000,
            square(at_units(t, 2048.0, 2048.0), 0.2),
            vec![feature("CBLSUB", Geometry::Line(vec![pts(t, dx)]), &[])],
        );
        build_draw_list(
            &[&cell],
            &VectorRequest {
                settings: other(),
                ..request(t)
            },
            lib(),
        )
    };
    let a = all_lines(&build(left, 0.0));
    let b = all_lines(&build(right, TILE_UNITS));
    // Inside both tiles' stroke margin the two lists draw the same.
    let (lo_x, hi_x) = (TILE_UNITS - 60.0, TILE_UNITS + 60.0);
    let (ba, bb) = (band(&a, 0.0, lo_x, hi_x), band(&b, TILE_UNITS, lo_x, hi_x));
    assert!(ba.len() >= 2, "{ba:?}");
    assert_eq!(ba, bb);
    // The straddling repeat is in both: strokes on each side of the edge.
    let both = |lines: &[(f32, Vec<[f32; 2]>)], dx: f64| {
        let xs: Vec<f64> = lines
            .iter()
            .flat_map(|l| l.1.iter().map(|p| f64::from(p[0]) + dx))
            .collect();
        (
            xs.iter().any(|x| *x < TILE_UNITS),
            xs.iter().any(|x| *x >= TILE_UNITS),
        )
    };
    assert_eq!(both(&a, 0.0), (true, true));
    assert_eq!(both(&b, TILE_UNITS), (true, true));
}

/// RESARE with CATREA 27 is `LC(ESSARE01)`: a tick toward +y at each
/// repeat. Every point of a line that is not on the area's boundary must
/// be inside the area (even-odd over `rings`, in tile units).
fn assert_ticks_inside(list: &DrawList, rings: &[Vec<[f64; 2]>]) {
    let tok = colour(&lib().line_style("ESSARE01").unwrap().colours[0]);
    let on_ring = |p: [f64; 2]| {
        rings.iter().any(|r| {
            r.windows(2).any(|w| {
                let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
                let l2 = d[0] * d[0] + d[1] * d[1];
                if l2 == 0.0 {
                    return false;
                }
                let t = (((p[0] - w[0][0]) * d[0] + (p[1] - w[0][1]) * d[1]) / l2).clamp(0.0, 1.0);
                (w[0][0] + t * d[0] - p[0]).hypot(w[0][1] + t * d[1] - p[1]) < 1.0
            })
        })
    };
    let even_odd = |p: [f64; 2]| {
        let mut odd = false;
        for r in rings {
            for w in r.windows(2) {
                if (w[0][1] > p[1]) != (w[1][1] > p[1]) {
                    let x = w[0][0] + (p[1] - w[0][1]) / (w[1][1] - w[0][1]) * (w[1][0] - w[0][0]);
                    if p[0] < x {
                        odd = !odd;
                    }
                }
            }
        }
        odd
    };
    let (mut off, mut bad) = (0, Vec::new());
    for (_, pts) in lines_in(list, tok).iter().map(|l| (l.0, &l.1)) {
        for p in pts {
            let p = [f64::from(p[0]), f64::from(p[1])];
            if p[0] < -60.0 || p[0] > TILE_UNITS + 60.0 || p[1] < -60.0 || p[1] > TILE_UNITS + 60.0
            {
                continue;
            }
            if on_ring(p) {
                continue;
            }
            off += 1;
            if !even_odd(p) {
                bad.push(p);
            }
        }
    }
    assert!(off >= 6, "only {off} off-axis points");
    assert!(bad.is_empty(), "{} ticks outside: {bad:?}", bad.len());
}

fn resare() -> (&'static str, Vec<(&'static str, &'static str)>) {
    ("RESARE", vec![("CATREA", "27")])
}

#[test]
fn lc_ticks_point_into_area_through_the_builder() {
    // A clockwise ring from the hand cell (the shape the builder makes
    // its own rings from).
    let at = ll(40.05, -73.95);
    let t = tile_at(at, 13);
    let ring = square(at, 0.01);
    let (class, attrs) = resare();
    let f = feature(class, Geometry::Area(vec![ring.clone()]), &attrs);
    let lookup = dhruva_s52::select_lookup(&f, lib()).unwrap();
    assert!(lookup.instruction.contains("LC(ESSARE01)"), "{lookup:?}");
    let cell = hand_cell(10_000, square(at, 0.05), vec![f]);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let local: Vec<[f64; 2]> = ring.iter().map(|p| units(*p, t)).collect();
    assert_ticks_inside(&list, &[local]);
}

#[test]
fn lc_ticks_inside_on_reader_strokes() {
    // The writer's DEPARE (square, with a hole) as a RESARE: its edges
    // come from the reader's strokes.
    // (The reader keeps strokes where an edge is a cell limit: edge 1.)
    let w = written(CellSpec {
        cell_limit_edge: Some(1),
        ..CellSpec::default()
    });
    let mut cell = w.cell.cell.clone();
    let f = cell
        .features
        .iter_mut()
        .find(|f| f.class == "DEPARE")
        .unwrap();
    assert!(f.strokes.is_some());
    f.class = "RESARE".into();
    f.attrs.insert("CATREA".into(), "27".into());
    let lookup = dhruva_s52::select_lookup(f, lib()).unwrap();
    assert!(lookup.instruction.contains("LC(ESSARE01)"), "{lookup:?}");
    let cell = PreparedCell::new(cell);
    let t = tile_at(ll(40.05, -73.95), 11);
    let list = build_draw_list(&[&cell], &request(t), lib());
    let ring = |pts: &[(f64, f64)]| -> Vec<[f64; 2]> {
        pts.iter().map(|&(a, b)| units(ll(a, b), t)).collect()
    };
    assert_ticks_inside(&list, &[ring(&SQUARE), ring(&HOLE)]);
}

// ---- cells across 180 degrees ----

/// The box of lat −17..−16, lon 179.9 east to −179.9 (it spans 180).
fn across_bounds() -> Bounds {
    Bounds {
        south: -17.0,
        west: 179.9,
        north: -16.0,
        east: -179.9,
    }
}

/// The ring of [`across_bounds`], as the reader gives it: longitudes
/// wrapped into −180..180.
fn across_ring() -> Vec<LatLon> {
    vec![
        ll(-17.0, 179.9),
        ll(-16.0, 179.9),
        ll(-16.0, -179.9),
        ll(-17.0, -179.9),
        ll(-17.0, 179.9),
    ]
}

fn with_bounds(mut f: Feature, b: Bounds) -> Feature {
    f.bounds = b;
    f
}

/// A cell across 180 degrees: coverage `ring`, bounds [`across_bounds`].
fn across_cell(scale: u32, ring: Vec<LatLon>, features: Vec<Feature>) -> PreparedCell {
    PreparedCell::new(S57Cell {
        name: "DH5ACROS".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: scale,
        bounds: across_bounds(),
        coverage: vec![ring],
        features,
        covers_nothing: false,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    })
}

/// Area in tile units of `t` of the box lat −17..−16, lon 179.9..180.1
/// that falls inside the tile, over the world copies.
fn across_box_in_tile(t: TileId) -> f64 {
    let (x0, y0) = {
        let u = units(ll(-16.0, 179.9), t);
        (u[0], u[1])
    };
    let (x1, y1) = {
        let u = units(ll(-17.0, 180.1), t);
        (u[0], u[1])
    };
    let world = TILE_UNITS * 2f64.powi(i32::from(t.z));
    let overlap = |a: f64, b: f64| (b.min(TILE_UNITS) - a.max(0.0)).max(0.0);
    let h = overlap(y0.min(y1), y0.max(y1));
    [-world, 0.0, world]
        .iter()
        .map(|o| overlap(x0 + o, x1 + o) * h)
        .sum()
}

#[test]
fn area_across_180_fills_only_near_180() {
    let depare = with_bounds(
        feature(
            "DEPARE",
            Geometry::Area(vec![across_ring()]),
            &[("DRVAL1", "0"), ("DRVAL2", "5")],
        ),
        across_bounds(),
    );
    let cell = across_cell(10_000, across_ring(), vec![depare]);
    let depvs = colour("DEPVS");
    for z in [0u8, 2, 4, 12] {
        let mut tiles = vec![
            tile_at(ll(-16.5, 179.95), z),
            tile_at(ll(-16.5, -179.95), z),
        ];
        tiles.dedup();
        for t in tiles {
            let list = build_draw_list(&[&cell], &request(t), lib());
            // Fills reach a margin past the tile (#87); the painter cuts
            // them at its edge, so only the part inside counts.
            let got = triangle_area_in_tile(&list, depvs);
            let want = across_box_in_tile(t);
            for item in &list.items {
                if let DrawItem::Triangles { vertices, .. } = item {
                    let ok = -FILL_MARGIN..=TILE_UNITS + FILL_MARGIN;
                    assert!(vertices.iter().all(|v| ok.contains(&f64::from(v[0]))
                        && ok.contains(&f64::from(v[1]))));
                }
            }
            assert!(want > 0.0, "z{z} {t:?}: test box misses the tile");
            assert!(
                (got - want).abs() / want < 0.01,
                "z{z} {t:?}: triangles {got}, want {want}"
            );
        }
    }
    // Far from 180 nothing is filled (not a band across the world).
    let far = tile_at(ll(-16.5, 0.0), 4);
    let list = build_draw_list(&[&cell], &request(far), lib());
    assert_eq!(triangle_area(&list, depvs), 0.0);
    assert!(
        !list
            .items
            .iter()
            .any(|i| matches!(i, DrawItem::Triangles { .. })),
        "no triangles at lon 0"
    );
}

#[test]
fn line_across_180_is_continuous() {
    let coalne = with_bounds(
        feature(
            "COALNE",
            Geometry::Line(vec![vec![ll(-16.5, 179.9), ll(-16.5, -179.9)]]),
            &[],
        ),
        across_bounds(),
    );
    let cell = across_cell(10_000, across_ring(), vec![coalne]);
    let z = 8;
    for (p, edge_x) in [(ll(-16.5, 179.95), 4096.0), (ll(-16.5, -179.95), 0.0)] {
        let t = tile_at(p, z);
        let list = build_draw_list(&[&cell], &request(t), lib());
        let lines: Vec<&Vec<[f32; 2]>> = list
            .items
            .iter()
            .filter_map(|i| match i {
                DrawItem::Line { points, .. } => Some(points),
                _ => None,
            })
            .collect();
        assert!(!lines.is_empty(), "{t:?}: no line");
        for pts in &lines {
            let len: f64 = pts
                .windows(2)
                .map(|w| f64::from(w[1][0] - w[0][0]).hypot(f64::from(w[1][1] - w[0][1])))
                .sum();
            assert!(len <= TILE_UNITS * 1.1, "{t:?}: line of {len} units");
        }
        let reaches = lines.iter().flat_map(|l| l.iter()).any(|p| {
            if edge_x == 0.0 {
                p[0] <= 1.0
            } else {
                p[0] >= 4095.0
            }
        });
        assert!(reaches, "{t:?}: no line reaches the edge x={edge_x}");
    }
}

#[test]
fn wide_feature_never_panics() {
    // A band round the world: lons −170, −50, 70, −170.
    let ring = vec![
        ll(-17.0, -170.0),
        ll(-16.0, -50.0),
        ll(-16.5, 70.0),
        ll(-17.0, -170.0),
    ];
    let land = feature("LNDARE", Geometry::Area(vec![ring.clone()]), &[]);
    let line = feature("COALNE", Geometry::Line(vec![ring.clone()]), &[]);
    let wide = Bounds {
        south: -17.0,
        west: -180.0,
        north: -16.0,
        east: 180.0,
    };
    let cell = PreparedCell::new(S57Cell {
        name: "DH5WIDE1".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 10_000,
        bounds: wide,
        coverage: vec![ring],
        features: vec![land, line],
        covers_nothing: false,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    });
    for z in 0..=6u8 {
        for lon in [-170.0, -100.0, 0.0, 70.0, 179.9] {
            let t = tile_at(ll(-16.5, lon), z);
            let _ = build_draw_list(&[&cell], &request(t), lib());
        }
    }
}

#[test]
fn coverage_across_180_cuts_coarser_cell() {
    let area = |class: &str| {
        with_bounds(
            feature(
                class,
                Geometry::Area(vec![across_ring()]),
                &[("DRVAL1", "0"), ("DRVAL2", "5")],
            ),
            across_bounds(),
        )
    };
    let coarse_ring = vec![
        ll(-18.0, 179.0),
        ll(-15.0, 179.0),
        ll(-15.0, -179.0),
        ll(-18.0, -179.0),
        ll(-18.0, 179.0),
    ];
    let coarse = PreparedCell::new(S57Cell {
        name: "DH3COARS".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 100_000,
        bounds: Bounds {
            south: -18.0,
            west: 179.0,
            north: -15.0,
            east: -179.0,
        },
        coverage: vec![coarse_ring.clone()],
        features: vec![with_bounds(
            feature(
                "DEPARE",
                Geometry::Area(vec![coarse_ring]),
                &[("DRVAL1", "10"), ("DRVAL2", "20")],
            ),
            Bounds {
                south: -18.0,
                west: 179.0,
                north: -15.0,
                east: -179.0,
            },
        )],
        covers_nothing: false,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    });
    let fine = across_cell(10_000, across_ring(), vec![area("DEPARE")]);
    let t = tile_at(ll(-16.5, -179.95), 10);
    let list = build_draw_list(&[&coarse, &fine], &request(t), lib());
    let first_clip = list
        .items
        .iter()
        .position(|i| matches!(i, DrawItem::ClipOut { .. }))
        .expect("the fine cell's coverage cuts the coarse one");
    let coarse_fill = list.items.iter().position(|i| {
        matches!(i, DrawItem::Triangles { colour: c, .. } if *c == colour("DEPMS") || *c == colour("DEPDW"))
    });
    // The fine fill (DEPVS) comes before the cut, the coarse one after.
    let fine_fill = list
        .items
        .iter()
        .position(|i| matches!(i, DrawItem::Triangles { colour: c, .. } if *c == colour("DEPVS")));
    assert!(fine_fill.is_some_and(|p| p < first_clip), "{fine_fill:?}");
    assert!(
        coarse_fill.is_none_or(|p| p > first_clip),
        "coarse fill {coarse_fill:?} before the cut {first_clip}"
    );
    // The cut is the fine cell's box in this tile's units: its west edge
    // (179.9, as −180.1) lies left of the tile, its east edge (−179.9)
    // inside it.
    let DrawItem::ClipOut { rings } = &list.items[first_clip] else {
        unreachable!()
    };
    assert_eq!(rings.len(), 1, "{rings:?}");
    let xs: Vec<f64> = rings[0].iter().map(|p| f64::from(p[0])).collect();
    let (min_x, max_x) = (
        xs.iter().cloned().fold(f64::MAX, f64::min),
        xs.iter().cloned().fold(f64::MIN, f64::max),
    );
    let want_min = units(ll(-16.5, -180.1), t)[0];
    let want_max = units(ll(-16.5, -179.9), t)[0];
    assert!(
        (min_x - want_min).abs() < 2.0,
        "min x {min_x}, want {want_min}"
    );
    assert!(
        (max_x - want_max).abs() < 2.0,
        "max x {max_x}, want {want_max}"
    );
}

#[test]
fn tiny_islet_keeps_a_handful_of_vertices() {
    // A 2000-vertex islet a few metres wide, seen at z10 (about 1/4 px).
    let at = ll(40.07, -73.95);
    let ring: Vec<LatLon> = (0..=2000)
        .map(|i| {
            let a = f64::from(i) / 2000.0 * std::f64::consts::TAU;
            ll(at.lat + 0.00002 * a.sin(), at.lon + 0.00002 * a.cos())
        })
        .collect();
    let islet = feature("LNDARE", Geometry::Area(vec![ring]), &[]);
    let cell = hand_cell(10_000, square(at, 0.05), vec![islet]);
    let list = build_draw_list(&[&cell], &request(tile_at(at, 10)), lib());
    let vertices: usize = list
        .items
        .iter()
        .map(|i| match i {
            DrawItem::Triangles { vertices, .. } => vertices.len(),
            DrawItem::Line { points, .. } => points.len(),
            _ => 0,
        })
        .sum();
    assert!(vertices <= 40, "{vertices} vertices for a tiny islet");
}

#[test]
fn world_wide_feature_draws_nothing() {
    // A band round the world is not drawn, not even as an open shape.
    let ring = vec![
        ll(-17.0, -170.0),
        ll(-16.0, -50.0),
        ll(-16.5, 70.0),
        ll(-17.0, -170.0),
    ];
    let land = feature("LNDARE", Geometry::Area(vec![ring.clone()]), &[]);
    let line = feature("COALNE", Geometry::Line(vec![ring.clone()]), &[]);
    let cell = PreparedCell::new(S57Cell {
        name: "DH5WIDE2".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 10_000,
        bounds: Bounds {
            south: -17.0,
            west: -180.0,
            north: -16.0,
            east: 180.0,
        },
        coverage: Vec::new(),
        covers_nothing: true,
        features: vec![land, line],
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    });
    for z in 0..=6u8 {
        for lon in [-170.0, -100.0, 0.0, 70.0, 179.9] {
            let list = build_draw_list(&[&cell], &request(tile_at(ll(-16.5, lon), z)), lib());
            assert!(
                !list
                    .items
                    .iter()
                    .any(|i| matches!(i, DrawItem::Triangles { .. } | DrawItem::Line { .. })),
                "z{z} lon {lon}: {:?}",
                list.items.len()
            );
        }
    }
}

/// A cell too wide for a coverage ring: the band's bounds, no coverage.
fn covers_nothing_cell(scale: u32, features: Vec<Feature>) -> PreparedCell {
    PreparedCell::new(S57Cell {
        name: "DH5WIDE3".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: scale,
        bounds: Bounds {
            south: -18.0,
            west: -180.0,
            north: -15.0,
            east: 180.0,
        },
        coverage: Vec::new(),
        covers_nothing: true,
        features,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    })
}

#[test]
fn covers_nothing_cell_draws_and_cuts_nothing() {
    let depare = |lo: &str, hi: &str| {
        with_bounds(
            feature(
                "DEPARE",
                Geometry::Area(vec![across_ring()]),
                &[("DRVAL1", lo), ("DRVAL2", hi)],
            ),
            across_bounds(),
        )
    };
    let wide = covers_nothing_cell(10_000, vec![depare("0", "5")]);
    let coarse = across_cell(100_000, across_ring(), vec![depare("10", "20")]);
    let t = tile_at(ll(-16.5, -179.95), 10);
    let list = build_draw_list(&[&coarse, &wide], &request(t), lib());
    assert!(
        !list
            .items
            .iter()
            .any(|i| matches!(i, DrawItem::ClipOut { .. })),
        "a cell that covers nothing cuts nothing"
    );
    assert!(triangle_area(&list, colour("DEPVS")) > 0.0, "its DEPARE");
    let colours: std::collections::BTreeSet<u16> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Triangles { colour, .. } => Some(*colour),
            _ => None,
        })
        .collect();
    assert!(colours.len() >= 2, "the coarse fill shows too: {colours:?}");
}

#[test]
fn label_across_180_is_emitted_by_one_tile() {
    // A traffic lane area across 180 degrees has one centred symbol.
    let lane = with_bounds(
        feature(
            "TSSLPT",
            Geometry::Area(vec![across_ring()]),
            &[("ORIENT", "90")],
        ),
        across_bounds(),
    );
    let cell = across_cell(10_000, across_ring(), vec![lane]);
    for z in [0u8, 1] {
        let mut tiles = vec![
            tile_at(ll(-16.5, 179.95), z),
            tile_at(ll(-16.5, -179.95), z),
        ];
        tiles.dedup();
        let per_tile: Vec<usize> = tiles
            .iter()
            .map(|t| symbols(&build_draw_list(&[&cell], &request(*t), lib())).len())
            .collect();
        assert_eq!(per_tile.iter().sum::<usize>(), 1, "z{z}: {per_tile:?}");
    }
}

// ---- Area patterns (AP) from HPGL and bitmaps ----

/// A ring from points in the tile units of `t`.
fn ring_units(t: TileId, pts: &[(f64, f64)]) -> Vec<LatLon> {
    let mut v: Vec<LatLon> = pts.iter().map(|p| at_units(t, p.0, p.1)).collect();
    v.push(v[0]);
    v
}

/// A tile's draw list for one area feature, in a cell that covers it.
fn area_list(
    t: TileId,
    class: &str,
    attrs: &[(&str, &str)],
    ring: Vec<LatLon>,
    px_per_mm: f32,
) -> DrawList {
    let f = feature(class, Geometry::Area(vec![ring]), attrs);
    let cell = hand_cell(10_000, square(at_units(t, 2048.0, 2048.0), 0.5), vec![f]);
    build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: other(),
            px_per_mm,
            ..request(t)
        },
        lib(),
    )
}

/// The tile's four corners and a margin, as an area ring.
fn whole_tile(t: TileId) -> Vec<LatLon> {
    ring_units(
        t,
        &[
            (-300.0, -300.0),
            (4400.0, -300.0),
            (4400.0, 4400.0),
            (-300.0, 4400.0),
        ],
    )
}

/// Tile units per HPGL unit at `px_per_mm`.
fn hpgl_scale(px_per_mm: f32) -> f64 {
    f64::from(px_per_mm) * 16.0 / 100.0
}

/// The world position of the first point of every whole, unclipped
/// drawing of the pattern's first stroke: one per cell.
fn cell_origins(list: &DrawList, t: TileId, name: &str, px_per_mm: f32) -> Vec<[f64; 2]> {
    let def = lib().pattern(name).unwrap();
    let stroke = &def.drawing.strokes[0];
    let want = colour(&def.colours[0]);
    let sc = hpgl_scale(px_per_mm);
    let rel: Vec<[f64; 2]> = stroke
        .points
        .iter()
        .map(|q| {
            [
                f64::from(q[0] - stroke.points[0][0]) * sc,
                f64::from(q[1] - stroke.points[0][1]) * sc,
            ]
        })
        .collect();
    lines_in(list, want)
        .into_iter()
        .filter(|l| {
            l.1.len() == rel.len()
                && l.1.iter().zip(&rel).all(|(p, r)| {
                    (f64::from(p[0] - l.1[0][0]) - r[0]).abs() < 0.6
                        && (f64::from(p[1] - l.1[0][1]) - r[1]).abs() < 0.6
                })
        })
        .map(|l| {
            [
                f64::from(l.1[0][0]) + f64::from(t.x) * TILE_UNITS,
                f64::from(l.1[0][1]) + f64::from(t.y) * TILE_UNITS,
            ]
        })
        .collect()
}

#[test]
fn dredged_area_draws_dots() {
    let t = tile_at(ll(40.07, -73.95), 16);
    let (lo, hi) = (500.0, 3500.0);
    let ring = ring_units(t, &[(lo, lo), (hi, lo), (hi, hi), (lo, hi)]);
    let list = area_list(
        t,
        "DRGARE",
        &[("DRVAL1", "5"), ("DRVAL2", "10")],
        ring,
        LOGICAL_PX_PER_MM,
    );
    let def = lib().pattern("DRGARE01").unwrap();
    let dots = lines_in(&list, colour(&def.colours[0]));
    assert!(dots.len() >= 10, "{} dots", dots.len());
    // A dot is one pixel long; every point is in the area, give or take
    // its width.
    for (_, pts) in &dots {
        for p in pts {
            let (x, y) = (f64::from(p[0]), f64::from(p[1]));
            assert!(
                (lo - 1.0..=hi + 1.0).contains(&x) && (lo - 1.0..=hi + 1.0).contains(&y),
                "{p:?}"
            );
        }
    }
}

#[test]
fn pattern_lines_stay_inside_area() {
    // Find a drawing of AIRARE02 in the open, then cut the area through
    // it with a diagonal edge: the drawing is cut there, not drawn whole.
    let px = 4.0;
    let t = tile_at(ll(40.07, -73.95), 15);
    let def = lib().pattern("AIRARE02").unwrap();
    let want = colour(&def.colours[0]);
    let open = area_list(t, "AIRARE", &[], whole_tile(t), px);
    let whole = lines_in(&open, want);
    let w = whole
        .iter()
        .find(|l| {
            l.1.iter()
                .all(|p| p[0] > 300.0 && p[0] < 3700.0 && p[1] > 300.0 && p[1] < 3700.0)
        })
        .expect("a whole drawing inside the tile");
    let xs = w.1.iter().map(|p| f64::from(p[0]));
    let ys = w.1.iter().map(|p| f64::from(p[1]));
    let c = [
        (xs.clone().fold(f64::MAX, f64::min) + xs.fold(f64::MIN, f64::max)) / 2.0,
        (ys.clone().fold(f64::MAX, f64::min) + ys.fold(f64::MIN, f64::max)) / 2.0,
    ];
    // A triangle whose long edge runs through `c`, the area up and left.
    let tri = [
        (c[0] + 250.0, c[1] - 250.0),
        (c[0] - 250.0, c[1] + 250.0),
        (c[0] - 250.0, c[1] - 250.0),
    ];
    let list = area_list(t, "AIRARE", &[], ring_units(t, &tri), px);
    let cut = lines_in(&list, want);
    assert!(!cut.is_empty(), "the drawing is cut, not dropped");
    let side = c[0] + c[1];
    let mut reaches_edge = false;
    for (_, pts) in &cut {
        for p in pts {
            let (x, y) = (f64::from(p[0]), f64::from(p[1]));
            assert!(
                x + y <= side + 0.6 && x >= c[0] - 250.0 - 0.6 && y >= c[1] - 250.0 - 0.6,
                "{p:?} is outside the triangle"
            );
            reaches_edge |= (x + y - side).abs() < 0.6;
        }
    }
    assert!(reaches_edge, "the cut lines end on the edge");
    // The open area really draws past that edge.
    assert!(
        whole
            .iter()
            .flat_map(|l| l.1.iter())
            .any(|p| f64::from(p[0]) + f64::from(p[1]) > side + 5.0)
    );
}

/// The cells' spacing in `list` as OpenCPN steps them: columns every
/// `cell_mm[0]`, rows every `cell_mm[1]`, odd rows moved half a column when
/// `staggered`. Returns the number of cells in rows that had a neighbour.
fn assert_lattice(origins: &[[f64; 2]], name: &str, px_per_mm: f32, shifted: bool) -> usize {
    let def = lib().pattern(name).unwrap();
    let upm = f64::from(px_per_mm) * 16.0;
    let step = [
        f64::from(def.cell_mm[0]) * upm,
        f64::from(def.cell_mm[1]) * upm,
    ];
    let first = origins[0];
    let mut rows: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for o in origins {
        let r = (o[1] - first[1]) / step[1];
        assert!(
            (r - r.round()).abs() * step[1] < 1.0,
            "{o:?} is off the rows ({step:?})"
        );
        rows.entry(r.round() as i64).or_default().push(o[0]);
    }
    let mut pairs = 0;
    let mut phase: BTreeMap<i64, f64> = BTreeMap::new();
    for (r, xs) in &mut rows {
        xs.sort_by(f64::total_cmp);
        for w in xs.windows(2) {
            // Whole columns apart (a cell cut by a tile edge is not here).
            let k = ((w[1] - w[0]) / step[0]).round();
            assert!(
                k >= 1.0 && (w[1] - w[0] - k * step[0]).abs() <= 1.0,
                "row {r}: {} apart, want a multiple of {}",
                w[1] - w[0],
                step[0]
            );
            pairs += usize::from(k == 1.0);
        }
        phase.insert(*r, xs[0].rem_euclid(step[0]));
    }
    // Adjacent rows: half a column apart when staggered, else the same.
    for (r, p) in &phase {
        if let Some(q) = phase.get(&(r + 1)) {
            let d = (q - p).rem_euclid(step[0]);
            let want = if shifted { step[0] / 2.0 } else { 0.0 };
            let off = (d - want).abs().min((d - want + step[0]).abs());
            let off = off.min((d - want - step[0]).abs());
            assert!(off <= 1.5, "rows {r}/{}: shift {d}, want {want}", r + 1);
        }
    }
    pairs
}

#[test]
fn pattern_spacing_follows_opencpn() {
    // AIRARE02 (staggered): 38.24 mm columns; every other row moved half.
    let px = 1.0;
    let def = lib().pattern("AIRARE02").unwrap();
    assert!(def.staggered && (def.cell_mm[0] - 38.24).abs() < 0.005);
    let t = tile_at(ll(40.07, -73.95), 15);
    let list = area_list(t, "AIRARE", &[], whole_tile(t), px);
    let origins = cell_origins(&list, t, "AIRARE02", px);
    assert!(origins.len() >= 12, "{} cells", origins.len());
    let pairs = assert_lattice(&origins, "AIRARE02", px, true);
    assert!(pairs >= 4, "{pairs} neighbouring cells");
    // The anchor of the drawing is HPGL point box_min on the grid point:
    // the first stroke point sits (p0 - box_min) from it.
    let upm = f64::from(px) * 16.0;
    let col_step = f64::from(def.cell_mm[0]) * upm;
    let p0 = def.drawing.strokes[0].points[0];
    let off = f64::from(p0[0] - def.box_min_units[0] as f32) * hpgl_scale(px);
    let g = origins[0][0] - off;
    let row0 = (origins[0][1] - f64::from(p0[1] - def.box_min_units[1] as f32) * hpgl_scale(px))
        / (f64::from(def.cell_mm[1]) * upm);
    let j = row0.round() as i64;
    let shift = if j.rem_euclid(2) == 1 {
        col_step / 2.0
    } else {
        0.0
    };
    let cols = (g - shift) / col_step;
    assert!(
        (cols - cols.round()).abs() * col_step < 1.0,
        "grid point {g} is off the world grid"
    );
}

#[test]
fn vector_pattern_cells_line_up_across_tiles() {
    // One grid for the world: the cells of two neighbouring tiles share
    // rows, columns and the stagger.
    let px = 1.0;
    let left = tile_at(ll(40.07, -73.95), 15);
    let right = TileId {
        x: left.x + 1,
        ..left
    };
    let ring = ring_units(
        left,
        &[
            (-300.0, -300.0),
            (8500.0, -300.0),
            (8500.0, 4400.0),
            (-300.0, 4400.0),
        ],
    );
    let f = feature("AIRARE", Geometry::Area(vec![ring]), &[]);
    let cell = hand_cell(10_000, square(at_units(left, 4096.0, 2048.0), 0.5), vec![f]);
    let build = |t: TileId| {
        build_draw_list(
            &[&cell],
            &VectorRequest {
                settings: other(),
                px_per_mm: px,
                ..request(t)
            },
            lib(),
        )
    };
    let (a, b) = (build(left), build(right));
    let mut all = cell_origins(&a, left, "AIRARE02", px);
    let na = all.len();
    all.extend(cell_origins(&b, right, "AIRARE02", px));
    assert!(na >= 6 && all.len() > na + 5, "{na} and {}", all.len() - na);
    assert_lattice(&all, "AIRARE02", px, true);
}

#[test]
fn foul_area_draws_bitmap_pattern() {
    let px = LOGICAL_PX_PER_MM;
    let def = lib().pattern("FOULAR01").unwrap();
    let id = def.raster_symbol.expect("FOULAR01 is a bitmap pattern");
    let t = tile_at(ll(40.07, -73.95), 15);
    let (lo, hi) = (400.0, 3700.0);
    let ring = ring_units(t, &[(lo, lo), (hi, lo), (hi, hi), (lo, hi)]);
    let list = area_list(t, "OBSTRN", &[("WATLEV", "3"), ("CATOBS", "6")], ring, px);
    let marks = pattern_marks(&list)
        .into_iter()
        .filter(|s| s.0 == id)
        .map(|s| [f64::from(s.1[0]), f64::from(s.1[1])])
        .collect::<Vec<[f64; 2]>>();
    assert!(marks.len() >= 6, "{} bitmap marks", marks.len());
    for p in &marks {
        assert!(
            (lo..=hi).contains(&p[0]) && (lo..=hi).contains(&p[1]),
            "{p:?} outside the area"
        );
    }
    // Stepped by the bitmap size alone, from the bitmap's corner: the mark
    // is at the grid point plus the symbol's pivot.
    let sym = &lib().symbols()[usize::from(id)];
    let upm = f64::from(px) * 16.0;
    let pivot = [
        f64::from(sym.pivot[0]) * f64::from(dhruva_s52::RASTER_MM_PER_PX) * upm,
        f64::from(sym.pivot[1]) * f64::from(dhruva_s52::RASTER_MM_PER_PX) * upm,
    ];
    let step = [
        f64::from(def.cell_mm[0]) * upm,
        f64::from(def.cell_mm[1]) * upm,
    ];
    let bitmap = [
        f64::from(def.atlas_rect.unwrap()[2]) * f64::from(dhruva_s52::RASTER_MM_PER_PX) * upm,
        f64::from(def.atlas_rect.unwrap()[3]) * f64::from(dhruva_s52::RASTER_MM_PER_PX) * upm,
    ];
    assert!((step[0] - bitmap[0]).abs() < 1e-6 && (step[1] - bitmap[1]).abs() < 1e-6);
    let world: Vec<[f64; 2]> = marks
        .iter()
        .map(|p| {
            [
                p[0] + f64::from(t.x) * TILE_UNITS - pivot[0],
                p[1] + f64::from(t.y) * TILE_UNITS - pivot[1],
            ]
        })
        .collect();
    let pairs = assert_lattice(&world, "FOULAR01", px, def.staggered);
    assert!(pairs >= 3, "{pairs} neighbouring marks");
    // Nothing else is drawn for the pattern: no lines of its colours.
    assert!(def.drawing.strokes.is_empty());
}

#[test]
fn bitmap_pattern_cells_line_up_across_tiles() {
    let px = LOGICAL_PX_PER_MM;
    let def = lib().pattern("FOULAR01").unwrap();
    let id = def.raster_symbol.unwrap();
    let left = tile_at(ll(40.07, -73.95), 15);
    let right = TileId {
        x: left.x + 1,
        ..left
    };
    let ring = ring_units(
        left,
        &[
            (-300.0, -300.0),
            (8500.0, -300.0),
            (8500.0, 4400.0),
            (-300.0, 4400.0),
        ],
    );
    let f = feature(
        "OBSTRN",
        Geometry::Area(vec![ring]),
        &[("WATLEV", "3"), ("CATOBS", "6")],
    );
    let cell = hand_cell(10_000, square(at_units(left, 4096.0, 2048.0), 0.5), vec![f]);
    let marks = |t: TileId| -> Vec<[f64; 2]> {
        let list = build_draw_list(
            &[&cell],
            &VectorRequest {
                settings: other(),
                px_per_mm: px,
                ..request(t)
            },
            lib(),
        );
        pattern_marks(&list)
            .into_iter()
            .filter(|s| s.0 == id)
            .map(|s| {
                [
                    f64::from(s.1[0]) + f64::from(t.x) * TILE_UNITS,
                    f64::from(s.1[1]) + f64::from(t.y) * TILE_UNITS,
                ]
            })
            .collect()
    };
    let (a, b) = (marks(left), marks(right));
    assert!(a.len() >= 6 && b.len() >= 6, "{} and {}", a.len(), b.len());
    // A mark whose bitmap crosses the edge is in both tiles, at the same
    // world point (each painter draws its part, cut at the edge); every
    // other mark is in one tile only.
    let sym = &lib().symbols()[usize::from(id)];
    let upm = f64::from(px) * 16.0;
    let mm = f64::from(dhruva_s52::RASTER_MM_PER_PX) * upm;
    let pivot_x = f64::from(sym.pivot[0]) * mm;
    let width = f64::from(def.atlas_rect.unwrap()[2]) * mm;
    let edge = f64::from(right.x) * TILE_UNITS;
    let crosses = |p: &[f64; 2]| p[0] - pivot_x < edge && p[0] - pivot_x + width > edge;
    let same = |p: &[f64; 2], q: &[f64; 2]| (q[0] - p[0]).abs() < 0.5 && (q[1] - p[1]).abs() < 0.5;
    let mut shared = 0;
    for p in &a {
        let in_b = b.iter().any(|q| same(p, q));
        assert_eq!(in_b, crosses(p), "{p:?}");
        shared += usize::from(in_b);
    }
    for q in &b {
        assert_eq!(a.iter().any(|p| same(p, q)), crosses(q), "{q:?}");
    }
    assert!(shared > 0, "no mark crosses the edge");
    let all: Vec<[f64; 2]> = a
        .iter()
        .chain(b.iter().filter(|q| !a.iter().any(|p| same(p, q))))
        .copied()
        .collect();
    assert_lattice(&all, "FOULAR01", px, def.staggered);
}

#[test]
fn pattern_cell_across_tile_edge_drawn_by_both() {
    // Some neighbouring tile pair has a drawing straddling its edge. Each
    // tile draws its part, cut at the edge, and the two meet at one point.
    let px = 4.0;
    let def = lib().pattern("AIRARE02").unwrap();
    let want = colour(&def.colours[0]);
    let base = tile_at(ll(40.07, -73.95), 16);
    let mut found = 0;
    for dx in 0..40 {
        let left = TileId {
            x: base.x + dx,
            ..base
        };
        let right = TileId {
            x: left.x + 1,
            ..left
        };
        let ring = ring_units(
            left,
            &[
                (-300.0, -300.0),
                (8500.0, -300.0),
                (8500.0, 4400.0),
                (-300.0, 4400.0),
            ],
        );
        let f = feature("AIRARE", Geometry::Area(vec![ring]), &[]);
        let cell = hand_cell(10_000, square(at_units(left, 4096.0, 2048.0), 0.5), vec![f]);
        let build = |t: TileId| {
            build_draw_list(
                &[&cell],
                &VectorRequest {
                    settings: other(),
                    px_per_mm: px,
                    ..request(t)
                },
                lib(),
            )
        };
        let (a, b) = (build(left), build(right));
        // Points on the edge: x = 4096 on the left, x = 0 on the right.
        let ends = |list: &DrawList, x: f64| -> Vec<i64> {
            let mut v = Vec::new();
            for (_, pts) in lines_in(list, want) {
                for p in pts {
                    if (f64::from(p[0]) - x).abs() < 1e-3 {
                        v.push((f64::from(p[1]) * 4.0).round() as i64);
                    }
                }
            }
            v.sort_unstable();
            v
        };
        let (l, r) = (ends(&a, TILE_UNITS), ends(&b, 0.0));
        if l.is_empty() && r.is_empty() {
            continue;
        }
        assert_eq!(l, r, "the cut ends meet at the edge (pair {dx})");
        found += 1;
    }
    assert!(found >= 1, "no drawing straddled an edge in 40 tile pairs");
}

#[test]
fn huge_area_pattern_is_capped() {
    // A 1 degree square at z18 with a fine cell: far more cells than the
    // cap in one tile. Built quickly, with at most 4096 cells.
    let at = ll(40.07, -73.95);
    let t = tile_at(at, 18);
    let drgare = feature(
        "DRGARE",
        Geometry::Area(vec![square(at, 0.5)]),
        &[("DRVAL1", "5"), ("DRVAL2", "10")],
    );
    let cell = hand_cell(10_000, square(at, 1.0), vec![drgare]);
    let def = lib().pattern("DRGARE01").unwrap();
    let want = colour(&def.colours[0]);
    // 0.5 px/mm (the least the builder takes) makes a 3.5 mm cell 28
    // units: about 21 000 cells in the tile.
    let list = build_draw_list(
        &[&cell],
        &VectorRequest {
            settings: other(),
            px_per_mm: 0.5,
            ..request(t)
        },
        lib(),
    );
    let n = lines_in(&list, want).len();
    assert!(
        n > 1000 && n <= 4096 * def.drawing.strokes.len(),
        "{n} dots"
    );
}

#[test]
fn pattern_in_a_ring_of_many_vertices() {
    // A 5 000-vertex circle, patterned finely: quick, every stroke inside,
    // and the cells inside are all there.
    let px = 0.5;
    let t = tile_at(ll(40.07, -73.95), 16);
    let n = 5000;
    let (cx, cy, r) = (2048.0, 2048.0, 400.0);
    let pts: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let a = f64::from(i) / f64::from(n) * std::f64::consts::TAU;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    let started = std::time::Instant::now();
    let list = area_list(
        t,
        "DRGARE",
        &[("DRVAL1", "5"), ("DRVAL2", "10")],
        ring_units(t, &pts),
        px,
    );
    let took = started.elapsed().as_secs_f64();
    assert!(took < 2.0, "{took} s");
    let def = lib().pattern("DRGARE01").unwrap();
    let dots = lines_in(&list, colour(&def.colours[0]));
    let upm = f64::from(px) * 16.0;
    let cell = f64::from(def.cell_mm[0]) * upm * f64::from(def.cell_mm[1]) * upm;
    // Two dots a cell.
    let expect = 2.0 * std::f64::consts::PI * r * r / cell;
    assert!(
        dots.len() as f64 > expect * 0.7 && (dots.len() as f64) < expect * 1.4,
        "{} dots, about {expect} cells",
        dots.len()
    );
    for (_, p) in &dots {
        for q in p {
            let d = (f64::from(q[0]) - cx).hypot(f64::from(q[1]) - cy);
            assert!(d <= r + 0.5, "{q:?} is {d} from the centre");
        }
    }
}

#[test]
fn same_named_symbol_not_used_for_vector_pattern() {
    // AIRARE02 is both a pattern and a point symbol; the area draws the
    // pattern's drawing, not the symbol.
    let t = tile_at(ll(40.07, -73.95), 15);
    let list = area_list(t, "AIRARE", &[], whole_tile(t), 1.0);
    assert!(
        !symbols(&list).iter().any(|s| s.0 == symbol_id("AIRARE02")),
        "{:?}",
        list.items.len()
    );
    assert!(!all_lines(&list).is_empty());
}

// ---- Pattern grids across 180 degrees ----

/// A ring from lon 100 east across 180 to lon -100 (160 degrees wide).
fn wide_across_ring() -> Vec<LatLon> {
    vec![
        ll(-50.0, 100.0),
        ll(50.0, 100.0),
        ll(50.0, -100.0),
        ll(-50.0, -100.0),
        ll(-50.0, 100.0),
    ]
}

fn wide_across_cell(class: &str, attrs: &[(&str, &str)]) -> PreparedCell {
    let f = with_bounds(
        feature(class, Geometry::Area(vec![wide_across_ring()]), attrs),
        Bounds {
            south: -50.0,
            west: 100.0,
            north: 50.0,
            east: -100.0,
        },
    );
    PreparedCell::new(S57Cell {
        name: "DH5ACRO2".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 10_000,
        bounds: Bounds {
            south: -50.0,
            west: 100.0,
            north: 50.0,
            east: -100.0,
        },
        coverage: vec![wide_across_ring()],
        features: vec![f],
        covers_nothing: false,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    })
}

/// World units of a tile's point, taken east of 180 degrees (past one
/// world width) when it is on the western half: one frame for both sides.
fn unwrapped(p: [f64; 2], z: u8) -> [f64; 2] {
    let w = TILE_UNITS * f64::from(1u32 << z);
    [if p[0] < w / 2.0 { p[0] + w } else { p[0] }, p[1]]
}

fn build_px(cell: &PreparedCell, t: TileId, px: f32) -> DrawList {
    build_draw_list(
        &[cell],
        &VectorRequest {
            settings: other(),
            px_per_mm: px,
            ..request(t)
        },
        lib(),
    )
}

#[test]
fn pattern_grid_seamless_across_180() {
    let px = 0.5;
    let vector = wide_across_cell("AIRARE", &[]);
    // The tiles either side of 180 at z3, and the one tile of z0 that
    // holds both ends.
    for (z, tiles) in [
        (
            3u8,
            vec![
                tile_at(ll(10.0, 170.0), 3),
                tile_at(ll(10.0, -170.0), 3),
                tile_at(ll(-10.0, 170.0), 3),
                tile_at(ll(-10.0, -170.0), 3),
            ],
        ),
        (0u8, vec![tile_at(ll(0.0, 0.0), 0)]),
    ] {
        let mut all: Vec<[f64; 2]> = Vec::new();
        for t in &tiles {
            let list = build_px(&vector, *t, px);
            all.extend(
                cell_origins(&list, *t, "AIRARE02", px)
                    .into_iter()
                    .map(|o| unwrapped(o, z)),
            );
        }
        assert!(all.len() >= 10, "z{z}: {} cells", all.len());
        // Both sides of 180 are there.
        let w = TILE_UNITS * f64::from(1u32 << z);
        assert!(
            all.iter().any(|o| o[0] < w) && all.iter().any(|o| o[0] >= w),
            "z{z}"
        );
        assert_lattice(&all, "AIRARE02", px, true);
    }
    // Bitmap marks: one lattice where copies meet. At z 0 the tile is the
    // whole world, so a mark crossing 180 degrees is listed once from each
    // world copy (each half drawn at its own side of the tile); unwrapped,
    // the two are one point and count once.
    let def = lib().pattern("FOULAR01").unwrap();
    let id = def.raster_symbol.unwrap();
    let foul = wide_across_cell("OBSTRN", &[("WATLEV", "3"), ("CATOBS", "6")]);
    let t = tile_at(ll(0.0, 0.0), 0);
    let list = build_px(&foul, t, px);
    let mut marks: Vec<[f64; 2]> = Vec::new();
    for s in pattern_marks(&list).into_iter().filter(|s| s.0 == id) {
        let p = unwrapped([f64::from(s.1[0]), f64::from(s.1[1])], 0);
        if !marks
            .iter()
            .any(|q| (q[0] - p[0]).abs() < 0.01 && (q[1] - p[1]).abs() < 0.01)
        {
            marks.push(p);
        }
    }
    assert!(marks.len() >= 10, "{} marks", marks.len());
    let sym = &lib().symbols()[usize::from(id)];
    let upm = f64::from(px) * 16.0;
    let pivot = [
        f64::from(sym.pivot[0]) * f64::from(dhruva_s52::RASTER_MM_PER_PX) * upm,
        f64::from(sym.pivot[1]) * f64::from(dhruva_s52::RASTER_MM_PER_PX) * upm,
    ];
    let grid: Vec<[f64; 2]> = marks
        .iter()
        .map(|m| [m[0] - pivot[0], m[1] - pivot[1]])
        .collect();
    assert_lattice(&grid, "FOULAR01", px, def.staggered);
    let step = f64::from(def.cell_mm[0]) * upm;
    for (i, a) in marks.iter().enumerate() {
        for b in &marks[i + 1..] {
            assert!(
                (a[0] - b[0]).hypot(a[1] - b[1]) > step - 1.0,
                "marks {a:?} and {b:?} are closer than one cell"
            );
        }
    }
}

// ---- CM93: rank under every chart, text, arcs and aids ----

/// A CM93 cell (scale 1:7500, finer than any KAP here) by hand.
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

/// The same cell as an S-57 cell of the given scale.
fn s57_cell(scale: u32, coverage: Vec<LatLon>, features: Vec<Feature>) -> PreparedCell {
    hand_cell(scale, coverage, features)
}

/// A square in the units of `t`, from (x0, y0) to (x1, y1).
fn unit_square(t: TileId, x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<LatLon> {
    vec![
        at_units(t, x0, y0),
        at_units(t, x0, y1),
        at_units(t, x1, y1),
        at_units(t, x1, y0),
        at_units(t, x0, y0),
    ]
}

fn named_buoy(at: LatLon, name: &str) -> Feature {
    feature(
        "BOYLAT",
        Geometry::Point(at),
        &[("CATLAM", "1"), ("COLOUR", "3"), ("OBJNAM", name)],
    )
}

fn drawn_at(list: &DrawList, p: LatLon, t: TileId) -> bool {
    let u = units(p, t);
    symbols(list).iter().any(|(_, at)| near(*at, u, 1.0))
}

#[test]
fn kap_cuts_cm93_whatever_scale() {
    let t = tile_at(ll(40.07, -73.95), 16);
    let left = at_units(t, 1000.0, 2048.0);
    let right = at_units(t, 3000.0, 2048.0);
    let cell = cm93_cell(
        unit_square(t, -4000.0, -4000.0, 8000.0, 8000.0),
        vec![named_buoy(left, "Left"), named_buoy(right, "Right")],
    );
    // A KAP of scale 1:1 000 000 over the left half.
    let req = VectorRequest {
        clip_out: vec![RasterClip {
            rank: 0,
            scale: 1_000_000,
            chart_scale: 1_000_000,
            rough: false,
            rings: vec![unit_square(t, -2000.0, -2000.0, 2048.0, 6000.0)],
        }],
        ..named(t)
    };
    let list = build_draw_list(&[&cell], &req, lib());
    assert!(!drawn_at(&list, left, t), "CM93 drawn under the KAP");
    assert!(drawn_at(&list, right, t), "CM93 missing beside the KAP");
    let texts = text_strings(&list);
    assert!(!texts.iter().any(|s| s == "Left"), "{texts:?}");
    assert!(texts.iter().any(|s| s == "Right"), "{texts:?}");
}

#[test]
fn enc_coverage_cuts_cm93() {
    let t = tile_at(ll(40.07, -73.95), 16);
    let left = at_units(t, 1000.0, 2048.0);
    let right = at_units(t, 3000.0, 2048.0);
    let cm93 = cm93_cell(
        unit_square(t, -4000.0, -4000.0, 8000.0, 8000.0),
        vec![named_buoy(left, "Left"), named_buoy(right, "Right")],
    );
    let enc = s57_cell(
        10_000,
        unit_square(t, -2000.0, -2000.0, 2048.0, 6000.0),
        Vec::new(),
    );
    let list = build_draw_list(&[&cm93, &enc], &named(t), lib());
    assert!(!drawn_at(&list, left, t), "CM93 drawn inside the ENC");
    assert!(drawn_at(&list, right, t), "CM93 missing outside the ENC");
}

#[test]
fn pack_rank_cuts_cm93_not_enc() {
    let t = tile_at(ll(40.07, -73.95), 16);
    let left = at_units(t, 1000.0, 2048.0);
    let right = at_units(t, 3000.0, 2048.0);
    let cm93 = cm93_cell(
        unit_square(t, -4000.0, -4000.0, 8000.0, 8000.0),
        vec![named_buoy(right, "Right")],
    );
    // An ENC over the left half only, with a buoy of its own.
    let enc = s57_cell(
        10_000,
        unit_square(t, -2000.0, -2000.0, 2048.0, 6000.0),
        vec![named_buoy(left, "Enc")],
    );
    let req = VectorRequest {
        clip_out: vec![RasterClip {
            rank: 0,
            scale: PACK_OVER_CM93_RANK,
            chart_scale: PACK_OVER_CM93_RANK,
            rough: false,
            rings: vec![unit_square(t, -2000.0, -2000.0, 6000.0, 6000.0)],
        }],
        ..named(t)
    };
    let list = build_draw_list(&[&cm93, &enc], &req, lib());
    assert!(drawn_at(&list, left, t), "the ENC is cut by the pack");
    assert!(!drawn_at(&list, right, t), "CM93 drawn under the pack");
    let texts = text_strings(&list);
    assert!(texts.iter().any(|s| s == "Enc"), "{texts:?}");
    assert!(!texts.iter().any(|s| s == "Right"), "{texts:?}");
}

#[test]
fn cm93_landarea_has_no_text_s57_has() {
    let t = tile_at(ll(40.07, -73.95), 16);
    let c = at_units(t, 2048.0, 2048.0);
    for class in ["LNDRGN", "LNDARE", "SEAARE", "BUAARE"] {
        let area = |source_cm93: bool| {
            let f = feature(
                class,
                Geometry::Area(vec![square(c, 0.0005)]),
                &[("OBJNAM", "Some Name")],
            );
            let cov = square(c, 0.01);
            let cell = if source_cm93 {
                cm93_cell(cov, vec![f])
            } else {
                s57_cell(7_500, cov, vec![f])
            };
            let req = VectorRequest {
                settings: with_text(true, true),
                ..request(t)
            };
            text_strings(&build_draw_list(&[&cell], &req, lib()))
        };
        let s57 = area(false);
        assert!(
            s57.iter().any(|s| s.contains("Some Name")),
            "{class}: S-57 has no text {s57:?}"
        );
        let cm93 = area(true);
        assert!(cm93.is_empty(), "{class}: CM93 text {cm93:?}");
    }
}

#[test]
fn cm93_tower_is_aton() {
    let t = tile_at(ll(40.07, -73.95), 16);
    let c = at_units(t, 2048.0, 2048.0);
    for class in ["TOWERS", "_slgto", "_boygn", "_bcngn", "_extgn"] {
        let attrs: &[(&str, &str)] = match class {
            "_slgto" => &[("BOYSHP", "1"), ("COLOUR", "3"), ("OBJNAM", "Aid")],
            _ => &[("OBJNAM", "Aid")],
        };
        let texts = |cm93: bool, show_names: bool| {
            let f = feature(class, Geometry::Point(c), attrs);
            let cov = square(c, 0.01);
            let cell = if cm93 {
                cm93_cell(cov, vec![f])
            } else {
                s57_cell(7_500, cov, vec![f])
            };
            let req = VectorRequest {
                settings: S52Settings {
                    show_names,
                    ..other()
                },
                ..request(t)
            };
            text_strings(&build_draw_list(&[&cell], &req, lib()))
        };
        // Only the classes with a text in the library tell the two apart.
        let s57 = texts(false, false);
        if s57.is_empty() {
            continue;
        }
        // An S-57 cell: not an aid, its name is drawn without the switch.
        assert!(s57.iter().any(|s| s == "Aid"), "{class}: {s57:?}");
        // A CM93 cell: an aid, its name needs the names switch.
        assert!(texts(true, false).is_empty(), "{class}: aid name drawn");
        assert!(
            texts(true, true).iter().any(|s| s == "Aid"),
            "{class}: no name with names on"
        );
    }
    // The two classes the library does give a text.
    let f = |class: &str| {
        feature(
            class,
            Geometry::Point(c),
            &[("BOYSHP", "1"), ("COLOUR", "3"), ("OBJNAM", "Aid")],
        )
    };
    for class in ["TOWERS", "_slgto"] {
        let cell = s57_cell(7_500, square(c, 0.01), vec![f(class)]);
        let req = VectorRequest {
            settings: other(),
            ..request(t)
        };
        let v = text_strings(&build_draw_list(&[&cell], &req, lib()));
        assert!(v.iter().any(|s| s == "Aid"), "{class} has no S-57 text");
    }
}

/// The radius, from `c`, and the width, of the red line of `list`.
fn red_arc(list: &DrawList, c: [f64; 2]) -> (f64, f32) {
    let red = colour("LITRD");
    let mut r = 0.0f64;
    let mut width = 0.0f32;
    for i in &list.items {
        if let DrawItem::Line {
            colour,
            points,
            width_px,
            ..
        } = i
            && *colour == red
        {
            for p in points {
                let (dx, dy) = (f64::from(p[0]) - c[0], f64::from(p[1]) - c[1]);
                r = r.max((dx * dx + dy * dy).sqrt());
            }
            width = width.max(*width_px);
        }
    }
    (r, width)
}

#[test]
fn cm93_light_arc_shrinks_s57_does_not() {
    let arc = |z: u8, cm93: bool, scamin: Option<u32>| {
        let t = tile_at(ll(40.07, -73.95), z);
        let c = at_units(t, 2048.0, 2048.0);
        let mut light = feature(
            "LIGHTS",
            Geometry::Point(c),
            &[("COLOUR", "3"), ("VALNMR", "20")],
        );
        light.scamin = scamin;
        let cov = square(c, 0.5);
        let cell = if cm93 {
            cm93_cell(cov, vec![light])
        } else {
            s57_cell(7_500, cov, vec![light])
        };
        let list = build_draw_list(&[&cell], &request(t), lib());
        red_arc(&list, units(c, t))
    };
    // The S-57 arc (16 mm for this light) is the same at every zoom.
    let (s17, w_s17) = arc(17, false, None);
    let r57 = s17;
    assert!(r57 > 100.0, "no arc: {r57}");
    // Zoom 10: the arc is kilometres of ground. The S-57 arc keeps its
    // size, the CM93 one is halved. Both keep their line width: the light
    // reaches 10 nm or more (issue 309).
    let (s10, _) = arc(10, false, None);
    assert!((s10 - r57).abs() < 1.0, "S-57 radius {s10}, want {r57}");
    let (c10, w_c10) = arc(10, true, None);
    assert!((c10 - r57 * 0.5).abs() < 1.0, "CM93 radius {c10}");
    assert_eq!(w_c10, w_s17, "a major light's ring got thinner");
    let (s12, w_s12) = arc(12, false, None);
    let (c12, w_c12) = arc(12, true, None);
    let scale12 = view_scale(tile_at(ll(40.07, -73.95), 12), LOGICAL_PX_PER_MM);
    let x =
        (1000.0 / (r57 / 16.0 / f64::from(LOGICAL_PX_PER_MM) / 1000.0 * scale12)).clamp(0.5, 1.0);
    assert!((s12 - r57).abs() < 1.0, "S-57 radius {s12}, want {r57}");
    assert!((c12 - r57 * x).abs() < 1.0, "CM93 radius {c12}, x {x}");
    assert!(x < 0.9, "the zoom does not test the shrink: x {x}");
    assert!(w_c12 == w_s12 && w_c12 <= (c12 / 16.0 / 5.0) as f32 + 0.01);
    // Zoom 17: under a kilometre of ground; x is 1.
    let (c17, w_c17) = arc(17, true, None);
    assert!((c17 - s17).abs() < 0.01, "CM93 radius {c17}, S-57 {s17}");
    assert_eq!(w_c17, w_s17);
    // A light with a SCAMIN keeps its size, in CM93 as in S-57.
    let (c12_scamin, _) = arc(12, true, Some(50_000_000));
    assert!((c12_scamin - r57).abs() < 1.0, "{c12_scamin}");
}

// Shared edges (issue #30): an edge two features use is stroked once, by
// the one with the higher display priority (OpenCPN s57chart.cpp:729,
// s52plib.cpp:7881, :7955, skip at :4804 and :5839).

const SHARED_AT: LatLon = LatLon {
    lat: 40.07,
    lon: -73.95,
};
const SHARED_EDGE: u32 = 7;

/// A CTNARE square (Area 2, `LS(DASH,2,TRFCD)`) whose north side, NW to
/// NE, is edge [`SHARED_EDGE`].
fn shared_area(class: &str) -> Feature {
    let ring = square(SHARED_AT, 0.004);
    let mut f = feature(class, Geometry::Area(vec![ring.clone()]), &[]);
    f.strokes = Some(vec![StrokePart {
        points: ring,
        quapos: None,
        shared: vec![EdgeSpan {
            id: SHARED_EDGE,
            first: 1,
            last: 2,
        }],
    }]);
    f
}

/// A line of `class` along the north side, edge [`SHARED_EDGE`].
fn shared_line(class: &str, attrs: &[(&str, &str)]) -> Feature {
    let ring = square(SHARED_AT, 0.004);
    let side = vec![ring[1], ring[2]];
    let mut f = feature(class, Geometry::Line(vec![side.clone()]), attrs);
    f.strokes = Some(vec![StrokePart {
        points: side,
        quapos: None,
        shared: vec![EdgeSpan {
            id: SHARED_EDGE,
            first: 0,
            last: 1,
        }],
    }]);
    f
}

/// How many `colour` lines step along the north side (either way), and
/// whether `colour` lines still draw the other three sides.
fn north_side_strokes(
    features: Vec<Feature>,
    settings: S52Settings,
    colour_token: &str,
) -> (usize, bool) {
    let t = tile_at(SHARED_AT, 14);
    let cell = hand_cell(10_000, square(SHARED_AT, 0.05), features);
    let list = build_draw_list(
        &[&cell],
        &VectorRequest {
            settings,
            ..request(t)
        },
        lib(),
    );
    let ring = square(SHARED_AT, 0.004);
    let (nw, ne, se) = (units(ring[1], t), units(ring[2], t), units(ring[3], t));
    let c = colour(colour_token);
    let mut north = 0;
    let mut east = false;
    for item in &list.items {
        let DrawItem::Line { colour, points, .. } = item else {
            continue;
        };
        if *colour != c {
            continue;
        }
        for w in points.windows(2) {
            let along = |a: [f64; 2], b: [f64; 2]| {
                (near(w[0], a, 0.5) && near(w[1], b, 0.5))
                    || (near(w[0], b, 0.5) && near(w[1], a, 0.5))
            };
            if along(nw, ne) {
                north += 1;
            }
            if along(ne, se) {
                east = true;
            }
        }
    }
    (north, east)
}

#[test]
fn shared_edge_stroked_once_by_higher_priority() {
    // NAVLNE (Point Symbol, LS(DASH,1,CHGRD)) outranks CTNARE (Area 2).
    let features = vec![shared_area("CTNARE"), shared_line("NAVLNE", &[])];
    let (ctnare_north, ctnare_east) =
        north_side_strokes(features.clone(), S52Settings::default(), "TRFCD");
    assert_eq!(ctnare_north, 0, "CTNARE strokes the shared edge");
    assert!(ctnare_east, "CTNARE lost its own edges");
    let (navlne, _) = north_side_strokes(features, S52Settings::default(), "CHGRD");
    assert_eq!(navlne, 1);
}

#[test]
fn shared_edge_of_equal_priority_drawn_by_both() {
    // As OpenCPN: an edge is skipped only for a strictly higher priority.
    let features = vec![shared_area("CTNARE"), shared_area("CTNARE")];
    let (north, _) = north_side_strokes(features, S52Settings::default(), "TRFCD");
    assert_eq!(north, 2);
}

#[test]
fn hidden_feature_does_not_take_the_shared_edge() {
    // A higher-priority feature that is not drawn (its category is off, or
    // SCAMIN hides it) leaves the edge to the one that is: the edge never
    // vanishes. RAILWY (Point Symbol) is in Other.
    let hidden_by_category = vec![shared_area("CTNARE"), shared_line("RAILWY", &[])];
    let (north, _) =
        north_side_strokes(hidden_by_category.clone(), S52Settings::default(), "TRFCD");
    assert_eq!(north, 1, "hidden by category");
    let (north, _) = north_side_strokes(hidden_by_category, other(), "TRFCD");
    assert_eq!(north, 0, "shown in Other");
    // NAVLNE with SCAMIN 1 000: hidden at z 14.
    let hidden_by_scamin = vec![
        shared_area("CTNARE"),
        shared_line("NAVLNE", &[("SCAMIN", "1000")]),
    ];
    let mut navlne = hidden_by_scamin;
    navlne[1].scamin = Some(1000);
    let (north, _) = north_side_strokes(navlne, S52Settings::default(), "TRFCD");
    assert_eq!(north, 1, "hidden by SCAMIN");
}

/// Real cells (`DHRUVA_TEST_ENC`, `<CELL>/ENC_ROOT/<CELL>/<CELL>.000`):
/// where two features share an edge and one strokes it at a higher
/// priority, the lower one's line colour is not drawn on that edge.
#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn real_cells_stroke_shared_edges_once() {
    let Ok(root) = std::env::var("DHRUVA_TEST_ENC") else {
        panic!("set DHRUVA_TEST_ENC to a folder of ENC cells");
    };
    let settings = other();
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|d| d.unwrap().path())
        .filter(|d| d.is_dir())
        .collect();
    dirs.sort();
    let mut checked = 0;
    for dir in dirs {
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let path = dir.join("ENC_ROOT").join(&name).join(format!("{name}.000"));
        if !path.exists() {
            continue;
        }
        let cache = tempfile::tempdir().unwrap();
        let cell = open_prepared(&path, cache.path()).unwrap();
        let ctx = CellContext::new(&cell);
        // Per shared edge: (priority, LS colours, has LC, the segment's
        // first two points) of each feature that strokes it.
        type Use = (u8, Vec<String>, bool, [LatLon; 2]);
        let mut uses: std::collections::HashMap<u32, Vec<Use>> = Default::default();
        for f in &cell.cell.features {
            let Some(parts) = &f.strokes else { continue };
            if parts.iter().any(|p| p.quapos.is_some()) {
                continue;
            }
            let out = dhruva_s52::portray(f, lib(), &settings, &ctx);
            let mut colours = Vec::new();
            let mut lc = false;
            let mut priority = None;
            for (i, p) in &out {
                match i {
                    dhruva_s52::Instruction::Line { colour, .. } => {
                        colours.push(colour.clone());
                        priority = Some(*p);
                    }
                    dhruva_s52::Instruction::ComplexLine { .. } => {
                        lc = true;
                        priority = Some(*p);
                    }
                    _ => {}
                }
            }
            let Some(priority) = priority else { continue };
            for part in parts {
                for e in &part.shared {
                    let i = e.first as usize;
                    let seg = [part.points[i], part.points[i + 1]];
                    uses.entry(e.id)
                        .or_default()
                        .push((priority, colours.clone(), lc, seg));
                }
            }
        }
        let mut ids: Vec<u32> = uses.keys().copied().collect();
        ids.sort_unstable();
        let mut in_cell = 0;
        for id in ids {
            let us = &uses[&id];
            let top = us.iter().map(|u| u.0).max().unwrap();
            if us.iter().any(|u| u.0 == top && u.2) {
                continue;
            }
            let top_colours: Vec<&String> = us
                .iter()
                .filter(|u| u.0 == top)
                .flat_map(|u| &u.1)
                .collect();
            let Some(low) = us
                .iter()
                .find(|u| u.0 < top && u.1.iter().any(|c| !top_colours.contains(&c)))
            else {
                continue;
            };
            let seg = low.3;
            let mid = ll(
                (seg[0].lat + seg[1].lat) / 2.0,
                (seg[0].lon + seg[1].lon) / 2.0,
            );
            let t = tile_at(mid, 16);
            let (a, b) = (units(seg[0], t), units(seg[1], t));
            let inside = |p: [f64; 2]| p.iter().all(|v| (8.0..TILE_UNITS - 8.0).contains(v));
            if !inside(a) || !inside(b) {
                continue;
            }
            let list = build_draw_list(
                &[&cell],
                &VectorRequest {
                    settings: settings.clone(),
                    ..request(t)
                },
                lib(),
            );
            let on_edge = |token: &str| {
                let c = colour(token);
                list.items.iter().any(|i| match i {
                    DrawItem::Line { colour, points, .. } if *colour == c => {
                        points.windows(2).any(|w| {
                            (near(w[0], a, 0.5) && near(w[1], b, 0.5))
                                || (near(w[0], b, 0.5) && near(w[1], a, 0.5))
                        })
                    }
                    _ => false,
                })
            };
            // The top feature may be hidden here (SCAMIN): then the edge
            // is rightly the lower one's.
            if !top_colours.iter().any(|c| on_edge(c)) {
                continue;
            }
            for c in low.1.iter().filter(|c| !top_colours.contains(c)) {
                assert!(
                    !on_edge(c),
                    "{name}: edge {id} stroked in {c} at priority {} under {top}",
                    low.0
                );
            }
            in_cell += 1;
            if in_cell >= 25 {
                break;
            }
        }
        println!("{name}: {in_cell} shared edges checked");
        checked += in_cell;
        // The safety contour never goes missing on a shared edge: where a
        // feature strokes it in DEPSC, a DEPSC line is drawn there, unless
        // a higher-priority feature takes the edge.
        let mut ids: Vec<u32> = uses
            .iter()
            .filter(|(_, us)| us.iter().any(|u| u.1.iter().any(|c| c == "DEPSC")))
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        // Edges where DEPSC loses to a higher feature in another colour.
        let lost = ids
            .iter()
            .filter(|id| {
                let us = &uses[id];
                let top = us.iter().map(|u| u.0).max().unwrap();
                !us.iter()
                    .any(|u| u.0 == top && u.1.iter().any(|c| c == "DEPSC"))
            })
            .count();
        println!(
            "{name}: {} edges with DEPSC, {lost} taken by a higher feature",
            ids.len()
        );
        let mut safety = 0;
        for id in ids {
            let us = &uses[&id];
            let top = us.iter().map(|u| u.0).max().unwrap();
            let Some(u) = us
                .iter()
                .find(|u| u.0 == top && u.1.iter().any(|c| c == "DEPSC"))
            else {
                continue;
            };
            let seg = u.3;
            let mid = ll(
                (seg[0].lat + seg[1].lat) / 2.0,
                (seg[0].lon + seg[1].lon) / 2.0,
            );
            let t = tile_at(mid, 16);
            let (a, b) = (units(seg[0], t), units(seg[1], t));
            let inside = |p: [f64; 2]| p.iter().all(|v| (8.0..TILE_UNITS - 8.0).contains(v));
            if !inside(a) || !inside(b) {
                continue;
            }
            let list = build_draw_list(
                &[&cell],
                &VectorRequest {
                    settings: settings.clone(),
                    ..request(t)
                },
                lib(),
            );
            let c = colour("DEPSC");
            let drawn = list.items.iter().any(|i| match i {
                DrawItem::Line { colour, points, .. } if *colour == c => {
                    points.windows(2).any(|w| {
                        (near(w[0], a, 0.5) && near(w[1], b, 0.5))
                            || (near(w[0], b, 0.5) && near(w[1], a, 0.5))
                    })
                }
                _ => false,
            });
            assert!(drawn, "{name}: safety contour missing on edge {id}");
            safety += 1;
            if safety >= 25 {
                break;
            }
        }
        println!("{name}: {safety} safety-contour edges checked");
    }
    assert!(checked > 0, "no shared edge to check");
}

/// Whether one disc of `list` holds the whole sprite of symbol `id` put at
/// `at`.
fn covered(list: &DrawList, id: u16, at: [f32; 2]) -> bool {
    let d = &lib().symbols()[usize::from(id)];
    let per_px = 16.0; // tile units to a logical pixel
    let px = f64::from(LOGICAL_PX_PER_MM);
    let size = [0, 1].map(|i| f64::from(d.size_mm[i]) * px * per_px);
    let from = [0, 1].map(|i| {
        f64::from(at[i]) - f64::from(d.pivot[i]) / f64::from(d.atlas_rect[i + 2]) * size[i]
    });
    clears(list).iter().any(|(r, p)| {
        p.len() == 1
            && [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
                .iter()
                .all(|(u, v)| {
                    let dx = from[0] + u * size[0] - f64::from(p[0][0]);
                    let dy = from[1] + v * size[1] - f64::from(p[0][1]);
                    dx.hypot(dy) <= f64::from(*r) * per_px
                })
    })
}

/// The clear shapes of a list: what a tint drawn over it leaves alone.
fn clears(list: &DrawList) -> Vec<(f32, Vec<[f32; 2]>)> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Clear { radius_px, points } => Some((*radius_px, points.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn dangers_say_what_a_tint_leaves_clear() {
    let c = ll(40.05, -73.95);
    let t = tile_at(c, 14);
    let line = vec![ll(40.049, -73.951), ll(40.051, -73.949)];
    let cover = square(c, 0.05);
    let list = |features: Vec<Feature>| {
        let cell = hand_cell(20_000, cover.clone(), features);
        let r = VectorRequest {
            settings: other(),
            ..request(t)
        };
        build_draw_list(&[&cell], &r, lib())
    };

    // A rock: a disc on its symbol.
    let l = list(vec![feature(
        "UWTROC",
        Geometry::Point(c),
        &[("WATLEV", "3")],
    )]);
    let marks = symbols(&l);
    assert!(!marks.is_empty());
    for (id, at) in marks {
        assert!(covered(&l, id, at), "{id} at {at:?}");
    }

    // An islet drawn as a dot on land.
    let l = list(vec![feature("LNDARE", Geometry::Point(c), &[])]);
    assert!(!symbols(&l).is_empty());
    for (id, at) in symbols(&l) {
        assert!(covered(&l, id, at), "{id} at {at:?}");
    }

    // A line obstruction: a band along it.
    let l = list(vec![feature(
        "OBSTRN",
        Geometry::Line(vec![line.clone()]),
        &[],
    )]);
    let found = clears(&l);
    assert!(
        found.iter().any(|(_, p)| p.len() >= 2
            && near(p[0], units(line[0], t), 1.0)
            && near(*p.last().unwrap(), units(line[1], t), 1.0)),
        "{found:?}"
    );

    // An area: a band round its edge.
    let ring = square(c, 0.001);
    let l = list(vec![feature(
        "WRECKS",
        Geometry::Area(vec![ring.clone()]),
        &[("VALSOU", "3")],
    )]);
    assert!(clears(&l).iter().any(|(_, p)| p.len() >= 4));

    // Foul ground: each mark of its pattern too.
    let l = list(vec![feature(
        "OBSTRN",
        Geometry::Area(vec![square(c, 0.004)]),
        &[("CATOBS", "6"), ("WATLEV", "3")],
    )]);
    let marks = pattern_marks(&l);
    assert!(!marks.is_empty());
    for (id, at) in marks {
        assert!(covered(&l, id, at), "{id} at {at:?}");
    }

    // A landmark, a coastline and a depth area are neither dangers nor
    // aids to navigation.
    let l = list(vec![
        feature("LNDMRK", Geometry::Point(c), &[("CATLMK", "17")]),
        feature("COALNE", Geometry::Line(vec![line.clone()]), &[]),
        feature(
            "DEPARE",
            Geometry::Area(vec![square(c, 0.001)]),
            &[("DRVAL1", "5"), ("DRVAL2", "10")],
        ),
    ]);
    assert!(!symbols(&l).is_empty());
    assert!(clears(&l).is_empty());

    // The list round trips.
    let l = list(vec![feature("OBSTRN", Geometry::Line(vec![line]), &[])]);
    assert_eq!(DrawList::decode(&l.encode()).unwrap(), l);
}

#[test]
fn aids_to_navigation_say_what_a_tint_leaves_clear() {
    let c = ll(40.05, -73.95);
    // Close in: topmarks are left out when zoomed out.
    let t = tile_at(c, 16);
    let cover = square(c, 0.05);
    let list = |source: CellSource, features: Vec<Feature>| {
        let mut cell = hand_cell(20_000, cover.clone(), features);
        cell.cell.source = source;
        let r = VectorRequest {
            settings: S52Settings {
                show_names: true,
                show_light_descriptions: true,
                ..other()
            },
            ..request(t)
        };
        build_draw_list(&[&cell], &r, lib())
    };

    // Marks: a disc on each symbol, none for the name.
    for (class, attrs) in [
        ("BOYCAR", &[("CATCAM", "1"), ("OBJNAM", "Nine")][..]),
        ("BCNLAT", &[("CATLAM", "1"), ("COLOUR", "3")][..]),
        ("DAYMAR", &[("TOPSHP", "1")][..]),
    ] {
        let l = list(
            CellSource::S57,
            vec![feature(class, Geometry::Point(c), attrs)],
        );
        let marks = symbols(&l);
        assert!(!marks.is_empty(), "{class}");
        assert_eq!(clears(&l).len(), marks.len(), "{class}");
        for (id, at) in marks {
            assert!(covered(&l, id, at), "{class}: {id} at {at:?}");
        }
    }

    // A topmark: whatever it draws (the simplified point style draws no
    // topmark by itself) has its disc.
    let l = list(
        CellSource::S57,
        vec![feature("TOPMAR", Geometry::Point(c), &[("TOPSHP", "1")])],
    );
    assert_eq!(clears(&l).len(), symbols(&l).len());

    // A sector light: a band no wider than each of its lines.
    let light = feature(
        "LIGHTS",
        Geometry::Point(c),
        &[("SECTR1", "0"), ("SECTR2", "90"), ("COLOUR", "3")],
    );
    let l = list(CellSource::S57, vec![light]);
    let lines = all_lines(&l);
    assert!(lines.iter().any(|(_, p)| p.len() > 2), "no arc: {lines:?}");
    assert!(lines.iter().any(|(_, p)| p.len() == 2), "no leg: {lines:?}");
    let want: Vec<(f32, Vec<[f32; 2]>)> = lines
        .iter()
        .map(|(w, p)| (w / 2.0 + 0.5, p.clone()))
        .collect();
    let bands: Vec<_> = clears(&l).into_iter().filter(|c| c.1.len() > 1).collect();
    assert_eq!(bands, want);

    // CM93's own aids, in a CM93 cell only.
    let tower = || vec![feature("TOWERS", Geometry::Point(c), &[])];
    let l = list(CellSource::Cm93, tower());
    assert_eq!(clears(&l).len(), symbols(&l).len());
    assert!(clears(&list(CellSource::S57, tower())).is_empty());
}

/// A danger drawn smaller when zoomed out keeps a hole that covers it and
/// is no bigger than that.
#[test]
fn a_clear_hole_follows_the_size_a_danger_is_drawn_at() {
    let c = ll(40.05, -73.95);
    for class in ["WRECKS", "UWTROC", "OBSTRN"] {
        let cell = hand_cell(
            20_000,
            square(c, 2.0),
            vec![feature(class, Geometry::Point(c), &[("WATLEV", "3")])],
        );
        // (tile zoom, sizes of the symbol's sprite, hole radius) at full
        // size (z14) and zoomed out above 1:160,000 (z10).
        let at_zoom = |z: u8| {
            let r = VectorRequest {
                settings: other(),
                ..request(tile_at(c, z))
            };
            let l = build_draw_list(&[&cell], &r, lib());
            let (id, at, size) = l
                .items
                .iter()
                .find_map(|i| match i {
                    DrawItem::Symbol { id, at, size, .. } => Some((*id, *at, *size)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{class} at z{z}: no symbol"));
            let discs = clears(&l);
            assert_eq!(discs.len(), 1, "{class} at z{z}");
            let d = &lib().symbols()[usize::from(id)];
            let per_px = 16.0; // tile units to a logical pixel
            let units = f64::from(LOGICAL_PX_PER_MM) * per_px * f64::from(size);
            let wh = [0, 1].map(|i| f64::from(d.size_mm[i]) * units);
            let from = [0, 1].map(|i| {
                f64::from(at[i]) - f64::from(d.pivot[i]) / f64::from(d.atlas_rect[i + 2]) * wh[i]
            });
            let (r_px, centre) = (f64::from(discs[0].0), discs[0].1[0]);
            for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let dx = from[0] + u * wh[0] - f64::from(centre[0]);
                let dy = from[1] + v * wh[1] - f64::from(centre[1]);
                assert!(dx.hypot(dy) <= r_px * per_px, "{class} at z{z}: tinted");
            }
            let tight = wh[0].hypot(wh[1]) / 2.0 / per_px;
            assert!(r_px <= tight + 1.5, "{class} at z{z}: {r_px} for {tight}");
            (size, r_px)
        };
        let (near_size, near_r) = at_zoom(14);
        let (far_size, far_r) = at_zoom(10);
        assert_eq!(near_size, 1.0, "{class}");
        assert!(far_size < 1.0, "{class}: not drawn smaller at z10");
        assert!(far_r < near_r, "{class}: {far_r} not under {near_r}");
    }
}

// ---- Raster charts far too rough for the zoom ----

/// The clip of a KAP of 1:`scale` over `ring`, too rough or not.
fn kap_clip(scale: u32, rank: u32, rough: bool, ring: Vec<LatLon>) -> RasterClip {
    RasterClip {
        scale,
        chart_scale: scale,
        rough,
        rank,
        rings: vec![ring],
    }
}

#[test]
fn a_too_rough_raster_cuts_only_cm93_cells_coarser_than_it() {
    let t = tile_at(ll(40.07, -73.95), 16);
    let at = at_units(t, 2048.0, 2048.0);
    let cell = cm93_cell(
        unit_square(t, -4000.0, -4000.0, 8000.0, 8000.0),
        vec![named_buoy(at, "Buoy")],
    );
    let all = unit_square(t, -2000.0, -2000.0, 6000.0, 6000.0);
    // Whether the CM93 buoy shows under the KAP, with the cell of level
    // scale 1:50 000.
    let shows = |scale: u32, rough: bool, kap_rank: u32, cell_rank: u32| {
        let req = VectorRequest {
            clip_out: vec![kap_clip(scale, kap_rank, rough, all.clone())],
            cell_scales: vec![50_000],
            ..named(t)
        };
        let list = build_draw_list_ranked(&[&cell], &[cell_rank], &req, lib());
        drawn_at(&list, at, t)
    };
    let max = u32::MAX;
    assert!(!shows(1_000_000, false, max, max), "not rough: KAP wins");
    assert!(shows(1_000_000, true, max, max), "rough and coarser: CM93");
    assert!(shows(50_000, true, max, max), "rough and as fine: CM93");
    assert!(!shows(20_000, true, max, max), "rough but finer: KAP");
    // A folder put above the CM93 one still wins.
    assert!(!shows(1_000_000, true, 0, 1), "rough in a folder above");
    assert!(shows(1_000_000, true, 1, 1), "rough in the same folder");
}

#[test]
fn a_pack_never_cuts_an_enc_that_lies_under_cm93() {
    let t = tile_at(ll(40.07, -73.95), 16);
    let left = at_units(t, 1000.0, 2048.0);
    let right = at_units(t, 3000.0, 2048.0);
    // A rough ENC and a finer CM93 cell, both everywhere.
    let enc = s57_cell(
        3_000_000,
        unit_square(t, -4000.0, -4000.0, 8000.0, 8000.0),
        vec![named_buoy(left, "EncL"), named_buoy(right, "EncR")],
    );
    let cm93 = cm93_cell(
        unit_square(t, -4000.0, -4000.0, 8000.0, 8000.0),
        vec![named_buoy(left, "CmL"), named_buoy(right, "CmR")],
    );
    let texts = |pack: Vec<LatLon>| {
        let req = VectorRequest {
            clip_out: vec![RasterClip {
                rank: u32::MAX,
                scale: PACK_OVER_CM93_RANK,
                chart_scale: 8_000,
                rough: false,
                rings: vec![pack],
            }],
            cell_scales: vec![3_000_000, 50_000],
            ..named(t)
        };
        let list = build_draw_list(&[&enc, &cm93], &req, lib());
        let mut got = text_strings(&list);
        got.sort();
        got
    };
    // A pack everywhere: it hides CM93, never the ENC.
    let all = unit_square(t, -2000.0, -2000.0, 6000.0, 6000.0);
    assert_eq!(texts(all), ["EncL", "EncR"]);
    // Over the right half: the finer CM93 hides the ENC on the left only.
    let half = unit_square(t, 2048.0, -2000.0, 6000.0, 6000.0);
    assert_eq!(texts(half), ["CmL", "EncR"]);
    // A pack in one corner cuts the ENC nowhere.
    let corner = unit_square(t, 3500.0, 3500.0, 6000.0, 6000.0);
    assert_eq!(texts(corner), ["CmL", "CmR"]);
}
