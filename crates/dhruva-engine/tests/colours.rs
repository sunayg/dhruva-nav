// SPDX-License-Identifier: GPL-3.0-or-later
//! `Engine::colours`: what it gathers from the clock and the position.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use dhruva_core::{ColourMode, LatLon};
use dhruva_engine::{
    ColoursAsk, Engine, EngineConfig, FixSource, PlaceFrom, PositionFix, SimConfig,
};

const LONDON: LatLon = LatLon {
    lat: 51.5,
    lon: -0.1,
};
const SYDNEY: LatLon = LatLon {
    lat: -33.9,
    lon: 151.2,
};

#[derive(Clone)]
struct FakeClock(Arc<Mutex<DateTime<Utc>>>);

impl FakeClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
    fn advance(&self, d: TimeDelta) {
        *self.0.lock().unwrap() += d;
    }
}

fn open() -> (tempfile::TempDir, Engine, FakeClock) {
    let dir = tempfile::tempdir().unwrap();
    let clock = FakeClock(Arc::new(Mutex::new(
        Utc.with_ymd_and_hms(2026, 3, 1, 12, 0, 0).unwrap(),
    )));
    let mut cfg = EngineConfig::new(dir.path().join("data"), Vec::new());
    let c = clock.clone();
    cfg.clock = Some(Arc::new(move || c.now()));
    cfg.no_tick_thread = true;
    cfg.no_tides = true;
    cfg.plugins_disabled = true;
    let engine = Engine::open(cfg).unwrap();
    assert!(engine.wait_for_first_chart_scan(Duration::from_secs(60)));
    (dir, engine, clock)
}

fn ask() -> ColoursAsk {
    ColoursAsk {
        auto: true,
        hand: None,
        shown: ColourMode::Dusk,
        saved_place: None,
        alarm_up: false,
    }
}

fn fix(pos: LatLon, time: DateTime<Utc>) -> PositionFix {
    PositionFix {
        pos,
        sog_kn: None,
        cog_deg: None,
        accuracy_m: Some(5.0),
        time,
        source: FixSource::Device,
    }
}

#[test]
fn a_fix_is_current_then_the_last_known_place() {
    let (_dir, e, clock) = open();
    let got = e.colours(&ask());
    assert_eq!((got.mode, got.place), (ColourMode::Dusk, PlaceFrom::None));
    e.push_fix(fix(LONDON, clock.now()));
    let got = e.colours(&ask());
    assert_eq!((got.mode, got.place), (ColourMode::Day, PlaceFrom::Current));
    assert_eq!(got.save_place, Some(LONDON));
    clock.advance(TimeDelta::hours(12));
    let got = e.colours(&ask());
    assert_eq!((got.mode, got.place), (ColourMode::Night, PlaceFrom::Last));
}

#[test]
fn a_simulated_place_is_used_but_not_saved() {
    let (_dir, e, _clock) = open();
    e.set_simulator(Some(SimConfig {
        start: SYDNEY,
        sog_kn: 5.0,
        cog_deg: 90.0,
    }));
    e.tick();
    let got = e.colours(&ask());
    assert_eq!(
        (got.mode, got.place),
        (ColourMode::Night, PlaceFrom::Current)
    );
    assert_eq!(got.save_place, None);
    e.set_simulator(None);
    assert_eq!(e.colours(&ask()).place, PlaceFrom::None);
}

#[test]
fn a_clock_twelve_hours_slow_is_put_right_by_the_gps() {
    let (_dir, e, clock) = open();
    e.push_fix(fix(LONDON, clock.now() + TimeDelta::hours(12)));
    assert_eq!(e.colours(&ask()).mode, ColourMode::Night);
}
