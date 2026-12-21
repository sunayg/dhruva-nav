// SPDX-License-Identifier: GPL-3.0-or-later
//! WMM model tests: NOAA's published test values, a cross-check against an
//! independent crate, zones, bad files and the poles.

use chrono::{TimeZone, Utc};
use dhruva_core::{MagZone, WmmModel, decimal_year};
use world_magnetic_model::GeomagneticField;
use world_magnetic_model::time::Date;
use world_magnetic_model::uom::si::angle::degree;
use world_magnetic_model::uom::si::f32::{Angle, Length};
use world_magnetic_model::uom::si::length::kilometer;

const COF: &str = include_str!("../data/WMM.COF");

#[test]
fn noaa_test_values() {
    let text = include_str!("data/WMM2025_TEST_VALUES.txt");
    let model = WmmModel::bundled();
    let mut rows = 0;
    for line in text.lines().filter(|l| !l.trim().starts_with('#')) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 19 {
            continue;
        }
        let n = |i: usize| f[i].parse::<f64>().unwrap();
        let (year, h_km, lat, lon) = (n(0), n(1), n(2), n(3));
        let (h_nt, d, ddot) = (n(7), n(10), n(18));
        let m = model.field(lat, lon, h_km, year);
        assert!((m.var_deg - d).abs() <= 0.01, "D at {line}: {}", m.var_deg);
        assert!((m.h_nt - h_nt).abs() <= 1.0, "H at {line}: {}", m.h_nt);
        assert!(
            (m.annual_change_deg - ddot).abs() <= 0.01,
            "Ddot at {line}: {}",
            m.annual_change_deg
        );
        rows += 1;
    }
    assert_eq!(rows, 12);
}

#[test]
fn cross_check_against_world_magnetic_model() {
    let model = WmmModel::bundled();
    // 2026.5 is 2 July 2026, the 183rd day of the year.
    let date = Date::from_ordinal_date(2026, 183).unwrap();
    let year = 2026.0 + 182.5 / 365.0;
    let mut worst: f64 = 0.0;
    let mut lat = -80;
    while lat <= 80 {
        let mut lon = -180;
        while lon < 180 {
            let theirs = GeomagneticField::new(
                Length::new::<kilometer>(0.0),
                Angle::new::<degree>(lat as f32),
                Angle::new::<degree>(lon as f32),
                date,
            )
            .unwrap()
            .declination()
            .get::<degree>() as f64;
            let ours = model.field(lat as f64, lon as f64, 0.0, year).var_deg;
            let mut diff = (ours - theirs).abs();
            if diff > 180.0 {
                diff = 360.0 - diff;
            }
            worst = worst.max(diff);
            assert!(
                diff < 0.05,
                "lat {lat} lon {lon}: ours {ours} theirs {theirs}"
            );
            lon += 10;
        }
        lat += 10;
    }
    eprintln!("worst difference: {worst}");
}

#[test]
fn bundled_model_header() {
    let m = WmmModel::bundled();
    assert_eq!(m.name(), "WMM-2025");
    assert_eq!(m.epoch(), 2025.0);
    assert_eq!(m.coef_date(), "11/13/2024");
    assert_eq!(m.valid_to_year(), 2030.0);
}

#[test]
fn blackout_near_north_magnetic_pole() {
    let m = WmmModel::bundled();
    assert_eq!(m.field(86.5, 150.0, 0.0, 2026.0).zone, MagZone::Blackout);
    let c = m.field(80.0, -120.0, 0.0, 2026.0);
    assert!(c.h_nt >= 2000.0 && c.h_nt < 6000.0, "H = {}", c.h_nt);
    assert_eq!(c.zone, MagZone::Caution);
    assert_eq!(m.field(50.0, 0.0, 0.0, 2026.0).zone, MagZone::Normal);
}

#[test]
fn uncertainty_formula() {
    let f = WmmModel::bundled().field(50.0, 0.0, 0.0, 2026.0);
    let want = (0.26f64.powi(2) + (5417.0f64 / f.h_nt).powi(2)).sqrt();
    assert!((f.uncertainty_deg - want).abs() < 1e-9);
}

#[test]
fn poles_are_finite() {
    let m = WmmModel::bundled();
    for lat in [90.0, -90.0, 89.99999, -89.99999] {
        let f = m.field(lat, 0.0, 0.0, 2026.0);
        assert!(f.var_deg.is_finite(), "lat {lat}");
        assert!(
            f.h_nt.is_finite() && f.annual_change_deg.is_finite(),
            "lat {lat}"
        );
    }
}

#[test]
fn pole_formula_matches_just_off_the_pole() {
    // The pole special case must join the normal formula without a jump.
    let m = WmmModel::bundled();
    for (pole, near) in [(90.0, 89.99), (-90.0, -89.99)] {
        for lon in [0.0, 90.0, -120.0] {
            let a = m.field(pole, lon, 0.0, 2026.0);
            let b = m.field(near, lon, 0.0, 2026.0);
            assert!((a.h_nt - b.h_nt).abs() < 5.0, "H at {pole}, {lon}");
            let mut d = (a.var_deg - b.var_deg).abs();
            if d > 180.0 {
                d = 360.0 - d;
            }
            // Near a pole the variation moves fast, but not by half a degree in 0.01 degree.
            assert!(
                d < 0.5,
                "D at {pole}, {lon}: {} vs {}",
                a.var_deg,
                b.var_deg
            );
        }
    }
}

#[test]
fn bad_files() {
    let first_40: String = COF.lines().take(40).collect::<Vec<_>>().join("\n");
    let with_nan = COF.replacen("-1410.8", "NaN", 1);
    let no_degree_12: String = COF
        .lines()
        .filter(|l| !l.trim_start().starts_with("12 "))
        .collect::<Vec<_>>()
        .join("\n");
    let header_only = COF.lines().next().unwrap().to_string();
    for (name, text) in [
        ("truncated", first_40.as_str()),
        ("nan", with_nan.as_str()),
        ("degree 11", no_degree_12.as_str()),
        ("empty", ""),
        ("header only", header_only.as_str()),
    ] {
        let err = WmmModel::parse(text).expect_err(name);
        assert!(!err.to_string().is_empty(), "{name}");
    }
    assert!(WmmModel::parse(COF).is_ok());
}

#[test]
fn decimal_year_values() {
    let y = |s: &str| decimal_year(s.parse().unwrap());
    assert_eq!(y("2025-01-01T00:00:00Z"), 2025.0);
    assert!((y("2025-07-02T12:00:00Z") - 2025.5).abs() < 0.001);
    assert!((y("2024-12-31T00:00:00Z") - (2024.0 + 365.0 / 366.0)).abs() < 1e-9);
    assert!(decimal_year(Utc.timestamp_opt(0, 0).unwrap()).is_finite());
}

#[test]
fn non_finite_input_is_blackout() {
    let m = WmmModel::bundled();
    for (lat, lon, year) in [
        (f64::NAN, 0.0, 2026.0),
        (50.0, f64::NAN, 2026.0),
        (50.0, 0.0, f64::NAN),
        (50.0, 0.0, f64::INFINITY),
    ] {
        let f = m.field(lat, lon, 0.0, year);
        assert_eq!(f.zone, MagZone::Blackout, "{lat} {lon} {year}");
    }
}
