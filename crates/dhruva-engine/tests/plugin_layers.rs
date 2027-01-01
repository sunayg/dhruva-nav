// SPDX-License-Identifier: GPL-3.0-or-later
//! Plugin vector layers drawn by the engine (plan Task 14). A fake host plays
//! the plugin host; the plugin clock is a test clock, so the one-a-second
//! rule takes no real time.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;
#[path = "support/layers_rig.rs"]
mod rig;

use std::sync::{Arc, Mutex};

use dhruva_core::ColourMode;
use dhruva_core::LatLon as GeoLatLon;
use dhruva_engine::PluginStore;
use dhruva_engine::plugins::{PanelPick, PluginPlace, PluginState};
use dhruva_plugin_protocol::*;
use dhruva_s52::drawlist::{DrawItem, DrawList, LineKind};
use fake_host::FakeHost;
use rig::*;

// ---------------------------------------------------------------- tiles

#[test]
fn layer_tiles_contain_features_in_that_tile_only() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let z = 6;
    r.set_layer(&h, A, RING, vec![dot(10.0, 10.0), dot(-40.0, 100.0)])
        .unwrap();
    assert_eq!(r.features(A, RING), Some(2));
    let (ax, ay, _, _) = tile_at(10.0, 10.0, z);
    let (bx, by, _, _) = tile_at(-40.0, 100.0, z);
    let a = r
        .tile(A, RING, z, ax, ay)
        .expect("a tile with the first dot");
    let b = r
        .tile(A, RING, z, bx, by)
        .expect("a tile with the second dot");
    // One dot each: a filled shape of triangles over its outline.
    assert_eq!(triangles(&a).len(), 2, "{a:?}");
    assert_eq!(triangles(&b).len(), 2);
    // The colour id is the role's place in the palette: primary is 0.
    assert_eq!(triangles(&a)[1].0, 0);
    // A tile with nothing in it has no list.
    assert!(r.tile(A, RING, z, 0, 0).is_none());
    // A layer that is not there has none either.
    assert!(r.tile(A, "other", z, ax, ay).is_none());
    assert!(r.tile("org.nobody", RING, z, ax, ay).is_none());
    // A tile off the world is an error, not a panic.
    assert!(r.engine.plugin_layer_tile(A, RING, 3, 99, 0, PPM).is_err());
}

#[test]
fn area_alpha_capped_day_and_night() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(
        &h,
        A,
        RING,
        vec![area(20.0, 20.0, 0.5, 255), area(30.0, 30.0, 0.5, 100)],
    )
    .unwrap();
    let alphas = |mode: ColourModeKind, z: u8, lat: f64, lon: f64| {
        r.engine.plugin_set_colour_mode(mode);
        let (x, y, _, _) = tile_at(lat, lon, z);
        let l = r.tile(A, RING, z, x, y).expect("a tile");
        triangles(&l).into_iter().map(|t| t.1).collect::<Vec<_>>()
    };
    // Opaque asked for: Day and Dusk give 50%, Night 35%.
    assert_eq!(alphas(ColourModeKind::Day, 5, 20.0, 20.0), vec![128]);
    assert_eq!(alphas(ColourModeKind::Dusk, 5, 20.0, 20.0), vec![128]);
    assert_eq!(alphas(ColourModeKind::Night, 5, 20.0, 20.0), vec![89]);
    // Less than the cap is kept as asked.
    assert_eq!(alphas(ColourModeKind::Day, 5, 30.0, 30.0), vec![100]);
    assert_eq!(alphas(ColourModeKind::Night, 5, 30.0, 30.0), vec![89]);
}

#[test]
fn user_opacity_applied() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![area(20.0, 20.0, 0.5, 255)])
        .unwrap();
    r.engine.plugin_set_colour_mode(ColourModeKind::Day);
    let (x, y, _, _) = tile_at(20.0, 20.0, 5);
    let alpha = |r: &Rig| triangles(&r.tile(A, RING, 5, x, y).unwrap())[0].1;
    assert_eq!(alpha(&r), 128);
    r.engine.set_plugin_layer(A, RING, true, 0.5).unwrap();
    assert_eq!(alpha(&r), 64);
    r.engine.set_plugin_layer(A, RING, true, 0.1).unwrap();
    assert_eq!(alpha(&r), 13);
    let info = r.layer(A, RING).unwrap();
    assert!(info.on && (info.opacity - 0.1).abs() < 1e-6);
    // Off: nothing is drawn. Out of range or unknown is an error.
    r.engine.set_plugin_layer(A, RING, false, 0.5).unwrap();
    assert!(r.tile(A, RING, 5, x, y).is_none());
    assert!(!r.layer(A, RING).unwrap().on);
    for bad in [0.05, 1.5, f32::NAN] {
        assert!(r.engine.set_plugin_layer(A, RING, true, bad).is_err());
    }
    assert!(r.engine.set_plugin_layer(A, "nope", true, 1.0).is_err());
    // The choice is kept by the engine.
    let store = PluginStore::open(&r.data()).unwrap();
    assert!(!store.layer_pref(A, RING).on);
}

#[test]
fn night_palette_has_no_white_or_blue() {
    let r = Rig::new(vec![]);
    let night = r.engine.plugin_palette(ColourMode::Night);
    assert_eq!(night.len(), 16 * 4, "sixteen roles, RGBA");
    for (i, c) in night.chunks(4).enumerate() {
        assert!(c[0] <= 230, "role {i}: red {} is too bright", c[0]);
        assert!(c[1] <= c[0] / 4 && c[2] <= c[0] / 4, "role {i}: {c:?}");
        assert_eq!(c[3], 255);
    }
    let day = r.engine.plugin_palette(ColourMode::Day);
    let dusk = r.engine.plugin_palette(ColourMode::Dusk);
    assert_eq!(day.len(), 64);
    assert_eq!(dusk.len(), 64);
    assert_ne!(day, night);
    // Primary is the app's accent in Day.
    assert_eq!(&day[0..3], &[0x0B, 0x3D, 0x91]);
}

#[test]
fn layer_update_never_touches_chart_cache() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // A chart tile in the chart's own cache.
    let before = r.engine.vector_tile(2, 1, 1, PPM).unwrap();
    let cached = r.engine.cached_vector_tiles();
    assert!(cached >= 1, "the chart tile is cached");
    let (x, y, _, _) = tile_at(10.0, 10.0, 4);
    for i in 0..100u32 {
        r.set_layer(&h, A, RING, vec![dot(10.0 + f64::from(i) * 1e-4, 10.0)])
            .unwrap();
        r.advance_ms(1000);
        // Each version is drawn, which fills the plugin cache, not the
        // chart's.
        assert!(r.tile(A, RING, 4, x, y).is_some());
        assert_eq!(r.engine.cached_vector_tiles(), cached, "update {i}");
    }
    let after = r.engine.vector_tile(2, 1, 1, PPM).unwrap();
    assert_eq!(before, after);
    assert_eq!(r.engine.cached_vector_tiles(), cached);
}

#[test]
fn layer_updates_limited_to_one_per_second() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let rx = r.engine.subscribe();
    let n = |k: usize| (0..k).map(|i| dot(1.0 + i as f64, 1.0)).collect::<Vec<_>>();
    // The first goes at once; the next two come inside the second and are
    // held, and every one is answered "done".
    assert_eq!(r.set_layer(&h, A, RING, n(1)), Ok(Reply::Done));
    assert_eq!(r.features(A, RING), Some(1));
    assert_eq!(r.set_layer(&h, A, RING, n(2)), Ok(Reply::Done));
    assert_eq!(r.set_layer(&h, A, RING, n(3)), Ok(Reply::Done));
    r.advance_ms(999);
    assert_eq!(r.features(A, RING), Some(1), "still the first");
    assert_eq!(changed(&rx), 1);
    // A second after the first, the latest is applied, with no other
    // message to wake anything.
    r.advance_ms(1);
    wait_until("the held layer applies", || r.features(A, RING) == Some(3));
    assert_eq!(changed(&rx), 1, "one change for the two held updates");
    // Nothing held: the next goes at once.
    r.advance_ms(1000);
    assert_eq!(r.set_layer(&h, A, RING, n(4)), Ok(Reply::Done));
    assert_eq!(r.features(A, RING), Some(4));
    // A removal is not held.
    assert_eq!(
        r.ask(&h, A, Request::RemoveLayer(RING.into())),
        Ok(Reply::Done)
    );
    assert_eq!(r.features(A, RING), None);
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn headless_tile_includes_plugin_layer() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let z = 5;
    let (x, y, px, py) = tile_at(20.0, 20.5, z);
    let base_vectors = r
        .engine
        .render_tile_with_vectors(z, x, y, ColourMode::Day, PPM)
        .unwrap();
    // A wide line along 20 N from 20 E to 21 E: its middle is under (px, py).
    r.set_layer(
        &h,
        A,
        RING,
        vec![line(vec![pt(20.0, 20.0), pt(20.0, 21.0)], 3.0)],
    )
    .unwrap();
    let with = r
        .engine
        .render_tile_with_plugin_layers(z, x, y, ColourMode::Day, PPM)
        .unwrap();
    let canvas = tiny_skia::Pixmap::decode_png(&with).unwrap();
    let c = canvas.pixel(px as u32, py as u32).unwrap();
    assert_eq!(
        [c.red(), c.green(), c.blue(), c.alpha()],
        [0x0B, 0x3D, 0x91, 255],
        "the primary colour of Day under the line"
    );
    // The chart's own path does not know about the layer.
    let again = r
        .engine
        .render_tile_with_vectors(z, x, y, ColourMode::Day, PPM)
        .unwrap();
    assert_eq!(again, base_vectors);
    assert_ne!(with, base_vectors);
    // Night: the same place is red on black, not the Day colour.
    let night = r
        .engine
        .render_tile_with_plugin_layers(z, x, y, ColourMode::Night, PPM)
        .unwrap();
    let n = tiny_skia::Pixmap::decode_png(&night)
        .unwrap()
        .pixel(px as u32, py as u32)
        .unwrap();
    assert_eq!([n.red(), n.green(), n.blue()], [176, 0, 0]);
    // A layer switched off is not drawn.
    r.engine.set_plugin_layer(A, RING, false, 1.0).unwrap();
    let off = r
        .engine
        .render_tile_with_plugin_layers(z, x, y, ColourMode::Day, PPM)
        .unwrap();
    assert_eq!(off, base_vectors);
}

#[test]
fn stopped_plugin_layer_kept_and_marked() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![dot(10.0, 10.0)]).unwrap();
    r.set_layer(&h, B, RING, vec![dot(10.0, 10.0)]).unwrap();
    assert!(!r.layer(A, RING).unwrap().stopped);
    // A fault stops A: its layer stays, marked.
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "boom".into(),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    let a = r.layer(A, RING).expect("still listed");
    assert!(a.stopped);
    assert_eq!(a.name, "Ring");
    assert_eq!(r.features(A, RING), Some(1));
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    assert!(r.tile(A, RING, 6, x, y).is_some(), "still drawn");
    assert!(!r.layer(B, RING).unwrap().stopped);
}

/// Its page is the only place left to hide what a stopped plugin drew: the
/// app must be told, or the tiles it holds stay on the chart.
#[test]
fn switching_off_a_stopped_plugin_hides_its_layer_and_tells_the_app() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![dot(10.0, 10.0)]).unwrap();
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "boom".into(),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    let rx = r.engine.subscribe();
    r.engine.set_plugin_shown(A, false).unwrap();
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    assert!(r.tile(A, RING, 6, x, y).is_none(), "hidden");
    wait_until("the app is told", || changed(&rx) > 0);
}

#[test]
fn turned_off_plugin_layer_removed() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![dot(10.0, 10.0)]).unwrap();
    r.set_layer(&h, B, RING, vec![dot(10.0, 10.0)]).unwrap();
    let rx = r.engine.subscribe();
    r.engine.plugin_set_on(A, false).unwrap();
    r.engine.plugins_barrier();
    assert_eq!(r.state(A), Some(PluginState::Off));
    assert!(r.layer(A, RING).is_none());
    assert_eq!(r.features(A, RING), None);
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    assert!(r.tile(A, RING, 6, x, y).is_none());
    assert!(changed(&rx) >= 1, "the app is told the layer is gone");
    // B is not touched.
    assert!(r.layer(B, RING).is_some());
    assert!(r.tile(B, RING, 6, x, y).is_some());
    // Removing a plugin drops its layers too.
    r.engine.plugin_remove(B).unwrap();
    r.engine.plugins_barrier();
    assert!(r.layer(B, RING).is_none());
}

#[test]
fn tile_over_budget_returns_none() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(
        &h,
        A,
        RING,
        (0..2000)
            .map(|i| dot(10.0, 10.0 + f64::from(i) * 1e-4))
            .collect(),
    )
    .unwrap();
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    // A real budget, spent inside the tile: 2,000 features at 0.5 ms.
    r.engine.plugin_set_tile_budget_ms(100);
    r.engine.plugin_set_tile_feature_delay_us(500);
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    assert_eq!(
        r.engine.plugin_layer_tile(A, RING, 6, x, y, PPM).unwrap(),
        None,
        "over budget is no list, not an error"
    );
    // The answer is not kept: with time to spare, the same tile is drawn.
    r.engine.plugin_set_tile_feature_delay_us(0);
    r.engine.plugin_set_tile_budget_ms(60_000);
    assert!(r.tile(A, RING, 6, x, y).is_some());
    // The engine and the plugin go on as before.
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.state(A), Some(PluginState::Running));
}

// ------------------------------------------------------- hostile content

#[test]
fn bad_feature_dropped_and_counted() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let bad_line = |p: LatLon| line(vec![pt(1.0, 1.0), p], 0.3);
    let features = vec![
        dot(10.0, 10.0),
        dot(11.0, 11.0),
        dot(12.0, 12.0),
        line(vec![pt(1.0, 1.0), pt(2.0, 2.0)], 0.3),
        // Bad: NaN, infinity, off the globe, empty, one point, NaN width.
        dot(f64::NAN, 5.0),
        bad_line(pt(f64::INFINITY, 0.0)),
        bad_line(pt(0.0, 181.0)),
        line(vec![], 0.3),
    ];
    assert_eq!(r.set_layer(&h, A, RING, features), Ok(Reply::Done));
    let s = r.engine.plugin_layer_stats(A, RING).unwrap();
    assert_eq!((s.features, s.dropped), (4, 4));
    // Neither the host nor the plugin is punished.
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
    // The good ones are drawn.
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    assert!(r.tile(A, RING, 6, x, y).is_some());
    // Most of a layer bad: refused without a strike, the old one stays.
    r.advance_ms(1000);
    let mostly_bad = vec![
        dot(1.0, 1.0),
        dot(f64::NAN, 1.0),
        dot(f64::NAN, 2.0),
        dot(91.0, 2.0),
    ];
    assert!(matches!(
        r.set_layer(&h, A, RING, mostly_bad),
        Err(HostError::InvalidInput(_))
    ));
    assert_eq!(r.strikes(A), 0);
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(4), "the old layer stays");
    assert_eq!(r.launcher.kills(), 0);
    // A width of NaN, or a rotation of infinity, is a bad feature too.
    let mut f = line(vec![pt(1.0, 1.0), pt(2.0, 2.0)], f32::NAN);
    let g = Feature {
        geometry: Geometry::Point {
            at: pt(1.0, 1.0),
            symbol: Symbol::S52("BOYCAN01".into()),
            rotation_deg: f32::INFINITY,
            label: None,
        },
        ..dot(1.0, 1.0)
    };
    f.id = Some("w".into());
    r.set_layer(&h, A, RING, vec![dot(5.0, 5.0), dot(6.0, 6.0), f, g])
        .unwrap();
    let s = r.engine.plugin_layer_stats(A, RING).unwrap();
    assert_eq!((s.features, s.dropped), (2, 2));
}

fn s52_point(lat: f64, lon: f64, name: &str) -> Feature {
    Feature {
        geometry: Geometry::Point {
            at: pt(lat, lon),
            symbol: Symbol::S52(name.into()),
            rotation_deg: 0.0,
            label: None,
        },
        ..dot(lat, lon)
    }
}

#[test]
fn an_s52_symbol_is_found_by_name_and_an_unknown_name_is_a_dot() {
    use dhruva_s52::drawlist::DrawItem;
    let lib = dhruva_s52::Library::builtin();
    let want = lib.symbol("BOYCAN01").expect("a real S-52 symbol").id;
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(
        &h,
        A,
        RING,
        vec![
            s52_point(10.0, 10.0, "BOYCAN01"),
            // Not in the library, too long, and not text a symbol could be.
            s52_point(20.0, 20.0, "NOSUCH01"),
            s52_point(30.0, 30.0, &"X".repeat(5000)),
            s52_point(40.0, 40.0, ""),
        ],
    )
    .unwrap();
    let s = r.engine.plugin_layer_stats(A, RING).unwrap();
    assert_eq!((s.features, s.dropped), (4, 0), "drawn, not dropped");
    assert_eq!(r.engine.plugin_layer_symbol_fallbacks(), 3, "counted");
    assert_eq!(r.strikes(A), 0, "not a strike");
    assert_eq!(r.launcher.kills(), 0);
    let z = 6;
    let (x, y, _, _) = tile_at(10.0, 10.0, z);
    let l = r.tile(A, RING, z, x, y).unwrap();
    assert!(
        l.items
            .iter()
            .any(|i| matches!(i, DrawItem::Symbol { id, .. } if *id == want)),
        "{l:?}"
    );
    for (lat, lon) in [(20.0, 20.0), (30.0, 30.0), (40.0, 40.0)] {
        let (x, y, _, _) = tile_at(lat, lon, z);
        let l = r.tile(A, RING, z, x, y).unwrap();
        assert_eq!(triangles(&l).len(), 2, "the plugin's dot instead: {l:?}");
        assert!(!l.items.iter().any(|i| matches!(i, DrawItem::Symbol { .. })));
    }
}

#[test]
fn polar_and_extreme_coordinates_never_panic() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(
        &h,
        A,
        RING,
        vec![
            dot(90.0, 0.0),
            dot(-90.0, 180.0),
            line(vec![pt(89.9, -180.0), pt(-89.9, 180.0)], 1.0),
            area(89.0, 0.0, 1.0, 255),
            Feature {
                geometry: Geometry::Polygon {
                    points: vec![
                        pt(90.0, -180.0),
                        pt(90.0, 180.0),
                        pt(-90.0, 180.0),
                        pt(-90.0, -180.0),
                    ],
                    width_mm: 0.3,
                    style: LineStyle::Dash,
                    fill_alpha: 255,
                },
                ..dot(0.0, 0.0)
            },
        ],
    )
    .unwrap();
    for z in [0u8, 1, 2, 8, 12, 18, 22] {
        for (x, y) in [
            (0u32, 0u32),
            ((1 << z) - 1, 0),
            (0, (1 << z) - 1),
            ((1 << z) - 1, (1 << z) - 1),
        ] {
            let _ = r.engine.plugin_layer_tile(A, RING, z, x, y, PPM).unwrap();
        }
    }
    assert_eq!(r.state(A), Some(PluginState::Running));
}

#[test]
fn antimeridian_polyline_tiles_on_both_sides() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // From 179 E to 179 W: a short line over the date line, not one
    // across the whole world.
    r.set_layer(
        &h,
        A,
        RING,
        vec![line(vec![pt(0.0, 179.0), pt(0.0, -179.0)], 1.0)],
    )
    .unwrap();
    let z = 3;
    let east = r
        .tile(A, RING, z, 7, 3)
        .or_else(|| r.tile(A, RING, z, 7, 4));
    let west = r
        .tile(A, RING, z, 0, 3)
        .or_else(|| r.tile(A, RING, z, 0, 4));
    let (east, west) = (east.expect("the east end"), west.expect("the west end"));
    for (name, l) in [("east", &east), ("west", &west)] {
        let ls = lines(l);
        assert_eq!(ls.len(), 1, "{name}: one piece");
        // About 2 degrees of 360 is 0.6% of 2048 px: a few pixels, which
        // is under 100 units a tile, not thousands.
        let xs = ls[0].iter().map(|p| p[0]);
        let (lo, hi) = xs.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        assert!(hi - lo < 600.0, "{name}: {lo}..{hi}");
    }
    // The tiles in between have nothing.
    for x in 1..7 {
        assert!(r.tile(A, RING, z, x, 3).is_none(), "tile {x}");
        assert!(r.tile(A, RING, z, x, 4).is_none(), "tile {x}");
    }
    // An area across the date line is filled on both sides too.
    r.advance_ms(1000);
    r.set_layer(
        &h,
        A,
        RING,
        vec![Feature {
            geometry: Geometry::Polygon {
                points: vec![
                    pt(-2.0, 178.0),
                    pt(-2.0, -178.0),
                    pt(2.0, -178.0),
                    pt(2.0, 178.0),
                ],
                width_mm: 0.3,
                style: LineStyle::Solid,
                fill_alpha: 100,
            },
            ..dot(0.0, 0.0)
        }],
    )
    .unwrap();
    let both = |x: u32| {
        [3u32, 4]
            .iter()
            .filter_map(|y| r.tile(A, RING, z, x, *y))
            .any(|l| !triangles(&l).is_empty())
    };
    assert!(both(7) && both(0));
    assert!(!both(3));
}

#[test]
fn labels_and_names_are_plain_text() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Wind\u{0}\u{202E}\nmap")]);
    let name = r.layer(A, RING).unwrap().name;
    assert!(
        !name.chars().any(|c| c.is_control() || c == '\u{202E}'),
        "{name:?}"
    );
    let long = format!("a\u{202E}b\n{}", "x".repeat(300));
    r.set_layer(&h, A, RING, vec![labelled(10.0, 10.0, &long)])
        .unwrap();
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    let l = r.tile(A, RING, 6, x, y).unwrap();
    let t = texts(&l);
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].chars().count(), 100);
    assert!(t[0].starts_with("a b "), "{:?}", t[0]);
    assert!(!t[0].chars().any(|c| c.is_control() || c == '\u{202E}'));
}

// ------------------------------------------------------------ caps, parts

#[test]
fn huge_layer_is_refused_and_struck() {
    // The `bad/huge-layer` plugin publishes 300,000 point features. The host
    // refuses that before it is sent (host tests: `over_cap_layer_is_refused_in_the_host`);
    // a host that sends the same layer in parts is refused by the engine at
    // the part that goes over 200,000, and the plugin is struck.
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![dot(1.0, 1.0)]).unwrap();
    let mut refused = None;
    for seq in 0..15u32 {
        match r.part(&h, A, RING, seq, dots(20_000, f64::from(seq))) {
            Ok(_) => {}
            Err(e) => {
                refused = Some((seq, e));
                break;
            }
        }
    }
    let (seq, e) = refused.expect("refused");
    assert_eq!(seq, 10, "at the part that goes past 200,000 features");
    assert_eq!(e, HostError::TooLarge);
    assert_eq!(r.strikes(A), 1);
    assert_eq!(r.launcher.kills(), 0, "the host is not blamed");
    // What was staged is gone, and so is any hope of a commit.
    assert!(r.commit(&h, A, RING, 10).is_err());
    assert!(r.engine.plugin_layer_bytes() > 0, "the old layer is held");
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(1), "the old layer stays");
}

#[test]
fn over_cap_layer_is_refused_and_old_one_kept() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![dot(1.0, 1.0), dot(2.0, 2.0)])
        .unwrap();
    let old_bytes = r.engine.plugin_layer_bytes();
    // 33 parts of about 1 MiB of long polylines go past 32 MiB encoded.
    let long = || {
        line(
            (0..10_000)
                .map(|i| pt(f64::from(i % 80), f64::from(i % 170)))
                .collect(),
            0.3,
        )
    };
    let per_part = 6; // 6 x 160 KB, under the part cap
    let mut refused = None;
    for seq in 0..40u32 {
        match r.part(&h, A, RING, seq, (0..per_part).map(|_| long()).collect()) {
            Ok(_) => {}
            Err(e) => {
                refused = Some((seq, e));
                break;
            }
        }
    }
    let (seq, e) = refused.expect("refused before 40 parts");
    assert!((30..=36).contains(&seq), "refused at part {seq}");
    assert_eq!(e, HostError::TooLarge);
    assert_eq!(r.strikes(A), 1);
    // The staged parts were freed; the old layer is untouched.
    assert_eq!(r.engine.plugin_layer_bytes(), old_bytes);
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(2));
}

#[test]
fn layer_parts_apply_only_at_commit() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let rx = r.engine.subscribe();
    r.set_layer(&h, A, RING, vec![dot(1.0, 1.0)]).unwrap();
    r.advance_ms(1000);
    let _ = changed(&rx);
    assert_eq!(r.part(&h, A, RING, 0, dots(10, 0.0)), Ok(Reply::Done));
    assert_eq!(r.part(&h, A, RING, 1, dots(5, 1.0)), Ok(Reply::Done));
    // Staged data counts against the engine's plugin data.
    assert!(r.engine.plugin_layer_bytes() > 0);
    // Nothing shows until the commit: the old layer is the one served.
    assert_eq!(r.features(A, RING), Some(1));
    assert_eq!(changed(&rx), 0);
    assert_eq!(r.commit(&h, A, RING, 2), Ok(Reply::Done));
    assert_eq!(r.features(A, RING), Some(15));
    assert_eq!(changed(&rx), 1);
    // Staging is gone: a second commit has nothing to commit.
    assert!(r.commit(&h, A, RING, 2).is_err());
    // Starting again at part 0 drops what was half sent.
    r.advance_ms(1000);
    r.part(&h, A, RING, 0, dots(7, 0.0)).unwrap();
    r.part(&h, A, RING, 1, dots(7, 1.0)).unwrap();
    r.part(&h, A, RING, 0, dots(3, 2.0)).unwrap();
    r.commit(&h, A, RING, 1).unwrap();
    assert_eq!(r.features(A, RING), Some(3));
    // The wrong number of parts, a gap, or a layer that was not offered:
    // refused, nothing applied, no strike.
    r.advance_ms(1000);
    r.part(&h, A, RING, 0, dots(4, 0.0)).unwrap();
    assert!(matches!(
        r.part(&h, A, RING, 2, dots(4, 0.0)),
        Err(HostError::InvalidInput(_))
    ));
    assert!(
        r.commit(&h, A, RING, 1).is_err(),
        "the gap dropped the staging"
    );
    r.part(&h, A, RING, 0, dots(4, 0.0)).unwrap();
    assert!(matches!(
        r.commit(&h, A, RING, 2),
        Err(HostError::InvalidInput(_))
    ));
    assert!(matches!(
        r.part(&h, A, "other", 0, dots(1, 0.0)),
        Err(HostError::InvalidInput(_))
    ));
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(3));
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn half_sent_layer_is_dropped_if_the_plugin_stops() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.part(&h, A, RING, 0, dots(100, 0.0)).unwrap();
    assert!(r.engine.plugin_layer_bytes() > 0);
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: String::new(),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    r.engine.plugins_barrier();
    assert_eq!(r.engine.plugin_layer_bytes(), 0, "the half layer is gone");
    assert_eq!(r.features(A, RING), None);
}

#[test]
fn parts_sent_during_init_are_staged_and_the_commit_waits_for_loaded() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.hosts.recv_timeout(WAIT).expect("a host");
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .unwrap();
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    // Far more than the 4 MiB a plugin may have held while loading.
    for seq in 0..8u32 {
        assert_eq!(
            r.part(&h, A, RING, seq, dots(20_000, f64::from(seq))),
            Ok(Reply::Done)
        );
    }
    assert_eq!(
        r.commit(&h, A, RING, 8),
        Ok(Reply::Done),
        "an answer at once"
    );
    assert_eq!(r.features(A, RING), None, "not shown before Loaded");
    h.send(&FromHost::Loaded {
        plugin,
        offers: offers_layers(&[(RING, "Ring")]),
        compiled: None,
    });
    wait_until("running", || r.state(A) == Some(PluginState::Running));
    wait_until("applied", || r.features(A, RING) == Some(160_000));
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn parts_of_a_layer_never_offered_are_dropped_at_loaded() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.hosts.recv_timeout(WAIT).expect("a host");
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .unwrap();
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    r.part(&h, A, "ghost", 0, dots(1000, 0.0)).unwrap();
    r.commit(&h, A, "ghost", 1).unwrap();
    h.send(&FromHost::Loaded {
        plugin,
        offers: offers_layers(&[(RING, "Ring")]),
        compiled: None,
    });
    wait_until("running", || r.state(A) == Some(PluginState::Running));
    r.engine.plugins_barrier();
    assert_eq!(r.engine.plugin_layer_bytes(), 0);
    assert!(r.layer(A, "ghost").is_none());
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn data_cap_of_all_plugins_refuses_without_a_strike() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, dots(1000, 0.0)).unwrap();
    let held = r.engine.plugin_layer_bytes();
    assert!(held > 0);
    // Room for what A holds and a little more, but not for B's layer too.
    r.engine.plugin_set_data_cap(held + held / 4);
    let e = r.set_layer(&h, B, RING, dots(1000, 0.0)).unwrap_err();
    assert!(matches!(e, HostError::Unavailable(_)), "{e:?}");
    assert_eq!(r.strikes(B), 0, "it is not B's fault alone");
    assert_eq!(r.features(B, RING), None);
    // A replacing its own layer with a smaller one still works.
    r.advance_ms(1000);
    r.set_layer(&h, A, RING, dots(100, 0.0)).unwrap();
    assert_eq!(r.features(A, RING), Some(100));
    // And B fits now.
    r.engine.plugin_set_data_cap(held * 2);
    r.set_layer(&h, B, RING, dots(500, 0.0)).unwrap();
    assert_eq!(r.features(B, RING), Some(500));
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn layer_the_plugin_did_not_offer_is_an_error_only() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    assert!(matches!(
        r.set_layer(&h, A, "other", vec![dot(1.0, 1.0)]),
        Err(HostError::InvalidInput(_))
    ));
    assert!(matches!(
        r.ask(&h, A, Request::RemoveLayer("other".into())),
        Err(HostError::InvalidInput(_))
    ));
    assert_eq!(r.strikes(A), 0);
}

// ------------------------------------------------------------ fix round 1

#[test]
fn self_crossing_star_tile_stays_in_budget() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![star(10_000, 4999, 20.0, 20.0, 2.0)])
        .unwrap();
    let (x, y, _, _) = tile_at(20.0, 20.0, 5);
    let l = r.tile(A, RING, 5, x, y).expect("the outline is drawn");
    // No fill is tried (nothing to wait for): the time is in `plugin_perf`.
    assert!(
        triangles(&l).is_empty(),
        "too complex to fill: outline only"
    );
    assert!(!lines(&l).is_empty());
    assert!(r.engine.plugin_layer_fills_skipped() >= 1, "counted");
    assert_eq!(r.state(A), Some(PluginState::Running));
}

#[test]
fn a_thousand_vertex_star_is_filled_or_left_to_its_outline() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![star(1000, 499, 20.0, 20.0, 2.0)])
        .unwrap();
    let (x, y, _, _) = tile_at(20.0, 20.0, 5);
    let l = r.tile(A, RING, 5, x, y).expect("a tile");
    // Either filled, or counted as left to its outline: never left out.
    assert!(!triangles(&l).is_empty() || r.engine.plugin_layer_fills_skipped() >= 1);
    assert!(!lines(&l).is_empty());
}

#[test]
fn tile_output_is_capped() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // 400 zig-zag lines of 1,000 points, all inside one tile: over 3 MB of
    // list, though the layer itself is well under the cap.
    let zig = |k: usize| {
        let pts = (0..1000)
            .map(|i| {
                pt(
                    8.0 + (k % 10) as f64 * 0.1 + (i % 2) as f64 * 0.05,
                    8.0 + i as f64 * 0.005,
                )
            })
            .collect();
        line(pts, 0.3)
    };
    let big: Vec<_> = (0..400).map(zig).collect();
    for (k, chunk) in big.chunks(40).enumerate() {
        r.part(&h, A, RING, k as u32, chunk.to_vec()).unwrap();
    }
    r.commit(&h, A, RING, 10).unwrap();
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    let (x, y, _, _) = tile_at(10.0, 10.0, 4);
    assert_eq!(
        r.engine.plugin_layer_tile(A, RING, 4, x, y, PPM).unwrap(),
        None
    );
    assert!(
        sink.lock().unwrap().iter().any(|l| l.contains("too large")),
        "{:?}",
        sink.lock().unwrap()
    );
    // A layer with few features in the same place still draws.
    r.advance_ms(1000);
    r.set_layer(&h, A, RING, dots(100, 10.0)).unwrap();
    assert!(r.tile(A, RING, 4, x, y).is_some());
}

#[test]
fn slow_tile_stops_at_the_budget_inside_the_feature_loop() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, dots(3000, 10.0)).unwrap();
    // 3,000 features at 1 ms is 3 s of work; the budget is 100 ms.
    r.engine.plugin_set_tile_feature_delay_us(1000);
    r.engine.plugin_set_tile_budget_ms(100);
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    // `None` is the budget hit inside the feature loop: with no check there
    // the tile would be made, after all 3,000 delays. (How soon it gives up
    // is in `plugin_perf`.)
    assert_eq!(
        r.engine.plugin_layer_tile(A, RING, 6, x, y, PPM).unwrap(),
        None
    );
    r.engine.plugin_set_tile_feature_delay_us(0);
    r.engine.plugin_set_tile_budget_ms(60_000);
    assert!(r.tile(A, RING, 6, x, y).is_some());
}

#[test]
fn the_index_is_counted_in_the_layer_and_the_cap() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // Two points 8 x 8 degrees apart: about 50 zoom-8 buckets each.
    let wide = |i: usize| line(vec![pt(0.0, i as f64 * 1e-6), pt(8.0, 10.0)], 0.3);
    let n = 1000;
    let feats = || (0..n).map(wide).collect::<Vec<_>>();
    r.set_layer(&h, A, RING, feats()).unwrap();
    let bytes = r.engine.plugin_layer_stats(A, RING).unwrap().bytes;
    // Each feature is about 150 bytes without its index, and at least 40
    // index entries of 8 bytes more with it.
    assert!(bytes >= n * 450, "{bytes} bytes for {n} lines");
    // A cap that fits the features alone refuses the layer.
    r.advance_ms(1000);
    r.engine.plugin_set_data_cap(bytes - bytes / 3);
    assert!(matches!(
        r.set_layer(&h, A, RING, feats()),
        Err(HostError::Unavailable(_))
    ));
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn set_layer_and_a_parted_layer_during_init_both_apply() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.hosts.recv_timeout(WAIT).expect("a host");
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .unwrap();
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    r.set_layer(&h, A, "small", vec![dot(1.0, 1.0), dot(2.0, 2.0)])
        .unwrap();
    for seq in 0..3u32 {
        r.part(&h, A, "big", seq, dots(10, f64::from(seq))).unwrap();
    }
    r.commit(&h, A, "big", 3).unwrap();
    // The same layer set small, then in parts: the later one wins.
    r.set_layer(&h, A, "both", vec![dot(1.0, 1.0)]).unwrap();
    r.part(&h, A, "both", 0, dots(7, 0.0)).unwrap();
    r.part(&h, A, "both", 1, dots(7, 1.0)).unwrap();
    r.commit(&h, A, "both", 2).unwrap();
    // Two parted layers in a row on one name: each commit takes its own.
    r.part(&h, A, "twice", 0, dots(4, 0.0)).unwrap();
    r.commit(&h, A, "twice", 1).unwrap();
    r.part(&h, A, "twice", 0, dots(9, 0.0)).unwrap();
    r.commit(&h, A, "twice", 1).unwrap();
    h.send(&FromHost::Loaded {
        plugin,
        offers: offers_layers(&[("small", "S"), ("big", "B"), ("both", "C"), ("twice", "T")]),
        compiled: None,
    });
    wait_until("running", || r.state(A) == Some(PluginState::Running));
    wait_until("small", || r.features(A, "small") == Some(2));
    wait_until("big", || r.features(A, "big") == Some(30));
    r.advance_ms(1000);
    wait_until("both", || r.features(A, "both") == Some(14));
    r.advance_ms(1000);
    wait_until("twice", || r.features(A, "twice") == Some(9));
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn struck_off_and_master_off_remove_layers_but_a_fault_keeps_them() {
    let r = Rig::new(vec![plug(A), plug(B), plug(C)]);
    let h = r.up(&[A, B, C], &[(RING, "Ring")]);
    for p in [A, B, C] {
        r.set_layer(&h, p, RING, vec![dot(10.0, 10.0)]).unwrap();
    }
    // B stops with a fault: its layer stays, marked.
    h.send(&FromHost::Fault {
        plugin: PluginId(B.into()),
        kind: FaultKind::Trap,
        text: String::new(),
    });
    wait_until("B stopped", || {
        matches!(r.state(B), Some(PluginState::Stopped { .. }))
    });
    assert!(r.layer(B, RING).unwrap().stopped);
    // A is struck off: three layers over the cap in ten minutes.
    for _ in 0..3 {
        for seq in 0..11u32 {
            let _ = r.part(&h, A, RING, seq, dots(20_000, 0.0));
        }
    }
    wait_until("A struck off", || {
        matches!(r.state(A), Some(PluginState::TurnedOff { .. }))
    });
    assert!(
        r.layer(A, RING).is_none(),
        "a turned-off plugin has no layers"
    );
    assert_eq!(r.features(A, RING), None);
    // The master switch off: nothing of any plugin is drawn.
    r.engine.plugins_set_master(false);
    r.engine.plugins_barrier();
    assert!(
        r.engine.plugin_layers().is_empty(),
        "{:?}",
        r.engine.plugin_layers()
    );
    assert_eq!(r.engine.plugin_layer_bytes(), 0);
}

// ------------------------------------------------------------ fix round 2

#[test]
fn self_crossing_999_star_fill_stays_in_budget() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // {999/499}: about 500,000 crossings, and every step is a long chord,
    // so the half-pixel simplify keeps all 999 vertices.
    r.set_layer(&h, A, RING, vec![star_at(999, 499, 20.0, 20.0, 2.0)])
        .unwrap();
    let (x, y, _, _) = tile_at(20.0, 20.0, 5);
    let l = r.tile(A, RING, 5, x, y).expect("the outline is drawn");
    // A fill of this star takes lyon seconds, and the call would give up
    // (no tile at all): so a tile with its outline means no fill was tried.
    // The time itself is checked in `plugin_perf`.
    assert!(triangles(&l).is_empty(), "too many crossings to fill");
    assert!(!lines(&l).is_empty());
    assert!(r.engine.plugin_layer_fills_skipped() >= 1);
    assert_eq!(r.state(A), Some(PluginState::Running));
}

#[test]
fn a_layer_of_200_crossing_stars_tiles_within_the_budget() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let stars: Vec<Feature> = (0..200)
        .map(|k| {
            star_at(
                999,
                499,
                18.0 + (k / 20) as f64 * 0.4,
                18.0 + (k % 20) as f64 * 0.4,
                0.15,
            )
        })
        .collect();
    for (k, chunk) in stars.chunks(40).enumerate() {
        r.part(&h, A, RING, k as u32, chunk.to_vec()).unwrap();
    }
    r.commit(&h, A, RING, 5).unwrap();
    for z in [5u8, 7] {
        let (x, y, _, _) = tile_at(20.0, 20.0, z);
        let l = r.engine.plugin_layer_tile(A, RING, z, x, y, PPM).unwrap();
        assert!(l.is_some(), "z{z} is drawn");
    }
}

#[test]
fn index_is_charged_within_ten_percent_of_what_it_holds() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // 1,024 lines, each across 8 x 8 zoom-8 tiles: the grid is full, with
    // 65,536 entries. (World pixels at zoom 8 are 65,536 wide.)
    let lon = |x: f64| x / 65536.0 * 360.0 - 180.0;
    let lat = |y: f64| {
        (std::f64::consts::PI * (1.0 - 2.0 * y / 65536.0))
            .sinh()
            .atan()
            .to_degrees()
    };
    let boxes: Vec<Feature> = (0..1024)
        .map(|k| {
            let (c, rw) = (f64::from(k % 32), f64::from(k / 32));
            let (x0, y0) = (c * 2048.0 + 10.0, rw * 2048.0 + 10.0);
            line(
                vec![pt(lat(y0), lon(x0)), pt(lat(y0 + 2028.0), lon(x0 + 2028.0))],
                0.3,
            )
        })
        .collect();
    r.set_layer(&h, A, RING, boxes).unwrap();
    let (charged, held) = r
        .engine
        .plugin_layer_index_probe(A, RING)
        .expect("the layer has an index");
    assert!(held >= 60_000 * 8, "a full grid: {held} bytes");
    let (c, h2) = (charged as f64, held as f64);
    assert!(
        (c - h2).abs() <= h2 * 0.10,
        "charged {charged} bytes, holds {held}"
    );
}

#[test]
fn a_big_polygon_that_does_not_cross_itself_is_still_filled() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let circle = star_at(900, 1, 20.0, 20.0, 2.0);
    r.set_layer(&h, A, RING, vec![circle]).unwrap();
    let (x, y, _, _) = tile_at(20.0, 20.0, 5);
    let l = r.tile(A, RING, 5, x, y).expect("drawn");
    assert!(!triangles(&l).is_empty());
}

// ------------------------------------------------------------ fix round 3

#[test]
fn replaced_layers_are_not_prepared_nor_kept() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // 40 updates in one second (the clock does not move), each a large
    // layer: the first goes live, the others replace each other as the
    // held one.
    let big = |k: usize| -> Vec<Feature> {
        (0..1500)
            .map(|i| {
                star_at(
                    30,
                    7,
                    10.0 + (i % 40) as f64 * 0.2,
                    10.0 + (i / 40) as f64 * 0.2 + k as f64 * 1e-4,
                    0.05,
                )
            })
            .collect()
    };
    for k in 0..40 {
        r.set_layer(&h, A, RING, big(k)).unwrap();
    }
    // What is made is the live version only; what is kept is the live one
    // and the held one, never the 38 that were replaced.
    wait_until("the workers are done", || {
        r.engine.plugin_layer_versions().0 <= 2
    });
    let (alive, prepared) = r.engine.plugin_layer_versions();
    assert!(alive <= 2, "{alive} versions in memory");
    assert!(
        prepared <= 1,
        "{prepared} indexes made for versions that never lived"
    );
    // The held one goes live a second later, and is made then.
    r.advance_ms(1000);
    wait_until("the held version is made", || {
        r.engine.plugin_layer_versions().1 == 2
    });
    assert!(r.engine.plugin_layer_versions().0 <= 2);
}

#[test]
fn a_zone_with_a_detailed_coast_is_filled_in_every_tile() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![zone(5000)]).unwrap();
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    // The middle, the coast corner, and a straight edge.
    for (lat, lon) in [(5.0, 5.0), (0.1, 0.2), (0.5, 8.0)] {
        let (x, y, _, _) = tile_at(lat, lon, 7);
        let l = r
            .tile(A, RING, 7, x, y)
            .unwrap_or_else(|| panic!("tile at {lat},{lon} is drawn"));
        assert!(!triangles(&l).is_empty(), "tile at {lat},{lon} is filled");
    }
    assert_eq!(r.engine.plugin_layer_fills_skipped(), 0);
}

#[test]
fn a_skipped_fill_is_logged_once_per_feature() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![star_at(999, 499, 20.0, 20.0, 2.0)])
        .unwrap();
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    for (dx, dy) in [(0, 0), (1, 0), (0, 1)] {
        let (x, y, _, _) = tile_at(20.0, 20.0, 5);
        let _ = r.engine.plugin_layer_tile(A, RING, 5, x + dx, y + dy, PPM);
    }
    let n = sink
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains("not filled"))
        .count();
    assert_eq!(n, 1, "{:?}", sink.lock().unwrap());
}

// ------------------------------------------------------------ fix round 4

#[test]
fn a_zone_with_a_very_detailed_coast_is_filled() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // The harsh coast of the first try: a wave every 2 vertices, which is
    // well over 1,000 vertices in the corner tile after the simplify, but
    // never crosses itself.
    r.set_layer(&h, A, RING, vec![zone_coast(5000, 0.5, 0.02)])
        .unwrap();
    for (lat, lon) in [(0.1, 0.2), (5.0, 5.0)] {
        let (x, y, _, _) = tile_at(lat, lon, 7);
        let l = r.tile(A, RING, 7, x, y).expect("drawn");
        assert!(!triangles(&l).is_empty(), "tile at {lat},{lon} is filled");
    }
}

#[test]
fn skipped_fill_lines_are_rate_limited() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // 1,000 small stars, about 5,000 crossings each: none is filled.
    let stars: Vec<Feature> = (0..1000)
        .map(|k| star_at(101, 50, 20.0 + k as f64 * 1e-5, 20.0, 0.05))
        .collect();
    for (k, chunk) in stars.chunks(250).enumerate() {
        r.part(&h, A, RING, k as u32, chunk.to_vec()).unwrap();
    }
    r.commit(&h, A, RING, 4).unwrap();
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    let (x, y, _, _) = tile_at(20.0, 20.0, 9);
    let _ = r.engine.plugin_layer_tile(A, RING, 9, x, y, PPM).unwrap();
    let n = sink
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains("not filled"))
        .count();
    assert!(n >= 1, "the first ones are said");
    assert!(
        n <= dhruva_engine::plugins::services::LOG_LINES_PER_SECOND as usize,
        "{n} lines"
    );
}

// ------------------------------------------------- time-based layers (Task 25)

const HOUR_MS: i64 = 3_600_000;

/// A dot with a label, so a tile says which features it holds.
fn named(label: &str, lat: f64, lon: f64) -> Feature {
    labelled(lat, lon, label)
}

/// The labels in the whole-world tile, sorted.
fn world_labels(r: &Rig, chart_time_ms: Option<i64>) -> Vec<String> {
    let mut v = r
        .tile_time(A, RING, 0, 0, 0, chart_time_ms)
        .map(|l| texts(&l))
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn timed_layer_shows_only_features_at_chart_time() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let now = r.now_ms();
    r.set_timed_layer(
        &h,
        A,
        RING,
        vec![
            (named("past", 10.0, 10.0), now - 2 * HOUR_MS, now - HOUR_MS),
            (named("now", 20.0, 20.0), now - HOUR_MS, now + HOUR_MS),
            (named("later", 30.0, 30.0), now + HOUR_MS, now + 2 * HOUR_MS),
        ],
    )
    .unwrap();
    let s = r.engine.plugin_layer_stats(A, RING).unwrap();
    assert_eq!((s.features, s.dropped, s.timed), (3, 0, true));
    // Chart time off: now. Only the feature whose range holds now.
    assert_eq!(world_labels(&r, None), ["now"]);
    // A chart time given: the engine takes it as it is (stage 5 passes it).
    assert_eq!(world_labels(&r, Some(now - 90 * 60_000)), ["past"]);
    assert_eq!(world_labels(&r, Some(now + 90 * 60_000)), ["later"]);
    // Both ends of a range are inside it.
    assert_eq!(world_labels(&r, Some(now + HOUR_MS)), ["later", "now"]);
    assert_eq!(world_labels(&r, Some(now - HOUR_MS)), ["now", "past"]);
    // Outside every range: nothing.
    assert_eq!(
        world_labels(&r, Some(now + 3 * HOUR_MS)),
        Vec::<String>::new()
    );
    // The engine clock moves on: "now" is a later time, and the tile follows
    // (the key of the cached tile carries the time).
    r.clock.advance(90 * 60);
    assert_eq!(world_labels(&r, None), ["later"]);
    r.clock.advance(60 * 60);
    assert_eq!(world_labels(&r, None), Vec::<String>::new());
    // The row under Layers says the layer is time-based and which set shows.
    let (a, b) = (
        r.engine.plugin_layers_at(Some(now)),
        r.engine.plugin_layers_at(Some(now + 90 * 60_000)),
    );
    let (a, b) = (&a[0], &b[0]);
    assert!(a.timed && b.timed);
    assert_ne!(a.time_state, b.time_state);
    // Two times between the same edges are the same set.
    let c = r.engine.plugin_layers_at(Some(now + 30 * 60_000));
    assert_eq!(c[0].time_state, a.time_state);
    // No strike, no host trouble.
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn a_plain_layer_ignores_the_chart_time() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(
        &h,
        A,
        RING,
        vec![named("a", 10.0, 10.0), named("b", 20.0, 20.0)],
    )
    .unwrap();
    assert_eq!(world_labels(&r, None), ["a", "b"]);
    assert_eq!(world_labels(&r, Some(0)), ["a", "b"]);
    assert_eq!(world_labels(&r, Some(i64::MAX)), ["a", "b"]);
    let l = r.layer(A, RING).unwrap();
    assert!(!l.timed);
    assert_eq!(l.time_state, 0);
    assert!(r.engine.plugin_layer_times(A, RING).is_empty());
    // A plain set replaces a timed one, and the other way round.
    r.advance_ms(1000);
    let now = r.now_ms();
    r.set_timed_layer(
        &h,
        A,
        RING,
        vec![(named("t", 5.0, 5.0), now + HOUR_MS, now + 2 * HOUR_MS)],
    )
    .unwrap();
    assert_eq!(world_labels(&r, None), Vec::<String>::new());
    r.advance_ms(1000);
    r.set_layer(&h, A, RING, vec![named("p", 5.0, 5.0)])
        .unwrap();
    assert_eq!(world_labels(&r, None), ["p"]);
    assert!(!r.layer(A, RING).unwrap().timed);
}

#[test]
fn timed_layer_times_join_the_time_bar() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring"), ("two", "Two")]);
    let now = r.now_ms();
    // Out of order and repeated: the steps are sorted, each once.
    let at = |k: i64| now + k * HOUR_MS;
    r.set_timed_layer(
        &h,
        A,
        RING,
        vec![
            (dot(1.0, 1.0), at(3), at(4)),
            (dot(2.0, 2.0), at(1), at(2)),
            (dot(3.0, 3.0), at(3), at(5)),
            (dot(4.0, 4.0), at(2), at(2)),
        ],
    )
    .unwrap();
    assert_eq!(
        r.engine.plugin_layer_times(A, RING),
        [at(1), at(2), at(3)],
        "the distinct from-ms times, sorted"
    );
    // A second layer joins them in the bar; a layer that is off does not.
    r.set_timed_layer(&h, A, "two", vec![(dot(1.0, 1.0), at(2) + 1, at(9))])
        .unwrap();
    assert_eq!(
        r.engine.plugin_time_steps(),
        [at(1), at(2), at(2) + 1, at(3)]
    );
    r.engine.set_plugin_layer(A, "two", false, 1.0).unwrap();
    assert_eq!(r.engine.plugin_time_steps(), [at(1), at(2), at(3)]);
    r.engine.set_plugin_layer(A, "two", true, 1.0).unwrap();
    // A plain layer adds no step.
    r.advance_ms(1000);
    r.set_layer(&h, A, "two", vec![dot(1.0, 1.0)]).unwrap();
    assert_eq!(r.engine.plugin_time_steps(), [at(1), at(2), at(3)]);
    // Capped at 500: 800 distinct times give 500, ascending, the first and
    // the last kept.
    r.advance_ms(1000);
    let many: Vec<_> = (0..800i64)
        .map(|k| (dot(1.0, 1.0), now + k * 60_000, now + k * 60_000 + 1))
        .collect();
    r.set_timed_layer(&h, A, RING, many).unwrap();
    let steps = r.engine.plugin_layer_times(A, RING);
    assert_eq!(steps.len(), 500);
    assert_eq!((steps[0], steps[499]), (now, now + 799 * 60_000));
    assert!(steps.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(r.engine.plugin_time_steps().len(), 500);
    // Exactly 500 is kept whole.
    r.advance_ms(1000);
    let exact: Vec<_> = (0..500i64)
        .map(|k| (dot(1.0, 1.0), now + k * 60_000, now + k * 60_000))
        .collect();
    r.set_timed_layer(&h, A, RING, exact).unwrap();
    assert_eq!(r.engine.plugin_layer_times(A, RING).len(), 500);
    assert_eq!(r.engine.plugin_layer_times(A, RING)[1], now + 60_000);
}

#[test]
fn timed_layer_in_parts_counts_against_caps() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B], &[(RING, "Ring")]);
    let now = r.now_ms();
    let timed_dots = |n: usize, k0: i64| -> Vec<(Feature, i64, i64)> {
        dots(n, 0.0)
            .into_iter()
            .enumerate()
            .map(|(i, f)| (f, now + (k0 + i as i64) * 1000, now + HOUR_MS))
            .collect()
    };
    // Parts and a commit make one timed layer, shown only at the commit.
    assert_eq!(
        r.timed_part(&h, A, RING, 0, timed_dots(10, 0)),
        Ok(Reply::Done)
    );
    assert_eq!(
        r.timed_part(&h, A, RING, 1, timed_dots(5, 10)),
        Ok(Reply::Done)
    );
    assert!(
        r.engine.plugin_layer_bytes() > 0,
        "staged parts are counted"
    );
    assert_eq!(r.features(A, RING), None);
    assert_eq!(r.commit(&h, A, RING, 2), Ok(Reply::Done));
    let s = r.engine.plugin_layer_stats(A, RING).unwrap();
    assert_eq!((s.features, s.timed), (15, true));
    assert_eq!(r.engine.plugin_layer_times(A, RING).len(), 15);
    // A timed layer costs more memory than the same features plain: its
    // ranges are counted.
    r.advance_ms(1000);
    r.set_layer(&h, A, RING, dots(15, 0.0)).unwrap();
    let plain = r.engine.plugin_layer_bytes();
    r.advance_ms(1000);
    r.set_timed_layer(&h, A, RING, timed_dots(15, 0)).unwrap();
    assert!(r.engine.plugin_layer_bytes() > plain);
    // Plain parts and timed parts do not mix in one layer.
    r.advance_ms(1000);
    r.timed_part(&h, A, RING, 0, timed_dots(3, 0)).unwrap();
    assert!(matches!(
        r.part(&h, A, RING, 1, dots(3, 0.0)),
        Err(HostError::InvalidInput(_))
    ));
    assert!(r.commit(&h, A, RING, 2).is_err(), "the staging is gone");
    r.part(&h, A, RING, 0, dots(3, 0.0)).unwrap();
    assert!(matches!(
        r.timed_part(&h, A, RING, 1, timed_dots(3, 0)),
        Err(HostError::InvalidInput(_))
    ));
    assert_eq!(r.strikes(A), 0, "mixing is a mistake, not a fault");
    // The 200,000-feature cap holds for a timed layer: refused at the part
    // that goes past it, the plugin is struck, the old layer stays.
    r.advance_ms(1000);
    r.set_timed_layer(&h, A, RING, timed_dots(2, 0)).unwrap();
    // Parts of 10,000, as a host sends them: a part of 20,000 timed dots costs
    // more than `MAX_LAYER_PART_COST` (a `Feature` is 128 bytes since a symbol
    // can be an S-52 name), so a real host would have split it, and the
    // engine's reader refuses such a message as a bad one.
    let mut refused = None;
    for seq in 0..30u32 {
        match r.timed_part(&h, A, RING, seq, timed_dots(10_000, 0)) {
            Ok(_) => {}
            Err(e) => {
                refused = Some((seq, e));
                break;
            }
        }
    }
    let (seq, e) = refused.expect("refused");
    assert_eq!((seq, e), (20, HostError::TooLarge));
    assert_eq!(r.strikes(A), 1);
    assert_eq!(r.launcher.kills(), 0);
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(2), "the old layer stays");
    // The 32 MiB cap too: ranges count in the bytes.
    let long = || {
        line(
            (0..10_000)
                .map(|i| pt(f64::from(i % 80), f64::from(i % 170)))
                .collect(),
            0.3,
        )
    };
    let mut refused = None;
    for seq in 0..40u32 {
        let part: Vec<_> = (0..6).map(|_| (long(), now, now + HOUR_MS)).collect();
        match r.timed_part(&h, A, RING, seq, part) {
            Ok(_) => {}
            Err(e) => {
                refused = Some((seq, e));
                break;
            }
        }
    }
    let (seq, e) = refused.expect("refused before 40 parts");
    assert!((30..=36).contains(&seq), "refused at part {seq}");
    assert_eq!(e, HostError::TooLarge);
    assert_eq!(r.strikes(A), 2);
    // The engine's plugin data (all plugins together) holds a timed layer
    // too: no room is an error without a strike.
    r.advance_ms(1000);
    let held = r.engine.plugin_layer_bytes();
    r.engine.plugin_set_data_cap(held + 1000);
    let e = r
        .set_timed_layer(&h, B, RING, timed_dots(1000, 0))
        .unwrap_err();
    assert!(matches!(e, HostError::Unavailable(_)), "{e:?}");
    assert_eq!(r.strikes(B), 0);
    assert_eq!(r.features(B, RING), None);
}

#[test]
fn bad_time_range_dropped_and_counted() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    let now = r.now_ms();
    let max = 253_402_300_799_999i64;
    let feats = vec![
        (named("ok1", 10.0, 10.0), now, now + HOUR_MS),
        (named("ok2", 11.0, 11.0), 0, max),
        (named("ok3", 12.0, 12.0), now, now),
        (named("ok4", 13.0, 13.0), now - HOUR_MS, now + HOUR_MS),
        // Bad: backwards, before 1970, after 9999, the extremes.
        (named("b1", 1.0, 1.0), now + HOUR_MS, now),
        (named("b2", 2.0, 2.0), -1, now),
        (named("b3", 3.0, 3.0), now, max + 1),
        (named("b4", 4.0, 4.0), i64::MIN, i64::MAX),
    ];
    assert_eq!(r.set_timed_layer(&h, A, RING, feats), Ok(Reply::Done));
    // Only those features are left out; the layer is kept.
    let s = r.engine.plugin_layer_stats(A, RING).unwrap();
    assert_eq!((s.features, s.dropped, s.timed), (4, 4, true));
    assert_eq!(world_labels(&r, None), ["ok1", "ok2", "ok3", "ok4"]);
    // The steps hold no time of a feature that was left out.
    assert_eq!(
        r.engine.plugin_layer_times(A, RING),
        [0, now - HOUR_MS, now]
    );
    // It is said in the log (with the count) and nobody is punished.
    let log = sink.lock().unwrap().join("\n");
    assert!(
        log.contains("4 features") && log.contains("left out"),
        "{log}"
    );
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
    // Also in parts: the counts add up, and good ones are kept.
    r.advance_ms(1000);
    r.timed_part(
        &h,
        A,
        RING,
        0,
        vec![(dot(1.0, 1.0), now, now + 1), (dot(2.0, 2.0), 5, 4)],
    )
    .unwrap();
    r.timed_part(
        &h,
        A,
        RING,
        1,
        vec![(dot(3.0, 3.0), now, now + 1), (dot(4.0, 4.0), -5, 4)],
    )
    .unwrap();
    r.timed_part(&h, A, RING, 2, vec![(dot(5.0, 5.0), now, now + 1)])
        .unwrap();
    r.commit(&h, A, RING, 3).unwrap();
    let s = r.engine.plugin_layer_stats(A, RING).unwrap();
    assert_eq!((s.features, s.dropped), (3, 2));
    // A layer of mostly bad ranges is refused like one of mostly bad
    // coordinates: no strike, the old layer stays.
    r.advance_ms(1000);
    let e = r
        .set_timed_layer(
            &h,
            A,
            RING,
            vec![
                (dot(1.0, 1.0), now, now + 1),
                (dot(2.0, 2.0), 9, 3),
                (dot(3.0, 3.0), 9, 3),
            ],
        )
        .unwrap_err();
    assert!(matches!(e, HostError::InvalidInput(_)), "{e:?}");
    assert_eq!(r.strikes(A), 0);
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(3));
    // A message whose ranges do not match its features is refused as that
    // one message; the host is not stopped and the layer stays.
    let e = r
        .ask(
            &h,
            A,
            Request::SetLayer(LayerData {
                layer: RING.into(),
                features: vec![dot(1.0, 1.0), dot(2.0, 2.0)],
                times: vec![TimeRange {
                    from_ms: 1,
                    to_ms: 2,
                }],
            }),
        )
        .unwrap_err();
    assert!(matches!(e, HostError::InvalidInput(_)), "{e:?}");
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(3));
    assert_eq!(r.state(A), Some(PluginState::Running));
}

// ---------------------------------------------------------------- picking

const LINES: &str = "lines";
const LIST: &str = "list";
const ZOOM: f64 = 10.0;
const RADIUS: f64 = 20.0;

/// A host that has loaded A, offering the layer `lines` and the panel `main`.
fn up_pick(r: &Rig) -> FakeHost {
    let h = r.hosts.recv_timeout(WAIT).expect("a host was launched");
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    let mut offers = offers_layers(&[(LINES, "Lines")]);
    offers.panels = vec![PanelInfo {
        id: "main".into(),
        title: "Main".into(),
        menu: true,
    }];
    h.send(&FromHost::Loaded {
        plugin,
        offers,
        compiled: None,
    });
    wait_until("running", || r.state(A) == Some(PluginState::Running));
    h
}

fn list_of(ids: &[&str], hint: Option<&str>) -> UiNode {
    let rows = ids
        .iter()
        .map(|id| UiRow {
            id: (*id).into(),
            title: (*id).into(),
            detail: vec![],
            value: None,
            level: Level::Info,
        })
        .collect();
    let mut n = UiNode::new(
        LIST,
        UiKind::Rows {
            label: String::new(),
            rows,
            selected: None,
        },
        vec![],
    );
    n.hints = hint
        .map(|v| ("chart".into(), v.into()))
        .into_iter()
        .collect();
    n
}

fn set_list(r: &Rig, h: &FakeHost, list: UiNode) {
    let tree = UiNode::new("root", UiKind::Column, vec![list]);
    r.ask(
        h,
        A,
        Request::SetPanel {
            panel: "main".into(),
            tree,
        },
    )
    .unwrap();
}

fn track(id: &str, points: &[(f64, f64)]) -> Feature {
    let mut f = line(points.iter().map(|&(a, o)| pt(a, o)).collect(), 0.6);
    f.id = Some(id.into());
    f
}

fn two_tracks() -> Vec<Feature> {
    vec![
        track("low", &[(10.0, 20.0), (10.0, 21.0)]),
        track("high", &[(10.02, 20.0), (10.02, 21.0)]),
    ]
}

fn pick(r: &Rig, lat: f64, lon: f64) -> Option<String> {
    r.engine
        .plugin_pick_at(GeoLatLon { lat, lon }, ZOOM, RADIUS)
        .map(|p| p.row)
}

/// A rig with the two tracks on the chart and a list that names them.
fn picking() -> (Rig, FakeHost) {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    r.set_layer(&h, A, LINES, two_tracks()).unwrap();
    set_list(&r, &h, list_of(&["low", "high"], Some(LINES)));
    (r, h)
}

#[test]
fn the_nearer_of_two_lines_is_picked() {
    let (r, _h) = picking();
    let got = r.engine.plugin_pick_at(
        GeoLatLon {
            lat: 10.015,
            lon: 20.5,
        },
        ZOOM,
        RADIUS,
    );
    assert_eq!(
        got,
        Some(PanelPick {
            plugin: A.into(),
            panel: "main".into(),
            node: LIST.into(),
            row: "high".into(),
        })
    );
    assert_eq!(pick(&r, 10.005, 20.5).as_deref(), Some("low"));
}

#[test]
fn a_tap_farther_than_the_radius_picks_nothing() {
    let (r, _h) = picking();
    assert_eq!(pick(&r, 10.1, 20.5), None);
    // Past the end of the lines.
    assert_eq!(pick(&r, 10.0, 21.1), None);
    // Numbers that are none.
    for (lat, zoom, radius) in [
        (f64::NAN, ZOOM, RADIUS),
        (10.0, f64::INFINITY, RADIUS),
        (10.0, ZOOM, f64::NAN),
        (10.0, ZOOM, -1.0),
    ] {
        let at = GeoLatLon { lat, lon: 20.5 };
        assert_eq!(r.engine.plugin_pick_at(at, zoom, radius), None);
    }
}

#[test]
fn a_line_across_180_degrees_is_hit_on_both_sides() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    r.set_layer(
        &h,
        A,
        LINES,
        vec![
            track("east", &[(0.0, 179.0), (0.0, -179.0)]),
            track("west", &[(1.0, -179.0), (1.0, 179.0)]),
        ],
    )
    .unwrap();
    set_list(&r, &h, list_of(&["east", "west"], Some(LINES)));
    for lon in [179.5, -179.5, 180.0, -180.0] {
        assert_eq!(pick(&r, 0.0, lon).as_deref(), Some("east"), "{lon}");
        assert_eq!(pick(&r, 1.0, lon).as_deref(), Some("west"), "{lon}");
    }
    // Not the long way round.
    assert_eq!(pick(&r, 0.0, 0.0), None);
}

#[test]
fn a_hidden_layer_a_stopped_plugin_or_a_greyed_out_list_picks_nothing() {
    let (r, h) = picking();
    let hit = |r: &Rig| pick(r, 10.0, 20.5);
    assert!(hit(&r).is_some());

    // The layer switched off under Layers.
    r.engine.set_plugin_layer(A, LINES, false, 1.0).unwrap();
    assert_eq!(hit(&r), None);
    r.engine.set_plugin_layer(A, LINES, true, 1.0).unwrap();

    // The plugin's one switch.
    r.engine.set_plugin_shown(A, false).unwrap();
    assert_eq!(hit(&r), None);
    r.engine.set_plugin_shown(A, true).unwrap();

    // The list greyed out, or what holds it.
    let mut off = list_of(&["low", "high"], Some(LINES));
    off.off = Some("Working".into());
    set_list(&r, &h, off);
    assert_eq!(hit(&r), None);
    let mut held = UiNode::new(
        "held",
        UiKind::Column,
        vec![list_of(&["low", "high"], Some(LINES))],
    );
    held.off = Some("Working".into());
    set_list(&r, &h, held);
    assert_eq!(hit(&r), None);
    set_list(&r, &h, list_of(&["low", "high"], Some(LINES)));
    assert!(hit(&r).is_some());

    // A fault: the layer is still drawn, but nobody is there to hear.
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "boom".into(),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    assert_eq!(r.features(A, LINES), Some(2));
    assert_eq!(hit(&r), None);
}

#[test]
fn a_layer_no_list_names_never_takes_a_tap() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    r.set_layer(&h, A, LINES, two_tracks()).unwrap();
    // No panel at all.
    assert_eq!(pick(&r, 10.0, 20.5), None);
    // No hint, another layer's name, or no row with the feature's id.
    for list in [
        list_of(&["low", "high"], None),
        list_of(&["low", "high"], Some("other")),
        list_of(&["nobody"], Some(LINES)),
    ] {
        set_list(&r, &h, list);
        assert_eq!(pick(&r, 10.0, 20.5), None);
    }
    // A feature without an id is nobody's row.
    r.set_layer(
        &h,
        A,
        LINES,
        vec![line(vec![pt(10.0, 20.0), pt(10.0, 21.0)], 0.6)],
    )
    .unwrap();
    set_list(&r, &h, list_of(&["low"], Some(LINES)));
    r.advance_ms(1_100);
    assert_eq!(pick(&r, 10.0, 20.5), None);
}

#[test]
fn a_feature_not_shown_at_the_chart_time_is_not_picked() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    let now = r.now_ms();
    r.set_timed_layer(
        &h,
        A,
        LINES,
        vec![(
            track("low", &[(10.0, 20.0), (10.0, 21.0)]),
            now + 3_600_000,
            now + 7_200_000,
        )],
    )
    .unwrap();
    set_list(&r, &h, list_of(&["low"], Some(LINES)));
    assert_eq!(pick(&r, 10.0, 20.5), None);
    r.engine.set_chart_time(Some(now + 5_000_000));
    assert_eq!(pick(&r, 10.0, 20.5).as_deref(), Some("low"));
}

#[test]
fn points_are_picked_and_a_line_wins_over_the_area_it_crosses() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    let mut ring = area(10.0, 20.5, 0.5, 100);
    ring.id = Some("area".into());
    let mut mark = dot(12.0, 20.5);
    mark.id = Some("mark".into());
    r.set_layer(
        &h,
        A,
        LINES,
        vec![ring, mark, track("low", &[(10.0, 20.0), (10.0, 21.0)])],
    )
    .unwrap();
    set_list(&r, &h, list_of(&["area", "mark", "low"], Some(LINES)));
    assert_eq!(pick(&r, 10.0, 20.5).as_deref(), Some("low"));
    assert_eq!(pick(&r, 10.2, 20.5).as_deref(), Some("area"));
    assert_eq!(pick(&r, 12.0, 20.505).as_deref(), Some("mark"));
    assert_eq!(pick(&r, 11.0, 20.5), None);
}

// ---------------------------------------------------------------- flags

fn flag(lat: f64, lon: f64, rotation_deg: f32, label: Option<&str>) -> Feature {
    Feature {
        geometry: Geometry::Point {
            at: pt(lat, lon),
            symbol: Symbol::Plugin(PluginSymbol::Flag),
            rotation_deg,
            label: label.map(Into::into),
        },
        ..dot(lat, lon)
    }
}

/// The palette id of the marks' outline, as the wind barbs'.
const OUTLINE: u16 = 17;

fn colour_of(i: &DrawItem) -> Option<u16> {
    match i {
        DrawItem::Line { colour, .. }
        | DrawItem::Triangles { colour, .. }
        | DrawItem::Text { colour, .. } => Some(*colour),
        _ => None,
    }
}

/// Every corner of a list's lines and filled shapes, in tile units from
/// `(cx, cy)`, over the size of a symbol (6 mm).
/// The outline is left out ([`the_dot_and_the_flag_have_an_outline_under_them`]).
fn shape(l: &DrawList, cx: f64, cy: f64) -> Vec<[f64; 2]> {
    let size = 6.0 * f64::from(PPM) * 16.0;
    l.items
        .iter()
        .filter(|i| colour_of(i) != Some(OUTLINE))
        .flat_map(|i| match i {
            DrawItem::Line { points, .. } => points.clone(),
            DrawItem::Triangles { vertices, .. } => vertices.clone(),
            _ => Vec::new(),
        })
        .map(|p| [(f64::from(p[0]) - cx) / size, (f64::from(p[1]) - cy) / size])
        .collect()
}

/// (west, north, east, south) of the corners.
fn extent(points: &[[f64; 2]]) -> (f64, f64, f64, f64) {
    points.iter().fold(
        (f64::MAX, f64::MAX, f64::MIN, f64::MIN),
        |(w, n, e, s), p| (w.min(p[0]), n.min(p[1]), e.max(p[0]), s.max(p[1])),
    )
}

/// The position at a world pixel of zoom `z`.
fn at_px(x: f64, y: f64, z: u8) -> (f64, f64) {
    let world = 256.0 * f64::from(1u32 << z);
    let lat = (std::f64::consts::PI * (1.0 - 2.0 * y / world))
        .sinh()
        .atan()
        .to_degrees();
    (lat, x / world * 360.0 - 180.0)
}

#[test]
fn a_flag_stands_on_its_place_and_turns_about_it() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let z = 5;
    let (x, y, px, py) = tile_at(20.0, 20.0, z);
    let (cx, cy) = (px * 16.0, py * 16.0);
    let drawn = |turn: f32| {
        r.set_layer(&h, A, RING, vec![flag(20.0, 20.0, turn, None)])
            .unwrap();
        r.advance_ms(1000);
        r.tile(A, RING, z, x, y).expect("a tile with the flag")
    };
    let upright = drawn(0.0);
    // The pole: from the place straight up.
    let pole = lines(&DrawList {
        items: upright
            .items
            .iter()
            .filter(|i| colour_of(i) != Some(OUTLINE))
            .cloned()
            .collect(),
    })[0]
        .clone();
    let pole = shape(
        &DrawList {
            items: vec![DrawItem::Line {
                colour: 0,
                width_px: 1.0,
                dash: LineKind::Solid,
                points: pole.clone(),
            }],
        },
        cx,
        cy,
    );
    assert!(
        pole[0][0].abs() < 0.01 && pole[0][1].abs() < 0.01,
        "{pole:?}"
    );
    assert!(
        pole[1][0].abs() < 0.01 && (pole[1][1] + 1.0).abs() < 0.01,
        "{pole:?}"
    );
    // The pennant and the base dot: nothing below the dot, and the whole
    // about 1 high and 0.65 wide.
    let (w, n, e, s) = extent(&shape(&upright, cx, cy));
    assert!((w + 0.1).abs() < 0.01, "{w}");
    assert!((n + 1.0).abs() < 0.01, "{n}");
    assert!((e - 0.55).abs() < 0.01, "{e}");
    assert!((s - 0.1).abs() < 0.01, "{s}");
    // The dot is filled, about the place.
    let dot_corners = shape(&upright, cx, cy)
        .into_iter()
        .filter(|p| (p[0].hypot(p[1]) - 0.1).abs() < 0.01)
        .count();
    assert!(dot_corners >= 8, "{dot_corners}");
    // Turned a quarter: it lies to the east of the place.
    let (w, n, e, s) = extent(&shape(&drawn(90.0), cx, cy));
    assert!((w + 0.1).abs() < 0.01, "{w}");
    assert!((e - 1.0).abs() < 0.01, "{e}");
    assert!((n + 0.1).abs() < 0.01, "{n}");
    assert!((s - 0.55).abs() < 0.01, "{s}");
}

/// They stand out on any chart, as the wind barbs do.
#[test]
fn the_dot_and_the_flag_have_an_outline_under_them() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let (x, y, ..) = tile_at(20.0, 20.0, 5);
    for symbol in [PluginSymbol::Dot, PluginSymbol::Flag] {
        let mut f = flag(20.0, 20.0, 0.0, Some("To"));
        if let Geometry::Point { symbol: s, .. } = &mut f.geometry {
            *s = Symbol::Plugin(symbol);
        }
        r.set_layer(&h, A, RING, vec![f]).unwrap();
        r.advance_ms(1000);
        let l = r.tile(A, RING, 5, x, y).expect("its tile");
        let ids: Vec<u16> = l.items.iter().filter_map(colour_of).collect();
        let under = ids.iter().take_while(|c| **c == OUTLINE).count();
        assert!(under > 0, "{symbol:?} {ids:?}");
        assert!(ids[under..].iter().all(|c| *c != OUTLINE), "{ids:?}");
    }
}

#[test]
fn a_flag_by_a_tile_edge_is_drawn_in_both_tiles_and_named_once() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let z = 5;
    let (tx, ty) = (17u32, 11u32);
    let (left, top) = (f64::from(tx) * 256.0, f64::from(ty) * 256.0);
    let world = 256.0 * f64::from(1u32 << z);
    // (the place in world pixels, turn, the other tile it reaches)
    let cases = [
        // Just below the top edge: the pole goes up into the tile above.
        ((left + 100.0, top + 5.0), 0.0, (tx, ty - 1)),
        // Just left of the right edge: the pennant goes east.
        ((left + 253.0, top + 100.0), 0.0, (tx + 1, ty)),
        // Turned upside down, just above the bottom edge.
        ((left + 100.0, top + 251.0), 180.0, (tx, ty + 1)),
        // At 180°: the pennant goes over into the first column.
        ((world - 2.0, top + 100.0), 0.0, (0, ty)),
    ];
    for ((wx, wy), turn, (ox, oy)) in cases {
        let (lat, lon) = at_px(wx, wy, z);
        r.set_layer(&h, A, RING, vec![flag(lat, lon, turn, Some("From"))])
            .unwrap();
        r.advance_ms(1000);
        let (x, y) = ((wx / 256.0).floor() as u32, (wy / 256.0).floor() as u32);
        let own = r.tile(A, RING, z, x, y).expect("its own tile");
        assert_eq!(texts(&own), ["From"], "{wx} {wy}");
        let other = r
            .tile(A, RING, z, ox, oy)
            .unwrap_or_else(|| panic!("the tile it reaches into, {wx} {wy}"));
        assert!(!lines(&other).is_empty(), "{wx} {wy}");
        assert_eq!(texts(&other), Vec::<String>::new(), "{wx} {wy}");
    }
    // Well inside a tile, it is drawn there only.
    let (lat, lon) = at_px(left + 100.0, top + 100.0, z);
    r.set_layer(&h, A, RING, vec![flag(lat, lon, 0.0, None)])
        .unwrap();
    r.advance_ms(1000);
    assert!(r.tile(A, RING, z, tx, ty).is_some());
    for (x, y) in [(tx, ty - 1), (tx + 1, ty), (tx - 1, ty), (tx, ty + 1)] {
        assert!(r.tile(A, RING, z, x, y).is_none(), "{x} {y}");
    }
}

fn mark(symbol: PluginSymbol, (lat, lon): (f64, f64), rotation_deg: f32) -> Feature {
    Feature {
        geometry: Geometry::Point {
            at: pt(lat, lon),
            symbol: Symbol::Plugin(symbol),
            rotation_deg,
            label: None,
        },
        ..dot(lat, lon)
    }
}

/// The boat of a timed layer, a few px inside a tile with its stern over the
/// edge: each tile cuts what it draws at its edge, so both must draw it.
#[test]
fn a_moving_boat_by_a_tile_edge_is_drawn_in_both_tiles() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let z = 5;
    let (tx, ty) = (17u32, 11u32);
    let (left, top) = (f64::from(tx) * 256.0, f64::from(ty) * 256.0);
    let now = r.now_ms();
    // Heading east, then north: first over the left edge, then the bottom.
    let places = [
        (at_px(left + 3.0, top + 100.0, z), 90.0, (tx - 1, ty)),
        (at_px(left + 100.0, top + 253.0, z), 0.0, (tx, ty + 1)),
    ];
    let boats = places.iter().zip(0..).map(|(&(at, turn, _), i)| {
        let from = now + i * HOUR_MS;
        let boat = mark(PluginSymbol::Boat, at, turn);
        (boat, from, from + HOUR_MS - 1)
    });
    r.set_timed_layer(&h, A, RING, boats.collect()).unwrap();
    for (i, (_, _, (ox, oy))) in (0..).zip(places) {
        r.engine.set_chart_time(Some(now + i * HOUR_MS));
        for (x, y) in [(tx, ty), (ox, oy)] {
            let l = r.tile(A, RING, z, x, y);
            assert!(l.is_some_and(|l| !lines(&l).is_empty()), "{i}: {x} {y}");
        }
    }
}

#[test]
fn every_plugin_symbol_by_a_tile_edge_is_drawn_in_both_tiles() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let z = 5;
    let (tx, ty) = (17u32, 11u32);
    let (left, top) = (f64::from(tx) * 256.0, f64::from(ty) * 256.0);
    for symbol in [
        PluginSymbol::Dot,
        PluginSymbol::Cross,
        PluginSymbol::Arrow,
        PluginSymbol::Barb,
        PluginSymbol::Boat,
    ] {
        let at = at_px(left + 2.0, top + 100.0, z);
        // The barb's feathers are on its east side: turned about for them.
        r.set_layer(&h, A, RING, vec![mark(symbol, at, 270.0)])
            .unwrap();
        r.advance_ms(1100);
        for x in [tx - 1, tx] {
            assert!(r.tile(A, RING, z, x, ty).is_some(), "{symbol:?} {x}");
        }
        // Well inside a tile, it is drawn there only.
        let at = at_px(left + 100.0, top + 100.0, z);
        r.set_layer(&h, A, RING, vec![mark(symbol, at, 270.0)])
            .unwrap();
        r.advance_ms(1100);
        assert!(r.tile(A, RING, z, tx, ty).is_some(), "{symbol:?}");
        assert!(r.tile(A, RING, z, tx - 1, ty).is_none(), "{symbol:?}");
    }
}

/// Over a route in its own colour the boat still stands out: a light hull,
/// as the flag's outline, with an edge in its own colour.
#[test]
fn the_boat_is_a_light_hull_with_a_coloured_edge() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let (x, y, ..) = tile_at(20.0, 20.0, 5);
    r.set_layer(
        &h,
        A,
        RING,
        vec![mark(PluginSymbol::Boat, (20.0, 20.0), 0.0)],
    )
    .unwrap();
    let l = r.tile(A, RING, 5, x, y).expect("its tile");
    // The outline under the edge, then the hull filled with it.
    let [
        DrawItem::Line {
            colour: under,
            width_px: wide,
            points: around,
            ..
        },
        DrawItem::Triangles {
            colour: fill,
            alpha: 255,
            vertices,
        },
        DrawItem::Line {
            colour: edge,
            width_px: thin,
            points: hull,
            ..
        },
    ] = l.items.as_slice()
    else {
        panic!("{:?}", l.items)
    };
    assert_eq!((*under, *fill), (OUTLINE, OUTLINE));
    assert_ne!(*edge, OUTLINE);
    assert!(wide > thin, "{wide} {thin}");
    assert_eq!(around, hull);
    // The five corners, closed, and all of the inside filled.
    assert_eq!(hull.len(), 6);
    assert_eq!(vertices.len(), 9);
    assert!(vertices.iter().all(|v| hull.contains(v)));
}

// ------------------------------------------------------- places to drag

fn position(id: &str, at: Option<(f64, f64)>, hint: Option<&str>) -> UiNode {
    let mut n = UiNode::new(
        id,
        UiKind::Position {
            label: id.to_uppercase(),
            at: at.map(|(lat, lon)| pt(lat, lon)),
            name: None,
        },
        vec![],
    );
    n.hints = hint
        .map(|v| ("chart".into(), v.into()))
        .into_iter()
        .collect();
    n
}

fn set_places(r: &Rig, h: &FakeHost, off: Option<&str>, nodes: Vec<UiNode>) {
    let mut tree = UiNode::new("root", UiKind::Column, nodes);
    tree.off = off.map(Into::into);
    r.ask(
        h,
        A,
        Request::SetPanel {
            panel: "main".into(),
            tree,
        },
    )
    .unwrap();
}

#[test]
fn places_to_drag_are_those_of_a_shown_layer() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    r.set_layer(&h, A, LINES, two_tracks()).unwrap();
    let from = PluginPlace {
        plugin: A.into(),
        panel: "main".into(),
        node: "from".into(),
        label: "FROM".into(),
        at: GeoLatLon {
            lat: 10.0,
            lon: 20.0,
        },
    };
    let to = PluginPlace {
        node: "to".into(),
        label: "TO".into(),
        at: GeoLatLon {
            lat: -5.0,
            lon: 179.5,
        },
        ..from.clone()
    };
    let both = || {
        vec![
            position("from", Some((10.0, 20.0)), Some(LINES)),
            position("to", Some((-5.0, 179.5)), Some(LINES)),
        ]
    };
    // No panel yet.
    assert_eq!(r.engine.plugin_places(), vec![]);
    set_places(&r, &h, None, both());
    assert_eq!(r.engine.plugin_places(), vec![from.clone(), to.clone()]);

    // Not without a place, the hint, or a layer of that name; nor greyed out.
    let mut off = position("off", Some((1.0, 1.0)), Some(LINES));
    off.off = Some("Working".into());
    let mut held = UiNode::new(
        "held",
        UiKind::Column,
        vec![position("in", Some((1.0, 1.0)), Some(LINES))],
    );
    held.off = Some(String::new());
    set_places(
        &r,
        &h,
        None,
        vec![
            position("unset", None, Some(LINES)),
            position("plain", Some((1.0, 1.0)), None),
            position("other", Some((1.0, 1.0)), Some("nothing")),
            off,
            held,
            position("from", Some((10.0, 20.0)), Some(LINES)),
        ],
    );
    assert_eq!(r.engine.plugin_places(), vec![from.clone()]);
    set_places(&r, &h, Some("Working"), both());
    assert_eq!(r.engine.plugin_places(), vec![]);
    set_places(&r, &h, None, both());

    // The layer switched off under Layers, or the plugin's one switch.
    r.engine.set_plugin_layer(A, LINES, false, 1.0).unwrap();
    assert_eq!(r.engine.plugin_places(), vec![]);
    r.engine.set_plugin_layer(A, LINES, true, 1.0).unwrap();
    r.engine.set_plugin_shown(A, false).unwrap();
    assert_eq!(r.engine.plugin_places(), vec![]);
    r.engine.set_plugin_shown(A, true).unwrap();
    assert_eq!(r.engine.plugin_places().len(), 2);

    // The layer taken away: nothing shows.
    assert_eq!(
        r.ask(&h, A, Request::RemoveLayer(LINES.into())),
        Ok(Reply::Done)
    );
    assert_eq!(r.engine.plugin_places(), vec![]);
    r.advance_ms(1_100);
    r.set_layer(&h, A, LINES, two_tracks()).unwrap();
    assert_eq!(r.engine.plugin_places().len(), 2);

    // A fault: the layer is still drawn, but nobody is there to hear.
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "boom".into(),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    assert_eq!(r.engine.plugin_places(), vec![]);
}

// ------------------------------------ drawing that goes with a panel

/// `main`'s tree with a list and a place, both drawn by `lines`. `goes`:
/// the root says that the drawing goes with the panel.
fn set_main(r: &Rig, h: &FakeHost, goes: bool) {
    let mut tree = UiNode::new(
        "root",
        UiKind::Column,
        vec![
            list_of(&["low", "high"], Some(LINES)),
            position("from", Some((10.0, 20.0)), Some(LINES)),
        ],
    );
    if goes {
        tree.hints = vec![("on-chart".into(), "while-open".into())];
    }
    r.ask(
        h,
        A,
        Request::SetPanel {
            panel: "main".into(),
            tree,
        },
    )
    .unwrap();
}

/// A rig with two timed tracks on the chart.
fn timed_tracks() -> (Rig, FakeHost) {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    let now = r.now_ms();
    let tracks = two_tracks()
        .into_iter()
        .map(|f| (f, now - 3_600_000, now + 3_600_000))
        .collect();
    r.set_timed_layer(&h, A, LINES, tracks).unwrap();
    (r, h)
}

/// Everything of A that the chart would draw or take a tap on: all there,
/// or none of it.
fn assert_on_chart(r: &Rig, on: bool, when: &str) {
    let (x, y, _, _) = tile_at(10.0, 20.5, 8);
    assert_eq!(r.engine.plugin_on_chart(A), on, "{when}");
    assert_eq!(r.tile(A, LINES, 8, x, y).is_some(), on, "tile, {when}");
    assert_eq!(!r.engine.plugin_places().is_empty(), on, "places, {when}");
    assert_eq!(pick(r, 10.0, 20.5).is_some(), on, "pick, {when}");
    assert_eq!(
        !r.engine.plugin_time_steps().is_empty(),
        on,
        "steps, {when}"
    );
}

fn layer_events(r: &Rig, rx: &std::sync::mpsc::Receiver<dhruva_engine::EngineEvent>) -> usize {
    r.advance_ms(1000);
    changed(rx)
}

#[test]
fn drawing_with_the_hint_is_there_only_while_the_panel_is_open() {
    let (r, h) = timed_tracks();
    set_main(&r, &h, true);
    assert!(r.engine.plugin_goes_with_panel(A));
    assert!(r.engine.plugin_shown(A), "the person has no switch to set");
    assert_on_chart(&r, false, "closed");

    let rx = r.engine.subscribe();
    r.engine.set_open_plugin_panel(Some(A));
    assert_on_chart(&r, true, "open");
    assert_eq!(layer_events(&r, &rx), 1, "told once");
    r.engine.set_open_plugin_panel(Some(A));
    assert_eq!(layer_events(&r, &rx), 0, "nothing changed");

    r.engine.set_open_plugin_panel(Some("org.other"));
    assert_on_chart(&r, false, "another plugin's panel");
    assert_eq!(layer_events(&r, &rx), 1);
    r.engine.set_open_plugin_panel(None);
    assert_eq!(layer_events(&r, &rx), 0, "it was off already");

    r.engine.set_open_plugin_panel(Some(A));
    assert_eq!(layer_events(&r, &rx), 1);
    r.engine.set_open_plugin_panel(None);
    assert_on_chart(&r, false, "closed again");
    assert_eq!(layer_events(&r, &rx), 1);
}

#[test]
fn a_hint_that_arrives_hides_and_one_that_goes_gives_back_the_switch() {
    let (r, h) = timed_tracks();
    set_main(&r, &h, false);
    assert_on_chart(&r, true, "no hint");
    let rx = r.engine.subscribe();
    set_main(&r, &h, true);
    assert_on_chart(&r, false, "the hint arrived");
    assert_eq!(layer_events(&r, &rx), 1);
    set_main(&r, &h, true);
    assert_eq!(layer_events(&r, &rx), 0, "the same again");
    set_main(&r, &h, false);
    assert!(!r.engine.plugin_goes_with_panel(A));
    assert_on_chart(&r, true, "the hint went");
    assert_eq!(layer_events(&r, &rx), 1);
}

/// A person who switched the plugin off before it asked to go with its
/// panel has no switch any more to turn it back on.
#[test]
fn an_old_switch_off_does_not_hide_it_while_open() {
    let (r, h) = timed_tracks();
    r.engine.set_plugin_shown(A, false).unwrap();
    set_main(&r, &h, true);
    assert!(r.engine.plugin_shown(A));
    r.engine.set_open_plugin_panel(Some(A));
    assert_on_chart(&r, true, "open");
    set_main(&r, &h, false);
    assert!(!r.engine.plugin_shown(A), "the switch is kept");
    assert_on_chart(&r, false, "back to the switch");
}

/// The root may be replaced on its own.
#[test]
fn an_update_of_the_root_node_changes_the_hint() {
    let (r, h) = timed_tracks();
    set_main(&r, &h, true);
    let node = UiNode::new("root", UiKind::Column, vec![]);
    r.ask(
        &h,
        A,
        Request::UpdateNode {
            panel: "main".into(),
            node,
        },
    )
    .unwrap();
    assert!(!r.engine.plugin_goes_with_panel(A));
}

#[test]
fn without_the_hint_opening_and_closing_change_nothing() {
    let (r, h) = timed_tracks();
    set_main(&r, &h, false);
    let rx = r.engine.subscribe();
    for open in [Some(A), Some("org.other"), None] {
        r.engine.set_open_plugin_panel(open);
        assert_on_chart(&r, true, "open or closed");
    }
    assert_eq!(layer_events(&r, &rx), 0);
}

#[test]
fn a_stopped_plugin_keeps_its_answer_and_an_uninstall_forgets_it() {
    let (r, h) = timed_tracks();
    set_main(&r, &h, true);
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "boom".into(),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    let (x, y, _, _) = tile_at(10.0, 20.5, 8);
    assert!(r.engine.plugin_goes_with_panel(A));
    assert!(
        r.tile(A, LINES, 8, x, y).is_none(),
        "its layer is held, closed"
    );
    r.engine.set_open_plugin_panel(Some(A));
    assert!(r.tile(A, LINES, 8, x, y).is_some(), "open");
    r.engine.plugin_remove(A).unwrap();
    r.engine.plugins_barrier();
    wait_until("forgotten", || !r.engine.plugin_goes_with_panel(A));
}

#[test]
fn the_open_panel_can_be_told_with_no_plugins() {
    let r = Rig::new(vec![]);
    r.engine.set_open_plugin_panel(Some(A));
    r.engine.set_open_plugin_panel(None);
    assert!(r.engine.plugin_on_chart(A));
    assert!(!r.engine.plugin_goes_with_panel(A));
}

// ---------------------------------------------------------------- bounds

/// South, west, north and east of a layer of `A`.
fn bounds(r: &Rig, layer: &str) -> Option<[f64; 4]> {
    r.engine
        .plugin_layer_bounds(A, layer)
        .map(|b| [b.south, b.west, b.north, b.east])
}

#[track_caller]
fn close(got: Option<[f64; 4]>, want: [f64; 4]) {
    let got = got.expect("bounds");
    assert!(
        got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9),
        "{got:?} is not {want:?}"
    );
}

/// The bounds of a layer of these features.
fn bounds_of(features: Vec<Feature>) -> Option<[f64; 4]> {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, features).unwrap();
    bounds(&r, RING)
}

#[test]
fn bounds_hold_lines_points_and_areas() {
    close(
        bounds_of(vec![
            line(vec![pt(50.0, -5.0), pt(52.0, -3.0)], 1.0),
            dot(48.0, -4.0),
            area(51.0, 1.0, 0.5, 100),
        ]),
        [48.0, -5.0, 52.0, 1.5],
    );
    close(bounds_of(vec![dot(10.0, 20.0)]), [10.0, 20.0, 10.0, 20.0]);
}

#[test]
fn bounds_across_the_date_line_take_the_narrow_way() {
    // Points on both sides.
    close(
        bounds_of(vec![dot(1.0, 179.0), dot(2.0, -178.0)]),
        [1.0, 179.0, 2.0, -178.0],
    );
    // A line that crosses, and a point west of it.
    close(
        bounds_of(vec![
            line(vec![pt(0.0, 170.0), pt(1.0, -170.0)], 1.0),
            dot(0.0, 160.0),
        ]),
        [0.0, 160.0, 1.0, -170.0],
    );
    // Either edge of the world is the same place.
    close(
        bounds_of(vec![dot(0.0, 180.0), dot(1.0, 170.0)]),
        [0.0, 170.0, 1.0, 180.0],
    );
}

#[test]
fn bounds_go_the_way_a_long_line_goes() {
    // Its two legs cover 200 degrees: the widest gap between the points
    // themselves would not tell which way round they go.
    close(
        bounds_of(vec![line(
            vec![pt(0.0, -100.0), pt(0.0, 0.0), pt(0.0, 100.0)],
            1.0,
        )]),
        [0.0, -100.0, 0.0, 100.0],
    );
}

#[test]
fn no_bounds_for_an_empty_unknown_or_hidden_layer() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    assert_eq!(bounds(&r, RING), None, "nothing sent yet");
    r.set_layer(&h, A, RING, vec![]).unwrap();
    assert_eq!(bounds(&r, RING), None, "empty");
    r.advance_ms(1000);
    r.set_layer(&h, A, RING, vec![dot(10.0, 10.0)]).unwrap();
    assert!(bounds(&r, RING).is_some());
    assert_eq!(bounds(&r, "nope"), None);
    assert_eq!(r.engine.plugin_layer_bounds("org.nobody", RING), None);
    r.engine.set_plugin_layer(A, RING, false, 1.0).unwrap();
    assert_eq!(bounds(&r, RING), None, "switched off");
    r.engine.set_plugin_layer(A, RING, true, 1.0).unwrap();
    r.engine.set_plugin_shown(A, false).unwrap();
    assert_eq!(bounds(&r, RING), None, "the plugin is switched off");
}

#[test]
fn bounds_leave_out_a_position_that_is_not_a_number() {
    close(
        bounds_of(vec![
            dot(10.0, 20.0),
            dot(f64::NAN, 30.0),
            dot(12.0, 22.0),
            line(vec![pt(0.0, 0.0), pt(1.0, f64::INFINITY)], 1.0),
            dot(11.0, 21.0),
        ]),
        [10.0, 20.0, 12.0, 22.0],
    );
}

// ---------------------------------------------------------------- the time a panel is about

/// A panel `main` of A whose root has these hints.
fn set_hints(r: &Rig, h: &FakeHost, hints: &[(&str, &str)]) {
    let mut tree = UiNode::new("root", UiKind::Column, vec![]);
    tree.hints = owned(hints);
    set_tree(r, h, tree);
}

fn owned(hints: &[(&str, &str)]) -> Vec<(String, String)> {
    hints
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn set_tree(r: &Rig, h: &FakeHost, tree: UiNode) {
    r.ask(
        h,
        A,
        Request::SetPanel {
            panel: "main".into(),
            tree,
        },
    )
    .unwrap();
}

fn span(r: &Rig) -> Option<(i64, i64)> {
    r.engine.plugin_time_span(A, "main")
}

fn near(r: &Rig, lat: f64, lon: f64) -> Option<i64> {
    r.engine
        .plugin_time_near(A, "main", GeoLatLon { lat, lon }, ZOOM, RADIUS)
}

/// A dot that is shown for one hour from `from`.
fn hour(lat: f64, lon: f64, from: i64) -> (Feature, i64, i64) {
    (dot(lat, lon), from, from + HOUR_MS - 1)
}

/// A rig whose panel names the timed layer `lines`.
fn timing(points: Vec<(Feature, i64, i64)>) -> (Rig, FakeHost) {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    r.set_timed_layer(&h, A, LINES, points).unwrap();
    set_hints(&r, &h, &[("time-at", LINES)]);
    (r, h)
}

fn stop(r: &Rig, h: &FakeHost) {
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "boom".into(),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
}

#[test]
fn a_panels_root_gives_the_time_span() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    // No panel yet.
    assert_eq!(span(&r), None);
    set_hints(&r, &h, &[("time-from", "1000"), ("time-to", "5000")]);
    assert_eq!(span(&r), Some((1000, 5000)));
    // The first and the last moment taken.
    set_hints(
        &r,
        &h,
        &[("time-from", "0"), ("time-to", "253402300799999")],
    );
    assert_eq!(span(&r), Some((0, 253_402_300_799_999)));
    // Another panel or plugin has none.
    assert_eq!(r.engine.plugin_time_span(A, "other"), None);
    assert_eq!(r.engine.plugin_time_span("org.nobody", "main"), None);
    stop(&r, &h);
    assert_eq!(span(&r), None);
}

#[test]
fn a_time_span_that_is_not_one_is_ignored() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    let bad: [&[(&str, &str)]; 9] = [
        &[("time-from", "1000")],
        &[("time-to", "5000")],
        &[("time-from", "soon"), ("time-to", "5000")],
        &[("time-from", "1000"), ("time-to", "5e3")],
        &[("time-from", "5000"), ("time-to", "1000")],
        &[("time-from", "5000"), ("time-to", "5000")],
        &[("time-from", "-1"), ("time-to", "5000")],
        &[("time-from", "1000"), ("time-to", "253402300800000")],
        &[],
    ];
    for hints in bad {
        set_hints(&r, &h, hints);
        assert_eq!(span(&r), None, "{hints:?}");
    }
    // Only the root says it.
    let mut below = UiNode::new("below", UiKind::Column, vec![]);
    below.hints = owned(&[("time-from", "1000"), ("time-to", "5000")]);
    set_tree(&r, &h, UiNode::new("root", UiKind::Column, vec![below]));
    assert_eq!(span(&r), None);
}

#[test]
fn a_tap_near_a_timed_point_gives_its_time_at_any_chart_time() {
    let (r, h) = timing(vec![]);
    let from = r.now_ms() + 48 * HOUR_MS;
    r.advance_ms(1_100);
    r.set_timed_layer(&h, A, LINES, vec![hour(10.0, 20.5, from)])
        .unwrap();
    assert_eq!(near(&r, 10.0, 20.51), Some(from));
    r.engine.set_chart_time(Some(from + 100 * HOUR_MS));
    assert_eq!(near(&r, 10.0, 20.51), Some(from));
    // Farther than the radius.
    assert_eq!(near(&r, 10.0, 20.6), None);
}

#[test]
fn lines_areas_texts_and_points_of_a_plain_layer_give_no_time() {
    let at = 1_000_000;
    let text = Feature {
        geometry: Geometry::Text {
            at: pt(10.0, 20.5),
            text: "06".into(),
        },
        ..dot(10.0, 20.5)
    };
    let all = |f: Feature| (f, at, at + HOUR_MS);
    let (r, h) = timing(vec![
        all(track("low", &[(10.0, 20.0), (10.0, 21.0)])),
        all(area(10.0, 20.5, 0.5, 100)),
        all(text),
    ]);
    assert_eq!(near(&r, 10.0, 20.5), None);
    // A layer with no times.
    r.advance_ms(1_100);
    r.set_layer(&h, A, LINES, vec![dot(10.0, 20.5)]).unwrap();
    r.advance_ms(1_100);
    assert_eq!(r.features(A, LINES), Some(1));
    assert_eq!(near(&r, 10.0, 20.5), None);
}

#[test]
fn only_a_named_layer_that_is_drawn_gives_a_time() {
    let (r, h) = timing(vec![hour(10.0, 20.5, 1_000_000)]);
    let hit = |r: &Rig| near(r, 10.0, 20.5);
    assert_eq!(hit(&r), Some(1_000_000));

    r.engine.set_plugin_layer(A, LINES, false, 1.0).unwrap();
    assert_eq!(hit(&r), None);
    r.engine.set_plugin_layer(A, LINES, true, 1.0).unwrap();

    r.engine.set_plugin_shown(A, false).unwrap();
    assert_eq!(hit(&r), None);
    r.engine.set_plugin_shown(A, true).unwrap();

    for hints in [&[][..], &[("time-at", "other")]] {
        set_hints(&r, &h, hints);
        assert_eq!(hit(&r), None, "{hints:?}");
    }
    set_hints(&r, &h, &[("time-at", LINES)]);
    assert!(hit(&r).is_some());

    stop(&r, &h);
    assert_eq!(r.features(A, LINES), Some(1));
    assert_eq!(hit(&r), None);
}

#[test]
fn a_time_is_found_across_180_degrees() {
    let (r, _h) = timing(vec![hour(0.0, 179.999, 1_000_000)]);
    for lon in [179.999, -179.999, 180.0, -180.0] {
        assert_eq!(near(&r, 0.0, lon), Some(1_000_000), "{lon}");
    }
    // Not the long way round.
    assert_eq!(near(&r, 0.0, 0.0), None);
}

#[test]
fn a_route_out_and_back_stays_on_the_leg_shown() {
    let out = 10 * HOUR_MS;
    let back = 30 * HOUR_MS;
    // At zoom 10, 0.001 degrees of longitude is about 0.7 px: the point of
    // the way back is 3 px from the one out, the last one 7 px.
    let (r, _h) = timing(vec![
        hour(10.0, 20.5, out),
        hour(10.0, 20.5041, back),
        hour(10.0, 20.51, 50 * HOUR_MS),
    ]);
    for (chart, want) in [(0, out), (29, back), (100, back)] {
        r.engine.set_chart_time(Some(chart * HOUR_MS));
        assert_eq!(near(&r, 10.0, 20.5), Some(want), "{chart}");
    }
}

#[test]
fn the_time_found_is_kept_inside_the_panels_span() {
    let (r, h) = timing(vec![hour(10.0, 20.5, 1000), hour(12.0, 20.5, 9000)]);
    set_hints(
        &r,
        &h,
        &[
            ("time-from", "2000"),
            ("time-to", "8000"),
            ("time-at", LINES),
        ],
    );
    assert_eq!(near(&r, 10.0, 20.5), Some(2000));
    assert_eq!(near(&r, 12.0, 20.5), Some(8000));
}

#[test]
fn a_tap_with_numbers_that_are_none_gives_no_time() {
    let (r, _h) = timing(vec![hour(10.0, 20.5, 1_000_000)]);
    for (lat, lon, zoom, radius) in [
        (f64::NAN, 20.5, ZOOM, RADIUS),
        (10.0, f64::INFINITY, ZOOM, RADIUS),
        (10.0, 20.5, f64::NAN, RADIUS),
        (10.0, 20.5, ZOOM, f64::NAN),
        (10.0, 20.5, ZOOM, -1.0),
    ] {
        let at = GeoLatLon { lat, lon };
        assert_eq!(r.engine.plugin_time_near(A, "main", at, zoom, radius), None);
    }
}

/// As Routing times its boat's places: each up to the moment before the next.
fn places(at: &[(f64, f64)], from: i64) -> Vec<(Feature, i64, i64)> {
    let n = at.len();
    let mut out = Vec::new();
    for (i, &(lat, lon)) in at.iter().enumerate() {
        let start = from + i as i64 * 1000;
        let end = start + 999 + i64::from(i + 1 == n);
        out.push((dot(lat, lon), start, end));
    }
    out
}

fn near_close(r: &Rig, lat: f64, lon: f64) -> Option<i64> {
    let at = GeoLatLon { lat, lon };
    r.engine.plugin_time_near(A, "main", at, 16.0, RADIUS)
}

#[test]
fn between_places_that_follow_on_a_tap_gives_the_nearer_ones_time() {
    // 0.15 nm apart at 50° N: 180 px at zoom 16, and a radius is far less.
    let (a, b) = ((50.0, 5.0), (50.0025, 5.0));
    // The next one starts as this one ends, or 1 ms after, as Routing's do.
    for end in [1999, 2000] {
        let (r, _h) = timing(vec![
            (dot(a.0, a.1), 1000, end),
            (dot(b.0, b.1), 2000, 3000),
        ]);
        assert_eq!(near_close(&r, 50.0011, 5.0), Some(1000), "{end}");
        assert_eq!(near_close(&r, 50.0014, 5.0), Some(2000), "{end}");
        // Far off the way.
        assert_eq!(near_close(&r, 50.00125, 5.002), None);
        // Past its end is not the way.
        assert_eq!(near_close(&r, 50.005, 5.0), None);
    }
}

#[test]
fn the_way_between_places_crosses_180_degrees() {
    let (r, _h) = timing(places(&[(0.0, 179.9985), (0.0, -179.9985)], 1000));
    assert_eq!(near_close(&r, 0.0, 179.9999), Some(1000));
    assert_eq!(near_close(&r, 0.0, -179.9999), Some(2000));
    // Not the long way round.
    assert_eq!(near_close(&r, 0.0, 0.0), None);
}

#[test]
fn a_gap_in_time_is_not_bridged() {
    let (r, _h) = timing(vec![
        (dot(50.0, 5.0), 1000, 1998),
        (dot(50.0025, 5.0), 2000, 3000),
    ]);
    assert_eq!(near_close(&r, 50.0011, 5.0), None);
    // Each still takes a tap of its own.
    assert_eq!(near_close(&r, 50.0, 5.0), Some(1000));
    assert_eq!(near_close(&r, 50.0025, 5.0), Some(2000));
}

#[test]
fn boats_with_the_same_times_are_not_joined() {
    let mut all = places(&[(50.0, 5.0), (50.0025, 5.0)], 1000);
    all.extend(places(&[(50.0, 5.01), (50.0025, 5.01)], 1000));
    let (r, _h) = timing(all);
    for lon in [5.0, 5.005, 5.01] {
        assert_eq!(near_close(&r, 50.00125, lon), None, "{lon}");
    }
}

#[test]
fn a_way_out_and_back_gives_the_leg_shown() {
    let line = [(50.0, 5.0), (50.0025, 5.0)];
    let back = 30 * HOUR_MS;
    let mut all = places(&line, 1000);
    all.extend(places(&[line[1], line[0]], back));
    let (r, _h) = timing(all);
    for (chart, want) in [(0, 1000), (40 * HOUR_MS, back + 1000)] {
        r.engine.set_chart_time(Some(chart));
        assert_eq!(near_close(&r, 50.0011, 5.0), Some(want), "{chart}");
    }
}

/// A route list on the panel, as Routing's: two lines 12 px apart at zoom 10
/// (`low` at 10° N, `high` north of it) and the boat's places along `low`.
fn two_routes(high: &[(f64, f64)], listed: bool) -> (Rig, FakeHost) {
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    // Lines are on the chart whatever its time, as Routing's.
    let always = |f: Feature| (f, 0, 4_102_444_800_000);
    let mut all = vec![
        always(track("low", &[(10.0, 20.0), (10.0, 20.2)])),
        always(track("high", high)),
    ];
    let along: Vec<(f64, f64)> = (0..=20)
        .map(|i| (10.0, 20.0 + f64::from(i) * 0.01))
        .collect();
    all.extend(places(&along, 1000));
    r.set_timed_layer(&h, A, LINES, all).unwrap();
    let mut tree = UiNode::new("root", UiKind::Column, vec![]);
    if listed {
        tree.children = vec![list_of(&["low", "high"], Some(LINES))];
    }
    tree.hints = owned(&[("time-at", LINES)]);
    set_tree(&r, &h, tree);
    (r, h)
}

/// 12 px north of `low`.
const HIGH: f64 = 10.0162;

#[test]
fn a_tap_on_another_route_gives_no_time() {
    let (r, _h) = two_routes(&[(HIGH, 20.0), (HIGH, 20.2)], true);
    assert_eq!(near(&r, HIGH, 20.1), None);
    // The tap goes on, and picks it.
    assert_eq!(pick(&r, HIGH, 20.1), Some("high".into()));
    assert_eq!(near(&r, 10.0, 20.1), Some(11_000));
    // About 5 px from the one and 7 px from the other: too close to call.
    assert!(near(&r, 10.007, 20.1).is_some());
}

#[test]
fn where_routes_cross_or_run_together_the_tap_still_gives_the_time() {
    // Crosses `low` at 20.1 E.
    let (r, _h) = two_routes(&[(10.05, 20.05), (9.95, 20.15)], true);
    assert_eq!(near(&r, 10.0, 20.1), Some(11_000));
    let (r, _h) = two_routes(&[(10.0, 20.0), (10.0, 20.2)], true);
    assert_eq!(near(&r, 10.0, 20.1), Some(11_000));
}

#[test]
fn with_no_chart_list_a_nearer_line_takes_nothing() {
    let (r, _h) = two_routes(&[(HIGH, 20.0), (HIGH, 20.2)], false);
    assert!(near(&r, HIGH, 20.1).is_some());
}

/// A tack: `low` runs east, turns 90° at (10° N, 20.1° E) and runs north,
/// with a timed place at each end only, so the way between them cuts the
/// corner. `high` is the same shape 12 px south and east. Gives, for `zoom`,
/// the rig and the place so many px east and north of the corner.
fn tack(zoom: f64) -> (Rig, FakeHost, impl Fn(f64, f64) -> (f64, f64)) {
    let px = 360.0 / (256.0 * zoom.exp2());
    let at = move |east: f64, north: f64| (10.0 + north * px * 0.985, 20.1 + east * px);
    let r = Rig::new(vec![plug(A)]);
    let h = up_pick(&r);
    let always = |f: Feature| (f, 0, 4_102_444_800_000);
    let (from, corner, to) = (at(-20.0, 0.0), at(0.0, 0.0), at(0.0, 20.0));
    let mut all = vec![
        always(track("low", &[from, corner, to])),
        always(track(
            "high",
            &[at(-20.0, -12.0), at(12.0, -12.0), at(12.0, 20.0)],
        )),
    ];
    all.extend(places(&[from, to], 1000));
    r.set_timed_layer(&h, A, LINES, all).unwrap();
    let mut tree = UiNode::new("root", UiKind::Column, vec![]);
    tree.children = vec![list_of(&["low", "high"], Some(LINES))];
    tree.hints = owned(&[("time-at", LINES)]);
    set_tree(&r, &h, tree);
    (r, h, at)
}

#[test]
fn a_tap_on_a_tack_gives_the_time() {
    for zoom in [15.0, 16.0] {
        let (r, _h, at) = tack(zoom);
        let near = |(lat, lon): (f64, f64)| {
            let tap = GeoLatLon { lat, lon };
            r.engine.plugin_time_near(A, "main", tap, zoom, RADIUS)
        };
        // The corner is 14 px from the way that cuts it.
        assert!(near(at(0.0, 0.0)).is_some(), "corner at {zoom}");
        assert!(near(at(-10.0, 0.0)).is_some(), "leg at {zoom}");
        // The other route's line is still its own.
        assert_eq!(near(at(-10.0, -12.0)), None, "other at {zoom}");
    }
}
