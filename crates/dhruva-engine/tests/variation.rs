// SPDX-License-Identifier: GPL-3.0-or-later
//! Magnetic variation in the engine: the date rule, a manual value and a
//! drop-in `WMM.COF`.

mod common;

use std::path::PathBuf;

use chrono::{TimeZone, Utc};
use common::{FakeClock, config, drain, fix_at, open};
use dhruva_core::{LatLon, MagZone, WmmModel, decimal_year};
use dhruva_engine::{
    EngineError, EngineEvent, ModelSource, Route, SimConfig, Variation, VariationSource, Waypoint,
};
use tempfile::TempDir;

fn day(y: i32, m: u32, d: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap()
}

fn here() -> LatLon {
    LatLon {
        lat: 50.0,
        lon: 0.0,
    }
}

fn bundled_text() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dhruva-core/data/WMM.COF");
    std::fs::read_to_string(p).unwrap()
}

#[test]
fn variation_at_matches_the_model() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(day(2026, 7, 1));
    let e = open(config(dir.path(), &clock));
    let v = e.variation_at(here());
    let want = WmmModel::bundled().field(50.0, 0.0, 0.0, decimal_year(clock.now()));
    assert!((v.var_deg - want.var_deg).abs() < 1e-9);
    assert!(!v.manual);
    assert!(!v.expired);
    assert!(!v.date_suspect);
    assert_eq!(v.model_name, "WMM-2025");
}

#[test]
fn expired_after_2029() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(day(2030, 1, 1));
    let e = open(config(dir.path(), &clock));
    let v = e.variation_at(here());
    assert!(v.expired);
    assert!(v.var_deg.is_finite());
}

#[test]
fn bad_clock_uses_gps_date() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(Utc.with_ymd_and_hms(1970, 1, 1, 0, 0, 0).unwrap());
    let e = open(config(dir.path(), &clock));
    // No fix and a clock before the model's epoch.
    assert!(e.variation_at(here()).date_suspect);

    let mut f = fix_at(here(), &clock);
    f.time = day(2026, 7, 1);
    e.push_fix(f);
    let v = e.variation_at(here());
    assert!(!v.date_suspect);
    let want = WmmModel::bundled().field(50.0, 0.0, 0.0, decimal_year(day(2026, 7, 1)));
    assert!((v.var_deg - want.var_deg).abs() < 1e-9);
}

#[test]
fn close_gps_and_clock_use_the_clock() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(day(2026, 7, 1));
    let e = open(config(dir.path(), &clock));
    let mut f = fix_at(here(), &clock);
    f.time = day(2026, 7, 20);
    e.push_fix(f);
    let v = e.variation_at(here());
    let want = WmmModel::bundled().field(50.0, 0.0, 0.0, decimal_year(day(2026, 7, 1)));
    assert!((v.var_deg - want.var_deg).abs() < 1e-9);
}

#[test]
fn manual_source() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(day(2026, 7, 1));
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.variation_source(), VariationSource::Auto);
    e.set_variation_source(VariationSource::Manual { var_deg: -3.5 })
        .unwrap();
    let v = e.variation_at(here());
    assert_eq!(v.var_deg, -3.5);
    assert!(v.manual);
    // Manual holds everywhere, also near the magnetic pole.
    let pole = e.variation_at(LatLon {
        lat: 86.0,
        lon: -150.0,
    });
    assert!(pole.manual);
    assert!(pole.to_magnetic(10.0).is_some());
    drop(e);

    let e = open(config(dir.path(), &clock));
    assert_eq!(
        e.variation_source(),
        VariationSource::Manual { var_deg: -3.5 }
    );
    for bad in [f64::NAN, 200.0, f64::INFINITY, -180.5] {
        assert!(matches!(
            e.set_variation_source(VariationSource::Manual { var_deg: bad }),
            Err(EngineError::InvalidInput(_))
        ));
    }
    // A refused value changes nothing.
    assert_eq!(
        e.variation_source(),
        VariationSource::Manual { var_deg: -3.5 }
    );
    e.set_variation_source(VariationSource::Auto).unwrap();
    assert!(!e.variation_at(here()).manual);
}

#[test]
fn unreadable_source_setting_falls_back_to_auto() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(day(2026, 7, 1));
    let e = open(config(dir.path(), &clock));
    e.set_variation_source(VariationSource::Manual { var_deg: 2.0 })
        .unwrap();
    drop(e);
    let db = dir.path().join("data/dhruva.sqlite");
    let store = dhruva_engine::Store::open(&db).unwrap();
    store.set_setting("variation", "{not json").unwrap();
    drop(store);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.variation_source(), VariationSource::Auto);
}

fn var(var_deg: f64, zone: MagZone, manual: bool) -> Variation {
    Variation {
        var_deg,
        annual_change_deg: 0.0,
        zone,
        uncertainty_deg: 0.5,
        manual,
        expired: false,
        date_suspect: false,
        model_name: "WMM-2025".into(),
    }
}

#[test]
fn to_magnetic_wraps() {
    let east = var(5.0, MagZone::Normal, false);
    // East is least: magnetic = true - east variation.
    assert!((east.to_magnetic(358.0).unwrap() - 353.0).abs() < 1e-9);
    assert!((east.to_magnetic(3.0).unwrap() - 358.0).abs() < 1e-9);
    let west = var(-5.0, MagZone::Normal, false);
    assert!((west.to_magnetic(2.0).unwrap() - 7.0).abs() < 1e-9);
    assert!((west.to_magnetic(357.0).unwrap() - 2.0).abs() < 1e-9);
    assert_eq!(var(5.0, MagZone::Blackout, false).to_magnetic(10.0), None);
    let m = var(5.0, MagZone::Blackout, true).to_magnetic(10.0).unwrap();
    assert!((m - 5.0).abs() < 1e-9);
}

#[test]
fn fix_event_carries_var_at_boat() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(day(2026, 7, 1));
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    let f = fix_at(here(), &clock);
    e.push_fix(f.clone());
    let got = drain(&rx)
        .into_iter()
        .find_map(|ev| match ev {
            EngineEvent::Fix { fix, var, .. } => Some((fix, var)),
            _ => None,
        })
        .expect("a Fix event");
    assert_eq!(got.0, f);
    assert_eq!(got.1.unwrap().var_deg, e.variation_at(f.pos).var_deg);
}

#[test]
fn follow_status_carries_var() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(day(2026, 7, 1));
    let e = open(config(dir.path(), &clock));
    let wp = |name: &str, lat: f64| Waypoint {
        id: uuid::Uuid::new_v4(),
        name: name.into(),
        pos: LatLon { lat, lon: 0.0 },
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    let r = Route {
        id: uuid::Uuid::new_v4(),
        name: "N".into(),
        points: vec![wp("A", 50.5), wp("B", 51.0)],
    };
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    e.push_fix(fix_at(here(), &clock));
    let st = e.follow_status().unwrap();
    assert_eq!(st.var.unwrap().var_deg, e.variation_at(here()).var_deg);
}

#[test]
fn drop_in_model() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(day(2026, 7, 1));
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.magnetic_model().source, ModelSource::Bundled);
    assert_eq!(e.magnetic_model().file_error, None);

    // Same epoch is used.
    let good = dir.path().join("mine/WMM.COF");
    std::fs::create_dir_all(good.parent().unwrap()).unwrap();
    std::fs::write(&good, bundled_text()).unwrap();
    let info = e.load_magnetic_model(&good).unwrap();
    assert_eq!(info.source, ModelSource::File);
    assert_eq!(info.name, "WMM-2025");
    assert_eq!(info.valid_to_year, info.epoch + 5.0);
    assert_eq!(e.magnetic_model(), info);
    assert!(dir.path().join("data/WMM.COF").exists());
    drop(e);

    let e = open(config(dir.path(), &clock));
    assert_eq!(e.magnetic_model().source, ModelSource::File);

    // An older epoch is refused and the current model stays.
    let text = bundled_text();
    let (head, rest) = text.split_once('\n').unwrap();
    let old_head = head.replacen(head.split_whitespace().next().unwrap(), "2020.0", 1);
    let old = dir.path().join("mine/old.COF");
    std::fs::write(&old, format!("{old_head}\n{rest}")).unwrap();
    match e.load_magnetic_model(&old) {
        Err(EngineError::BadFile(m)) => assert!(m.contains("old.COF"), "{m}"),
        other => panic!("{other:?}"),
    }
    // A truncated file is refused.
    let cut = dir.path().join("mine/cut.COF");
    let half: String = text.lines().take(40).collect::<Vec<_>>().join("\n");
    std::fs::write(&cut, half).unwrap();
    match e.load_magnetic_model(&cut) {
        Err(EngineError::BadFile(m)) => assert!(m.contains("cut.COF"), "{m}"),
        other => panic!("{other:?}"),
    }
    // A missing file is a bad file too.
    assert!(matches!(
        e.load_magnetic_model(&dir.path().join("nope.COF")),
        Err(EngineError::BadFile(_))
    ));
    assert_eq!(e.magnetic_model().source, ModelSource::File);

    // Remove: back to the bundled model, file gone.
    let info = e.remove_magnetic_model().unwrap();
    assert_eq!(info.source, ModelSource::Bundled);
    assert!(!dir.path().join("data/WMM.COF").exists());
    // Removing again is fine.
    e.remove_magnetic_model().unwrap();
}

#[test]
fn file_gone_bad_between_runs_falls_back_and_says_so() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(day(2026, 7, 1));
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    std::fs::write(dir.path().join("data/WMM.COF"), "garbage\n").unwrap();
    let e = open(config(dir.path(), &clock));
    let info = e.magnetic_model();
    assert_eq!(info.source, ModelSource::Bundled);
    assert!(info.file_error.unwrap().contains("WMM.COF"));
    assert!(e.variation_at(here()).var_deg.is_finite());
}

#[test]
fn simulator_fix_has_var_with_a_1970_clock() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(Utc.with_ymd_and_hms(1970, 1, 1, 0, 0, 0).unwrap());
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    e.set_simulator(Some(SimConfig {
        start: here(),
        sog_kn: 3.0,
        cog_deg: 90.0,
    }));
    clock.advance(1);
    e.tick();
    let var = drain(&rx)
        .into_iter()
        .find_map(|ev| match ev {
            EngineEvent::Fix { var, .. } => Some(var),
            _ => None,
        })
        .expect("a Fix event");
    let v = var.expect("a variation");
    assert!(v.var_deg.is_finite());
    assert!(v.date_suspect);
}

#[test]
fn saved_copy_is_the_text_that_was_checked() {
    // The saved file is made from the text that was parsed, so what is in
    // the data folder always loads as the model in use.
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::at(day(2026, 7, 1));
    let e = open(config(dir.path(), &clock));
    let src = dir.path().join("mine.COF");
    std::fs::write(&src, bundled_text()).unwrap();
    e.load_magnetic_model(&src).unwrap();
    // Changing the source afterwards does not touch the saved copy.
    std::fs::write(&src, "garbage\n").unwrap();
    let saved = std::fs::read_to_string(dir.path().join("data/WMM.COF")).unwrap();
    assert_eq!(saved, bundled_text());
    assert!(!dir.path().join("data/WMM.COF.tmp").exists());
}
