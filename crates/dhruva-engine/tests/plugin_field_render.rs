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
    FIELD_CACHE_BYTES, FieldLook, FieldTile, NUMBERS_SPACING_MM, arrows, barbs, numbers_spacing_px,
    ramps,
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

/// A tile at the chart time.
fn tile(r: &Rig, layer: &str, (z, x, y): (u8, u32, u32), mode: ColourMode) -> Option<FieldTile> {
    let at = r.engine.chart_time().utc_ms;
    r.engine
        .field_tile(layer, z, x, y, PPM, mode, at)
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
    r.engine
        .set_field_layer(&id, false, FieldLook::Barbs)
        .unwrap();
    let l = r.engine.field_layers().remove(0);
    assert!(!l.on);
    assert!(tile(&r, &id, TILE, ColourMode::Day).is_none());
    // Wind's default look is barbs.
    assert_eq!(l.look, FieldLook::Barbs);
    switch(&r, &id, FieldLook::Numbers);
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

/// Pressure over the wide area whose value is 1000 hPa at the first step
/// and 1020 hPa at the second.
fn publish_two_steps(r: &Rig) -> String {
    let w = wide("run", FieldQuantity::PressureMslPa);
    let grids = [100_000.0f32, 102_000.0]
        .iter()
        .map(|&v| grid(w.area, w.cols, w.rows, 1, &|_, _, _| v))
        .collect();
    r.engine
        .plugin_fields()
        .unwrap()
        .publish(
            A,
            FieldMeta {
                dataset: "run".into(),
                quantity: FieldQuantity::PressureMslPa,
                level: FieldLevel::Surface,
                part: 0,
                run_time_ms: T0,
                valid_times_ms: w.times.clone(),
                source: "Test model".into(),
            },
            grids,
        )
        .unwrap()
}

#[test]
fn a_tile_is_drawn_at_the_time_asked_not_the_chart_time() {
    let r = rig();
    publish_two_steps(&r);
    let id = layer_of(&r, FieldQuantity::PressureMslPa);
    switch(&r, &id, FieldLook::Numbers);
    let at = |ms: i64| {
        let t = r
            .engine
            .field_tile(&id, TILE.0, TILE.1, TILE.2, PPM, ColourMode::Day, ms)
            .expect("a tile call");
        texts_of(&list(t))
    };
    // The chart time moved on to the second step while the tile for the
    // first was asked: the tile is of the first.
    r.engine.set_chart_time(Some(T0 + 3 * HOUR));
    assert!(at(T0).iter().all(|t| t == "1000"), "{:?}", at(T0));
    assert!(at(T0 + 3 * HOUR).iter().all(|t| t == "1020"));
    // And the other way, from the cache too.
    r.engine.set_chart_time(Some(T0));
    assert!(at(T0 + 3 * HOUR).iter().all(|t| t == "1020"));
    assert!(at(T0).iter().all(|t| t == "1000"));
    // A time outside the steps draws nothing, whatever the chart time.
    let t = r
        .engine
        .field_tile(
            &id,
            TILE.0,
            TILE.1,
            TILE.2,
            PPM,
            ColourMode::Day,
            T0 + 4 * HOUR,
        )
        .unwrap();
    assert!(t.is_none());
}

#[test]
fn a_replace_with_the_same_run_changes_the_layer_generation() {
    let r = rig();
    let first = publish_two_steps(&r);
    let g0 = r.engine.field_layers()[0].generation;
    assert_eq!(r.engine.field_layers()[0].generation, g0, "stable");
    let w = wide("run", FieldQuantity::PressureMslPa);
    r.engine
        .plugin_fields()
        .unwrap()
        .replace(
            A,
            &first,
            FieldMeta {
                dataset: "run".into(),
                quantity: FieldQuantity::PressureMslPa,
                level: FieldLevel::Surface,
                part: 0,
                run_time_ms: T0,
                valid_times_ms: w.times.clone(),
                source: "Test model".into(),
            },
            w.times
                .iter()
                .map(|_| grid(w.area, w.cols, w.rows, 1, &|_, _, _| 99_000.0))
                .collect(),
        )
        .unwrap();
    let l = &r.engine.field_layers()[0];
    assert_eq!(l.run_ms, T0, "the same run");
    assert_ne!(l.generation, g0, "a new generation");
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
            .field_tile(
                &id,
                3,
                99,
                3,
                PPM,
                ColourMode::Day,
                r.engine.chart_time().utc_ms
            )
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
    r.engine
        .set_field_layer(&id, false, FieldLook::Barbs)
        .unwrap();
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

/// Wind of a new dataset (a new download) from the same plugin.
fn publish_wind(r: &Rig, dataset: &str) -> String {
    publish(r, &wide(dataset, FieldQuantity::WindMps), &|comp, _, _| {
        if comp == 0 { 10.0 } else { 0.0 }
    })
}

fn wind_of(r: &Rig, dataset: &str) -> dhruva_engine::plugins::field_render::FieldLayerInfo {
    r.engine
        .field_layers()
        .into_iter()
        .find(|l| l.quantity == FieldQuantity::WindMps && l.dataset == dataset)
        .expect("a wind layer")
}

fn choice_rows(r: &Rig) -> i64 {
    let c = rusqlite::Connection::open(r.data().join("plugins.sqlite")).unwrap();
    c.query_row("SELECT COUNT(*) FROM field_choices", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn a_new_download_keeps_the_choice_of_on_and_look() {
    let r = rig();
    let first = publish_wind(&r, "run1");
    let a = wind_of(&r, "run1");
    assert!(a.on, "the first wind is on by itself");
    assert_eq!(a.look, FieldLook::Barbs);
    switch(&r, &a.id, FieldLook::Shading);
    // The next download: a new dataset id, the old one removed.
    publish_wind(&r, "run2");
    r.engine.plugin_fields().unwrap().remove(A, &first).unwrap();
    let b = wind_of(&r, "run2");
    assert_eq!(b.id, a.id, "the layer is the model's: the same row");
    assert!(b.on, "the new download is shown as the old one was");
    assert_eq!(b.look, FieldLook::Shading);
    // Many downloads later the choices are still one row.
    for k in 3..20 {
        publish_wind(&r, &format!("run{k}"));
    }
    assert_eq!(choice_rows(&r), 1);
    // Off is kept the same way.
    r.engine
        .set_field_layer(&wind_of(&r, "run19").id, false, FieldLook::Barbs)
        .unwrap();
    publish_wind(&r, "run20");
    let c = wind_of(&r, "run20");
    assert!(!c.on);
    assert_eq!(c.look, FieldLook::Barbs);
    assert_eq!(choice_rows(&r), 1);
}

#[test]
fn until_a_person_chooses_the_last_wind_downloaded_is_the_one_on() {
    let r = rig();
    let on = |r: &Rig| -> Vec<String> {
        r.engine
            .field_layers()
            .into_iter()
            .filter(|l| l.on)
            .map(|l| l.dataset)
            .collect()
    };
    publish(
        &r,
        &wide("press", FieldQuantity::PressureMslPa),
        &|_, _, _| 101_000.0,
    );
    assert!(on(&r).is_empty(), "only wind comes on by itself");
    publish_run(&r, "ec", "ECMWF", T0, vec![T0, T0 + 3 * HOUR], 10.0);
    assert_eq!(on(&r), ["ec"]);
    // Two winds over each other can't be read: the last one shows.
    publish_run(&r, "gfs", "GFS", T0, vec![T0, T0 + 3 * HOUR], 20.0);
    assert_eq!(on(&r), ["gfs"]);
    // Off by a person: no other wind takes its place, then or later.
    let gfs = wind_of(&r, "gfs").id;
    r.engine
        .set_field_layer(&gfs, false, FieldLook::Barbs)
        .unwrap();
    assert!(on(&r).is_empty());
    publish_run(&r, "icon", "ICON", T0, vec![T0, T0 + 3 * HOUR], 30.0);
    assert!(on(&r).is_empty());
}

// ------------------------------------------------- the newest run is shown

/// Wind of `kn` knots from the west, of `source`, in `dataset`, made by
/// the run at `run_ms`, with `steps`.
fn publish_run(
    r: &Rig,
    dataset: &str,
    source: &str,
    run_ms: i64,
    steps: Vec<i64>,
    kn: f32,
) -> String {
    let w = wide(dataset, FieldQuantity::WindMps);
    let grids = steps
        .iter()
        .map(|_| {
            grid(w.area, w.cols, w.rows, 2, &|comp, _, _| {
                if comp == 0 { kn * KN } else { 0.0 }
            })
        })
        .collect();
    r.engine
        .plugin_fields()
        .unwrap()
        .publish(
            A,
            FieldMeta {
                dataset: dataset.into(),
                quantity: FieldQuantity::WindMps,
                level: FieldLevel::Surface,
                part: 0,
                run_time_ms: run_ms,
                valid_times_ms: steps,
                source: source.into(),
            },
            grids,
        )
        .unwrap()
}

fn winds(r: &Rig) -> Vec<dhruva_engine::plugins::field_render::FieldLayerInfo> {
    r.engine
        .field_layers()
        .into_iter()
        .filter(|l| l.quantity == FieldQuantity::WindMps)
        .collect()
}

/// The knots the `numbers` look writes on the tile at `at_ms`.
fn knots_at(r: &Rig, id: &str, at_ms: i64) -> Vec<String> {
    match r
        .engine
        .field_tile(id, TILE.0, TILE.1, TILE.2, PPM, ColourMode::Day, at_ms)
        .unwrap()
    {
        None => Vec::new(),
        some => {
            let mut t = texts_of(&list(some));
            t.dedup();
            t
        }
    }
}

fn weather_kn(r: &Rig) -> Vec<f32> {
    use dhruva_engine::plugins::field_render::WeatherNumber;
    r.engine
        .weather_at(20.0, 20.0)
        .into_iter()
        .filter_map(|w| match w.value {
            WeatherNumber::Vector { u, v } => Some((u.hypot(v) / KN).round()),
            _ => None,
        })
        .collect()
}

/// Run A at T0 (steps T0 to T0+3h, 10 kn) and run B an hour later (steps
/// T0+1h to T0+4h, 20 kn), both of one model: the wind row, on, numbers.
fn two_runs(r: &Rig) -> (String, String, String) {
    let a = publish_run(r, "a", "GFS", T0, vec![T0, T0 + 3 * HOUR], 10.0);
    let b = publish_run(
        r,
        "b",
        "GFS",
        T0 + HOUR,
        vec![T0 + HOUR, T0 + 4 * HOUR],
        20.0,
    );
    let rows = winds(r);
    assert_eq!(rows.len(), 1, "one row for one model");
    switch(r, &rows[0].id, FieldLook::Numbers);
    (rows[0].id.clone(), a, b)
}

fn pinned(r: &Rig) -> Vec<String> {
    let mut d: Vec<String> = r
        .engine
        .plugin_fields()
        .unwrap()
        .pinned_datasets()
        .into_iter()
        .map(|(_, d)| d)
        .collect();
    d.sort();
    d
}

#[test]
fn only_the_newest_run_of_a_model_is_shown() {
    let r = rig();
    r.engine.set_chart_time(Some(T0 + 2 * HOUR));
    let (id, _a, _b) = two_runs(&r);
    let row = &winds(&r)[0];
    assert_eq!(row.run_ms, T0 + HOUR, "the row names run B");
    assert_eq!(row.dataset, "b");
    assert_eq!(knots_at(&r, &id, T0 + 2 * HOUR), vec!["20"]);
    assert_eq!(weather_kn(&r), vec![20.0]);
    assert_eq!(pinned(&r), vec!["b"], "only B is safe from eviction");
    // The steps: B's, and A's where B has no forecast (before its first).
    assert_eq!(
        r.engine.chart_time_steps(),
        vec![T0, T0 + HOUR, T0 + 4 * HOUR]
    );
}

#[test]
fn an_older_run_is_shown_where_the_newest_has_no_forecast() {
    let r = rig();
    r.engine.set_chart_time(Some(T0 + 2 * HOUR));
    let (id, _a, _b) = two_runs(&r);
    // Before B's first step, A has a forecast: A is drawn and named.
    r.engine.set_chart_time(Some(T0 + HOUR / 2));
    let row = &winds(&r)[0];
    assert_eq!(row.id, id, "the same row");
    assert_eq!(row.run_ms, T0, "the row names run A");
    assert!(row.in_range_at_chart_time);
    assert_eq!(knots_at(&r, &id, T0 + HOUR / 2), vec!["10"]);
    assert_eq!(weather_kn(&r), vec![10.0]);
    assert_eq!(pinned(&r), vec!["a"]);
}

#[test]
fn removing_the_newest_run_shows_the_older_again() {
    let r = rig();
    r.engine.set_chart_time(Some(T0 + 2 * HOUR));
    let (id, _a, b) = two_runs(&r);
    r.engine.plugin_fields().unwrap().remove(A, &b).unwrap();
    let row = &winds(&r)[0];
    assert_eq!(row.run_ms, T0);
    assert!(row.on, "the choice is the model's");
    assert_eq!(knots_at(&r, &id, T0 + 2 * HOUR), vec!["10"]);
    assert_eq!(weather_kn(&r), vec![10.0]);
}

#[test]
fn a_newer_run_still_arriving_is_not_shown() {
    let r = rig();
    r.engine.set_chart_time(Some(T0 + 2 * HOUR));
    let (id, _a, _b) = two_runs(&r);
    // Run C starts to arrive: one part of many, not committed.
    let head = FieldHead {
        replaces: None,
        meta: FieldMeta {
            dataset: "c".into(),
            quantity: FieldQuantity::WindMps,
            level: FieldLevel::Surface,
            part: 0,
            run_time_ms: T0 + 2 * HOUR,
            valid_times_ms: vec![T0 + 2 * HOUR, T0 + 5 * HOUR],
            source: "GFS".into(),
        },
        area: area(-60.0, -170.0, 60.0, 170.0),
        columns: 341,
        rows: 121,
    };
    r.engine
        .plugin_fields()
        .unwrap()
        .upload_part(
            A,
            FieldPart {
                upload: 1,
                seq: 0,
                head: Some(head),
                values_le: vec![0u8; 4096],
            },
        )
        .unwrap();
    let row = &winds(&r)[0];
    assert_eq!(row.run_ms, T0 + HOUR, "B, not the partial C");
    assert_eq!(knots_at(&r, &id, T0 + 2 * HOUR), vec!["20"]);
}

#[test]
fn a_newest_run_that_cannot_be_read_gives_way_to_the_older() {
    let r = rig();
    r.engine.set_chart_time(Some(T0 + 2 * HOUR));
    let (id, _a, b) = two_runs(&r);
    r.engine
        .plugin_fields()
        .unwrap()
        .plugin_test_break_field(&b);
    // The first tile finds B unreadable (nothing drawn); from then on A is
    // shown, and the row names it.
    let first = knots_at(&r, &id, T0 + 2 * HOUR);
    assert!(first.is_empty() || first == vec!["10"], "{first:?}");
    assert_eq!(knots_at(&r, &id, T0 + 2 * HOUR), vec!["10"]);
    let row = &winds(&r)[0];
    assert_eq!(row.run_ms, T0, "the row names run A");
    assert_eq!(weather_kn(&r), vec![10.0]);
    assert_eq!(pinned(&r), vec!["a"]);
    // B is not deleted: only the store's own room rules drop it.
    assert!(r.engine.plugin_fields().unwrap().in_store(&b));
}

// ------------------------------------------------- two areas of one model

/// Wind of `kn` knots from the west over `a`, of the model "GFS".
fn publish_area(r: &Rig, dataset: &str, run_ms: i64, steps: Vec<i64>, a: Bbox, kn: f32) -> String {
    let grids = steps
        .iter()
        .map(|_| {
            grid(a, 21, 21, 2, &|comp, _, _| {
                if comp == 0 { kn * KN } else { 0.0 }
            })
        })
        .collect();
    r.engine
        .plugin_fields()
        .unwrap()
        .publish(
            A,
            FieldMeta {
                dataset: dataset.into(),
                quantity: FieldQuantity::WindMps,
                level: FieldLevel::Surface,
                part: 0,
                run_time_ms: run_ms,
                valid_times_ms: steps,
                source: "GFS".into(),
            },
            grids,
        )
        .unwrap()
}

/// The knots `weather_at` gives at a point.
fn kn_at(r: &Rig, lat: f64, lon: f64) -> Vec<f32> {
    use dhruva_engine::plugins::field_render::WeatherNumber;
    r.engine
        .weather_at(lat, lon)
        .into_iter()
        .filter_map(|w| match w.value {
            WeatherNumber::Vector { u, v } => Some((u.hypot(v) / KN).round()),
            _ => None,
        })
        .collect()
}

/// The different numbers on the tile, sorted.
fn numbers_on(r: &Rig, id: &str, at_ms: i64) -> Vec<String> {
    let mut t = knots_at(r, id, at_ms);
    t.sort();
    t.dedup();
    t
}

#[test]
fn two_areas_of_one_model_are_both_shown() {
    // The second download is of the same run, or of a newer one.
    for later in [0, HOUR] {
        let r = rig();
        let steps = vec![T0, T0 + 3 * HOUR];
        let (west, east) = (area(0.0, 0.0, 40.0, 20.0), area(0.0, 25.0, 40.0, 45.0));
        publish_area(&r, "west", T0, steps.clone(), west, 10.0);
        publish_area(&r, "east", T0 + later, steps, east, 20.0);
        let rows = winds(&r);
        assert_eq!(rows.len(), 1, "one row for one model");
        let id = rows[0].id.clone();
        switch(&r, &id, FieldLook::Numbers);
        assert_eq!(numbers_on(&r, &id, T0 + HOUR), ["10", "20"]);
        assert_eq!(kn_at(&r, 20.0, 10.0), [10.0]);
        assert_eq!(kn_at(&r, 20.0, 35.0), [20.0]);
        assert!(kn_at(&r, 20.0, 22.5).is_empty(), "between the two");
        // The shading is drawn over both, and not between them.
        switch(&r, &id, FieldLook::Shading);
        let img = png(tile(&r, &id, TILE, ColourMode::Day));
        let y = 180;
        // 45 degrees of longitude are 256 px.
        assert!(img.get_pixel(57, y)[3] > 0, "west");
        assert!(img.get_pixel(199, y)[3] > 0, "east");
        assert_eq!(img.get_pixel(128, y)[3], 0, "between the two");
    }
}

#[test]
fn a_newer_run_wins_only_where_it_has_the_area() {
    let r = rig();
    let steps = vec![T0, T0 + 3 * HOUR];
    let (wide, small) = (area(0.0, 0.0, 41.0, 45.0), area(10.0, 10.0, 30.0, 30.0));
    publish_area(&r, "wide", T0, steps.clone(), wide, 10.0);
    publish_area(&r, "small", T0 + HOUR, steps, small, 20.0);
    let id = winds(&r)[0].id.clone();
    switch(&r, &id, FieldLook::Numbers);
    assert_eq!(numbers_on(&r, &id, T0 + HOUR), ["10", "20"]);
    assert_eq!(kn_at(&r, 20.0, 20.0), [20.0], "one value, the newer run's");
    assert_eq!(kn_at(&r, 5.0, 40.0), [10.0]);
    // Only the newest is kept safe: the other goes when room is needed.
    assert_eq!(pinned(&r), vec!["small"]);
}

#[test]
fn an_older_run_inside_the_newest_is_not_shown() {
    let r = rig();
    let steps = vec![T0, T0 + 3 * HOUR];
    let (wide, small) = (area(0.0, 0.0, 41.0, 45.0), area(10.0, 10.0, 30.0, 30.0));
    publish_area(&r, "small", T0, steps.clone(), small, 20.0);
    publish_area(&r, "wide", T0 + HOUR, steps, wide, 10.0);
    let id = winds(&r)[0].id.clone();
    switch(&r, &id, FieldLook::Numbers);
    assert_eq!(numbers_on(&r, &id, T0 + HOUR), ["10"]);
    assert_eq!(kn_at(&r, 20.0, 20.0), [10.0]);
}

#[test]
fn the_steps_of_another_area_are_kept() {
    let r = rig();
    let (west, east) = (area(0.0, 0.0, 40.0, 20.0), area(0.0, 25.0, 40.0, 45.0));
    publish_area(
        &r,
        "west",
        T0,
        vec![T0, T0 + HOUR, T0 + 2 * HOUR],
        west,
        10.0,
    );
    publish_area(&r, "east", T0 + HOUR, vec![T0, T0 + 3 * HOUR], east, 20.0);
    let id = winds(&r)[0].id.clone();
    switch(&r, &id, FieldLook::Numbers);
    assert_eq!(
        r.engine.chart_time_steps(),
        vec![T0, T0 + HOUR, T0 + 2 * HOUR, T0 + 3 * HOUR]
    );
}

#[test]
fn the_row_gives_the_age_of_the_oldest_run_on_the_chart() {
    let r = rig();
    let old = T0 - 120 * HOUR;
    let steps = vec![T0, T0 + 3 * HOUR];
    let (west, east) = (area(0.0, 0.0, 40.0, 20.0), area(0.0, 25.0, 40.0, 45.0));
    publish_area(&r, "west", old, steps.clone(), west, 10.0);
    publish_area(&r, "east", T0, steps.clone(), east, 20.0);
    // The row must not call the chart fresh while five-day-old wind is on it.
    assert_eq!(winds(&r)[0].run_ms, old);
    // A new run over the old one's area hides it: the row is fresh again.
    publish_area(&r, "west2", T0 + HOUR, steps, west, 30.0);
    assert_eq!(winds(&r)[0].run_ms, T0);
}

#[test]
fn a_broken_wave_period_of_one_run_does_not_blank_the_other() {
    let r = rig();
    let wave = |dataset: &'static str, q, a, from: i64| {
        let p = Pub {
            dataset,
            quantity: q,
            part: 0,
            area: a,
            cols: 21,
            rows: 21,
            times: vec![from, T0 + 3 * HOUR],
        };
        let v = if q == FieldQuantity::WavePeriodMeanS {
            8.0
        } else {
            270.0
        };
        publish(&r, &p, &|_, _, _| v)
    };
    let (west, east) = (area(0.0, 0.0, 40.0, 20.0), area(0.0, 25.0, 40.0, 45.0));
    let (dir, period) = (
        FieldQuantity::WaveDirMeanFromDeg,
        FieldQuantity::WavePeriodMeanS,
    );
    wave("west", dir, west, T0 - HOUR);
    let broken = wave("west", period, west, T0 - HOUR);
    wave("east", dir, east, T0);
    wave("east", period, east, T0);
    r.engine
        .plugin_fields()
        .unwrap()
        .plugin_test_break_field(&broken);
    let id = layer_of(&r, dir);
    switch(&r, &id, FieldLook::Arrows);
    let items = list(tile(&r, &id, TILE, ColourMode::Day)).items;
    let xs: Vec<f32> = items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Line { points, .. } => Some(points[0][0] / 16.0),
            _ => None,
        })
        .collect();
    assert!(xs.iter().any(|x| *x < 114.0), "west, at the default length");
    assert!(xs.iter().any(|x| *x > 142.0), "east");
}

#[test]
fn two_models_of_one_plugin_keep_their_own_choices() {
    let r = rig();
    publish_run(&r, "gfs", "GFS", T0, vec![T0, T0 + 3 * HOUR], 10.0);
    publish_run(&r, "ecmwf", "ECMWF", T0, vec![T0, T0 + 3 * HOUR], 20.0);
    let rows = winds(&r);
    assert_eq!(rows.len(), 2, "a row for each model");
    let gfs = rows.iter().find(|l| l.source == "GFS").unwrap().id.clone();
    let ecmwf = rows
        .iter()
        .find(|l| l.source == "ECMWF")
        .unwrap()
        .id
        .clone();
    switch(&r, &gfs, FieldLook::Shading);
    let rows = winds(&r);
    let of = |id: &str| rows.iter().find(|l| l.id == id).unwrap().clone();
    assert!(of(&gfs).on && of(&gfs).look == FieldLook::Shading);
    assert!(!of(&ecmwf).on, "the other model is untouched");
    assert_eq!(of(&ecmwf).look, FieldLook::Barbs);
    // A new GFS download keeps GFS's choice; ECMWF's stays off.
    publish_run(&r, "gfs2", "GFS", T0 + HOUR, vec![T0, T0 + 3 * HOUR], 12.0);
    let rows = winds(&r);
    assert_eq!(rows.len(), 2);
    let g = rows.iter().find(|l| l.source == "GFS").unwrap();
    assert!(g.on && g.look == FieldLook::Shading && g.dataset == "gfs2");
    assert!(!rows.iter().find(|l| l.source == "ECMWF").unwrap().on);
}

// ------------------------------------------------------- follow-ups (B3)

/// The pref is on in the plugin store and the app has not called: the
/// engine's own store still treats the dataset as shown once published.
#[test]
fn a_dataset_whose_pref_is_on_is_pinned_on_publish() {
    let r = rig();
    dhruva_engine::PluginStore::open(&r.data())
        .unwrap()
        .set_field_choice(A, "Test model", "WindMps", "surface", true, "barbs")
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
                    .field_tile(
                        &id,
                        6,
                        x,
                        y,
                        PPM,
                        ColourMode::Day,
                        r.engine.chart_time().utc_ms
                    )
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

// ------------------------------------------------- barbs, arrows, isobars

fn lines_of(l: &DrawList) -> Vec<(u16, Vec<[f32; 2]>)> {
    l.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Line { colour, points, .. } => Some((*colour, points.clone())),
            _ => None,
        })
        .collect()
}

fn triangles_of(l: &DrawList) -> usize {
    l.items
        .iter()
        .filter(|i| matches!(i, DrawItem::Triangles { .. }))
        .count()
}

/// Wind of `kn` knots from `from_deg`, as a field of u and v (towards).
fn wind_from(kn: f32, from_deg: f32) -> impl Fn(usize, u32, u32) -> f32 {
    let to = (from_deg + 180.0).to_radians();
    let (u, v) = (kn * KN * to.sin(), kn * KN * to.cos());
    move |comp, _, _| if comp == 0 { u } else { v }
}

/// Where a tile's point is in world pixels.
fn world((z, x, y): (u8, u32, u32), p: [f32; 2]) -> (f64, f64) {
    let _ = z;
    (
        f64::from(x) * 256.0 + f64::from(p[0]) / 16.0,
        f64::from(y) * 256.0 + f64::from(p[1]) / 16.0,
    )
}

#[test]
fn barb_for_25_kn_has_two_full_one_half() {
    let c = barbs::barb_counts(25.0).expect("not calm");
    assert_eq!((c.pennants, c.full, c.half), (0, 2, 1));
    // Rounded to the nearest 5 kn.
    assert_eq!(barbs::barb_counts(27.4), barbs::barb_counts(25.0));
    assert_eq!(barbs::barb_counts(27.6), barbs::barb_counts(30.0));
    assert_eq!(
        barbs::barb_counts(5.0).map(|c| (c.full, c.half)),
        Some((0, 1))
    );
    // Under 2.5 kn is calm; 2.5 is the first half barb.
    assert!(barbs::barb_counts(2.4).is_none());
    assert_eq!(
        barbs::barb_counts(2.5).map(|c| (c.full, c.half)),
        Some((0, 1))
    );
    // On the chart: a staff, two full barbs and a half barb for each, and
    // no pennant.
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::WindMps),
        &wind_from(25.0, 270.0),
    );
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Barbs);
    let l = list(tile(&r, &id, TILE, ColourMode::Day));
    assert!(texts_of(&l).is_empty(), "barbs have no numbers");
    assert_eq!(triangles_of(&l), 0);
    let n = lines_of(&l).len();
    assert!(n >= 8 && n.is_multiple_of(4), "{n} lines: 4 for each barb");
}

#[test]
fn barb_for_65_kn_has_pennant_one_full_one_half() {
    let c = barbs::barb_counts(65.0).expect("not calm");
    assert_eq!((c.pennants, c.full, c.half), (1, 1, 1));
    let c = barbs::barb_counts(100.0).unwrap();
    assert_eq!((c.pennants, c.full, c.half), (2, 0, 0));
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::WindMps),
        &wind_from(65.0, 180.0),
    );
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Barbs);
    let l = list(tile(&r, &id, TILE, ColourMode::Day));
    let barbs_n = triangles_of(&l);
    assert!(barbs_n >= 2, "a pennant for each barb");
    // A staff, a full and a half barb for each.
    assert_eq!(lines_of(&l).len(), 3 * barbs_n);
}

#[test]
fn calm_is_a_small_circle() {
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::WindMps),
        &wind_from(1.0, 90.0),
    );
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Barbs);
    let l = list(tile(&r, &id, TILE, ColourMode::Day));
    let lines = lines_of(&l);
    assert!(!lines.is_empty());
    // One closed ring for each; no staff.
    assert!(
        lines
            .iter()
            .all(|(_, p)| p.len() > 4 && p.first() == p.last())
    );
}

#[test]
fn barbs_spacing_fixed_in_mm_at_two_zooms() {
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::WindMps),
        &wind_from(25.0, 270.0),
    );
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Barbs);
    for t in [(3u8, 4u32, 3u32), (4, 8, 6)] {
        // The step divides the world, so it is the same across 180°.
        let step = barbs::step_px(PPM, t.0);
        let world_px = 256.0 * f64::from(1u32 << t.0);
        assert!(((world_px / step).round() - world_px / step).abs() < 1e-9);
        assert!((step / f64::from(PPM) - f64::from(barbs::BARBS_SPACING_MM)).abs() < 0.6);
        let l = list(tile(&r, &id, t, ColourMode::Day));
        // Each barb is 4 lines, the staff first; the staff starts at the
        // lattice point.
        let lines = lines_of(&l);
        let mut xs: Vec<f64> = Vec::new();
        let mut ys: Vec<f64> = Vec::new();
        for staff in lines.iter().step_by(4) {
            let (wx, wy) = world(t, staff.1[0]);
            // The lattice is on the world: points are at (k + 1/2) steps.
            assert!(
                ((wx / step) - 0.5 - (wx / step - 0.5).round()).abs() < 1e-3,
                "{wx}"
            );
            assert!(
                ((wy / step) - 0.5 - (wy / step - 0.5).round()).abs() < 1e-3,
                "{wy}"
            );
            xs.push(wx);
            ys.push(wy);
        }
        for v in [&mut xs, &mut ys] {
            v.sort_by(f64::total_cmp);
            v.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
            assert!(v.len() >= 2);
            assert!(
                v.windows(2).all(|w| (w[1] - w[0] - step).abs() < 1e-2),
                "z{}: {v:?}",
                t.0
            );
        }
    }
}

#[test]
fn a_barb_across_a_tile_edge_is_whole_in_both_tiles() {
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::WindMps),
        &wind_from(25.0, 270.0),
    );
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Barbs);
    let (a, b) = ((3u8, 4u32, 3u32), (3u8, 5u32, 3u32));
    let edge = 5.0 * 256.0;
    // The lines that reach within 4 px of the edge, in world pixels.
    let near = |t: (u8, u32, u32), l: &DrawList| -> Vec<Vec<(i64, i64)>> {
        let mut v: Vec<Vec<(i64, i64)>> = lines_of(l)
            .iter()
            .map(|(_, p)| {
                p.iter()
                    .map(|q| world(t, *q))
                    .map(|(x, y)| ((x * 100.0).round() as i64, (y * 100.0).round() as i64))
                    .collect::<Vec<_>>()
            })
            .filter(|p: &Vec<(i64, i64)>| {
                let (lo, hi) = (
                    p.iter().map(|q| q.0).min().unwrap(),
                    p.iter().map(|q| q.0).max().unwrap(),
                );
                lo < ((edge + 4.0) * 100.0) as i64 && hi > ((edge - 4.0) * 100.0) as i64
            })
            .collect();
        v.sort();
        v
    };
    let la = near(a, &list(tile(&r, &id, a, ColourMode::Day)));
    let lb = near(b, &list(tile(&r, &id, b, ColourMode::Day)));
    assert!(la.len() >= 4, "barbs reach the edge");
    assert_eq!(la, lb, "the two tiles draw the same barbs at the edge");
}

#[test]
fn barbs_sit_on_the_left_in_the_north_and_the_right_in_the_south() {
    // Wind from the north: the staff points up. Looking from its end
    // toward the station (down the screen), left is east.
    let side = |north: bool| {
        let r = rig();
        publish(
            &r,
            &wide("run", FieldQuantity::WindMps),
            &wind_from(10.0, 0.0),
        );
        let id = layer_of(&r, FieldQuantity::WindMps);
        switch(&r, &id, FieldLook::Barbs);
        // z3: y3 is lat 0 to 41 north, y4 is 0 to 41 south.
        let t = (3u8, 4u32, if north { 3 } else { 4 });
        let l = list(tile(&r, &id, t, ColourMode::Day));
        let lines = lines_of(&l);
        // A barb with its anchor well inside the tile (the margin has the
        // other hemisphere's). Staff, then one full barb (10 kn): the
        // barb's far point is to the side of the staff.
        let inside = |wy: f64| {
            if north {
                wy < 1024.0 - 20.0
            } else {
                wy > 1024.0 + 20.0
            }
        };
        let (staff, barb) = lines
            .chunks(2)
            .map(|c| (&c[0].1, &c[1].1))
            .find(|(s, _)| inside(world(t, s[0]).1))
            .expect("a barb");
        assert!(staff[1][1] < staff[0][1], "the staff points up");
        barb[1][0] - barb[0][0]
    };
    assert!(side(true) > 0.0, "east of the staff in the north");
    assert!(side(false) < 0.0, "west of the staff in the south");
}

fn arrow_ends(l: &DrawList) -> Vec<([f32; 2], [f32; 2])> {
    // The shaft of each arrow is its first line (2 points); the head is
    // the line after it.
    lines_of(l)
        .chunks(2)
        .map(|c| (c[0].1[0], c[0].1[c[0].1.len() - 1]))
        .collect()
}

#[test]
fn wave_arrow_points_away_from_from_direction() {
    let travel = |from_deg: f32| {
        let r = rig();
        publish(
            &r,
            &wide("run", FieldQuantity::WaveDirMeanFromDeg),
            &move |_, _, _| from_deg,
        );
        let id = layer_of(&r, FieldQuantity::WaveDirMeanFromDeg);
        assert_eq!(r.engine.field_layers()[0].look, FieldLook::Arrows);
        switch(&r, &id, FieldLook::Arrows);
        let l = list(tile(&r, &id, TILE, ColourMode::Day));
        assert!(texts_of(&l).is_empty());
        let ends = arrow_ends(&l);
        assert!(ends.len() >= 4);
        ends
    };
    // Waves from the west travel east: the tip is right of the tail.
    for (tail, tip) in travel(270.0) {
        assert!(
            tip[0] > tail[0] && (tip[1] - tail[1]).abs() < 0.5,
            "{tail:?} {tip:?}"
        );
    }
    // Waves from the north travel south: the tip is lower on the screen.
    for (tail, tip) in travel(0.0) {
        assert!(
            tip[1] > tail[1] && (tip[0] - tail[0]).abs() < 0.5,
            "{tail:?} {tip:?}"
        );
    }
    // The arrow module says the same.
    let (dx, dy) = arrows::travel_vector(270.0);
    assert!(dx > 0.99 && dy.abs() < 1e-6);
}

#[test]
fn wave_arrow_length_grows_with_period() {
    let len = |period: f32| {
        let r = rig();
        publish(
            &r,
            &wide("run", FieldQuantity::WaveDirMeanFromDeg),
            &|_, _, _| 270.0,
        );
        publish(
            &r,
            &wide("run", FieldQuantity::WavePeriodMeanS),
            &move |_, _, _| period,
        );
        let id = layer_of(&r, FieldQuantity::WaveDirMeanFromDeg);
        switch(&r, &id, FieldLook::Arrows);
        let l = list(tile(&r, &id, TILE, ColourMode::Day));
        let (tail, tip) = arrow_ends(&l)[0];
        (tip[0] - tail[0]) / 16.0
    };
    let (short, long) = (len(5.0), len(14.0));
    assert!(long > short * 1.3, "{short} px for 5 s, {long} px for 14 s");
    assert!(short > 0.0);
}

#[test]
fn current_arrows_are_coloured_by_speed() {
    let colours = |kn: f32, mode: ColourMode| {
        let r = rig();
        publish(
            &r,
            &wide("run", FieldQuantity::CurrentMps),
            &|comp, _, _| {
                if comp == 0 { kn * KN } else { 0.0 }
            },
        );
        let id = layer_of(&r, FieldQuantity::CurrentMps);
        assert_eq!(r.engine.field_layers()[0].look, FieldLook::Arrows);
        switch(&r, &id, FieldLook::Arrows);
        let l = list(tile(&r, &id, TILE, mode));
        let mut c: Vec<u16> = lines_of(&l).iter().map(|(c, _)| *c).collect();
        c.sort();
        c.dedup();
        c
    };
    let ramp = |kn: f32, mode| {
        ramps::ramp(FieldQuantity::CurrentMps, mode)
            .unwrap()
            .colour_of(kn)
    };
    let slow = colours(0.6, ColourMode::Day);
    let fast = colours(2.4, ColourMode::Day);
    assert_eq!((slow.len(), fast.len()), (1, 1));
    assert_ne!(slow, fast);
    // The colour of each is the ramp's, for that speed.
    assert_eq!(Some(slow[0]), ramp(0.6, ColourMode::Day));
    assert_eq!(Some(fast[0]), ramp(2.4, ColourMode::Day));
    // Night takes the Night ramp: palette ids of its own six steps.
    let night = colours(2.4, ColourMode::Night);
    assert_eq!(night, vec![ramp(2.4, ColourMode::Night).unwrap()]);
    // Arrows point where the water goes: u east is to the right.
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::CurrentMps),
        &|comp, _, _| {
            if comp == 0 { 1.0 } else { 0.0 }
        },
    );
    let id = layer_of(&r, FieldQuantity::CurrentMps);
    switch(&r, &id, FieldLook::Arrows);
    let l = list(tile(&r, &id, TILE, ColourMode::Day));
    for (tail, tip) in arrow_ends(&l) {
        assert!(tip[0] > tail[0]);
    }
}

#[test]
fn wind_arrows_are_an_option() {
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::WindMps),
        &wind_from(15.0, 270.0),
    );
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Arrows);
    let l = list(tile(&r, &id, TILE, ColourMode::Day));
    assert!(texts_of(&l).is_empty());
    // From the west: the wind goes east.
    for (tail, tip) in arrow_ends(&l) {
        assert!(tip[0] > tail[0]);
    }
}

/// Pressure: `base` hPa plus `f` of (lat, lon).
fn pressure(f: impl Fn(f64, f64) -> f64 + 'static) -> impl Fn(usize, u32, u32) -> f32 {
    // `wide`: 341 x 121, -170..170 and 60..-60.
    move |_, r, c| {
        let lat = 60.0 - f64::from(r);
        let lon = -170.0 + f64::from(c);
        ((1000.0 + f(lat, lon)) * 100.0) as f32
    }
}

fn pressure_layer(r: &Rig, look: FieldLook) -> String {
    let id = layer_of(r, FieldQuantity::PressureMslPa);
    assert_eq!(r.engine.field_layers()[0].look, FieldLook::Isolines);
    switch(r, &id, look);
    id
}

#[test]
fn isobars_every_4_hpa_labelled() {
    let r = rig();
    // Half a hPa a degree north: 1000 at the equator.
    publish(
        &r,
        &wide("run", FieldQuantity::PressureMslPa),
        &pressure(|lat, _| lat * 0.5),
    );
    let id = pressure_layer(&r, FieldLook::Isolines);
    let l = list(tile(&r, &id, TILE, ColourMode::Day));
    let texts = texts_of(&l);
    assert!(!texts.is_empty(), "labelled");
    for t in &texts {
        let v: i32 = t.parse().unwrap_or_else(|_| panic!("a number, not {t:?}"));
        assert_eq!(v % 4, 0, "{t}");
        assert!((1000..=1020).contains(&v), "{t}");
    }
    assert!(texts.len() >= 2, "{texts:?}");
    assert!(!lines_of(&l).is_empty());
    // Night: the same list, in palette roles only.
    let night = list(tile(&r, &id, TILE, ColourMode::Night));
    assert_eq!(night, l);
    for (c, _) in lines_of(&l) {
        assert!(c < 6, "roles only, not {c}");
    }
    // A layer option gives 2 hPa.
    switch(&r, &id, FieldLook::IsolinesFine);
    let fine = texts_of(&list(tile(&r, &id, TILE, ColourMode::Day)));
    assert!(
        fine.iter().all(|t| t.parse::<i32>().unwrap() % 2 == 0),
        "{fine:?}"
    );
    assert!(
        fine.iter().any(|t| t.parse::<i32>().unwrap() % 4 != 0),
        "2 hPa lines that 4 hPa has not: {fine:?}"
    );
}

#[test]
fn labels_are_at_least_the_minimum_apart() {
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::PressureMslPa),
        &pressure(|lat, _| lat * 0.5),
    );
    let id = pressure_layer(&r, FieldLook::Isolines);
    let l = list(tile(&r, &id, TILE, ColourMode::Day));
    let mut at: Vec<(String, [f32; 2])> = l
        .items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Text { text, at, .. } => Some((text.clone(), *at)),
            _ => None,
        })
        .collect();
    let min = dhruva_engine::plugins::field_render::isolines::MIN_LABEL_SPACING_MM * PPM * 16.0;
    at.sort_by(|a, b| a.0.cmp(&b.0));
    for w in at.windows(2) {
        if w[0].0 == w[1].0 {
            let d = (w[0].1[0] - w[1].1[0])
                .abs()
                .max((w[0].1[1] - w[1].1[1]).abs());
            assert!(
                d >= min - 1.0,
                "two {} labels {d} apart (min {min})",
                w[0].0
            );
        }
    }
}

#[test]
fn isobars_join_across_tile_edges() {
    let r = rig();
    // A slanted, wavy field so that lines cross the edge at angles.
    publish(
        &r,
        &wide("run", FieldQuantity::PressureMslPa),
        &pressure(|lat, lon| lat * 0.4 + (lon * 0.1).sin() * 6.0),
    );
    let id = pressure_layer(&r, FieldLook::Isolines);
    for (a, b, edge, along_x) in [
        ((3u8, 4u32, 3u32), (3u8, 5u32, 3u32), 5.0 * 256.0, true),
        ((3, 4, 3), (3, 4, 4), 4.0 * 256.0, false),
    ] {
        let pts = |t: (u8, u32, u32)| -> Vec<(i64, i64)> {
            let l = list(tile(&r, &id, t, ColourMode::Day));
            let mut v: Vec<(i64, i64)> = lines_of(&l)
                .iter()
                .flat_map(|(_, p)| p.iter().copied())
                .map(|p| world(t, p))
                .filter(|(x, y)| ((if along_x { *x } else { *y }) - edge).abs() < 6.0)
                .map(|(x, y)| ((x * 100.0).round() as i64, (y * 100.0).round() as i64))
                .collect();
            v.sort();
            v.dedup();
            v
        };
        let (pa, pb) = (pts(a), pts(b));
        assert!(pa.len() > 3, "lines cross the edge");
        assert_eq!(pa, pb, "no gap or seam at the edge");
    }
}

#[test]
fn high_and_low_marked() {
    let r = rig();
    // A high at 25N 15E and a low at 10N 35E: both inside the tile.
    let bump = |lat: f64, lon: f64, la: f64, lo: f64, h: f64| {
        h * (-(((lat - la).powi(2) + (lon - lo).powi(2)) / (2.0 * 5.0f64.powi(2)))).exp()
    };
    publish(
        &r,
        &wide("run", FieldQuantity::PressureMslPa),
        &pressure(move |lat, lon| {
            bump(lat, lon, 25.0, 15.0, 20.0) + bump(lat, lon, 10.0, 35.0, -20.0)
        }),
    );
    let id = pressure_layer(&r, FieldLook::Isolines);
    let texts = texts_of(&list(tile(&r, &id, TILE, ColourMode::Day)));
    assert_eq!(texts.iter().filter(|t| *t == "H").count(), 1, "{texts:?}");
    assert_eq!(texts.iter().filter(|t| *t == "L").count(), 1, "{texts:?}");
    // The high's value is written with it.
    assert!(texts.iter().any(|t| t == "1020"), "{texts:?}");
}

#[test]
fn no_high_or_low_at_the_edge_of_the_data() {
    let r = rig();
    // The highest value is on the eastern edge of the data: not a high.
    publish(
        &r,
        &Pub {
            area: area(0.0, 0.0, 41.0, 30.0),
            cols: 31,
            rows: 42,
            ..wide("run", FieldQuantity::PressureMslPa)
        },
        &|_, _, c| 100_000.0 + 50.0 * c as f32,
    );
    let id = pressure_layer(&r, FieldLook::Isolines);
    let texts = texts_of(&list(tile(&r, &id, TILE, ColourMode::Day)));
    assert!(!texts.iter().any(|t| t == "H" || t == "L"), "{texts:?}");
}

#[test]
fn a_high_is_in_one_tile_only() {
    let r = rig();
    let bump =
        |lat: f64, lon: f64| 20.0 * (-(((lat - 20.0).powi(2) + (lon - 45.0).powi(2)) / 50.0)).exp();
    // The high sits on the line between two tiles (lon 45).
    publish(
        &r,
        &wide("run", FieldQuantity::PressureMslPa),
        &pressure(bump),
    );
    let id = pressure_layer(&r, FieldLook::Isolines);
    let n = |t| {
        texts_of(&list(tile(&r, &id, t, ColourMode::Day)))
            .iter()
            .filter(|t| *t == "H")
            .count()
    };
    assert_eq!(n((3, 4, 3)) + n((3, 5, 3)), 1);
}

#[test]
fn wave_height_has_isolines_every_metre() {
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::WaveHeightM),
        &|_, row, _| (60 - row as i32) as f32 * 0.1,
    );
    let id = layer_of(&r, FieldQuantity::WaveHeightM);
    switch(&r, &id, FieldLook::Isolines);
    let texts = texts_of(&list(tile(&r, &id, TILE, ColourMode::Day)));
    assert!(!texts.is_empty());
    assert!(
        texts
            .iter()
            .all(|t| matches!(t.as_str(), "0" | "1" | "2" | "3" | "4")),
        "{texts:?}"
    );
}

#[test]
fn barbs_across_180_have_no_gap() {
    let r = rig();
    let times = vec![T0, T0 + 3 * HOUR];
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
            &wind_from(25.0, 270.0),
        );
    }
    let id = r.engine.field_layers()[0].id.clone();
    switch(&r, &id, FieldLook::Barbs);
    // z3: the field is 10° (57 px) wide on each side of the 180° line.
    let step = barbs::step_px(PPM, 3);
    let anchors = |t: (u8, u32, u32), shift: f64| -> Vec<f64> {
        let l = list(tile(&r, &id, t, ColourMode::Day));
        lines_of(&l)
            .iter()
            .step_by(4)
            .map(|(_, p)| world(t, p[0]).0 + shift)
            .collect()
    };
    // Tile 7 draws the barbs that reach across the seam, whole; tile 0 the
    // ones that reach back (its x is shifted by the world's width).
    let east = anchors((3, 7, 3), 0.0);
    let west = anchors((3, 0, 3), 2048.0);
    assert!(
        east.iter().any(|x| *x > 2048.0),
        "a barb past 180° in tile 7"
    );
    assert!(
        west.iter().any(|x| *x < 2048.0),
        "a barb before 180° in tile 0"
    );
    // The spacing is the same across the seam: both tiles' anchors, side by
    // side, are one lattice.
    let mut all: Vec<f64> = east.iter().chain(&west).copied().collect();
    all.sort_by(f64::total_cmp);
    all.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    assert!(all.len() >= 2 && all.iter().any(|x| *x < 2048.0), "{all:?}");
    assert!(
        all.windows(2).all(|w| (w[1] - w[0] - step).abs() < 1e-2),
        "{all:?}"
    );
    // The same barbs are whole on both sides: the lines near the seam.
    let near = |t: (u8, u32, u32), shift: f64| -> Vec<Vec<(i64, i64)>> {
        let l = list(tile(&r, &id, t, ColourMode::Day));
        let mut v: Vec<Vec<(i64, i64)>> = lines_of(&l)
            .iter()
            .map(|(_, p)| {
                p.iter()
                    .map(|q| world(t, *q))
                    .map(|(x, y)| {
                        (
                            ((x + shift) * 100.0).round() as i64,
                            (y * 100.0).round() as i64,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|p: &Vec<(i64, i64)>| {
                p.iter().map(|q| q.0).min().unwrap() < 204_800 + 400
                    && p.iter().map(|q| q.0).max().unwrap() > 204_800 - 400
            })
            .collect();
        v.sort();
        v
    };
    let (ne, nw) = (near((3, 7, 3), 0.0), near((3, 0, 3), 2048.0));
    assert!(ne.len() >= 4);
    assert_eq!(ne, nw, "the barbs at the seam are the same in both tiles");
}

#[test]
fn a_low_on_180_gets_an_l() {
    let r = rig();
    let low =
        |lat: f64, dlon: f64| 1000.0 - 20.0 * (-((lat - 10.0).powi(2) + dlon.powi(2)) / 50.0).exp();
    for (part, west, east) in [(0u8, 160.0, 180.0), (1, -180.0, -160.0)] {
        publish(
            &r,
            &Pub {
                dataset: "run",
                quantity: FieldQuantity::PressureMslPa,
                part,
                area: area(-30.0, west, 50.0, east),
                cols: 21,
                rows: 81,
                times: vec![T0, T0 + 3 * HOUR],
            },
            &move |_, row, c| {
                let lat = 50.0 - f64::from(row);
                let dlon = if part == 0 {
                    f64::from(c) - 20.0
                } else {
                    f64::from(c)
                };
                (low(lat, dlon) * 100.0) as f32
            },
        );
    }
    let id = r.engine.field_layers()[0].id.clone();
    switch(&r, &id, FieldLook::Isolines);
    let n = |t| {
        texts_of(&list(tile(&r, &id, t, ColourMode::Day)))
            .iter()
            .filter(|t| *t == "L")
            .count()
    };
    assert_eq!(n((3, 7, 3)) + n((3, 0, 3)), 1, "one L, in one tile");
}

#[test]
fn app_and_headless_paint_same_lists() {
    let r = rig();
    publish(
        &r,
        &wide("run", FieldQuantity::WindMps),
        &wind_from(25.0, 270.0),
    );
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Barbs);
    let (z, x, y) = TILE;
    // The app's path: the bytes of the tile call, painted with the plugin
    // palette over the chart's tile.
    let Some(FieldTile::DrawList(bytes)) = tile(&r, &id, TILE, ColourMode::Day) else {
        panic!("a draw list")
    };
    let chart = r
        .engine
        .render_tile_with_vectors(z, x, y, ColourMode::Day, PPM)
        .unwrap();
    let mut canvas = tiny_skia::Pixmap::decode_png(&chart).unwrap();
    dhruva_s52::paint_with_palette(
        &DrawList::decode(&bytes).unwrap(),
        &dhruva_s52::plugin_palette(ColourMode::Day),
        dhruva_s52::Library::builtin(),
        ColourMode::Day,
        PPM,
        &mut canvas,
    );
    let by_app = canvas.encode_png().unwrap();
    // The headless path.
    let headless = r
        .engine
        .render_tile_with_plugin_layers(z, x, y, ColourMode::Day, PPM)
        .unwrap();
    assert_ne!(headless, chart, "the field is drawn");
    assert_eq!(headless, by_app, "the same list, painted the same");
    // Night: the same list in Night's colours.
    let Some(FieldTile::DrawList(nb)) = tile(&r, &id, TILE, ColourMode::Night) else {
        panic!("a draw list")
    };
    assert_eq!(*nb, *bytes);
}

// --------------------------------------------- bounds and the work cap

/// Publish a constant field; `None` if the store refuses the value.
fn try_publish_constant(r: &Rig, q: FieldQuantity, v: f32) -> bool {
    let a = area(-60.0, -170.0, 60.0, 170.0);
    let g = grid(a, 341, 121, q.components(), &|_, _, _| v);
    r.engine
        .plugin_fields()
        .unwrap()
        .publish(
            A,
            FieldMeta {
                dataset: "run".into(),
                quantity: q,
                level: FieldLevel::Surface,
                part: 0,
                run_time_ms: T0,
                valid_times_ms: vec![T0, T0 + 3 * HOUR],
                source: "Test model".into(),
            },
            vec![g.clone(), g],
        )
        .is_ok()
}

#[test]
fn absurd_wind_speed_draws_nothing_and_stays_small() {
    use dhruva_engine::plugins::field_render::{FieldLayerInfo, barbs};
    // The counts are bounded whatever the speed.
    for kn in [1e8_f32, 9.999e20, f32::MAX, f32::INFINITY, f32::NAN] {
        if let Some(c) = barbs::barb_counts(kn) {
            assert!(c.pennants <= 6, "{kn}: {c:?}");
        }
    }
    let quantities = [
        FieldQuantity::WindMps,
        FieldQuantity::GustMps,
        FieldQuantity::CurrentMps,
        FieldQuantity::WaveDirMeanFromDeg,
        FieldQuantity::WavePeriodMeanS,
        FieldQuantity::WaveHeightM,
        FieldQuantity::PressureMslPa,
        FieldQuantity::RainRateKgM2S,
    ];
    for q in quantities {
        for v in [
            1e8_f32,
            9.999e20,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ] {
            // The store turns a direction into an angle: a big finite one
            // is a direction like any other.
            if v.is_finite() && q == FieldQuantity::WaveDirMeanFromDeg {
                continue;
            }
            let r = rig();
            if !try_publish_constant(&r, q, v) {
                continue;
            }
            let l: FieldLayerInfo = r.engine.field_layers().remove(0);
            for look in l.looks.clone() {
                switch(&r, &l.id, look);
                let started = std::time::Instant::now();
                let got = tile(&r, &l.id, TILE, ColourMode::Day);
                assert!(
                    started.elapsed() < std::time::Duration::from_secs(3),
                    "{q:?} {v} {look:?} took {:?}",
                    started.elapsed()
                );
                assert!(
                    got.is_none(),
                    "{q:?} {v} {look:?}: nothing is drawn, got {got:?}"
                );
            }
        }
    }
    // A few garbage points in good data: the tile stays small.
    let r = rig();
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, row, _| {
        let kn = if row < 40 { 1e8 } else { 20.0 };
        if comp == 0 { kn * KN } else { 0.0 }
    });
    let id = layer_of(&r, FieldQuantity::WindMps);
    for look in [
        FieldLook::Barbs,
        FieldLook::Arrows,
        FieldLook::Numbers,
        FieldLook::Shading,
    ] {
        switch(&r, &id, look);
        let bytes = match tile(&r, &id, TILE, ColourMode::Day) {
            Some(FieldTile::DrawList(b) | FieldTile::Png(b)) => b.len(),
            None => 0,
        };
        assert!(bytes < 100_000, "{look:?}: {bytes} bytes");
    }
}

#[test]
fn sink_stops_at_the_cap() {
    use dhruva_engine::plugins::field_render::Sink;
    let mut s = Sink::new(
        10,
        25,
        std::time::Instant::now() + std::time::Duration::from_secs(60),
    );
    let line = || DrawItem::Line {
        colour: 0,
        width_px: 1.0,
        dash: dhruva_s52::drawlist::LineKind::Solid,
        points: vec![[0.0, 0.0]; 4],
    };
    let mut n = 0;
    while s.push(line()) {
        n += 1;
    }
    assert_eq!(n, 6, "25 vertices hold six lines of four");
    assert!(s.capped());
    assert!(s.vertices() <= 25 && s.items() <= 10);
    // Items count too.
    let mut s = Sink::new(
        3,
        1000,
        std::time::Instant::now() + std::time::Duration::from_secs(60),
    );
    let t = || DrawItem::Triangles {
        colour: 0,
        alpha: 255,
        vertices: vec![[0.0; 2]; 3],
    };
    assert!(s.push(t()) && s.push(t()) && s.push(t()) && !s.push(t()));
    // Past the deadline it stops, and says so.
    let mut s = Sink::new(1000, 1000, std::time::Instant::now());
    let mut pushed = 0;
    while s.push(t()) && pushed < 1000 {
        pushed += 1;
    }
    assert!(pushed < 1000 && s.timed_out());
}

const ANDROID_PPM: f32 = 160.0 / 25.4;

fn counts(l: &DrawList) -> (usize, usize) {
    let v = l
        .items
        .iter()
        .map(|i| match i {
            DrawItem::Triangles { vertices, .. } => vertices.len(),
            DrawItem::Line { points, .. } => points.len(),
            _ => 0,
        })
        .sum();
    (l.items.len(), v)
}

#[test]
fn a_realistic_dense_tile_is_far_under_the_cap() {
    use dhruva_engine::plugins::field_render::{MAX_FIELD_TILE_ITEMS, MAX_FIELD_TILE_VERTICES};
    let r = rig();
    // A deep low with tight isobars, and a strong wind that turns.
    let bump = |lat: f64, lon: f64| {
        -60.0 * (-(((lat - 20.0).powi(2) + (lon - 20.0).powi(2)) / 20.0)).exp()
    };
    publish(
        &r,
        &wide("run", FieldQuantity::PressureMslPa),
        &pressure(bump),
    );
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, row, c| {
        let d = (f64::from(row) * 7.0 + f64::from(c) * 5.0).to_radians();
        (40.0 * KN)
            * if comp == 0 {
                d.sin() as f32
            } else {
                d.cos() as f32
            }
    });
    let mut worst = (0, 0);
    for (q, look) in [
        (FieldQuantity::PressureMslPa, FieldLook::IsolinesFine),
        (FieldQuantity::WindMps, FieldLook::Barbs),
        (FieldQuantity::WindMps, FieldLook::Arrows),
        (FieldQuantity::WindMps, FieldLook::Numbers),
    ] {
        let id = layer_of(&r, q);
        switch(&r, &id, look);
        let t = r
            .engine
            .field_tile(
                &id,
                3,
                4,
                3,
                ANDROID_PPM,
                ColourMode::Day,
                r.engine.chart_time().utc_ms,
            )
            .unwrap();
        let l = list(t);
        let c = counts(&l);
        worst = (worst.0.max(c.0), worst.1.max(c.1));
    }
    eprintln!("densest realistic tile: {worst:?}");
    assert!(worst.0 * 4 <= MAX_FIELD_TILE_ITEMS, "{worst:?}");
    assert!(worst.1 * 4 <= MAX_FIELD_TILE_VERTICES, "{worst:?}");
}

#[test]
fn hostile_field_tile_stays_under_the_work_cap() {
    use dhruva_engine::plugins::field_render::{MAX_FIELD_TILE_ITEMS, MAX_FIELD_TILE_VERTICES};
    use std::sync::{Arc, Mutex};
    let r = rig();
    // 299 kn, the direction changing at every grid point: finite, under
    // 300 kn. Pressure alternating by 50 hPa at every cell.
    publish(&r, &wide("run", FieldQuantity::WindMps), &|comp, row, c| {
        let d = ((row * 37 + c * 91) % 360) as f32 * std::f32::consts::PI / 180.0;
        299.0 * KN * if comp == 0 { d.sin() } else { d.cos() }
    });
    publish(
        &r,
        &wide("run", FieldQuantity::PressureMslPa),
        &|_, row, c| (1000.0 + 50.0 * ((row + c) % 2) as f32) * 100.0,
    );
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    r.engine
        .plugin_set_log_sink(Arc::new(move |l: &str| sink.lock().unwrap().push(l.into())));
    let wind = layer_of(&r, FieldQuantity::WindMps);
    let pres = layer_of(&r, FieldQuantity::PressureMslPa);
    let run = |tile_id: (u8, u32, u32)| {
        let mut capped_lists = 0;
        for (id, looks) in [
            (
                &wind,
                vec![
                    FieldLook::Barbs,
                    FieldLook::Arrows,
                    FieldLook::Numbers,
                    FieldLook::Shading,
                ],
            ),
            (
                &pres,
                vec![
                    FieldLook::Isolines,
                    FieldLook::IsolinesFine,
                    FieldLook::Shading,
                    FieldLook::Numbers,
                ],
            ),
        ] {
            for look in looks {
                switch(&r, id, look);
                let started = std::time::Instant::now();
                let t = r
                    .engine
                    .field_tile(
                        id,
                        tile_id.0,
                        tile_id.1,
                        tile_id.2,
                        ANDROID_PPM,
                        ColourMode::Day,
                        r.engine.chart_time().utc_ms,
                    )
                    .unwrap();
                let took = started.elapsed();
                if let Some(FieldTile::DrawList(b)) = t {
                    let c = counts(&DrawList::decode(&b).unwrap());
                    assert!(
                        c.0 <= MAX_FIELD_TILE_ITEMS && c.1 <= MAX_FIELD_TILE_VERTICES,
                        "{look:?} {c:?}"
                    );
                    capped_lists += 1;
                }
                eprintln!("{look:?}: {took:?}");
            }
        }
        capped_lists
    };
    // The count and the log, with the budget of the rig.
    assert!(run(TILE) >= 4);
    let said: Vec<String> = lines
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains("work cap"))
        .cloned()
        .collect();
    assert_eq!(said.len(), 1, "once for the layer: {said:?}");
    assert!(said[0].contains("PressureMslPa"), "{said:?}");
    // Another tile, with the real budget: back well inside it.
    r.engine.plugin_set_tile_budget_ms(500);
    let started = std::time::Instant::now();
    run((3, 5, 3));
    assert!(
        started.elapsed() < std::time::Duration::from_secs(8),
        "eight tiles took {:?}",
        started.elapsed()
    );
    let again = lines
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains("work cap"))
        .count();
    assert_eq!(again, 1, "still once");
}

// -------------------------------------------------------- a small forecast

/// Where the glyphs of a tile are, in world pixels: the middle of each
/// calm ring of a barb, or of the whole of an arrow.
fn glyphs(l: &DrawList, (x, y): (u32, u32), look: FieldLook) -> Vec<(i64, i64)> {
    let at = |p: [f32; 2]| {
        (
            f64::from(x) * 256.0 + f64::from(p[0]) / 16.0,
            f64::from(y) * 256.0 + f64::from(p[1]) / 16.0,
        )
    };
    l.items
        .iter()
        .filter_map(|i| {
            let points = match i {
                DrawItem::Line { points, .. } if look == FieldLook::Barbs => {
                    assert_eq!(points.len(), 13, "a calm ring");
                    &points[..12]
                }
                DrawItem::Triangles { vertices, .. } => &vertices[..],
                _ => return None,
            };
            let n = points.len() as f64;
            let (sx, sy) = points.iter().fold((0.0, 0.0), |s, &p| {
                let p = at(p);
                (s.0 + p.0, s.1 + p.1)
            });
            Some(((sx / n).round() as i64, (sy / n).round() as i64))
        })
        .collect()
}

#[test]
fn a_small_area_has_one_barb_at_any_zoom() {
    let r = rig();
    let a = area(10.1, 20.1, 10.6, 20.6);
    publish(
        &r,
        &Pub {
            area: a,
            cols: 3,
            rows: 3,
            ..wide("d1", FieldQuantity::WindMps)
        },
        &|_, _, _| 0.0,
    );
    let id = layer_of(&r, FieldQuantity::WindMps);
    switch(&r, &id, FieldLook::Barbs);
    let mut single = 0;
    for z in 3..=12u8 {
        let px = |lat: f64, lon: f64| lonlat_to_world_px(LatLon { lat, lon }, z);
        let (nw, se) = (px(a.north_deg, a.west_deg), px(a.south_deg, a.east_deg));
        // Every tile the area touches, and its neighbours.
        let range = |lo: f64, hi: f64| (lo / 256.0) as u32 - 1..=(hi / 256.0) as u32 + 1;
        let mut tiles = Vec::new();
        for y in range(nw.1, se.1) {
            for x in range(nw.0, se.0) {
                if let Some(t) = tile(&r, &id, (z, x, y), ColourMode::Day) {
                    tiles.push(((x, y), glyphs(&list(Some(t)), (x, y), FieldLook::Barbs)));
                }
            }
        }
        let mut all: Vec<(i64, i64)> = tiles.iter().flat_map(|t| t.1.clone()).collect();
        all.sort_unstable();
        all.dedup_by(|a, b| (a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1);
        assert!(!all.is_empty(), "no barb at zoom {z}");
        if all.len() == 1 {
            single += 1;
            let (bx, by) = all[0];
            let home = ((bx / 256) as u32, (by / 256) as u32);
            assert!(
                tiles.iter().any(|t| t.0 == home && !t.1.is_empty()),
                "zoom {z}: the barb's own tile has it"
            );
        }
    }
    assert!(single >= 3, "the low zooms have the one barb");
}

#[test]
fn a_small_area_has_an_arrow_at_a_low_zoom() {
    let r = rig();
    publish(
        &r,
        &Pub {
            area: area(10.1, 20.1, 10.6, 20.6),
            cols: 3,
            rows: 3,
            ..wide("d1", FieldQuantity::CurrentMps)
        },
        &|_, _, _| 0.5,
    );
    let id = layer_of(&r, FieldQuantity::CurrentMps);
    switch(&r, &id, FieldLook::Arrows);
    let (wx, wy) = lonlat_to_world_px(
        LatLon {
            lat: 10.35,
            lon: 20.35,
        },
        3,
    );
    let home = (3, (wx / 256.0) as u32, (wy / 256.0) as u32);
    let l = list(tile(&r, &id, home, ColourMode::Day));
    assert!(!l.items.is_empty(), "no arrow");
}
