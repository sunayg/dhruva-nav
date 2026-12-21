// SPDX-License-Identifier: GPL-3.0-or-later
//! Reference station predictions: NOAA comparisons and hand-computed sums.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{noaa_series, unix_s};
use dhruva_tides::{
    Curve, DataFile, ReferencePredictor, StationDetail, StationKind, TideError, open_data_file,
};

fn xtide_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("data/xtide/harmonics-dwf-20251228-free.tcd")
}

/// Predictor for the reference record with this station id in a file.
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

fn worst_error(p: &mut ReferencePredictor, series: &[(i64, f64)]) -> f64 {
    series
        .iter()
        .map(|(t, v)| (p.value(*t).expect("value") - v).abs())
        .fold(0.0, f64::max)
}

// Worst error measured: 0.0095 m (limit 0.05 m).
#[test]
fn san_francisco_hourly_matches_noaa() {
    let mut p = xtide("9414290");
    let series = noaa_series("sf_9414290_hourly.json");
    assert!(series.len() > 300);
    let worst = worst_error(&mut p, &series);
    println!("worst error SF {worst} m");
    assert!(worst < 0.05, "worst error {worst} m");
}

// Worst error measured: 0.0129 m (limit 0.05 m).
#[test]
fn battery_hourly_matches_noaa() {
    let mut p = xtide("8518750");
    let series = noaa_series("battery_8518750_hourly.json");
    assert!(series.len() > 300);
    let worst = worst_error(&mut p, &series);
    println!("worst error Battery {worst} m");
    assert!(worst < 0.05, "worst error {worst} m");
}

#[test]
fn no_step_at_new_year() {
    let mut p = xtide("9414290");
    let ny = unix_s(2027, 1, 1, 0, 0);
    // Two seconds apart the curve itself moves by slope · 2 s (up to 1.4e-4 m
    // here), so a step is what is left after removing that.
    let a = p.value(ny - 1).unwrap();
    let b = p.value(ny + 1).unwrap();
    let step = (b - a - 2.0 * p.slope(ny).unwrap()).abs();
    assert!(step < 1e-4, "step {step}");
    // Slope is continuous across the edges of the blend and its middle.
    for edge in [-1800, 0, 1800] {
        let a = p.slope(ny + edge - 1).unwrap();
        let b = p.slope(ny + edge + 1).unwrap();
        assert!(
            (a - b).abs() < 1e-6,
            "slope step {} at {edge}",
            (a - b).abs()
        );
    }
    // And at both ends of the one hour window.
    for edge in [-3600, 3600] {
        let a = p.slope(ny + edge - 1).unwrap();
        let b = p.slope(ny + edge + 1).unwrap();
        assert!((a - b).abs() < 1e-6, "slope step at {edge}");
        let a = p.value(ny + edge - 1).unwrap();
        let b = p.value(ny + edge + 1).unwrap();
        let step = (b - a - 2.0 * p.slope(ny + edge).unwrap()).abs();
        assert!(step < 1e-4, "value step {step} at {edge}");
    }
}

#[test]
fn slope_matches_finite_difference() {
    for id in ["9414290", "SFB1202_17"] {
        let mut p = xtide(id);
        let t0 = unix_s(2026, 12, 30, 7, 13);
        for i in 0..50 {
            let t = t0 + i * 9_173; // spans the new year
            let fd = (p.value(t + 30).unwrap() - p.value(t - 30).unwrap()) / 60.0;
            let s = p.slope(t).unwrap();
            assert!((fd - s).abs() < 1e-6, "{id} t={t}: fd {fd} slope {s}");
        }
    }
}

#[test]
fn kind_follows_station() {
    assert_eq!(xtide("9414290").kind(), StationKind::Tide);
    assert_eq!(xtide("SFB1202_17").kind(), StationKind::Current);
}

// ---- hand-computed sums on the invented IDX fixture -------------------

/// (name, speed_deg_per_hr, equilibrium_deg 2026, node factor 2026), from the fixture.
const CONSTS_2026: [(&str, f64, f64, f64); 3] = [
    ("M2", 28.9841042, 100.0, 1.01),
    ("S2", 30.0, 0.0, 1.0),
    ("K1", 15.0410686, 10.5, 0.9),
];

/// Σ A f cos(ω t' + eq − κ) for 2026, t' seconds from 1 Jan 2026 00:00 UTC,
/// meridian `m_s`, amplitudes and phases as the fixture lists them.
fn hand_sum(amps: [f64; 3], kappas: [f64; 3], m_s: f64, t: i64) -> f64 {
    let t_y = unix_s(2026, 1, 1, 0, 0);
    let mut s = 0.0;
    for (i, (_, speed, eq, f)) in CONSTS_2026.iter().enumerate() {
        let omega = speed.to_radians() / 3600.0;
        let arg = omega * ((t - t_y) as f64 + m_s) + eq.to_radians() - kappas[i].to_radians();
        s += amps[i] * f * arg.cos();
    }
    s
}

fn idx_predictor(name: &str) -> ReferencePredictor {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/idx/feet_knots2.IDX");
    let (f, errs) = open_data_file(&p).expect("opens");
    assert!(errs.is_empty(), "{errs:?}");
    let s = f
        .stations()
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("station {name}"));
    let c = f.constants(s.record).expect("constants");
    ReferencePredictor::new(Arc::clone(f.tables()), s, Arc::new(c)).expect("predictor")
}

#[test]
fn feet_converted_and_datum_added() {
    let mut p = idx_predictor("Feetville, Footland");
    // Fixture: amplitudes 2.0 0.5 0.2 (feet), phases 50 60 70, datum 4.0 ft,
    // meridian 10:00 = 36000 s.
    for t in [
        unix_s(2026, 3, 3, 4, 5),
        unix_s(2026, 7, 20, 15, 45),
        unix_s(2026, 11, 2, 23, 59),
    ] {
        let s = hand_sum([2.0, 0.5, 0.2], [50.0, 60.0, 70.0], 36000.0, t);
        let want = (s + 4.0) * 0.3048;
        let got = p.value(t).unwrap();
        assert!((got - want).abs() < 1e-6, "t={t}: got {got} want {want}");
    }
}

#[test]
fn knots_squared_root() {
    let mut p = idx_predictor("Squid Narrows Current");
    assert_eq!(p.kind(), StationKind::Current);
    let mut saw_neg = false;
    let mut saw_pos = false;
    for k in 0..40 {
        let t = unix_s(2026, 5, 10, 0, 0) + k * 5_000;
        // Amplitudes 3.0 1.0 0.5, phases 80 90 100, datum 0.0, meridian 10:30.
        let s = hand_sum([3.0, 1.0, 0.5], [80.0, 90.0, 100.0], 37800.0, t);
        let want = s.signum() * s.abs().sqrt() + 0.0;
        saw_neg |= s < 0.0;
        saw_pos |= s > 0.0;
        let got = p.value(t).unwrap();
        // The file's tables are f32, the hand sum uses the exact decimals.
        assert!((got - want).abs() < 1e-6, "t={t}: got {got} want {want}");
    }
    assert!(saw_neg && saw_pos, "test covers both signs");
}

#[test]
fn knots_squared_slope_matches_finite_difference() {
    let mut p = idx_predictor("Squid Narrows Current");
    for k in 0..20 {
        let t = unix_s(2026, 5, 10, 0, 0) + k * 7_919;
        let fd = (p.value(t + 1).unwrap() - p.value(t - 1).unwrap()) / 2.0;
        let s = p.slope(t).unwrap();
        assert!(
            (fd - s).abs() < 1e-6 + 1e-3 * s.abs(),
            "t={t}: fd {fd} slope {s}"
        );
    }
}

#[test]
fn year_outside_tables_errors() {
    let mut p = xtide("9414290");
    let t = unix_s(2101, 6, 1, 0, 0);
    for r in [p.value(t), p.slope(t)] {
        match r {
            Err(e @ TideError::YearOutOfRange { year: 2101 }) => {
                assert_eq!(e.to_string(), "No prediction for 2101 in this data");
            }
            other => panic!("expected YearOutOfRange, got {other:?}"),
        }
    }
}

#[test]
fn subordinate_is_refused() {
    let (f, _) = open_data_file(&xtide_path()).expect("opens");
    let s = f
        .stations()
        .iter()
        .find(|s| matches!(s.detail, StationDetail::Subordinate(_)))
        .expect("a subordinate");
    let c = Arc::new(dhruva_tides::Constants {
        amplitude: vec![],
        phase_deg: vec![],
    });
    assert!(ReferencePredictor::new(Arc::clone(f.tables()), s, c).is_err());
}
