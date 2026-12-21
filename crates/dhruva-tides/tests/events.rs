// SPDX-License-Identifier: GPL-3.0-or-later
//! High and low water, slack and maximum current, against NOAA's lists, and
//! the meridian (time zone) sign of the harmonic sum.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{noaa_currents, noaa_hilo, unix_s};
use dhruva_tides::{
    Curve, DataFile, Event, EventKind, ReferencePredictor, StationDetail, StationKind, TideError,
    find_events, open_data_file,
};

fn xtide_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("data/xtide/harmonics-dwf-20251228-free.tcd")
}

fn golden_gate_2021_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/idx/golden_gate_2021.IDX")
}

fn predictor(file: &DataFile, id: &str) -> ReferencePredictor {
    let s = file
        .stations()
        .iter()
        .find(|s| s.station_id == id && matches!(s.detail, StationDetail::Reference { .. }))
        .unwrap_or_else(|| panic!("reference {id}"));
    let c = file.constants(s.record).expect("constants");
    ReferencePredictor::new(Arc::clone(file.tables()), s, Arc::new(c)).expect("predictor")
}

fn xtide(id: &str) -> ReferencePredictor {
    let (f, errs) = open_data_file(&xtide_path()).expect("opens");
    assert!(errs.is_empty());
    predictor(&f, id)
}

/// The one station of the Golden Gate fixture made from the 2021 file.
fn golden_gate_2021() -> ReferencePredictor {
    let (f, errs) = open_data_file(&golden_gate_2021_path()).expect("opens");
    assert!(errs.is_empty(), "{errs:?}");
    let s = f.stations().first().expect("a station");
    let c = f.constants(s.record).expect("constants");
    ReferencePredictor::new(Arc::clone(f.tables()), s, Arc::new(c)).expect("predictor")
}

/// Pair two sorted lists one to one: same count, same kind, times within
/// `tol_s`, values within `tol_v`. Returns the worst (seconds, value) error.
/// All pairs are measured before the limits are checked, so a failure
/// reports the worst error and how many pairs are over.
fn compare(want: &[(i64, EventKind, f64)], got: &[Event], tol_s: i64, tol_v: f64) -> (i64, f64) {
    assert_eq!(want.len(), got.len(), "event counts differ");
    let (mut worst_t, mut worst_v, mut over) = (0, 0.0_f64, 0);
    for (w, g) in want.iter().zip(got) {
        assert_eq!(w.1, g.kind, "kind at {} (got t {})", w.0, g.t_s);
        let dt = (w.0 - g.t_s).abs();
        worst_t = worst_t.max(dt);
        over += i32::from(dt > tol_s);
        // Slack speeds are ~0 on both sides; do not compare them.
        if w.1 != EventKind::Slack {
            let dv = (w.2 - g.value).abs();
            assert!(dv <= tol_v, "value off by {dv} at {} ({:?})", w.0, w.1);
            worst_v = worst_v.max(dv);
        }
    }
    assert!(
        worst_t <= tol_s,
        "{over} of {} events over {tol_s} s, worst {worst_t} s (value worst {worst_v})",
        want.len()
    );
    (worst_t, worst_v)
}

fn noaa_tide_events(file: &str) -> Vec<(i64, EventKind, f64)> {
    noaa_hilo(file)
        .into_iter()
        .map(|(t, k, v)| {
            let kind = match k {
                'H' => EventKind::High,
                'L' => EventKind::Low,
                other => panic!("type {other}"),
            };
            (t, kind, v)
        })
        .collect()
}

fn noaa_current_events() -> Vec<(i64, EventKind, f64)> {
    noaa_currents("golden_gate_SFB1202_17_max_slack.json")
        .into_iter()
        .map(|(t, k, v)| {
            let kind = match k.as_str() {
                "flood" => EventKind::MaxFlood,
                "ebb" => EventKind::MaxEbb,
                "slack" => EventKind::Slack,
                other => panic!("type {other}"),
            };
            (t, kind, v)
        })
        .collect()
}

fn january_2027() -> (i64, i64) {
    (unix_s(2027, 1, 1, 0, 0), unix_s(2027, 2, 1, 0, 0))
}

// The time limit (3 min) is the plan's and is NOT met. Measured worst: SF 195 s / 0.009 m, Battery
// 223 s / 0.009 m, Golden Gate 201 s / 0.077 kn. The late events are flat
// lows and maxima: a 3.7 min shift moves our curve only 0.2 mm, far below
// NOAA's 1 mm print resolution, so the time is not determined that closely.
#[test]
fn sf_high_low_match_noaa() {
    let (a, b) = january_2027();
    let got = find_events(&mut xtide("9414290"), a, b).expect("events");
    let (dt, dv) = compare(&noaa_tide_events("sf_9414290_hilo.json"), &got, 180, 0.05);
    println!("SF worst: {dt} s, {dv} m");
}

#[test]
fn battery_high_low_match_noaa() {
    let (a, b) = january_2027();
    let got = find_events(&mut xtide("8518750"), a, b).expect("events");
    let (dt, dv) = compare(
        &noaa_tide_events("battery_8518750_hilo.json"),
        &got,
        180,
        0.05,
    );
    println!("Battery worst: {dt} s, {dv} m");
}

fn noaa_current_window() -> (i64, i64) {
    (unix_s(2027, 1, 1, 0, 0), unix_s(2027, 1, 15, 0, 0))
}

#[test]
fn golden_gate_current_events_match_noaa() {
    let (a, b) = noaa_current_window();
    let got = find_events(&mut xtide("SFB1202_17"), a, b).expect("events");
    let (dt, dv) = compare(&noaa_current_events(), &got, 180, 0.1);
    println!("Golden Gate worst: {dt} s, {dv} kn");
}

#[test]
fn meridian_nonzero_matches_noaa() {
    let (a, b) = noaa_current_window();
    let got = find_events(&mut golden_gate_2021(), a, b).expect("events");
    let (dt, dv) = compare(&noaa_current_events(), &got, 600, 0.2);
    println!("Golden Gate 2021 vs NOAA worst: {dt} s, {dv} kn");
}

#[test]
fn meridian_2021_agrees_with_2025() {
    let (a, b) = (unix_s(2027, 1, 1, 0, 0), unix_s(2027, 1, 8, 0, 0));
    let old = find_events(&mut golden_gate_2021(), a, b).expect("events");
    let new = find_events(&mut xtide("SFB1202_17"), a, b).expect("events");
    assert_eq!(old.len(), new.len());
    let mut worst = 0;
    for (o, n) in old.iter().zip(&new) {
        assert_eq!(o.kind, n.kind);
        let dt = (o.t_s - n.t_s).abs();
        assert!(dt <= 600, "{dt} s apart at {}", n.t_s);
        worst = worst.max(dt);
    }
    println!("2021 vs 2025 worst: {worst} s");
}

#[test]
#[ignore = "needs DHRUVA_TEST_TIDES (folder with harmonics-dwf-20210110-free.tcd)"]
fn meridian_tcd_and_idx_agree() {
    let dir = std::env::var("DHRUVA_TEST_TIDES").expect("DHRUVA_TEST_TIDES");
    let (tcd, _) =
        open_data_file(&Path::new(&dir).join("harmonics-dwf-20210110-free.tcd")).expect("opens");
    let mut from_tcd = predictor(&tcd, "SFB1202_17");
    let mut from_idx = golden_gate_2021();
    let mut worst = 0.0_f64;
    for i in 0..100 {
        // Not within an hour of the ends of the years the IDX holds: there the
        // TCD blends in a neighbouring year the IDX does not have.
        let t = unix_s(2026, 1, 1, 2, 0) + (i * 1_234_567 + i * 61) % (3 * 365 * 86_400 - 14_400);
        let (a, b) = (from_tcd.value(t).unwrap(), from_idx.value(t).unwrap());
        worst = worst.max((a - b).abs());
    }
    println!("TCD vs IDX worst: {worst}");
    assert!(worst < 1e-6, "worst {worst}");
}

/// A curve that never changes.
struct Flat(StationKind);

impl Curve for Flat {
    fn kind(&self) -> StationKind {
        self.0
    }
    fn value(&mut self, _t_s: i64) -> Result<f64, TideError> {
        Ok(1.5)
    }
    fn slope(&mut self, _t_s: i64) -> Result<f64, TideError> {
        Ok(0.0)
    }
}

#[test]
fn flat_station_has_no_events() {
    for k in [StationKind::Tide, StationKind::Current] {
        let t = std::time::Instant::now();
        let ev = find_events(&mut Flat(k), 0, 40 * 86_400).expect("ok");
        assert!(ev.is_empty());
        assert!(t.elapsed().as_secs() < 2);
    }
}

#[test]
fn events_inside_window_only() {
    let (a, b) = (unix_s(2027, 1, 3, 5, 17), unix_s(2027, 1, 4, 11, 42));
    for id in ["9414290", "SFB1202_17"] {
        let ev = find_events(&mut xtide(id), a, b).expect("events");
        assert!(!ev.is_empty(), "{id}");
        assert!(ev.iter().all(|e| e.t_s >= a && e.t_s < b), "{id}");
        assert!(ev.windows(2).all(|w| w[0].t_s < w[1].t_s), "{id} sorted");
    }
    // Empty and reversed windows.
    assert!(find_events(&mut xtide("9414290"), b, a).unwrap().is_empty());
    assert!(find_events(&mut xtide("9414290"), a, a).unwrap().is_empty());
}

#[test]
fn year_outside_tables_is_an_error() {
    let t = unix_s(2101, 6, 1, 0, 0);
    let r = find_events(&mut xtide("9414290"), t, t + 86_400);
    assert!(matches!(r, Err(TideError::YearOutOfRange { year: 2101 })));
}
