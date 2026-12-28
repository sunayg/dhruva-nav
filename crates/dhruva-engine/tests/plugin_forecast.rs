// SPDX-License-Identifier: GPL-3.0-or-later
//! `Engine::downloaded_weather`: the weather plugins have published, at
//! points and times, whether or not its layer is switched on. The fields are
//! put in the engine's store directly; no plugin runs.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use common::{FakeClock, config, open};
use dhruva_core::LatLon;
use dhruva_engine::Engine;
use dhruva_engine::plugins::fields::FieldStore;
use dhruva_engine::plugins::forecast::{ForecastValue, Forecasts, MAX_FORECAST_ASKS};
use dhruva_plugin_protocol::*;
use tempfile::TempDir;

const HOUR: i64 = 3_600_000;

fn setup() -> (TempDir, Engine, Arc<FieldStore>) {
    let dir = TempDir::new().unwrap();
    let e = open(config(dir.path(), &FakeClock::new()));
    let fields = e.plugin_fields().expect("the engine has a plugin system");
    (dir, e, fields)
}

/// Publish one run over 0..10 N, 0..10 E with `steps` hourly steps; every
/// point holds `value` (both parts of a vector).
fn publish(
    fields: &FieldStore,
    dataset: &str,
    quantity: FieldQuantity,
    run_h: i64,
    steps: i64,
    value: f32,
) -> String {
    let comps = quantity.components();
    let grid = || Grid {
        area: Bbox {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 10.0,
            east_deg: 10.0,
        },
        columns: 3,
        rows: 3,
        values: vec![value; 9 * comps],
    };
    let meta = FieldMeta {
        dataset: dataset.into(),
        quantity,
        level: FieldLevel::Surface,
        part: 0,
        run_time_ms: run_h * HOUR,
        valid_times_ms: (0..steps).map(|i| i * HOUR).collect(),
        source: "test model".into(),
    };
    fields
        .publish("org.a", meta, (0..steps).map(|_| grid()).collect())
        .unwrap()
}

fn ask(e: &Engine, asks: &[(f64, f64, i64)]) -> Forecasts {
    let asks: Vec<(LatLon, i64)> = asks
        .iter()
        .map(|&(lat, lon, t)| (LatLon { lat, lon }, t))
        .collect();
    e.downloaded_weather(&asks, Instant::now() + Duration::from_secs(60))
        .unwrap()
}

/// (ask, values, run hour), in ask order.
fn got(f: &Forecasts) -> Vec<(usize, Vec<f32>, i64)> {
    let mut v: Vec<_> = f
        .values
        .iter()
        .map(|v| (v.ask, v.values.clone(), v.run_time_ms / HOUR))
        .collect();
    v.sort_by_key(|g| g.0);
    v
}

#[test]
fn gives_fields_that_are_not_switched_on() {
    let (_d, e, fields) = setup();
    publish(&fields, "r1", FieldQuantity::WindMps, 5, 3, 4.0);
    assert!(e.weather_at(5.0, 5.0).is_empty(), "no layer is on");
    let f = ask(&e, &[(5.0, 5.0, HOUR)]);
    assert_eq!(
        f.values,
        vec![ForecastValue {
            ask: 0,
            quantity: FieldQuantity::WindMps,
            level: FieldLevel::Surface,
            publisher: "org.a".into(),
            source: "test model".into(),
            run_time_ms: 5 * HOUR,
            values: vec![4.0, 4.0],
        }]
    );
    assert_eq!(f.unreadable, 0);
}

#[test]
fn newest_run_wins_and_an_older_one_fills_in() {
    let (_d, e, fields) = setup();
    let q = FieldQuantity::PressureMslPa;
    publish(&fields, "old", q, 1, 4, 100_000.0);
    publish(&fields, "new", q, 7, 2, 101_000.0);
    // Two times in one call: each gets the newest run that has it.
    let f = ask(&e, &[(5.0, 5.0, 3 * HOUR), (5.0, 5.0, HOUR)]);
    assert_eq!(
        got(&f),
        vec![(0, vec![100_000.0], 1), (1, vec![101_000.0], 7)]
    );
    // A newer run with no data there, or only a wild number, is passed over.
    publish(&fields, "hole", q, 8, 4, f32::NAN);
    publish(&fields, "wild", q, 9, 4, 9.999e20);
    assert_eq!(
        got(&ask(&e, &[(5.0, 5.0, HOUR)])),
        vec![(0, vec![101_000.0], 7)]
    );
}

#[test]
fn outside_area_or_time_gives_nothing() {
    let (_d, e, fields) = setup();
    publish(&fields, "r1", FieldQuantity::WaveHeightM, 5, 3, 2.0);
    let f = ask(
        &e,
        &[(20.0, 5.0, HOUR), (5.0, 10.01, HOUR), (5.0, 5.0, 3 * HOUR)],
    );
    assert_eq!(f.values, vec![]);
    assert_eq!(f.unreadable, 0);
}

#[test]
fn an_unreadable_field_is_counted() {
    let (_d, e, fields) = setup();
    let q = FieldQuantity::PressureMslPa;
    publish(&fields, "old", q, 1, 3, 100_000.0);
    let bad = publish(&fields, "new", q, 7, 3, 101_000.0);
    publish(&fields, "new", FieldQuantity::WaveHeightM, 7, 3, 2.0);
    fields.plugin_test_break_field(&bad);
    // Counted once, however often it is wanted, also once it is marked.
    for _ in 0..2 {
        let f = ask(&e, &[(5.0, 5.0, HOUR), (5.0, 5.0, 2 * HOUR)]);
        assert_eq!(f.unreadable, 1);
        let mut values: Vec<f32> = f.values.iter().map(|v| v.values[0]).collect();
        values.sort_by(f32::total_cmp);
        assert_eq!(values, vec![2.0, 2.0, 100_000.0, 100_000.0]);
    }
}

#[test]
fn too_many_asks_and_a_passed_deadline() {
    let (_d, e, fields) = setup();
    publish(&fields, "r1", FieldQuantity::WaveHeightM, 5, 3, 2.0);
    let one = (LatLon { lat: 5.0, lon: 5.0 }, HOUR);
    let later = Instant::now() + Duration::from_secs(60);
    assert_eq!(MAX_FORECAST_ASKS, 100);
    let all = e.downloaded_weather(&[one; 100], later).unwrap();
    assert_eq!(all.values.len(), 100);
    assert_eq!(
        e.downloaded_weather(&[one; 101], later),
        Err(HostError::TooLarge)
    );
    assert_eq!(
        e.downloaded_weather(&[one], Instant::now()),
        Err(HostError::Busy)
    );
}

#[test]
fn plugins_off_is_unavailable() {
    let dir = TempDir::new().unwrap();
    let mut cfg = config(dir.path(), &FakeClock::new());
    cfg.plugins_disabled = true;
    let e = open(cfg);
    let asks = [(LatLon { lat: 5.0, lon: 5.0 }, HOUR)];
    let r = e.downloaded_weather(&asks, Instant::now() + Duration::from_secs(60));
    assert!(matches!(r, Err(HostError::Unavailable(_))), "{r:?}");
}

/// One part (half) of a run of pressure, `west`..`east`, one step an hour.
fn publish_part(fields: &FieldStore, part: u8, west: f64, run_h: i64, value: f32) -> String {
    let (meta, grids) = pressure_part(part, west, run_h, value);
    fields.publish("org.a", meta, grids).unwrap()
}

fn pressure_part(part: u8, west: f64, run_h: i64, value: f32) -> (FieldMeta, Vec<Grid>) {
    let grid = || Grid {
        area: Bbox {
            south_deg: 0.0,
            west_deg: west,
            north_deg: 10.0,
            east_deg: west + 10.0,
        },
        columns: 3,
        rows: 3,
        values: vec![value; 9],
    };
    let meta = FieldMeta {
        dataset: "split".into(),
        quantity: FieldQuantity::PressureMslPa,
        level: FieldLevel::Surface,
        part,
        run_time_ms: run_h * HOUR,
        valid_times_ms: vec![0, HOUR],
        source: "test model".into(),
    };
    (meta, vec![grid(), grid()])
}

#[test]
fn each_half_of_a_split_field_keeps_its_own_run() {
    let (_d, e, fields) = setup();
    publish_part(&fields, 0, 170.0, 5, 100_000.0);
    publish_part(&fields, 1, -180.0, 7, 101_000.0);
    let f = ask(&e, &[(5.0, 175.0, HOUR), (5.0, -175.0, HOUR)]);
    assert_eq!(
        got(&f),
        vec![(0, vec![100_000.0], 5), (1, vec![101_000.0], 7)]
    );
}

#[test]
fn longitude_180_and_minus_180_are_one_place() {
    let (_d, e, fields) = setup();
    publish_part(&fields, 1, -180.0, 7, 101_000.0);
    // Only the western half is there: 180 is its edge too.
    assert_eq!(
        got(&ask(&e, &[(5.0, 180.0, HOUR)])),
        vec![(0, vec![101_000.0], 7)]
    );
    publish_part(&fields, 0, 170.0, 5, 100_000.0);
    // With both halves, each side of the line is read from its own.
    assert_eq!(
        got(&ask(&e, &[(5.0, 180.0, HOUR), (5.0, -180.0, HOUR)])),
        vec![(0, vec![100_000.0], 5), (1, vec![101_000.0], 7)]
    );
}

/// Replace the field with run `run_h + n` before each of the first `times`
/// samples, as a plugin may at any moment.
fn replace_while_read(fields: &Arc<FieldStore>, id: String, times: i64) {
    let store = Arc::downgrade(fields);
    let done = AtomicI64::new(0);
    fields.plugin_test_on_sample(Some(Arc::new(move || {
        let n = done.fetch_add(1, Ordering::SeqCst) + 1;
        if n <= times {
            let (meta, grids) = pressure_part(0, 0.0, 5 + n, 100_000.0 + 100.0 * n as f32);
            let fields = store.upgrade().unwrap();
            fields.replace("org.a", &id, meta, grids).unwrap();
        }
    })));
}

#[test]
fn a_field_replaced_during_a_call_is_read_again() {
    let (_d, e, fields) = setup();
    let id = publish_part(&fields, 0, 0.0, 5, 100_000.0);
    replace_while_read(&fields, id, 1);
    // The new values with the new run, never with the old one.
    assert_eq!(
        got(&ask(&e, &[(5.0, 5.0, HOUR)])),
        vec![(0, vec![100_100.0], 6)]
    );
}

#[test]
fn a_field_replaced_at_every_try_is_busy() {
    let (_d, e, fields) = setup();
    let id = publish_part(&fields, 0, 0.0, 5, 100_000.0);
    replace_while_read(&fields, id, 100);
    let asks = [(LatLon { lat: 5.0, lon: 5.0 }, HOUR)];
    let r = e.downloaded_weather(&asks, Instant::now() + Duration::from_secs(60));
    assert_eq!(r, Err(HostError::Busy));
}

#[test]
fn a_read_leaves_the_memory_copies_alone() {
    let (_d, e, fields) = setup();
    let id = publish(&fields, "r1", FieldQuantity::WaveHeightM, 5, 3, 2.0);
    assert_eq!(ask(&e, &[(5.0, 5.0, HOUR)]).values.len(), 1);
    assert!(!fields.in_memory(&id));
}
