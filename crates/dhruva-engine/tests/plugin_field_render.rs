// SPDX-License-Identifier: GPL-3.0-or-later
//! Field tiles (weather plan, Task B3): field layers, the tile call, the
//! ramps, the shading PNG, the `numbers` look and the field tile cache.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;
#[path = "support/layers_rig.rs"]
mod rig;

use dhruva_core::{ColourMode, LatLon, lonlat_to_world_px};
use dhruva_engine::plugins::field_render::{
    FIELD_CACHE_BYTES, FieldLook, FieldTile, NUMBERS_SPACING_MM, numbers_spacing_px, ramps,
};
use dhruva_engine::plugins::layers::{FILL_ALPHA_CAP, FILL_ALPHA_CAP_NIGHT};
use dhruva_plugin_protocol::*;
use dhruva_s52::drawlist::{DrawItem, DrawList};
use rig::*;

const HOUR: i64 = 3_600_000;
/// The chart time of the tests: not "now", so nothing moves with the clock.
const T0: i64 = 1_700_000_000_000;
const KN: f32 = 1852.0 / 3600.0;

fn area(south: f64, west: f64, north: f64, east: f64) -> Bbox {
    Bbox {
        south_deg: south,
        west_deg: west,
        north_deg: north,
        east_deg: east,
    }
}

/// A grid whose value at (component, row, column) is `f`.
fn grid(a: Bbox, cols: u32, rows: u32, comps: usize, f: &dyn Fn(usize, u32, u32) -> f32) -> Grid {
    let mut values = Vec::new();
    for comp in 0..comps {
        for r in 0..rows {
            for c in 0..cols {
                values.push(f(comp, r, c));
            }
        }
    }
    Grid {
        area: a,
        columns: cols,
        rows,
        values,
    }
}

struct Pub<'a> {
    dataset: &'a str,
    quantity: FieldQuantity,
    part: u8,
    area: Bbox,
    cols: u32,
    rows: u32,
    times: Vec<i64>,
}

/// Publish a field straight into the store; the values are `f`.
fn publish(r: &Rig, p: &Pub, f: &dyn Fn(usize, u32, u32) -> f32) -> String {
    let comps = p.quantity.components();
    let grids = p
        .times
        .iter()
        .map(|_| grid(p.area, p.cols, p.rows, comps, f))
        .collect();
    r.engine
        .plugin_fields()
        .expect("a field store")
        .publish(
            A,
            FieldMeta {
                dataset: p.dataset.into(),
                quantity: p.quantity,
                level: FieldLevel::Surface,
                part: p.part,
                run_time_ms: p.times[0],
                valid_times_ms: p.times.clone(),
                source: "Test model".into(),
            },
            grids,
        )
        .expect("published")
}

/// A field over most of the world, so any tile of the tests is inside it.
fn wide(dataset: &str, quantity: FieldQuantity) -> Pub<'_> {
    Pub {
        dataset,
        quantity,
        part: 0,
        area: area(-60.0, -170.0, 60.0, 170.0),
        cols: 341,
        rows: 121,
        times: vec![T0, T0 + 3 * HOUR],
    }
}

fn rig() -> Rig {
    let r = Rig::new(vec![plug(A)]);
    r.engine.set_chart_time(Some(T0 + HOUR));
    r
}

/// The id of the one field layer of `quantity`.
fn layer_of(r: &Rig, q: FieldQuantity) -> String {
    r.engine
        .field_layers()
        .into_iter()
        .find(|l| l.quantity == q)
        .expect("a field layer")
        .id
}

fn tile(r: &Rig, layer: &str, (z, x, y): (u8, u32, u32), mode: ColourMode) -> Option<FieldTile> {
    r.engine
        .field_tile(layer, z, x, y, PPM, mode)
        .expect("a tile call")
}

/// z3, x4, y3: lon 0 to 45, lat 0 to 41.
const TILE: (u8, u32, u32) = (3, 4, 3);

fn png(t: Option<FieldTile>) -> image::RgbaImage {
    match t {
        Some(FieldTile::Png(b)) => image::load_from_memory(&b).expect("a PNG").to_rgba8(),
        other => panic!("not a PNG: {other:?}"),
    }
}

fn list(t: Option<FieldTile>) -> DrawList {
    match t {
        Some(FieldTile::DrawList(b)) => DrawList::decode(&b).expect("a draw list"),
        other => panic!("not a draw list: {other:?}"),
    }
}

fn texts_of(l: &DrawList) -> Vec<String> {
    l.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn switch(r: &Rig, id: &str, look: FieldLook) {
    r.engine.set_field_layer(id, true, look).unwrap();
}

// ------------------------------------------------------------------ ramps

#[test]
fn night_tables_have_no_white_and_at_most_6_bands() {
    let night = dhruva_s52::plugin_palette(ColourMode::Night);
    let ceiling = night.iter().flat_map(|c| [c[0], c[1], c[2]]).max().unwrap();
    assert!(ceiling < 255, "the night palette has no white");
    let mut shaded = 0;
    for q in ramps::SHADED {
        shaded += 1;
        let n = ramps::ramp(*q, ColourMode::Night).expect("a night ramp");
        assert!(
            !n.bands.is_empty() && n.bands.len() <= 6,
            "{q:?}: {} night bands",
            n.bands.len()
        );
        for b in &n.bands {
            let c = night[usize::from(b.colour)];
            assert!(
                c[0] <= ceiling && c[1] <= ceiling && c[2] <= ceiling,
                "{q:?}: {c:?}"
            );
            assert!(c[1] == 0 && c[2] == 0, "{q:?}: red only, not {c:?}");
            assert_eq!(c[3], 255);
        }
        // Day and Dusk: colour-blind safe ramps, ramp 0 to 9 of the palette.
        for mode in [ColourMode::Day, ColourMode::Dusk] {
            let d = ramps::ramp(*q, mode).expect("a ramp");
            assert!(d.bands.len() >= 2 && d.bands.len() <= 10);
            for b in &d.bands {
                assert!((6..16).contains(&b.colour), "{q:?}: colour id {}", b.colour);
            }
            let lows: Vec<f32> = d.bands.iter().map(|b| b.lo).collect();
            assert!(lows.windows(2).all(|w| w[0] < w[1]), "{q:?}: {lows:?}");
        }
    }
    assert_eq!(shaded, 6, "wind, gust, pressure, waves, rain, current");
}

#[test]
fn speed_steps_are_in_knots_and_rain_has_a_floor() {
    let w = ramps::ramp(FieldQuantity::WindMps, ColourMode::Day).unwrap();
    assert_eq!(w.bands[1].lo, 5.0);
    assert_eq!(ramps::to_display(FieldQuantity::WindMps, 10.0), 10.0 / KN);
    let rain = ramps::ramp(FieldQuantity::RainRateKgM2S, ColourMode::Day).unwrap();
    assert_eq!(rain.floor, Some(0.1));
    assert_eq!(rain.colour_of(0.05), None);
    assert!(rain.colour_of(0.2).is_some());
    let waves = ramps::ramp(FieldQuantity::WaveHeightM, ColourMode::Day).unwrap();
    assert_eq!(waves.bands[1].lo, 0.5, "wave height steps are in metres");
}

// ---------------------------------------------------------------- shading

#[test]
fn shading_alpha_capped() {
    let r = rig();
    // 10 m/s from the west: 19 kn.
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, _, _| {
        if comp == 0 { 10.0 } else { 0.0 }
    });
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Shading);
    for (mode, cap) in [
        (ColourMode::Day, FILL_ALPHA_CAP),
        (ColourMode::Dusk, FILL_ALPHA_CAP),
        (ColourMode::Night, FILL_ALPHA_CAP_NIGHT),
    ] {
        let img = png(tile(&r, &id, TILE, mode));
        assert_eq!(img.dimensions(), (256, 256));
        let alphas: Vec<u8> = img.pixels().map(|p| p[3]).collect();
        assert_eq!(*alphas.iter().max().unwrap(), cap, "{mode:?}");
        assert!(alphas.iter().all(|a| *a == 0 || *a == cap), "{mode:?}");
        if mode == ColourMode::Night {
            let night = dhruva_s52::plugin_palette(ColourMode::Night);
            let ceiling = night.iter().map(|c| c[0]).max().unwrap();
            for p in img.pixels().filter(|p| p[3] > 0) {
                assert!(p[0] <= ceiling && p[1] == 0 && p[2] == 0, "{p:?}");
            }
        }
    }
}

#[test]
fn rain_below_0_1_mm_h_transparent() {
    let r = rig();
    // Lon -170 + column: under 20°E it rains 0.05 mm/h, from there 0.2.
    let to_rate = |mm_h: f32| mm_h / 3600.0;
    publish(
        &r,
        &wide("run", FieldQuantity::RainRateKgM2S),
        &|_, _, c| {
            if c < 190 { to_rate(0.05) } else { to_rate(0.2) }
        },
    );
    let id = layer_of(&r, FieldQuantity::RainRateKgM2S);
    switch(&r, &id, FieldLook::Shading);
    let img = png(tile(&r, &id, TILE, ColourMode::Day));
    // The tile runs from lon 0 to 45: pixel 28 is 5°E, pixel 227 is 40°E.
    let at = |x: u32| img.get_pixel(x, 100)[3];
    assert_eq!(at(28), 0, "0.05 mm/h is not drawn");
    assert_eq!(at(227), FILL_ALPHA_CAP, "0.2 mm/h is");
}

#[test]
fn tile_across_180_has_no_gap() {
    let r = rig();
    let times = vec![T0, T0 + 3 * HOUR];
    // One field in two parts: 170°E to 180°, and -180° to -170°.
    for (part, west, east) in [(0u8, 170.0, 180.0), (1, -180.0, -170.0)] {
        publish(
            &r,
            &Pub {
                dataset: "run",
                quantity: FieldQuantity::WindMps,
                part,
                area: area(0.0, west, 20.0, east),
                cols: 11,
                rows: 21,
                times: times.clone(),
            },
            &|comp, _, _| if comp == 0 { 8.0 } else { 0.0 },
        );
    }
    let layers = r.engine.field_layers();
    assert_eq!(layers.len(), 1, "the two parts are one layer");
    let id = layers[0].id.clone();
    switch(&r, &id, FieldLook::Shading);
    // The whole world is one tile at z0.
    let img = png(tile(&r, &id, (0, 0, 0), ColourMode::Day));
    let (_, y) = lonlat_to_world_px(
        LatLon {
            lat: 10.0,
            lon: 0.0,
        },
        0,
    );
    let y = y as u32;
    let x_of = |lon: f64| ((lon + 180.0) / 360.0 * 256.0) as u32;
    for x in (0..=x_of(-170.5)).chain(x_of(170.5)..256) {
        assert_eq!(
            img.get_pixel(x, y)[3],
            FILL_ALPHA_CAP,
            "a gap at pixel {x} (lon {:.1})",
            f64::from(x) / 256.0 * 360.0 - 180.0
        );
    }
    // Nothing smeared into the sea between.
    assert_eq!(img.get_pixel(128, y)[3], 0);
    assert_eq!(img.get_pixel(x_of(-150.0), y)[3], 0);
    assert_eq!(img.get_pixel(x_of(150.0), y)[3], 0);
}

// ------------------------------------------------------------------ time

#[test]
fn outside_time_range_draws_nothing() {
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::PressureMslPa),
        &|_, _, _| 101_300.0,
    );
    let id = layer_of(&r, FieldQuantity::PressureMslPa);
    switch(&r, &id, FieldLook::Shading);
    let info = |r: &Rig| {
        r.engine
            .field_layers()
            .into_iter()
            .find(|l| l.id == id)
            .unwrap()
    };
    // Inside the range (T0 to T0 + 3 h): between the steps it is drawn.
    assert!(info(&r).in_range_at_chart_time);
    assert!(tile(&r, &id, TILE, ColourMode::Day).is_some());
    for outside in [T0 - HOUR, T0 + 4 * HOUR] {
        r.engine.set_chart_time(Some(outside));
        assert!(!info(&r).in_range_at_chart_time);
        assert!(tile(&r, &id, TILE, ColourMode::Day).is_none(), "{outside}");
        r.engine
            .set_field_layer(&id, true, FieldLook::Numbers)
            .unwrap();
        assert!(tile(&r, &id, TILE, ColourMode::Day).is_none(), "numbers");
        switch(&r, &id, FieldLook::Shading);
    }
    // The edges are inside.
    for edge in [T0, T0 + 3 * HOUR] {
        r.engine.set_chart_time(Some(edge));
        assert!(info(&r).in_range_at_chart_time);
    }
}

// ---------------------------------------------------------------- numbers

#[test]
fn numbers_in_knots_for_wind() {
    let r = rig();
    // 10 m/s: 19.4 kn.
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, _, _| {
        if comp == 0 { 6.0 } else { 8.0 }
    });
    let id = layer_of(&r, FieldQuantity::WindMps);
    // A new layer starts off.
    let l = r.engine.field_layers().remove(0);
    assert!(!l.on);
    assert!(tile(&r, &id, TILE, ColourMode::Day).is_none());
    // Wind's default look is barbs, which B3b builds: numbers until then.
    assert_eq!(l.look, FieldLook::Barbs);
    r.engine.set_field_layer(&id, true, l.look).unwrap();
    let day = list(tile(&r, &id, TILE, ColourMode::Day));
    let texts = texts_of(&day);
    assert!(!texts.is_empty());
    assert!(texts.iter().all(|t| t == "19"), "{texts:?}");
    // The labels sit on a lattice a fixed number of mm apart.
    let step = numbers_spacing_px(PPM) as f32 * 16.0;
    assert!((numbers_spacing_px(PPM) as f32 / PPM - NUMBERS_SPACING_MM).abs() < 0.2);
    let mut xs: Vec<f32> = day
        .items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Text { at, .. } => Some(at[0]),
            _ => None,
        })
        .collect();
    xs.sort_by(f32::total_cmp);
    xs.dedup();
    assert!(xs.len() >= 2);
    assert!(xs.windows(2).all(|w| (w[1] - w[0] - step).abs() < 0.01));
    // Text uses the palette's primary role; Night has the same list.
    for i in &day.items {
        if let DrawItem::Text { colour, .. } = i {
            assert_eq!(*colour, 0);
        }
    }
    assert_eq!(
        texts_of(&list(tile(&r, &id, TILE, ColourMode::Night))),
        texts
    );
}

#[test]
fn numbers_for_the_other_quantities() {
    let one = |q, v: f32| {
        let r = rig();
        publish(&r, &wide("run", q), &|_, _, _| v);
        let id = layer_of(&r, q);
        switch(&r, &id, FieldLook::Numbers);
        match tile(&r, &id, TILE, ColourMode::Day) {
            None => Vec::new(),
            some => texts_of(&list(some)),
        }
    };
    let all = |t: Vec<String>, want: &str| {
        assert!(
            !t.is_empty() && t.iter().all(|s| s == want),
            "{want}: {t:?}"
        )
    };
    all(one(FieldQuantity::GustMps, 10.0), "19");
    all(one(FieldQuantity::PressureMslPa, 101_320.0), "1013");
    all(one(FieldQuantity::WaveHeightM, 2.34), "2.3");
    all(one(FieldQuantity::WavePeriodMeanS, 8.4), "8");
    all(one(FieldQuantity::RainRateKgM2S, 2.0 / 3600.0), "2.0");
    // Nothing is written for rain under 0.1 mm/h.
    assert!(one(FieldQuantity::RainRateKgM2S, 0.05 / 3600.0).is_empty());
}

// ------------------------------------------------------------------ cache

#[test]
fn field_cache_never_touches_chart_cache() {
    let r = rig();
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, _, _| {
        if comp == 0 { 10.0 } else { 0.0 }
    });
    let id = layer_of(&r, FieldQuantity::WindMps);
    let (charts, plugin_layers) = (
        r.engine.cached_vector_tiles(),
        r.engine.plugin_layer_cache_entries(),
    );
    for look in [FieldLook::Shading, FieldLook::Numbers] {
        switch(&r, &id, look);
        assert!(tile(&r, &id, TILE, ColourMode::Day).is_some());
        assert!(tile(&r, &id, TILE, ColourMode::Day).is_some());
    }
    assert_eq!(r.engine.field_cache_stats().0, 2, "one entry for each look");
    assert_eq!(r.engine.cached_vector_tiles(), charts);
    assert_eq!(r.engine.plugin_layer_cache_entries(), plugin_layers);
}

#[test]
fn field_cache_is_bounded() {
    assert_eq!(
        FIELD_CACHE_BYTES,
        if cfg!(target_os = "android") {
            4 << 20
        } else {
            8 << 20
        }
    );
    let r = rig();
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, _, _| {
        if comp == 0 { 10.0 } else { 0.0 }
    });
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Numbers);
    r.engine.plugin_test_field_cache_cap(6_000);
    for k in 0..60 {
        // Each chart time is a key of its own.
        r.engine.set_chart_time(Some(T0 + HOUR + k * 1000));
        assert!(tile(&r, &id, TILE, ColourMode::Day).is_some());
        let (entries, bytes) = r.engine.field_cache_stats();
        assert!(bytes <= 6_000, "{bytes} bytes in {entries} entries");
    }
    let (entries, _) = r.engine.field_cache_stats();
    assert!(entries > 0 && entries < 60, "{entries} entries");
}

#[test]
fn replace_keeps_the_layer_and_drops_its_cache() {
    let r = rig();
    let first = publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, _, _| {
        if comp == 0 { 10.0 } else { 0.0 }
    });
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Numbers);
    assert_eq!(
        texts_of(&list(tile(&r, &id, TILE, ColourMode::Day)))[0],
        "19"
    );
    assert_eq!(r.engine.field_cache_stats().0, 1);
    // The same field again, with other values.
    let w = wide("run", FieldQuantity::WindMps);
    let grids = w
        .times
        .iter()
        .map(|_| {
            grid(w.area, w.cols, w.rows, 2, &|comp, _, _| {
                if comp == 0 { 5.0 } else { 0.0 }
            })
        })
        .collect();
    r.engine
        .plugin_fields()
        .unwrap()
        .replace(
            A,
            &first,
            FieldMeta {
                dataset: "run".into(),
                quantity: FieldQuantity::WindMps,
                level: FieldLevel::Surface,
                part: 0,
                run_time_ms: T0,
                valid_times_ms: w.times.clone(),
                source: "Test model".into(),
            },
            grids,
        )
        .unwrap();
    let layers = r.engine.field_layers();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].id, id, "the id outlives a replace");
    assert!(
        layers[0].on && layers[0].look == FieldLook::Numbers,
        "prefs"
    );
    assert_eq!(r.engine.field_cache_stats().0, 0, "its entries went");
    assert_eq!(
        texts_of(&list(tile(&r, &id, TILE, ColourMode::Day)))[0],
        "10"
    );
    // Removing the field drops the layer and what it cached.
    r.engine.plugin_fields().unwrap().remove(A, &first).unwrap();
    assert!(r.engine.field_layers().is_empty());
    assert_eq!(r.engine.field_cache_stats().0, 0);
    assert!(tile(&r, &id, TILE, ColourMode::Day).is_none());
}

// ---------------------------------------------------- the tile call itself

#[test]
fn a_tile_over_budget_is_none_and_not_cached() {
    let r = rig();
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, _, _| {
        if comp == 0 { 10.0 } else { 0.0 }
    });
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Shading);
    r.engine.plugin_set_tile_budget_ms(0);
    assert!(tile(&r, &id, TILE, ColourMode::Day).is_none());
    assert_eq!(r.engine.field_cache_stats().0, 0, "a miss is not kept");
    r.engine.plugin_set_tile_budget_ms(60_000);
    assert!(tile(&r, &id, TILE, ColourMode::Day).is_some());
}

#[test]
fn a_tile_off_the_field_is_none() {
    let r = rig();
    publish(
        &r,
        &Pub {
            area: area(0.0, 0.0, 10.0, 10.0),
            cols: 11,
            rows: 11,
            ..wide("run", FieldQuantity::WindMps)
        },
        &|comp, _, _| if comp == 0 { 10.0 } else { 0.0 },
    );
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Shading);
    // Lon -180 to -135: far from the field.
    assert!(tile(&r, &id, (3, 0, 3), ColourMode::Day).is_none());
    assert!(
        r.engine
            .field_tile(&id, 3, 99, 3, PPM, ColourMode::Day)
            .is_err(),
        "a tile off the world is an error"
    );
    assert!(
        tile(&r, "no such layer", TILE, ColourMode::Day).is_none(),
        "an unknown layer is nothing"
    );
}

#[test]
fn what_is_shown_is_kept_and_read() {
    let r = rig();
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, _, _| {
        if comp == 0 { 10.0 } else { 0.0 }
    });
    let id = layer_of(&r, FieldQuantity::WindMps);
    let here = |r: &Rig| r.engine.plugin_field_values_at(20.0, 20.0, None).unwrap();
    assert!(here(&r).is_empty(), "a layer that is off is not shown");
    switch(&r, &id, FieldLook::Numbers);
    assert_eq!(here(&r).len(), 1, "the dataset of a layer that is on is");
    r.engine
        .set_field_layer(&id, false, FieldLook::Numbers)
        .unwrap();
    assert!(here(&r).is_empty());
    // A look the quantity does not have is refused; so is an unknown layer.
    assert!(
        r.engine
            .set_field_layer(&id, true, FieldLook::Isolines)
            .is_err()
    );
    assert!(
        r.engine
            .set_field_layer("nope", true, FieldLook::Numbers)
            .is_err()
    );
}

#[test]
fn other_quantities_are_not_layers() {
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::AirTemperatureK),
        &|_, _, _| 290.0,
    );
    assert!(r.engine.field_layers().is_empty(), "not in the sailing set");
}

// ------------------------------------------------------- follow-ups (B3)

/// The pref is on in the plugin store and the app has not called: the
/// engine's own store still treats the dataset as shown once published.
#[test]
fn a_dataset_whose_pref_is_on_is_pinned_on_publish() {
    let r = rig();
    dhruva_engine::PluginStore::open(&r.data())
        .unwrap()
        .set_field_layer_pref(A, "org.a/run/WindMps/surface", true, "barbs")
        .unwrap();
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, _, _| {
        if comp == 0 { 10.0 } else { 0.0 }
    });
    let shown = r
        .engine
        .plugin_fields()
        .unwrap()
        .values_at(20.0, 20.0, T0 + HOUR)
        .unwrap();
    assert_eq!(shown.len(), 1, "pinned with no call from the app");
}

#[test]
fn busy_and_over_budget_log_lines_are_rate_limited() {
    use std::sync::{Arc, Mutex};
    let r = rig();
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, _, _| {
        if comp == 0 { 6.0 } else { 8.0 }
    });
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Numbers);
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    r.engine
        .plugin_set_log_sink(Arc::new(move |l: &str| sink.lock().unwrap().push(l.into())));
    // A budget of nothing: every tile "took over".
    r.engine.plugin_set_tile_budget_ms(0);
    let started = std::time::Instant::now();
    let mut calls = 0;
    for x in 0..64 {
        for y in 20..24 {
            assert!(
                r.engine
                    .field_tile(&id, 6, x, y, PPM, ColourMode::Day)
                    .unwrap()
                    .is_none()
            );
            calls += 1;
        }
    }
    let said = lines
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains("field layer") && !l.contains("dropped"))
        .count();
    let secs = started.elapsed().as_secs() as usize;
    assert!(said >= 1, "the first lines are written");
    assert!(
        said <= 100 * (secs + 1),
        "{said} lines for {calls} calls in {secs} s"
    );
}
