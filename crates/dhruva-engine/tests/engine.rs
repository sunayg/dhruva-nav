// SPDX-License-Identifier: GPL-3.0-or-later

mod common;

// Test chart writers of dhruva-s57 and dhruva-charts, shared rather than
// copied.
#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, TimeZone, Utc};
use dhruva_charts::ChartKind;
use dhruva_core::{Bounds, ColourMode, LatLon};
use dhruva_engine::{
    AnchorConfig, AnchorState, CHART_EXPECTED_ZOOM, ChartCard, ChartHereState, Engine,
    EngineConfig, EngineError, EngineEvent, FixSource, MobState, OpenHooks, PositionFix, SimConfig,
    ViewArea, ViewCoverage, motion::Motion,
};
use tempfile::TempDir;

/// Write `key` straight into the safety file's `state` table, where the
/// anchor watch, Boat GPS and MOB are kept. `data` is the data folder.
fn set_safety_state(data: &Path, key: &str, value: &str) {
    let c = rusqlite::Connection::open(data.join("dhruva-safety.sqlite")).unwrap();
    c.execute(
        "INSERT INTO state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = ?2",
        rusqlite::params![key, value],
    )
    .unwrap();
}

/// A row of the safety file's `state` table.
fn safety_state(data: &Path, key: &str) -> Option<String> {
    use rusqlite::OptionalExtension;
    rusqlite::Connection::open(data.join("dhruva-safety.sqlite"))
        .unwrap()
        .query_row("SELECT value FROM state WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()
        .unwrap()
}

/// A clock the test moves by hand.
#[derive(Clone)]
struct FakeClock(Arc<Mutex<DateTime<Utc>>>);

impl FakeClock {
    fn new() -> Self {
        FakeClock(Arc::new(Mutex::new(
            Utc.with_ymd_and_hms(2026, 12, 20, 2, 0, 0).unwrap(),
        )))
    }
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
    fn advance(&self, s: i64) {
        *self.0.lock().unwrap() += Duration::seconds(s);
    }
}

fn config(dir: &Path, clock: &FakeClock) -> EngineConfig {
    let c = clock.clone();
    EngineConfig {
        data_dir: dir.join("data"),
        chart_dirs: vec![],
        clock: Some(Arc::new(move || c.now())),
        no_tick_thread: true,
        prepared_cache_bytes: None,
        no_tides: true,
        storage_limited: false,
        plugin_launcher: None,
        plugins_disabled: false,
        plugin_hooks: Default::default(),
        own_gps_portable: false,
        library_dirs: vec![],
        free_bytes_for_tests: None,
        download_http_for_tests: false,
    }
}

/// Open, and wait for the background chart scan so its `ChartsChanged`
/// cannot land among the events a test counts.
fn open(cfg: EngineConfig) -> Engine {
    let e = Engine::open(cfg).unwrap();
    assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
    e
}

fn start() -> LatLon {
    LatLon {
        lat: 15.4,
        lon: 73.8,
    }
}

fn fix_at(pos: LatLon, clock: &FakeClock) -> PositionFix {
    PositionFix {
        pos,
        sog_kn: Some(0.0),
        cog_deg: None,
        accuracy_m: Some(5.0),
        time: clock.now(),
        source: FixSource::Device,
    }
}

fn drain(rx: &Receiver<EngineEvent>) -> Vec<EngineEvent> {
    rx.try_iter()
        .filter(|e| *e != EngineEvent::TidesChanged)
        .collect()
}

/// The next event that is not `TidesChanged` (the tide library may load at
/// any time after open).
fn recv_event(
    rx: &Receiver<EngineEvent>,
    timeout: std::time::Duration,
) -> Result<EngineEvent, std::sync::mpsc::RecvTimeoutError> {
    let end = std::time::Instant::now() + timeout;
    loop {
        let left = end.saturating_duration_since(std::time::Instant::now());
        match rx.recv_timeout(left)? {
            EngineEvent::TidesChanged => {}
            ev => return Ok(ev),
        }
    }
}

#[test]
fn arm_refused_until_boat_gps() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.boat_gps(), None);
    e.push_fix(fix_at(start(), &clock));
    assert!(matches!(
        e.arm_anchor(None, 30.0),
        Err(EngineError::NotBoatGps)
    ));
    e.set_boat_gps(false).unwrap();
    assert!(matches!(
        e.arm_anchor(None, 30.0),
        Err(EngineError::NotBoatGps)
    ));
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);

    e.set_boat_gps(true).unwrap();
    assert_eq!(e.boat_gps(), Some(true));
    e.push_fix(fix_at(start(), &clock));
    e.arm_anchor(None, 30.0).unwrap();
    assert!(matches!(e.anchor_state(), AnchorState::Watching { .. }));
    assert_eq!(e.anchor_config().unwrap().anchor, start());
}

#[test]
fn a_first_good_fix_right_at_the_anchor_is_sent() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(start(), &clock));
    let rx = e.subscribe();
    e.arm_anchor(None, 30.0).unwrap();
    let watching = |rx: &std::sync::mpsc::Receiver<EngineEvent>| {
        rx.try_iter()
            .filter_map(|ev| match ev {
                EngineEvent::Anchor(AnchorState::Watching { distance_m, .. }) => Some(distance_m),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(watching(&rx), [None], "armed: no fix since");
    // A boat at rest on the anchor: 0 m, which is now known.
    clock.advance(1);
    e.push_fix(fix_at(start(), &clock));
    assert_eq!(watching(&rx), [Some(0.0)]);
}

#[test]
fn arm_without_fix_is_no_fix() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_boat_gps(true).unwrap();
    assert!(matches!(e.arm_anchor(None, 30.0), Err(EngineError::NoFix)));
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);
    // With an explicit position no fix is needed.
    e.arm_anchor(Some(start()), 30.0).unwrap();
    assert!(e.anchor_config().is_some());
}

#[test]
fn arm_rejects_bad_radius_after_boat_gps_and_fix_checks() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    assert!(matches!(
        e.arm_anchor(None, f64::NAN),
        Err(EngineError::NotBoatGps)
    ));
    e.set_boat_gps(true).unwrap();
    assert!(matches!(e.arm_anchor(None, -1.0), Err(EngineError::NoFix)));
    e.push_fix(fix_at(start(), &clock));
    assert!(matches!(
        e.arm_anchor(None, 0.0),
        Err(EngineError::InvalidInput(_))
    ));
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);
}

#[test]
fn armed_state_survives_restart() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let cfg = {
        let e = open(config(dir.path(), &clock));
        e.set_boat_gps(true).unwrap();
        e.push_fix(fix_at(start(), &clock));
        e.arm_anchor(None, 40.0).unwrap();
        e.anchor_config().unwrap()
    };
    clock.advance(600);
    let e = open(config(dir.path(), &clock));
    assert!(
        matches!(
            e.anchor_state(),
            AnchorState::Watching { .. } | AnchorState::GpsLost { .. }
        ),
        "{:?}",
        e.anchor_state()
    );
    assert_eq!(e.anchor_config(), Some(cfg));
    assert_eq!(e.boat_gps(), Some(true));

    // No fix after the restart: GPS lost after 30 s, never silence.
    for _ in 0..30 {
        clock.advance(1);
        e.tick();
    }
    assert!(matches!(e.anchor_state(), AnchorState::GpsLost { .. }));

    // Disarm also survives a restart.
    e.disarm_anchor().unwrap();
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);
    assert_eq!(e.anchor_config(), None);
}

#[test]
fn unreadable_stored_anchor_opens_disarmed_and_keeps_setting() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    {
        let e = open(config(dir.path(), &clock));
        e.set_boat_gps(true).unwrap();
        e.arm_anchor(Some(start()), 40.0).unwrap();
    }
    set_safety_state(&dir.path().join("data"), "anchor", "{not json");
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);
    drop(e);
    assert_eq!(
        safety_state(&dir.path().join("data"), "anchor").as_deref(),
        Some("{not json")
    );
}

#[test]
fn simulator_emits_fixes_and_drags_anchor() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    e.set_boat_gps(true).unwrap();
    e.set_simulator(Some(SimConfig {
        start: start(),
        sog_kn: 3.0,
        cog_deg: 90.0,
    }));
    e.arm_anchor(Some(start()), 30.0).unwrap();

    let mut fixes = 0;
    let mut dragged_at = None;
    for s in 1..=40 {
        clock.advance(1);
        e.tick();
        for ev in drain(&rx) {
            match ev {
                EngineEvent::Fix { fix: f, .. } => {
                    assert_eq!(f.source, FixSource::Simulator);
                    fixes += 1;
                }
                EngineEvent::Anchor(AnchorState::Dragging { .. }) if dragged_at.is_none() => {
                    dragged_at = Some(s);
                }
                _ => {}
            }
        }
    }
    assert!(fixes >= 40, "fixes={fixes}");
    assert!(dragged_at.is_some(), "no Dragging event within 40 s");
    assert!(e.last_fix().is_some());
}

#[test]
fn fixes_do_not_feed_anchor_unless_boat_gps() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_boat_gps(true).unwrap();
    e.arm_anchor(Some(start()), 30.0).unwrap();
    e.set_boat_gps(false).unwrap();
    // Fixes from a device not marked Boat GPS are ignored by the watch, so
    // it goes GpsLost (loud) instead of watching them.
    for _ in 0..30 {
        clock.advance(1);
        e.push_fix(fix_at(start(), &clock));
        e.tick();
    }
    assert!(matches!(e.anchor_state(), AnchorState::GpsLost { .. }));
    assert!(e.last_fix().is_some());
}

#[test]
fn track_records_while_moving() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let id = e.start_track("Evening sail").unwrap();
    assert_eq!(e.recording_track(), Some(id));
    e.set_simulator(Some(SimConfig {
        start: start(),
        sog_kn: 5.0,
        cog_deg: 0.0,
    }));
    for _ in 0..60 {
        clock.advance(1);
        e.tick();
    }
    let t = e.get_track(id).unwrap();
    assert!(t.points.len() >= 5, "points={}", t.points.len());
    // 5 kn is about 2.6 m/s: a point every 4 s (10 m), not every tick.
    assert!(t.points.len() <= 20, "points={}", t.points.len());
}

#[test]
fn a_recorded_track_summary_says_when_it_ended() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let empty = e.start_track("Empty").unwrap();
    e.stop_track().unwrap();
    let id = e.start_track("Evening sail").unwrap();
    e.set_simulator(Some(SimConfig {
        start: start(),
        sog_kn: 5.0,
        cog_deg: 0.0,
    }));
    for _ in 0..60 {
        clock.advance(1);
        e.tick();
    }
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    let last = e.get_track(id).unwrap().points.last().unwrap().time;
    assert!(last.is_some());
    let list = e.list_tracks().unwrap();
    let got = list.iter().find(|t| t.id == id).unwrap();
    assert_eq!(got.ended, last);
    // A track with no points has no end.
    assert_eq!(list.iter().find(|t| t.id == empty).unwrap().ended, None);
}

#[test]
fn stationary_track_records_every_10s_and_survives_restart() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let id = {
        let e = open(config(dir.path(), &clock));
        let id = e.start_track("At anchor").unwrap();
        for _ in 0..31 {
            e.push_fix(fix_at(start(), &clock));
            clock.advance(1);
        }
        id
    };
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.recording_track(), Some(id));
    // t = 0, 10, 20, 30.
    assert_eq!(e.get_track(id).unwrap().points.len(), 4);
    e.stop_track().unwrap();
    assert_eq!(e.recording_track(), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.recording_track(), None);
}

#[test]
fn wild_fixes_skip_track_and_follower() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let id = e.start_track("t").unwrap();
    let mut f = fix_at(start(), &clock);
    f.accuracy_m = Some(150.0);
    e.push_fix(f.clone());
    f.accuracy_m = Some(f64::NAN);
    e.push_fix(f.clone());
    f.accuracy_m = Some(5.0);
    f.pos.lat = f64::NAN;
    e.push_fix(f);
    assert_eq!(e.get_track(id).unwrap().points.len(), 0);
    // The wild fix is still the latest fix.
    assert!(e.last_fix().is_some());
}

#[test]
fn route_follow_status_and_events() {
    use dhruva_engine::{Route, Waypoint};
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    let wp = |name: &str, lat: f64| Waypoint {
        id: uuid::Uuid::new_v4(),
        name: name.into(),
        pos: LatLon { lat, lon: 73.8 },
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    let r = Route {
        id: uuid::Uuid::new_v4(),
        name: "North".into(),
        points: vec![wp("A", 15.5), wp("B", 15.6)],
    };
    e.save_route(&r).unwrap();
    assert_eq!(e.list_routes().unwrap().len(), 1);
    e.activate_route(r.id).unwrap();
    assert_eq!(e.follow_status(), None);
    e.push_fix(fix_at(start(), &clock));
    let st = e.follow_status().unwrap();
    assert_eq!(st.next_name, "A");
    assert!(
        drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Follow(Some(_))))
    );
    e.deactivate_route();
    assert_eq!(e.follow_status(), None);
    assert!(
        drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Follow(None)))
    );
    assert!(matches!(
        e.activate_route(uuid::Uuid::new_v4()),
        Err(EngineError::NotFound)
    ));
}

#[test]
fn active_route_id_follows_activate_and_deactivate() {
    use dhruva_engine::{Route, Waypoint};
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let r = Route {
        id: uuid::Uuid::new_v4(),
        name: "North".into(),
        points: vec![Waypoint {
            id: uuid::Uuid::new_v4(),
            name: "A".into(),
            pos: LatLon {
                lat: 15.5,
                lon: 73.8,
            },
            sym: None,
            note: None,
            created: None,
            eta: None,
        }],
    };
    e.save_route(&r).unwrap();
    assert_eq!(e.active_route_id(), None);
    e.activate_route(r.id).unwrap();
    assert_eq!(e.active_route_id(), Some(r.id));
    e.deactivate_route();
    assert_eq!(e.active_route_id(), None);
}

#[test]
fn deleting_the_followed_route_stops_following_it() {
    use dhruva_engine::{Route, Waypoint};
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let route = |name: &str| Route {
        id: uuid::Uuid::new_v4(),
        name: name.into(),
        points: vec![Waypoint {
            id: uuid::Uuid::new_v4(),
            name: "A".into(),
            pos: LatLon {
                lat: 15.5,
                lon: 73.8,
            },
            sym: None,
            note: None,
            created: None,
            eta: None,
        }],
    };
    let (followed, other) = (route("North"), route("South"));
    e.save_route(&followed).unwrap();
    e.save_route(&other).unwrap();
    e.activate_route(followed.id).unwrap();
    e.push_fix(fix_at(start(), &clock));
    assert!(e.follow_status().is_some());

    // Deleting another route leaves the follower alone.
    e.delete_route(other.id).unwrap();
    assert_eq!(e.active_route_id(), Some(followed.id));

    let rx = e.subscribe();
    e.delete_route(followed.id).unwrap();
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.follow_status(), None);
    assert!(drain(&rx).contains(&EngineEvent::Follow(None)));
    // Later fixes produce no status for the deleted route.
    e.push_fix(fix_at(start(), &clock));
    assert_eq!(e.follow_status(), None);
}

#[test]
fn render_tile_returns_png() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let png = e.render_tile(3, 5, 3, ColourMode::Day).unwrap();
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    assert!(matches!(
        e.render_tile(1, 5, 0, ColourMode::Night),
        Err(EngineError::Chart(_))
    ));
}

/// Pixels of `tile` painted the day land colour.
fn land_pixels(e: &Engine, z: u8, x: u32, y: u32) -> usize {
    let png = e.render_tile(z, x, y, ColourMode::Day).unwrap();
    let want = dhruva_charts::palette::land(ColourMode::Day);
    image::load_from_memory(&png)
        .unwrap()
        .to_rgba8()
        .pixels()
        .filter(|p| p.0 == want)
        .count()
}

#[test]
fn a_new_install_with_no_charts_shows_the_built_in_base_map() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let charts = e.charts();
    assert_eq!(charts.len(), 1, "{charts:?}");
    assert_eq!(charts[0].kind, ChartKind::Basemap);
    assert!(e.chart_errors().is_empty(), "{:?}", e.chart_errors());
    // Land over Eurasia and Africa; open sea in the South Pacific.
    assert!(land_pixels(&e, 2, 2, 1) > 10_000);
    assert_eq!(land_pixels(&e, 3, 0, 5), 0);
}

#[test]
fn built_in_base_map_survives_a_rescan_and_a_restart() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    {
        let e = open(config(dir.path(), &clock));
        e.set_chart_dirs(vec![dir.path().join("none")]);
        assert!(land_pixels(&e, 2, 2, 1) > 10_000);
    }
    let e = open(config(dir.path(), &clock));
    assert!(land_pixels(&e, 2, 2, 1) > 10_000);
}

#[test]
fn built_in_base_map_that_cannot_be_written_is_reported_not_fatal() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let cfg = config(dir.path(), &clock);
    // A file where the base map folder should be.
    std::fs::create_dir_all(&cfg.data_dir).unwrap();
    let blocked = cfg.data_dir.join("builtin-basemap");
    std::fs::write(&blocked, b"x").unwrap();
    let e = open(cfg);
    assert!(e.charts().is_empty());
    let errors = e.chart_errors();
    assert!(errors.iter().any(|(p, _)| p == &blocked), "{errors:?}");
    // The engine still works: a tile is drawn, with sea only.
    assert_eq!(land_pixels(&e, 2, 2, 1), 0);
}

#[test]
fn set_chart_dirs_persists_reports_errors_and_notifies() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let charts = dir.path().join("charts");
    std::fs::create_dir_all(&charts).unwrap();
    std::fs::write(charts.join("broken.kap"), b"not a chart").unwrap();
    let missing = dir.path().join("missing");
    {
        let e = open(config(dir.path(), &clock));
        let rx = e.subscribe();
        let errs = e.set_chart_dirs(vec![charts.clone(), missing.clone()]);
        let paths: Vec<_> = errs.iter().map(|(p, _)| p.clone()).collect();
        assert!(paths.contains(&charts.join("broken.kap")), "{errs:?}");
        assert!(paths.contains(&missing), "{errs:?}");
        assert_eq!(e.chart_errors().len(), errs.len());
        assert!(
            drain(&rx)
                .iter()
                .any(|ev| matches!(ev, EngineEvent::ChartsChanged))
        );
        assert!(e.charts().iter().all(|c| c.kind == ChartKind::Basemap));
    }
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.chart_dirs(), vec![charts, missing]);
    assert_eq!(e.chart_errors().len(), 2);
}

#[test]
fn multiple_subscribers_and_dropped_ones() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let a = e.subscribe();
    let b = e.subscribe();
    drop(e.subscribe());
    e.push_fix(fix_at(start(), &clock));
    assert_eq!(drain(&a).len(), 1);
    assert_eq!(drain(&b).len(), 1);
}

#[test]
fn waypoint_passthroughs() {
    use dhruva_engine::Waypoint;
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let w = Waypoint {
        id: uuid::Uuid::new_v4(),
        name: "Buoy".into(),
        pos: start(),
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    e.save_waypoint(&w).unwrap();
    assert_eq!(e.list_waypoints().unwrap(), vec![w.clone()]);
    e.delete_waypoint(w.id).unwrap();
    assert!(e.list_waypoints().unwrap().is_empty());
}

#[test]
fn tick_thread_runs_and_drop_does_not_hang() {
    let dir = TempDir::new().unwrap();
    let mut cfg = config(dir.path(), &FakeClock::new());
    cfg.clock = None;
    cfg.no_tick_thread = false;
    let e = open(cfg);
    let rx = e.subscribe();
    e.set_simulator(Some(SimConfig {
        start: start(),
        sog_kn: 1.0,
        cog_deg: 0.0,
    }));
    // The tick thread produces a simulator fix about once a second.
    let ev = recv_event(&rx, std::time::Duration::from_secs(5)).unwrap();
    assert!(matches!(ev, EngineEvent::Fix { .. }));
    // A hang guard, not a speed check. Drop may legitimately wait for the
    // data-open thread (up to DATA_JOIN_WAIT, 500 ms) and the track writer
    // (up to a second): about 1.5 s at most. The guard is ten times that,
    // so only a drop that waits for a thread that never ends reaches it.
    let t = std::time::Instant::now();
    drop(e);
    assert!(
        t.elapsed() < std::time::Duration::from_secs(15),
        "drop hung: {:?}",
        t.elapsed()
    );
    // Senders went away with the engine.
    while rx.recv().is_ok() {}
}

#[test]
fn engine_is_send_and_sync() {
    fn check<T: Send + Sync>() {}
    check::<Engine>();
    let _ = AnchorConfig {
        anchor: start(),
        radius_m: 1.0,
    };
}

/// A device fix `dist_m` east of `start()`.
fn device_fix_east(dist_m: f64, clock: &FakeClock) -> PositionFix {
    fix_at(
        dhruva_core::destination(start(), 90.0, dist_m / dhruva_core::M_PER_NM),
        clock,
    )
}

fn parked_sim(at: LatLon) -> Option<SimConfig> {
    Some(SimConfig {
        start: at,
        sog_kn: 0.0,
        cog_deg: 0.0,
    })
}

#[test]
fn device_fix_reaches_anchor_while_simulator_on() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_boat_gps(true).unwrap();
    // A forgotten simulator parked on the anchor, inside the radius.
    e.set_simulator(parked_sim(start()));
    e.arm_anchor(Some(start()), 30.0).unwrap();
    // The real boat drags 200 m away.
    let mut dragged = false;
    for _ in 0..10 {
        clock.advance(1);
        e.push_fix(device_fix_east(200.0, &clock));
        e.tick();
        dragged |= matches!(e.anchor_state(), AnchorState::Dragging { .. });
    }
    assert!(dragged, "{:?}", e.anchor_state());
    // The display keeps showing the simulator.
    assert_eq!(e.last_fix().unwrap().source, FixSource::Simulator);
}

/// Once a device fix has reached the engine, simulator fixes never reach
/// the anchor watch again: with only simulator fixes after that the watch
/// goes GpsLost (30 s) and stays there.
#[test]
fn sim_fixes_latched_out_after_device_fix() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_boat_gps(true).unwrap();
    // Simulator parked on the anchor: if it counted, the watch would stay
    // Watching for ever.
    e.set_simulator(parked_sim(start()));
    e.arm_anchor(Some(start()), 30.0).unwrap();
    clock.advance(1);
    e.push_fix(device_fix_east(5.0, &clock));
    e.tick();
    let mut lost_at = None;
    for s in 2..=600 {
        clock.advance(1);
        e.tick();
        let st = e.anchor_state();
        if lost_at.is_none() {
            if matches!(st, AnchorState::GpsLost { .. }) {
                lost_at = Some(s);
            } else {
                assert!(s < 31, "t={s} {st:?}");
            }
        } else {
            assert!(matches!(st, AnchorState::GpsLost { .. }), "t={s} {st:?}");
        }
    }
    // Last device fix at t = 1.
    assert_eq!(lost_at, Some(31));
}

/// A forgotten simulator parked at the anchor, and a real boat 200 m away
/// whose fixes come only every 45 s (throttled background GPS): the watch
/// must alarm (Dragging or GpsLost), never stay silent.
#[test]
fn sparse_device_fixes_with_sim_still_alarm() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_boat_gps(true).unwrap();
    e.set_simulator(parked_sim(start()));
    e.arm_anchor(Some(start()), 30.0).unwrap();
    let (mut dragged, mut first_alarm) = (false, None);
    for s in 1..=600i64 {
        clock.advance(1);
        if s % 45 == 0 {
            e.push_fix(device_fix_east(200.0, &clock));
        }
        e.tick();
        let st = e.anchor_state();
        dragged |= matches!(st, AnchorState::Dragging { .. });
        if st.is_alarm() && first_alarm.is_none() {
            first_alarm = Some(s);
        }
        // Once alarmed, never back to silence (GpsLost/Dragging latch or recur).
        if s >= 120 {
            assert!(st.is_alarm(), "t={s} {st:?}");
        }
    }
    assert!(first_alarm.is_some_and(|s| s <= 90), "{first_alarm:?}");
    assert!(dragged);
}

/// Editing a running simulator (new speed or course) restarts its run but
/// is not a start: the device-fix latch, the anchor watch and the active
/// route follower all carry on.
#[test]
fn reconfiguring_running_simulator_keeps_latch_and_route() {
    use dhruva_engine::{Route, Waypoint};
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_boat_gps(true).unwrap();
    e.set_simulator(parked_sim(start()));
    e.arm_anchor(Some(start()), 30.0).unwrap();
    let r = Route {
        id: uuid::Uuid::new_v4(),
        name: "North".into(),
        points: ["A", "B"]
            .iter()
            .enumerate()
            .map(|(i, n)| Waypoint {
                id: uuid::Uuid::new_v4(),
                name: (*n).into(),
                pos: LatLon {
                    lat: 15.5 + 0.1 * i as f64,
                    lon: 73.8,
                },
                sym: None,
                note: None,
                created: None,
                eta: None,
            })
            .collect(),
    };
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    clock.advance(1);
    e.push_fix(device_fix_east(5.0, &clock));
    e.tick();
    assert!(e.follow_status().is_some());
    // Edit the running simulator: a new config, still parked on the anchor.
    clock.advance(1);
    e.set_simulator(Some(SimConfig {
        start: start(),
        sog_kn: 0.0,
        cog_deg: 90.0,
    }));
    assert!(e.follow_status().is_some());
    assert!(matches!(e.anchor_state(), AnchorState::Watching { .. }));
    // The latch stayed: simulator fixes still do not feed the watch, so it
    // goes GpsLost 30 s after the last device fix.
    let mut lost = false;
    for _ in 0..40 {
        clock.advance(1);
        e.tick();
        lost |= matches!(e.anchor_state(), AnchorState::GpsLost { .. });
    }
    assert!(lost, "{:?}", e.anchor_state());
    assert!(e.follow_status().is_some());
}

#[test]
fn restarting_simulator_or_rearming_resets_latch() {
    let away = || dhruva_core::destination(start(), 90.0, 200.0 / dhruva_core::M_PER_NM);
    let ticks_until_drag = |e: &Engine, clock: &FakeClock| {
        for s in 1..=10 {
            clock.advance(1);
            e.tick();
            if matches!(e.anchor_state(), AnchorState::Dragging { .. }) {
                return Some(s);
            }
        }
        None
    };
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_boat_gps(true).unwrap();
    // Simulator 200 m out: it drags within about 5 s when it counts.
    e.set_simulator(parked_sim(away()));
    e.arm_anchor(Some(start()), 30.0).unwrap();
    e.push_fix(device_fix_east(5.0, &clock));
    // Latched out: no drag from the simulator.
    assert_eq!(ticks_until_drag(&e, &clock), None);

    // Re-arming resets the latch.
    e.arm_anchor(Some(start()), 30.0).unwrap();
    assert!(ticks_until_drag(&e, &clock).is_some());

    // Latch again, then restart the simulator (off, then on): it counts again.
    e.arm_anchor(Some(start()), 30.0).unwrap();
    e.push_fix(device_fix_east(5.0, &clock));
    assert_eq!(ticks_until_drag(&e, &clock), None);
    e.set_simulator(None);
    e.set_simulator(parked_sim(away()));
    assert!(ticks_until_drag(&e, &clock).is_some());
}

/// The UI may send the same simulator config again while it runs (screen
/// rebuild, app resume). That is not a start and must not let simulator
/// fixes back into the watch.
#[test]
fn resending_simulator_config_does_not_reset_latch() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_boat_gps(true).unwrap();
    e.set_simulator(parked_sim(start()));
    e.arm_anchor(Some(start()), 30.0).unwrap();
    let mut alarmed = false;
    for s in 1..=600i64 {
        clock.advance(1);
        if s % 45 == 1 {
            e.push_fix(device_fix_east(200.0, &clock));
        }
        if s % 10 == 0 {
            e.set_simulator(parked_sim(start()));
        }
        e.tick();
        let st = e.anchor_state();
        alarmed |= st.is_alarm();
        if s >= 120 {
            assert!(st.is_alarm(), "t={s} {st:?}");
        }
    }
    assert!(alarmed);
}

#[test]
fn restore_error_set_when_stored_config_rejected() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    drop(open(config(dir.path(), &clock)));
    let bad = AnchorConfig {
        anchor: start(),
        radius_m: -5.0,
    };
    set_safety_state(
        &dir.path().join("data"),
        "anchor",
        &serde_json::to_string(&bad).unwrap(),
    );
    let e = open(config(dir.path(), &clock));
    assert!(e.anchor_restore_error().is_some());
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);
}

#[test]
fn arm_clears_restore_error() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    drop(open(config(dir.path(), &clock)));
    set_safety_state(&dir.path().join("data"), "anchor", "{not json");
    let e = open(config(dir.path(), &clock));
    assert!(e.anchor_restore_error().is_some());
    e.set_boat_gps(true).unwrap();
    e.arm_anchor(Some(start()), 30.0).unwrap();
    assert_eq!(e.anchor_restore_error(), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.anchor_restore_error(), None);
    assert!(e.anchor_config().is_some());
}

#[test]
fn simulator_off_clears_simulated_last_fix() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_boat_gps(true).unwrap();
    e.set_simulator(parked_sim(start()));
    clock.advance(1);
    e.tick();
    assert!(e.last_fix().is_some());
    e.set_simulator(None);
    assert_eq!(e.last_fix(), None);
    // So arming at "here" cannot use the fake spot.
    assert!(matches!(e.arm_anchor(None, 30.0), Err(EngineError::NoFix)));
    // A device fix after that is used again.
    e.push_fix(fix_at(start(), &clock));
    assert_eq!(e.last_fix().unwrap().source, FixSource::Device);
    // Stopping a simulator that is not running keeps a device fix.
    e.set_simulator(None);
    assert!(e.last_fix().is_some());
}

#[test]
fn simulator_not_persisted() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    {
        let e = open(config(dir.path(), &clock));
        e.set_simulator(parked_sim(start()));
        clock.advance(1);
        e.tick();
        assert!(e.last_fix().is_some());
    }
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    for _ in 0..3 {
        clock.advance(1);
        e.tick();
    }
    assert_eq!(e.last_fix(), None);
    assert!(
        !drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Fix { .. }))
    );
}

#[test]
fn anchor_restore_error_reported() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    {
        let e = open(config(dir.path(), &clock));
        assert_eq!(e.anchor_restore_error(), None);
        e.set_boat_gps(true).unwrap();
        e.arm_anchor(Some(start()), 40.0).unwrap();
    }
    set_safety_state(&dir.path().join("data"), "anchor", "{not json");
    let e = open(config(dir.path(), &clock));
    assert!(e.anchor_restore_error().is_some());
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);
    // Disarming removes the bad setting and clears the error.
    e.disarm_anchor().unwrap();
    assert_eq!(e.anchor_restore_error(), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.anchor_restore_error(), None);
}

/// Let a blocked `open` of the FIFO at `p` go on: open its other end, write
/// junk and close it (the chart reader then fails on it).
fn release_fifo(p: &Path) {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
    let _ = f.write_all(b"not a chart");
}

#[test]
fn open_does_not_wait_for_the_chart_scan() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    {
        let e = open(config(dir.path(), &clock));
        e.set_boat_gps(true).unwrap();
        e.push_fix(fix_at(start(), &clock));
        e.arm_anchor(None, 40.0).unwrap();
    }
    // A chart file whose open blocks until the test lets it go: stands in
    // for a scan of a slow card or a huge folder.
    let charts = dir.path().join("charts");
    std::fs::create_dir_all(&charts).unwrap();
    let fifo = charts.join("slow.kap");
    let ok = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(ok.success());

    let mut cfg = config(dir.path(), &clock);
    cfg.chart_dirs = vec![charts.clone()];
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(Engine::open(cfg));
    });
    let e = match rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(e) => e.unwrap(),
        Err(_) => {
            release_fifo(&fifo);
            panic!("Engine::open waited for the chart scan");
        }
    };
    // The anchor watch is back before any chart is read.
    assert!(e.anchor_config().is_some());
    assert_ne!(e.anchor_state(), AnchorState::Disarmed);
    // At most the built-in base map, shown before the scan.
    assert!(e.charts().iter().all(|c| c.kind == ChartKind::Basemap));
    assert!(!e.wait_for_first_chart_scan(std::time::Duration::from_millis(50)));
    assert_eq!(e.chart_dirs(), vec![charts.clone()]);

    let events = e.subscribe();
    release_fifo(&fifo);
    assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(5)));
    assert!(events.try_iter().any(|ev| ev == EngineEvent::ChartsChanged));
    let errors = e.chart_errors();
    assert!(errors.iter().any(|(p, _)| p == &fifo), "{errors:?}");
}

#[test]
fn set_chart_dirs_during_the_first_scan_wins() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let charts = dir.path().join("charts");
    std::fs::create_dir_all(&charts).unwrap();
    let fifo = charts.join("slow.kap");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let mut cfg = config(dir.path(), &clock);
    cfg.chart_dirs = vec![charts];
    let e = Engine::open(cfg).unwrap();
    let other = dir.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    let errs = e.set_chart_dirs(vec![other.clone()]);
    assert!(errs.is_empty(), "{errs:?}");
    release_fifo(&fifo);
    assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
    // The stale first scan (with its broken slow.kap) was dropped.
    assert_eq!(e.chart_dirs(), vec![other]);
    assert!(e.chart_errors().is_empty(), "{:?}", e.chart_errors());
}

// Chart groups, detail and hidden charts.

mod groups {
    use super::*;
    use dhruva_charts::{ChartGroup, GroupElement};
    use image::{ImageFormat, Rgba, RgbaImage};
    use rusqlite::{Connection, params};
    use std::io::Cursor;
    use std::path::PathBuf;

    const RED: [u8; 4] = [200, 20, 20, 255];
    const GREEN: [u8; 4] = [20, 200, 20, 255];
    const BLUE: [u8; 4] = [20, 20, 200, 255];

    /// A one-tile MBTiles pack (zoom 0, world) of a single colour.
    fn pack(dir: &Path, colour: [u8; 4]) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let p = dir.join("pack.mbtiles");
        let db = Connection::open(&p).unwrap();
        db.execute_batch(
            "CREATE TABLE metadata (name TEXT, value TEXT);
             CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);
             INSERT INTO metadata VALUES ('maxzoom', '0');",
        )
        .unwrap();
        let mut png = Cursor::new(Vec::new());
        RgbaImage::from_pixel(256, 256, Rgba(colour))
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        db.execute(
            "INSERT INTO tiles VALUES (0, 0, 0, ?1)",
            params![png.into_inner()],
        )
        .unwrap();
        p
    }

    fn group(id: &str, name: &str, path: &Path) -> ChartGroup {
        ChartGroup {
            id: id.into(),
            name: name.into(),
            elements: vec![GroupElement {
                path: path.to_path_buf(),
                excluded: vec![],
            }],
        }
    }

    fn centre_pixel(e: &Engine) -> [u8; 4] {
        let png = e.render_tile(0, 0, 0, ColourMode::Day).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        img.get_pixel(128, 128).0
    }

    /// Two equal-scale packs over the same area: A is red, B is green.
    struct Fixture {
        dir: TempDir,
        clock: FakeClock,
        a: PathBuf,
        b: PathBuf,
        charts: PathBuf,
    }

    fn fixture() -> Fixture {
        let dir = TempDir::new().unwrap();
        let charts = dir.path().join("charts");
        let a = charts.join("a");
        let b = charts.join("b");
        pack(&a, RED);
        pack(&b, GREEN);
        Fixture {
            dir,
            clock: FakeClock::new(),
            a,
            b,
            charts,
        }
    }

    fn open_fx(f: &Fixture) -> Engine {
        let e = open(config(f.dir.path(), &f.clock));
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.is_empty(), "{errs:?}");
        e
    }

    #[test]
    fn groups_round_trip_across_reopen() {
        let f = fixture();
        {
            let e = open_fx(&f);
            let mut g = group("ga", "Alpha", &f.a);
            g.elements[0].excluded = vec![f.a.join("old")];
            e.save_chart_group(&g).unwrap();
            e.save_chart_group(&group("gb", "Beta", &f.b)).unwrap();
            // Updating keeps the place in the list.
            let mut g2 = group("ga", "Alpha 2", &f.a);
            g2.elements[0].excluded = vec![f.a.join("old")];
            e.save_chart_group(&g2).unwrap();
            let ids: Vec<_> = e
                .list_chart_groups()
                .unwrap()
                .into_iter()
                .map(|g| g.id)
                .collect();
            assert_eq!(ids, ["ga", "gb"]);
        }
        let e = open_fx(&f);
        let gs = e.list_chart_groups().unwrap();
        assert_eq!(gs.len(), 2);
        assert_eq!(gs[0].name, "Alpha 2");
        assert_eq!(gs[0].elements[0].path, f.a);
        assert_eq!(gs[0].elements[0].excluded, vec![f.a.join("old")]);
        assert_eq!(gs[1].id, "gb");
    }

    #[test]
    fn active_group_and_detail_persist_across_reopen() {
        let f = fixture();
        {
            let e = open_fx(&f);
            e.save_chart_group(&group("ga", "Alpha", &f.a)).unwrap();
            e.set_active_chart_group(Some("ga")).unwrap();
            e.set_chart_detail(-3).unwrap();
            assert_eq!(e.active_chart_group().as_deref(), Some("ga"));
            assert_eq!(e.chart_detail(), -3);
        }
        let e = open_fx(&f);
        assert_eq!(e.active_chart_group().as_deref(), Some("ga"));
        assert_eq!(e.chart_detail(), -3);
    }

    #[test]
    fn stale_active_group_and_bad_settings_use_defaults() {
        let f = fixture();
        {
            let e = open_fx(&f);
            e.save_chart_group(&group("ga", "Alpha", &f.a)).unwrap();
            e.set_active_chart_group(Some("ga")).unwrap();
        }
        let db = Connection::open(f.dir.path().join("data").join("dhruva.sqlite")).unwrap();
        db.execute("DELETE FROM chart_groups", []).unwrap();
        for (k, v) in [("chart_detail", "lots"), ("hidden_charts", "{oops")] {
            db.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = ?2",
                params![k, v],
            )
            .unwrap();
        }
        drop(db);
        let e = open_fx(&f);
        assert_eq!(e.active_chart_group(), None);
        assert_eq!(e.chart_detail(), 0);
        assert!(e.hidden_charts().is_empty());
    }

    #[test]
    fn deleting_active_group_falls_back_to_all() {
        let f = fixture();
        let e = open_fx(&f);
        e.save_chart_group(&group("ga", "Alpha", &f.a)).unwrap();
        e.set_active_chart_group(Some("ga")).unwrap();
        assert_eq!(centre_pixel(&e), RED);
        let rx = e.subscribe();
        e.delete_chart_group("ga").unwrap();
        assert_eq!(e.active_chart_group(), None);
        assert!(e.list_chart_groups().unwrap().is_empty());
        assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
        // Not in group A any more: either pack may draw.
        assert!([RED, GREEN].contains(&centre_pixel(&e)));
        drop(e);
        let e = open_fx(&f);
        assert_eq!(e.active_chart_group(), None);
    }

    #[test]
    fn duplicate_or_blank_group_name_rejected() {
        let f = fixture();
        let e = open_fx(&f);
        e.save_chart_group(&group("ga", "Alpha", &f.a)).unwrap();
        for name in ["", "   ", "alpha", " ALPHA "] {
            assert!(
                matches!(
                    e.save_chart_group(&group("gb", name, &f.b)),
                    Err(EngineError::InvalidInput(_))
                ),
                "{name:?}"
            );
        }
        // Saving a group under its own name is fine.
        e.save_chart_group(&group("ga", "ALPHA", &f.a)).unwrap();
        assert_eq!(e.list_chart_groups().unwrap().len(), 1);
    }

    #[test]
    fn detail_out_of_range_rejected() {
        let f = fixture();
        let e = open_fx(&f);
        for d in [-6, 6, i8::MIN, i8::MAX] {
            assert!(matches!(
                e.set_chart_detail(d),
                Err(EngineError::InvalidInput(_))
            ));
        }
        e.set_chart_detail(5).unwrap();
        e.set_chart_detail(-5).unwrap();
        assert_eq!(e.chart_detail(), -5);
        assert!(matches!(
            e.set_active_chart_group(Some("nope")),
            Err(EngineError::InvalidInput(_))
        ));
    }

    #[test]
    fn group_with_missing_folder_is_kept_and_empty() {
        let f = fixture();
        let missing = f.dir.path().join("gone");
        {
            let e = open_fx(&f);
            e.save_chart_group(&group("gm", "Gone", &missing)).unwrap();
            e.set_active_chart_group(Some("gm")).unwrap();
            let at = LatLon { lat: 0.0, lon: 0.0 };
            assert!(!e.group_covers(Some("gm"), at));
            assert!(e.group_covers(None, at));
            assert!(!e.group_covers(Some("unknown"), at));
            // Only the base map (none here) draws: neither pack.
            assert!(![RED, GREEN].contains(&centre_pixel(&e)));
        }
        let e = open_fx(&f);
        assert_eq!(e.list_chart_groups().unwrap().len(), 1);
        assert_eq!(e.active_chart_group().as_deref(), Some("gm"));
    }

    #[test]
    fn setting_group_sends_charts_changed() {
        let f = fixture();
        let e = open_fx(&f);
        e.save_chart_group(&group("ga", "Alpha", &f.a)).unwrap();
        let rx = e.subscribe();
        e.set_active_chart_group(Some("ga")).unwrap();
        assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
        // Saving the active group changes drawing too.
        e.save_chart_group(&group("ga", "Alpha", &f.b)).unwrap();
        assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
        e.set_chart_detail(2).unwrap();
        assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
        let path = e.charts()[0].path.clone();
        e.set_chart_hidden(&path, true).unwrap();
        assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
        // Saving a group that is not active draws nothing new.
        e.set_active_chart_group(None).unwrap();
        drain(&rx);
        e.save_chart_group(&group("gb", "Beta", &f.b)).unwrap();
        assert!(!drain(&rx).contains(&EngineEvent::ChartsChanged));
    }

    #[test]
    fn render_tile_respects_active_group() {
        let f = fixture();
        let e = open_fx(&f);
        e.save_chart_group(&group("ga", "Alpha", &f.a)).unwrap();
        e.save_chart_group(&group("gb", "Beta", &f.b)).unwrap();
        e.set_active_chart_group(Some("ga")).unwrap();
        assert_eq!(centre_pixel(&e), RED);
        e.set_active_chart_group(Some("gb")).unwrap();
        assert_eq!(centre_pixel(&e), GREEN);
    }

    #[test]
    fn group_element_with_trailing_slash_still_selects_charts() {
        let f = fixture();
        let e = open_fx(&f);
        let slashed = PathBuf::from(format!("{}/", f.a.display()));
        let dotted = f.charts.join(".").join("a");
        for p in [slashed, dotted] {
            e.save_chart_group(&group("ga", "Alpha", &p)).unwrap();
            // Stored in the same form as chart paths.
            assert_eq!(e.list_chart_groups().unwrap()[0].elements[0].path, f.a);
            e.set_active_chart_group(Some("ga")).unwrap();
            assert!(e.group_covers(Some("ga"), LatLon { lat: 0.0, lon: 0.0 }));
            assert_eq!(centre_pixel(&e), RED);
        }
        // Hidden paths are normalised too.
        let chart = e.charts()[0].path.clone();
        let slashed = PathBuf::from(format!("{}/", chart.display()));
        e.set_chart_hidden(&slashed, true).unwrap();
        assert_eq!(e.hidden_charts(), vec![chart]);
    }

    // Automatic groups.

    fn auto_id(p: &Path) -> String {
        dhruva_charts::auto_groups::auto_group_id(p)
    }

    #[test]
    fn auto_groups_listed_after_scan() {
        let f = fixture();
        let e = open_fx(&f);
        let gs = e.list_auto_chart_groups();
        let ids: Vec<_> = gs.iter().map(|g| g.id.clone()).collect();
        assert_eq!(
            ids,
            [auto_id(&f.charts), auto_id(&f.a), auto_id(&f.b)],
            "{gs:?}"
        );
        assert_eq!(gs[1].name, "a");
        assert!(e.auto_chart_groups_on());
        // Hand-made groups stay hand-made only.
        assert!(e.list_chart_groups().unwrap().is_empty());
    }

    /// Saves auto group A as active, then reopens with the first scan held
    /// at the `before_chart_scan` hook (after the saved chart list, if
    /// any, is shown). Returns the engine, the sender that lets the scan
    /// go on, and A's id.
    fn reopen_held_with_auto_group(
        f: &Fixture,
        keep_list: bool,
    ) -> (Engine, std::sync::mpsc::Sender<()>, String) {
        let id = auto_id(&f.a);
        {
            let e = open_fx(f);
            e.set_active_chart_group(Some(&id)).unwrap();
            assert_eq!(centre_pixel(&e), RED);
            e.set_active_chart_group(Some(&auto_id(&f.b))).unwrap();
            assert_eq!(centre_pixel(&e), GREEN);
            e.set_active_chart_group(Some(&id)).unwrap();
        }
        let list = f.dir.path().join("data/charts.list");
        assert!(list.exists(), "the scans saved a chart list");
        if !keep_list {
            std::fs::remove_file(&list).unwrap();
        }
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let (shown_tx, shown) = std::sync::mpsc::channel::<()>();
        let shown_tx = Mutex::new(shown_tx);
        let hooks = OpenHooks {
            before_chart_scan: Some(Arc::new(move || {
                let _ = shown_tx.lock().unwrap().send(());
                let _ = wait.lock().unwrap().recv();
            })),
            ..OpenHooks::default()
        };
        let e = Engine::open_with_hooks(config(f.dir.path(), &f.clock), hooks).unwrap();
        shown
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the first scan reached its start");
        (e, go, id)
    }

    /// After the scan: A is still active, and draws.
    fn after_scan_a_is_active(e: &Engine, go: std::sync::mpsc::Sender<()>, id: &str) {
        drop(go);
        assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
        assert_eq!(e.active_chart_group().as_deref(), Some(id));
        assert_eq!(centre_pixel(e), RED);
    }

    fn user_charts(e: &Engine) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = e
            .charts()
            .into_iter()
            .filter(|c| c.kind != ChartKind::Basemap)
            .map(|c| c.path)
            .collect();
        v.sort();
        v
    }

    #[test]
    fn auto_group_active_survives_restart_and_is_named_before_scan() {
        let f = fixture();
        let (e, go, id) = reopen_held_with_auto_group(&f, true);
        // Before the scan: the charts come from the saved list, and the
        // group is active and listed under its folder's name.
        assert_eq!(user_charts(&e).len(), 2, "{:?}", user_charts(&e));
        assert_eq!(e.active_chart_group().as_deref(), Some(id.as_str()));
        let listed = e.list_auto_chart_groups();
        let a = listed.iter().find(|g| g.id == id).expect("A is listed");
        assert_eq!(a.name, "a");
        assert_eq!(centre_pixel(&e), RED, "A draws from the list");
        after_scan_a_is_active(&e, go, &id);
    }

    #[test]
    fn auto_group_active_survives_restart_without_a_chart_list() {
        let f = fixture();
        let (e, go, id) = reopen_held_with_auto_group(&f, false);
        // No list: only the base map before the scan, and the restored
        // group is still active and named.
        assert!(user_charts(&e).is_empty(), "{:?}", user_charts(&e));
        assert_eq!(e.active_chart_group().as_deref(), Some(id.as_str()));
        let listed = e.list_auto_chart_groups();
        assert_eq!(listed.len(), 1, "only the restored group");
        assert_eq!(listed[0].id, id);
        assert_eq!(listed[0].name, "a");
        after_scan_a_is_active(&e, go, &id);
    }

    /// Opens with the saved active auto group `id`, the first scan held up
    /// by a FIFO. Returns the engine and the FIFO to release.
    /// An engine whose first scan is stuck on a FIFO, with no saved chart
    /// list (as on the first start after an update), so nothing but the
    /// base map is shown before the scan.
    fn open_with_stalled_scan(f: &Fixture) -> (Engine, PathBuf) {
        let _ = std::fs::remove_file(f.dir.path().join("data/charts.list"));
        let fifo = f.charts.join("slow.kap");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let cfg = config(f.dir.path(), &f.clock);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(Engine::open(cfg));
        });
        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(e) => (e.unwrap(), fifo),
            Err(_) => {
                release_fifo(&fifo);
                panic!("Engine::open waited for the chart scan");
            }
        }
    }

    #[test]
    fn restored_auto_group_listed_before_first_scan() {
        let f = fixture();
        let id = auto_id(&f.a);
        {
            let e = open_fx(&f);
            e.set_active_chart_group(Some(&id)).unwrap();
        }
        let (e, fifo) = open_with_stalled_scan(&f);
        let listed = e.list_auto_chart_groups();
        release_fifo(&fifo);
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(listed[0].id, id);
        assert_eq!(listed[0].name, "a");
    }

    #[test]
    fn auto_groups_of_the_saved_list_are_listed_before_first_scan() {
        let f = fixture();
        drop(open_fx(&f));
        let fifo = f.charts.join("slow.kap");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let e = Engine::open(config(f.dir.path(), &f.clock)).unwrap();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut ids: Vec<String> = Vec::new();
        while std::time::Instant::now() < end {
            ids = e
                .list_auto_chart_groups()
                .into_iter()
                .map(|g| g.id)
                .collect();
            if ids.contains(&auto_id(&f.b)) {
                break;
            }
            std::thread::yield_now();
        }
        let scanned = e.wait_for_first_chart_scan(std::time::Duration::ZERO);
        release_fifo(&fifo);
        assert!(!scanned);
        assert!(ids.contains(&auto_id(&f.a)), "{ids:?}");
        assert!(ids.contains(&auto_id(&f.b)), "{ids:?}");
    }

    #[test]
    fn reselecting_restored_auto_group_before_scan_is_ok() {
        let f = fixture();
        let id = auto_id(&f.a);
        {
            let e = open_fx(&f);
            e.set_active_chart_group(Some(&id)).unwrap();
        }
        let (e, fifo) = open_with_stalled_scan(&f);
        let again = e.set_active_chart_group(Some(&id));
        // Another auto id is still refused before the first scan.
        let other = e.set_active_chart_group(Some(&auto_id(&f.b)));
        let active = e.active_chart_group();
        release_fifo(&fifo);
        again.unwrap();
        assert!(
            matches!(other, Err(dhruva_engine::EngineError::InvalidInput(_))),
            "{other:?}"
        );
        assert_eq!(active.as_deref(), Some(id.as_str()));
    }

    #[test]
    fn save_and_delete_refuse_auto_ids() {
        let f = fixture();
        let e = open_fx(&f);
        let id = auto_id(&f.a);
        assert!(matches!(
            e.save_chart_group(&group(&id, "Mine", &f.a)),
            Err(EngineError::InvalidInput(_))
        ));
        assert!(matches!(
            e.delete_chart_group(&id),
            Err(EngineError::InvalidInput(_))
        ));
        assert!(e.list_chart_groups().unwrap().is_empty());
        // An auto id that is not listed cannot be made active.
        assert!(matches!(
            e.set_active_chart_group(Some(&auto_id(&f.dir.path().join("nope")))),
            Err(EngineError::InvalidInput(_))
        ));
        assert_eq!(e.active_chart_group(), None);
    }

    #[test]
    fn switch_off_while_active_falls_back_to_all() {
        let f = fixture();
        let id = auto_id(&f.a);
        {
            let e = open_fx(&f);
            e.set_active_chart_group(Some(&id)).unwrap();
            let rx = e.subscribe();
            e.set_auto_chart_groups_on(false).unwrap();
            assert!(!e.auto_chart_groups_on());
            assert_eq!(e.active_chart_group(), None);
            assert!(e.list_auto_chart_groups().is_empty());
            assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
            assert!(matches!(
                e.set_active_chart_group(Some(&id)),
                Err(EngineError::InvalidInput(_))
            ));
        }
        // Off and All charts survive a restart.
        let e = open_fx(&f);
        assert!(!e.auto_chart_groups_on());
        assert_eq!(e.active_chart_group(), None);
        assert!(e.list_auto_chart_groups().is_empty());
        e.set_auto_chart_groups_on(true).unwrap();
        assert_eq!(e.list_auto_chart_groups().len(), 3);
        e.set_active_chart_group(Some(&id)).unwrap();
    }

    #[test]
    fn saved_auto_id_ignored_while_switch_off() {
        let f = fixture();
        {
            let e = open_fx(&f);
            e.set_active_chart_group(Some(&auto_id(&f.a))).unwrap();
        }
        let db = Connection::open(f.dir.path().join("data").join("dhruva.sqlite")).unwrap();
        db.execute(
            "INSERT INTO settings (key, value) VALUES ('chart_groups_auto', 'false')
             ON CONFLICT(key) DO UPDATE SET value = 'false'",
            [],
        )
        .unwrap();
        drop(db);
        let e = open_fx(&f);
        assert!(!e.auto_chart_groups_on());
        assert_eq!(e.active_chart_group(), None);
    }

    #[test]
    fn copy_with_taken_name_gets_2() {
        let f = fixture();
        let e = open_fx(&f);
        let id = auto_id(&f.a);
        let c1 = e.copy_auto_chart_group(&id).unwrap();
        assert_eq!(c1.name, "a");
        assert!(!dhruva_charts::auto_groups::is_auto(&c1.id));
        assert_eq!(c1.elements.len(), 1);
        assert_eq!(c1.elements[0].path, f.a);
        // Case is ignored.
        let c2 = e.copy_auto_chart_group(&id).unwrap();
        assert_eq!(c2.name, "a 2");
        let c3 = e.copy_auto_chart_group(&id).unwrap();
        assert_eq!(c3.name, "a 3");
        assert_ne!(c1.id, c2.id);
        let names: Vec<_> = e
            .list_chart_groups()
            .unwrap()
            .into_iter()
            .map(|g| g.name)
            .collect();
        assert_eq!(names, ["a", "a 2", "a 3"]);
        e.save_chart_group(&group("gx", "B", &f.b)).unwrap();
        assert_eq!(e.copy_auto_chart_group(&auto_id(&f.b)).unwrap().name, "b 2");
        assert!(matches!(
            e.copy_auto_chart_group("ga"),
            Err(EngineError::InvalidInput(_))
        ));
        assert!(matches!(
            e.copy_auto_chart_group(&auto_id(&f.dir.path().join("nope"))),
            Err(EngineError::InvalidInput(_))
        ));
    }

    #[test]
    fn group_covers_works_with_auto_ids() {
        let f = fixture();
        let e = open_fx(&f);
        let at = LatLon { lat: 0.0, lon: 0.0 };
        assert!(e.group_covers(Some(&auto_id(&f.a)), at));
        assert!(e.group_covers(Some(&auto_id(&f.charts)), at));
        assert!(!e.group_covers(Some(&auto_id(&f.dir.path().join("nope"))), at));
        e.set_chart_hidden(&f.a.join("pack.mbtiles"), true).unwrap();
        assert!(!e.group_covers(Some(&auto_id(&f.a)), at));
        assert!(e.group_covers(Some(&auto_id(&f.b)), at));
    }

    // When the active automatic group goes away.

    use dhruva_engine::GroupNotice;

    fn stored_active(f: &Fixture) -> Option<String> {
        let db = Connection::open(f.dir.path().join("data").join("dhruva.sqlite")).unwrap();
        db.query_row(
            "SELECT value FROM settings WHERE key = 'chart_group_active'",
            [],
            |r| r.get(0),
        )
        .ok()
    }

    #[test]
    fn removed_folder_falls_back_to_all_and_saves() {
        let f = fixture();
        let id = auto_id(&f.a);
        {
            let e = open_fx(&f);
            e.set_active_chart_group(Some(&id)).unwrap();
            assert_eq!(e.take_group_notice(), None);
            assert!(e.set_chart_dirs(vec![f.b.clone()]).is_empty());
            assert_eq!(e.active_chart_group(), None);
            assert_eq!(
                e.take_group_notice(),
                Some(GroupNotice::Gone { name: "a".into() })
            );
            // Read once: cleared.
            assert_eq!(e.take_group_notice(), None);
            assert_eq!(centre_pixel(&e), GREEN);
        }
        assert_eq!(stored_active(&f), None);
        let e = open(config(f.dir.path(), &f.clock));
        assert_eq!(e.active_chart_group(), None);
    }

    /// Mode 0o000 on a folder, put back on drop so the temp dir can go.
    #[cfg(unix)]
    struct Locked(PathBuf);

    #[cfg(unix)]
    impl Locked {
        fn new(p: &Path) -> Locked {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o000)).unwrap();
            Locked(p.to_path_buf())
        }
        fn unlock(&self) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[cfg(unix)]
    impl Drop for Locked {
        fn drop(&mut self) {
            self.unlock();
        }
    }

    /// Root reads folders of mode 0o000, so the tests below cannot run.
    #[cfg(unix)]
    fn running_as_root() -> bool {
        let out = std::process::Command::new("id").arg("-u").output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim() == "0"
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_folder_keeps_saved_group_and_returns() {
        if running_as_root() {
            eprintln!("skipped: root can read a folder of mode 0o000");
            return;
        }
        let f = fixture();
        let id = auto_id(&f.a);
        let e = open_fx(&f);
        e.set_active_chart_group(Some(&id)).unwrap();
        let lock = Locked::new(&f.a);
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(!errs.is_empty());
        assert_eq!(
            e.take_group_notice(),
            Some(GroupNotice::Unreadable { name: "a".into() })
        );
        assert_eq!(e.active_chart_group(), None);
        assert_eq!(stored_active(&f).as_deref(), Some(id.as_str()));
        // Back: the next good scan makes it active again.
        lock.unlock();
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        assert_eq!(e.active_chart_group().as_deref(), Some(id.as_str()));
        assert_eq!(centre_pixel(&e), RED);
        assert_eq!(e.take_group_notice(), None);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_subfolder_counts_as_unreadable() {
        if running_as_root() {
            eprintln!("skipped: root can read a folder of mode 0o000");
            return;
        }
        let f = fixture();
        // The group of the parent folder; every chart under it sits in a
        // subfolder that cannot be read, so the group has nothing left.
        let id = auto_id(&f.charts);
        let e = open_fx(&f);
        e.set_active_chart_group(Some(&id)).unwrap();
        let _lock_a = Locked::new(&f.a);
        let _lock_b = Locked::new(&f.b);
        e.set_chart_dirs(vec![f.charts.clone()]);
        assert_eq!(
            e.take_group_notice(),
            Some(GroupNotice::Unreadable {
                name: "charts".into()
            })
        );
        assert_eq!(e.active_chart_group(), None);
        assert_eq!(stored_active(&f).as_deref(), Some(id.as_str()));
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_subfolder_does_not_drop_group_with_charts() {
        if running_as_root() {
            eprintln!("skipped: root can read a folder of mode 0o000");
            return;
        }
        let f = fixture();
        let id = auto_id(&f.charts);
        let e = open_fx(&f);
        e.set_active_chart_group(Some(&id)).unwrap();
        // A folder that can never be read (lost+found on a card) below a
        // folder that still has charts.
        let _lock = Locked::new(&f.b);
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(!errs.is_empty());
        assert_eq!(e.active_chart_group().as_deref(), Some(id.as_str()));
        assert_eq!(e.take_group_notice(), None);
        assert_eq!(centre_pixel(&e), RED);
    }

    #[test]
    fn pick_clears_pending_auto() {
        let f = fixture();
        let id = auto_id(&f.a);
        {
            let e = open_fx(&f);
            e.save_chart_group(&group("gh", "Hand", &f.b)).unwrap();
            e.set_active_chart_group(Some(&id)).unwrap();
        }
        // The folder shows no chart while storage is limited: Unreadable.
        let pack_a = f.a.join("pack.mbtiles");
        let kept = f.dir.path().join("kept.mbtiles");
        std::fs::rename(&pack_a, &kept).unwrap();
        let mut cfg = config(f.dir.path(), &f.clock);
        cfg.storage_limited = true;
        let e = open(cfg);
        assert_eq!(
            e.take_group_notice(),
            Some(GroupNotice::Unreadable { name: "a".into() })
        );
        assert_eq!(e.active_chart_group(), None);
        // The user picks a hand group; then the folder is readable again.
        e.set_active_chart_group(Some("gh")).unwrap();
        std::fs::rename(&kept, &pack_a).unwrap();
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        assert_eq!(e.active_chart_group().as_deref(), Some("gh"));
        assert_eq!(e.take_group_notice(), None);
        assert_eq!(stored_active(&f).as_deref(), Some("gh"));
        // And All charts is a pick too.
        e.set_active_chart_group(None).unwrap();
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        assert_eq!(e.active_chart_group(), None);
        assert_eq!(stored_active(&f), None);
    }

    #[test]
    fn missing_chart_folder_at_open_is_unreadable() {
        let f = fixture();
        let id = auto_id(&f.a);
        {
            let e = open(config(f.dir.path(), &f.clock));
            assert!(e.set_chart_dirs(vec![f.a.clone(), f.b.clone()]).is_empty());
            e.set_active_chart_group(Some(&id)).unwrap();
        }
        // The chart folder itself is not there (a card not mounted).
        let away = f.dir.path().join("away");
        std::fs::rename(&f.a, &away).unwrap();
        let e = open(config(f.dir.path(), &f.clock));
        assert_eq!(
            e.take_group_notice(),
            Some(GroupNotice::Unreadable { name: "a".into() })
        );
        assert_eq!(e.active_chart_group(), None);
        assert_eq!(stored_active(&f).as_deref(), Some(id.as_str()));
        // Mounted again, with charts: the group is back.
        std::fs::rename(&away, &f.a).unwrap();
        e.set_chart_dirs(vec![f.a.clone(), f.b.clone()]);
        assert_eq!(e.active_chart_group().as_deref(), Some(id.as_str()));
        assert_eq!(centre_pixel(&e), RED);
    }

    #[test]
    fn storage_limited_ignores_folders_outside_the_chart_dirs() {
        let f = fixture();
        let id = auto_id(&f.a);
        {
            let e = open_fx(&f);
            e.set_active_chart_group(Some(&id)).unwrap();
        }
        // Chart folders are now only `b`: `a` is not one, so it is gone,
        // not unreadable, whatever the platform limits.
        let mut cfg = config(f.dir.path(), &f.clock);
        cfg.storage_limited = true;
        cfg.chart_dirs = vec![f.b.clone()];
        let e = open(cfg);
        assert!(e.set_chart_dirs(vec![f.b.clone()]).is_empty());
        assert_eq!(
            e.take_group_notice(),
            Some(GroupNotice::Gone { name: "a".into() })
        );
        assert_eq!(stored_active(&f), None);
    }

    #[test]
    fn storage_limited_empty_folder_counts_as_unreadable() {
        let f = fixture();
        let id = auto_id(&f.a);
        {
            let e = open_fx(&f);
            e.set_active_chart_group(Some(&id)).unwrap();
        }
        // The folder is there but shows no chart (no all-files access).
        std::fs::remove_file(f.a.join("pack.mbtiles")).unwrap();
        let mut cfg = config(f.dir.path(), &f.clock);
        cfg.storage_limited = true;
        let e = open(cfg);
        assert_eq!(
            e.take_group_notice(),
            Some(GroupNotice::Unreadable { name: "a".into() })
        );
        assert_eq!(e.active_chart_group(), None);
        assert_eq!(stored_active(&f).as_deref(), Some(id.as_str()));
        // Without the limit the same folder is simply gone.
        drop(e);
        let e = open(config(f.dir.path(), &f.clock));
        assert_eq!(
            e.take_group_notice(),
            Some(GroupNotice::Gone { name: "a".into() })
        );
        assert_eq!(stored_active(&f), None);
    }

    #[test]
    fn bad_basemap_in_folder_is_not_unreadable() {
        let f = fixture();
        let id = auto_id(&f.a);
        let e = open_fx(&f);
        e.set_active_chart_group(Some(&id)).unwrap();
        // A base map that does not load is an error, not an unreadable folder.
        std::fs::write(f.a.join("basemap_low.shp"), b"not a shapefile").unwrap();
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(!errs.is_empty(), "the bad base map is reported");
        assert_eq!(e.active_chart_group().as_deref(), Some(id.as_str()));
        assert_eq!(e.take_group_notice(), None);
        assert_eq!(centre_pixel(&e), RED);
    }

    #[test]
    fn fallback_save_failure_still_shows_all_and_reports() {
        let f = fixture();
        let id = auto_id(&f.a);
        let e = open_fx(&f);
        e.set_active_chart_group(Some(&id)).unwrap();
        e.fail_store_writes(true);
        e.set_chart_dirs(vec![f.b.clone()]);
        assert_eq!(e.active_chart_group(), None);
        assert_eq!(centre_pixel(&e), GREEN);
        assert_eq!(
            e.take_group_notice(),
            Some(GroupNotice::Gone { name: "a".into() })
        );
        let errors = e.chart_errors();
        assert!(
            errors
                .iter()
                .any(|(_, why)| why.contains("could not save the chart group")),
            "{errors:?}"
        );
    }

    #[test]
    fn pick_during_install_is_not_wiped() {
        let f = fixture();
        let e = open_fx(&f);
        e.save_chart_group(&group("gh", "Hand", &f.b)).unwrap();
        e.set_active_chart_group(Some(&auto_id(&f.a))).unwrap();
        // A folder whose scan blocks until the test lets it go.
        let other = f.dir.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let fifo = other.join("slow.kap");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        std::thread::scope(|s| {
            let install = s.spawn(|| e.set_chart_dirs(vec![other.clone()]));
            // The pick lands while the scan is still reading; the install
            // then drops group `a` (its folder is gone) but must leave the
            // pick alone.
            let picker = s.spawn(|| e.set_active_chart_group(Some("gh")));
            picker.join().unwrap().unwrap();
            release_fifo(&fifo);
            install.join().unwrap();
        });
        assert_eq!(e.active_chart_group().as_deref(), Some("gh"));
        assert_eq!(e.take_group_notice(), None);
        drop(e);
        assert_eq!(stored_active(&f).as_deref(), Some("gh"));
        // The FIFO would block the scan of a reopen.
        std::fs::remove_file(&fifo).unwrap();
        let e = open(config(f.dir.path(), &f.clock));
        assert_eq!(e.active_chart_group().as_deref(), Some("gh"));
    }

    #[test]
    fn tick_and_push_fix_do_not_wait_for_a_slow_install() {
        use std::sync::mpsc;
        use std::time::Duration as Wait;
        let f = fixture();
        let e = open_fx(&f);
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        // The install stalls here, with the chart lock held.
        e.set_install_pause(Some(Arc::new(move || {
            let _ = entered_tx.send(());
            let _ = release_rx.lock().unwrap().recv();
        })));
        let (done_tx, done_rx) = mpsc::channel::<&'static str>();
        let (fix_ok, tick_ok) = std::thread::scope(|s| {
            let install = s.spawn(|| e.set_chart_dirs(vec![f.b.clone()]));
            entered_rx
                .recv_timeout(Wait::from_secs(10))
                .expect("the install started");
            let tx = done_tx.clone();
            s.spawn(|| {
                let tx = tx;
                e.push_fix(fix_at(start(), &f.clock));
                let _ = tx.send("push_fix");
                e.tick();
                let _ = tx.send("tick");
            });
            let fix_ok = done_rx.recv_timeout(Wait::from_secs(1)).is_ok();
            let tick_ok = done_rx.recv_timeout(Wait::from_secs(1)).is_ok();
            // Always let the install go, so a failure cannot hang the test.
            release_tx.send(()).unwrap();
            install.join().unwrap();
            (fix_ok, tick_ok)
        });
        assert!(fix_ok, "push_fix waited for the install");
        assert!(tick_ok, "the tick waited for the install");
        e.set_install_pause(None);
        assert_eq!(centre_pixel(&e), GREEN);
    }

    #[test]
    fn hidden_chart_persists_and_is_not_drawn() {
        let f = fixture();
        let a_pack = f.a.join("pack.mbtiles");
        {
            let e = open_fx(&f);
            e.set_chart_hidden(&a_pack, true).unwrap();
            assert_eq!(e.hidden_charts(), vec![a_pack.clone()]);
            assert_eq!(centre_pixel(&e), GREEN);
        }
        let e = open_fx(&f);
        assert_eq!(e.hidden_charts(), vec![a_pack.clone()]);
        assert_eq!(centre_pixel(&e), GREEN);
        e.set_chart_hidden(&a_pack, false).unwrap();
        assert!(e.hidden_charts().is_empty());
        // Hiding both leaves nothing to cover the point.
        e.set_chart_hidden(&a_pack, true).unwrap();
        e.set_chart_hidden(&f.b.join("pack.mbtiles"), true).unwrap();
        assert!(!e.group_covers(None, LatLon { lat: 0.0, lon: 0.0 }));
    }

    // Session switches ("Charts here").

    /// The point the group fixture's world packs cover.
    fn here() -> LatLon {
        LatLon { lat: 0.0, lon: 0.0 }
    }

    /// A point no world pack covers (above their latitude limit).
    fn nowhere() -> LatLon {
        LatLon {
            lat: 89.0,
            lon: 0.0,
        }
    }

    fn view_at(centre: LatLon, z: u8) -> ViewArea {
        ViewArea {
            centre,
            bounds: Bounds {
                south: centre.lat - 0.5,
                west: centre.lon - 0.5,
                north: centre.lat + 0.5,
                east: centre.lon + 0.5,
            },
            z,
        }
    }

    /// Make the pack in `dir` an overlay pack.
    fn make_overlay(dir: &Path) {
        Connection::open(dir.join("pack.mbtiles"))
            .unwrap()
            .execute("INSERT INTO metadata VALUES ('type', 'overlay')", [])
            .unwrap();
    }

    /// The state of the chart at `path` in "Charts here" at the world view.
    fn state_of(e: &Engine, path: &Path) -> ChartHereState {
        e.charts_here(view_at(here(), 0))
            .into_iter()
            .find(|c| c.info.path == path)
            .unwrap()
            .state
    }

    #[test]
    fn everything_starts_on_and_a_switch_is_saved() {
        let f = fixture();
        let (pa, pb) = (f.a.join("pack.mbtiles"), f.b.join("pack.mbtiles"));
        let top;
        let other;
        {
            let e = open_fx(&f);
            assert!(!e.any_chart_switched());
            assert_eq!(state_of(&e, &pa), ChartHereState::On);
            assert_eq!(state_of(&e, &pb), ChartHereState::On);
            top = centre_pixel(&e);
            // Switch off the pack drawn on top: the other shows.
            let off;
            (off, other) = if top == RED { (&pa, GREEN) } else { (&pb, RED) };
            let rx = e.subscribe();
            e.set_chart_on(off, false, here()).unwrap();
            assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
            assert_eq!(centre_pixel(&e), other);
            assert_eq!(state_of(&e, off), ChartHereState::Off);
            assert!(e.any_chart_switched());
            // Not a Settings hide.
            assert!(e.hidden_charts().is_empty());
        }
        // After a restart it is still off.
        let e = open_fx(&f);
        assert_eq!(centre_pixel(&e), other);
        assert!(e.any_chart_switched());
        let off = if top == RED { &pa } else { &pb };
        e.set_chart_on(off, true, here()).unwrap();
        drop(e);
        let e = open_fx(&f);
        assert_eq!(centre_pixel(&e), top);
        assert!(!e.any_chart_switched());
    }

    #[test]
    fn folder_switch_turns_its_charts_off_and_on_saved() {
        let f = fixture();
        let (pa, pb) = (f.a.join("pack.mbtiles"), f.b.join("pack.mbtiles"));
        {
            let e = open_fx(&f);
            e.set_folder_on(&f.a, false, here()).unwrap();
            assert_eq!(state_of(&e, &pa), ChartHereState::Off);
            assert_eq!(state_of(&e, &pb), ChartHereState::OnlyChartHere);
            assert_eq!(centre_pixel(&e), GREEN);
        }
        let e = open_fx(&f);
        assert_eq!(state_of(&e, &pa), ChartHereState::Off);
        assert_eq!(centre_pixel(&e), GREEN);
        // The only charts on here are B's: its folder cannot go off.
        let err = e.set_folder_on(&f.b, false, here()).unwrap_err();
        assert!(
            matches!(&err, EngineError::InvalidInput(m) if m == "only chart here"),
            "{err:?}"
        );
        // Away from every chart the rule does not apply.
        e.set_folder_on(&f.b, false, nowhere()).unwrap();
        e.set_folder_on(&f.b, true, nowhere()).unwrap();
        // On again: every chart in it.
        e.set_folder_on(&f.a, true, here()).unwrap();
        assert_eq!(state_of(&e, &pa), ChartHereState::On);
        // A folder with no chart is refused.
        assert!(matches!(
            e.set_folder_on(&f.dir.path().join("nope"), false, here()),
            Err(EngineError::InvalidInput(_))
        ));
    }

    #[test]
    fn charts_here_gives_folder_and_on_top() {
        let f = fixture();
        make_overlay(&f.b);
        let e = open_fx(&f);
        let list = e.charts_here(view_at(here(), 0));
        let a = list
            .iter()
            .find(|c| c.info.path == f.a.join("pack.mbtiles"))
            .unwrap();
        let b = list
            .iter()
            .find(|c| c.info.path == f.b.join("pack.mbtiles"))
            .unwrap();
        assert_eq!(a.folder, f.a);
        assert_eq!(a.folder_name, "a");
        assert!(!a.on_top);
        assert_eq!(b.folder, f.b);
        assert!(b.on_top);
    }

    /// The folders on the Charts sheet keep their order when a folder (or
    /// one chart in it) is switched off: the sheet follows the person's
    /// folder order, not the draw rank (#181).
    #[test]
    fn charts_here_folder_order_survives_a_switch_off() {
        let f = fixture();
        let c = f.charts.join("c");
        pack(&c, BLUE);
        let e = open_fx(&f);
        let order = || -> Vec<PathBuf> {
            let mut seen: Vec<PathBuf> = Vec::new();
            for r in e.charts_here(view_at(here(), 0)) {
                if !seen.contains(&r.folder) {
                    seen.push(r.folder);
                }
            }
            seen
        };
        e.set_chart_folder_order(&[f.a.clone(), f.b.clone(), c.clone()])
            .unwrap();
        let before = order();
        assert_eq!(before, vec![f.a.clone(), f.b.clone(), c.clone()]);
        // Hide the middle folder: it stays in the middle.
        e.set_folder_on(&f.b, false, here()).unwrap();
        assert_eq!(order(), before);
        // Hide the top one as well, then switch one chart off in the last.
        e.set_folder_on(&f.a, false, here()).unwrap();
        assert_eq!(order(), before);
        e.set_folder_on(&f.a, true, here()).unwrap();
        e.set_chart_on(&c.join("pack.mbtiles"), false, here())
            .unwrap();
        assert_eq!(order(), before);
        // And a single chart off in the middle folder.
        e.set_folder_on(&f.b, true, here()).unwrap();
        e.set_chart_on(&f.b.join("pack.mbtiles"), false, here())
            .unwrap();
        assert_eq!(order(), before);
    }

    /// Charts a level or more below a folder of the chart folder (a NOAA
    /// download has a folder per cell) are that folder's, as in the
    /// automatic groups: one row, one switch, one name.
    #[test]
    fn nested_charts_belong_to_their_auto_group_folder() {
        let f = fixture();
        let set = f.charts.join("set");
        let one = pack(&set.join("c1").join("inner"), RED);
        let two = pack(&set.join("c2").join("inner"), GREEN);
        let e = open_fx(&f);
        let here_list = e.charts_here(view_at(here(), 0));
        let folder_of = |p: &Path| {
            here_list
                .iter()
                .find(|c| c.info.path == p)
                .unwrap()
                .folder
                .clone()
        };
        assert_eq!(folder_of(&one), set);
        assert_eq!(folder_of(&two), set);
        assert_eq!(folder_of(&f.a.join("pack.mbtiles")), f.a);
        // The folder switch reaches both.
        e.set_folder_on(&set, false, here()).unwrap();
        assert_eq!(state_of(&e, &one), ChartHereState::Off);
        assert_eq!(state_of(&e, &two), ChartHereState::Off);
        e.set_folder_on(&set, true, here()).unwrap();
        // The name is the automatic group's.
        e.rename_chart_folder(&set, "Survey").unwrap();
        let g = e
            .list_auto_chart_groups()
            .into_iter()
            .find(|g| g.id == auto_id(&set))
            .unwrap();
        assert_eq!(g.name, "Survey");
        let c = e
            .charts_here(view_at(here(), 0))
            .into_iter()
            .find(|c| c.info.path == one)
            .unwrap();
        assert_eq!(c.folder_name, "Survey");
    }

    /// A chart folder with more subfolders than get a group each (an ENC
    /// set with a folder per cell) is one folder.
    #[test]
    fn many_subfolders_are_one_folder() {
        let dir = TempDir::new().unwrap();
        let charts = dir.path().join("enc");
        let packs: Vec<PathBuf> = (0..11)
            .map(|i| pack(&charts.join(format!("cell{i:02}")), RED))
            .collect();
        let clock = FakeClock::new();
        let e = open(config(dir.path(), &clock));
        assert!(e.set_chart_dirs(vec![charts.clone()]).is_empty());
        let list = e.charts_here(view_at(here(), 0));
        for p in &packs {
            let c = list.iter().find(|c| &c.info.path == p).unwrap();
            assert_eq!(c.folder, charts);
            assert_eq!(c.folder_name, "enc");
        }
    }

    #[test]
    fn a_folders_shown_name_is_its_own_or_the_given_one() {
        let f = fixture();
        let e = open_fx(&f);
        assert_eq!(e.chart_folder_name(&f.a), "a");
        e.rename_chart_folder(&f.a, "Harbour").unwrap();
        assert_eq!(e.chart_folder_name(&f.a), "Harbour");
        // A trailing slash is the same folder.
        let slash = PathBuf::from(format!("{}/", f.a.display()));
        assert_eq!(e.chart_folder_name(&slash), "Harbour");
        e.rename_chart_folder(&f.a, " ").unwrap();
        assert_eq!(e.chart_folder_name(&slash), "a");
        // A folder the engine does not know is its last part.
        assert_eq!(e.chart_folder_name(Path::new("/no/such/Card/")), "Card");
    }

    #[test]
    fn folder_rename_is_saved_and_names_its_auto_group() {
        let f = fixture();
        let a_group = |e: &Engine| {
            e.list_auto_chart_groups()
                .into_iter()
                .find(|g| g.id == auto_id(&f.a))
                .unwrap()
                .name
        };
        {
            let e = open_fx(&f);
            e.set_active_chart_group(Some(&auto_id(&f.a))).unwrap();
            let rx = e.subscribe();
            e.rename_chart_folder(&f.a, "  Harbour charts ").unwrap();
            assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
            let a = e
                .charts_here(view_at(here(), 0))
                .into_iter()
                .find(|c| c.folder == f.a)
                .unwrap();
            assert_eq!(a.folder_name, "Harbour charts");
            assert_eq!(a_group(&e), "Harbour charts");
        }
        let e = open_fx(&f);
        assert_eq!(a_group(&e), "Harbour charts");
        // An empty name goes back to the folder's own.
        e.rename_chart_folder(&f.a, " ").unwrap();
        assert_eq!(a_group(&e), "a");
        drop(e);
        let e = open_fx(&f);
        assert_eq!(a_group(&e), "a");
    }

    #[test]
    fn active_auto_group_keeps_its_new_name_after_restart() {
        let f = fixture();
        {
            let e = open_fx(&f);
            e.rename_chart_folder(&f.a, "Harbour").unwrap();
            e.set_active_chart_group(Some(&auto_id(&f.a))).unwrap();
        }
        // Before the first scan the active group is built from its folder.
        let e = open(config(f.dir.path(), &f.clock));
        let _ = e.set_chart_dirs(vec![f.charts.clone()]);
        let g = e
            .list_auto_chart_groups()
            .into_iter()
            .find(|g| g.id == auto_id(&f.a))
            .unwrap();
        assert_eq!(g.name, "Harbour");
    }

    #[test]
    fn switch_that_cannot_be_saved_changes_nothing() {
        let f = fixture();
        let (pa, pb) = (f.a.join("pack.mbtiles"), f.b.join("pack.mbtiles"));
        let e = open_fx(&f);
        let before = centre_pixel(&e);
        let rx = e.subscribe();
        e.fail_store_writes(true);
        assert!(e.set_chart_on(&pa, false, here()).is_err());
        assert!(e.set_chart_on(&pb, false, here()).is_err());
        assert!(e.set_folder_on(&f.a, false, here()).is_err());
        assert!(e.rename_chart_folder(&f.a, "X").is_err());
        assert_eq!(centre_pixel(&e), before);
        assert_eq!(state_of(&e, &pa), ChartHereState::On);
        assert!(!e.any_chart_switched());
        assert!(drain(&rx).is_empty());
        e.fail_store_writes(false);
        e.set_folder_on(&f.a, false, here()).unwrap();
        e.fail_store_writes(true);
        assert!(e.set_folder_on(&f.a, true, here()).is_err());
        assert_eq!(state_of(&e, &pa), ChartHereState::Off);
    }

    #[test]
    fn unreadable_saved_switches_fall_back_to_on() {
        let f = fixture();
        {
            let e = open_fx(&f);
            e.set_chart_on(&f.a.join("pack.mbtiles"), false, here())
                .unwrap();
            e.rename_chart_folder(&f.a, "Harbour").unwrap();
        }
        let db = Connection::open(f.dir.path().join("data").join("dhruva.sqlite")).unwrap();
        for key in ["charts_off", "chart_folder_names"] {
            let n = db
                .execute(
                    "UPDATE settings SET value = 'not json' WHERE key = ?1",
                    [key],
                )
                .unwrap();
            assert_eq!(n, 1, "{key} is saved");
        }
        drop(db);
        let e = open_fx(&f);
        assert!(!e.any_chart_switched());
        assert_eq!(state_of(&e, &f.a.join("pack.mbtiles")), ChartHereState::On);
        let a = e
            .list_auto_chart_groups()
            .into_iter()
            .find(|g| g.id == auto_id(&f.a))
            .unwrap();
        assert_eq!(a.name, "a");
    }

    #[test]
    fn cannot_switch_off_last_chart_at_centre() {
        let f = fixture();
        let e = open_fx(&f);
        let (pa, pb) = (f.a.join("pack.mbtiles"), f.b.join("pack.mbtiles"));
        e.set_chart_on(&pa, false, here()).unwrap();
        let drawn = centre_pixel(&e);
        let rx = e.subscribe();
        // B is the only chart on at the centre: refused, nothing changes.
        let err = e.set_chart_on(&pb, false, here()).unwrap_err();
        assert!(
            matches!(&err, EngineError::InvalidInput(m) if m == "only chart here"),
            "{err:?}"
        );
        assert_eq!(centre_pixel(&e), drawn);
        assert!(drain(&rx).is_empty());
        assert_eq!(state_of(&e, &pb), ChartHereState::OnlyChartHere);
        // Away from every chart the rule does not apply.
        e.set_chart_on(&pb, false, nowhere()).unwrap();
        // An unknown path is refused too.
        assert!(matches!(
            e.set_chart_on(&f.dir.path().join("nope.kap"), false, here()),
            Err(EngineError::InvalidInput(_))
        ));
        assert!(matches!(
            e.set_chart_on(&f.dir.path().join("nope.kap"), true, here()),
            Err(EngineError::InvalidInput(_))
        ));
    }

    /// Two charts of one folder that are the only ones on here: each may go
    /// off alone, the folder may not, and "Charts here" says so.
    #[test]
    fn folder_holding_every_chart_here_cannot_go_off() {
        let f = fixture();
        let set = f.charts.join("set");
        let one = pack(&set.join("c1"), RED);
        let two = pack(&set.join("c2"), GREEN);
        let e = open_fx(&f);
        let holds_last = |e: &Engine, p: &Path| {
            e.charts_here(view_at(here(), 0))
                .into_iter()
                .find(|c| c.info.path == p)
                .unwrap()
                .folder_holds_last
        };
        // Other folders are on here too: no folder holds the last.
        assert!(!holds_last(&e, &one));
        e.set_folder_on(&f.a, false, here()).unwrap();
        e.set_folder_on(&f.b, false, here()).unwrap();
        assert!(holds_last(&e, &one));
        assert!(holds_last(&e, &two));
        assert!(!holds_last(&e, &f.a.join("pack.mbtiles")));
        let err = e.set_folder_on(&set, false, here()).unwrap_err();
        assert!(
            matches!(&err, EngineError::InvalidInput(m) if m == "only chart here"),
            "{err:?}"
        );
        // One chart of it may still go off.
        e.set_chart_on(&one, false, here()).unwrap();
        assert_eq!(state_of(&e, &two), ChartHereState::OnlyChartHere);
    }

    #[test]
    fn on_top_pack_starts_on_and_counts_as_a_chart() {
        let f = fixture();
        make_overlay(&f.b);
        let (pa, po) = (f.a.join("pack.mbtiles"), f.b.join("pack.mbtiles"));
        let e = open_fx(&f);
        assert!(e.overlay_packs_on());
        let overlay_px = |e: &Engine| {
            e.render_overlay_tile(0, 0, 0, ColourMode::Day)
                .unwrap()
                .map(|t| {
                    image::load_from_memory(&t)
                        .unwrap()
                        .to_rgba8()
                        .get_pixel(128, 128)
                        .0
                })
        };
        assert_eq!(overlay_px(&e), Some(GREEN));
        // Drawn on top, not in the chart tile.
        assert_eq!(centre_pixel(&e), RED);
        // A counts as a chart beside it: either may go off, not both.
        e.set_chart_on(&pa, false, here()).unwrap();
        assert!(matches!(
            e.set_chart_on(&po, false, here()),
            Err(EngineError::InvalidInput(_))
        ));
        e.set_chart_on(&pa, true, here()).unwrap();
        e.set_chart_on(&po, false, here()).unwrap();
        assert!(!e.overlay_packs_on());
        assert_eq!(overlay_px(&e), None);
        assert_eq!(state_of(&e, &po), ChartHereState::Off);
        drop(e);
        let e = open_fx(&f);
        assert!(!e.overlay_packs_on());
    }

    #[test]
    fn group_covers_counts_switched_off_charts() {
        // "No charts here" in the group list only when nothing covers the
        // point: a group whose charts are switched off still has charts here.
        let f = fixture();
        let e = open_fx(&f);
        let pa = f.a.join("pack.mbtiles");
        e.save_chart_group(&group("ga", "Alpha", &f.a)).unwrap();
        assert!(e.group_covers(Some("ga"), here()));
        e.set_chart_on(&pa, false, here()).unwrap();
        assert!(e.group_covers(Some("ga"), here()));
        // Hidden in Settings: not there.
        e.set_chart_hidden(&pa, true).unwrap();
        assert!(!e.group_covers(Some("ga"), here()));
    }

    #[test]
    fn group_covers_counts_on_top_packs() {
        let f = fixture();
        make_overlay(&f.b);
        let e = open_fx(&f);
        e.save_chart_group(&group("gb", "Beta", &f.b)).unwrap();
        assert!(e.group_covers(Some("gb"), here()));
        e.set_folder_on(&f.b, false, nowhere()).unwrap();
        assert!(e.group_covers(Some("gb"), here()));
        assert!(!e.group_covers(Some("gb"), nowhere()));
    }

    // Why the map is empty (`view_coverage`).

    #[test]
    fn view_coverage_shown_nothing_and_off() {
        let f = fixture();
        make_overlay(&f.b);
        let e = open_fx(&f);
        let po = f.b.join("pack.mbtiles");
        e.save_chart_group(&group("gb", "Beta", &f.b)).unwrap();
        e.set_active_chart_group(Some("gb")).unwrap();
        assert_eq!(e.view_coverage(here(), 0), ViewCoverage::Shown);
        assert_eq!(e.view_coverage(nowhere(), 0), ViewCoverage::Nothing);
        e.rename_chart_folder(&f.b, "Satellite").unwrap();
        e.set_chart_on(&po, false, nowhere()).unwrap();
        assert_eq!(
            e.view_coverage(here(), 0),
            ViewCoverage::Off {
                folders: vec![(f.b.clone(), "Satellite".to_string())]
            }
        );
        assert_eq!(e.view_coverage(nowhere(), 0), ViewCoverage::Nothing);
        // Hidden in Settings is not "switched off".
        e.set_chart_hidden(&po, true).unwrap();
        assert_eq!(e.view_coverage(here(), 0), ViewCoverage::Nothing);
        e.set_chart_hidden(&po, false).unwrap();
        // "Switch Satellite on".
        e.set_folder_on(&f.b, true, here()).unwrap();
        assert_eq!(e.view_coverage(here(), 0), ViewCoverage::Shown);
    }

    #[test]
    fn view_coverage_with_other_charts_on_is_shown() {
        let f = fixture();
        let e = open_fx(&f);
        e.set_chart_on(&f.b.join("pack.mbtiles"), false, here())
            .unwrap();
        assert_eq!(e.view_coverage(here(), 0), ViewCoverage::Shown);
    }

    // The card at the top of the chart (`chart_card`).

    #[test]
    fn chart_card_says_no_charts_yet_at_any_zoom() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let e = open(config(dir.path(), &clock));
        assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
        for z in [0, CHART_EXPECTED_ZOOM, 18] {
            assert_eq!(e.chart_card(here(), z), Some(ChartCard::NoCharts));
        }
    }

    #[test]
    fn chart_card_says_no_chart_here_only_close_in_and_uncovered() {
        let f = fixture();
        let e = open_fx(&f);
        let z = CHART_EXPECTED_ZOOM;
        assert_eq!(e.chart_card(here(), z), None);
        assert_eq!(e.chart_card(nowhere(), z - 1), None);
        assert_eq!(e.chart_card(nowhere(), z), Some(ChartCard::NoChartHere));
    }

    #[test]
    fn chart_card_leaves_charts_off_or_outside_the_group_to_their_own_notice() {
        let f = fixture();
        let e = open_fx(&f);
        let (pa, pb) = (f.a.join("pack.mbtiles"), f.b.join("pack.mbtiles"));
        let z = CHART_EXPECTED_ZOOM;
        // A group that holds no chart here: the group's message says so.
        let empty = group("ge", "Empty", &f.dir.path().join("none"));
        e.save_chart_group(&empty).unwrap();
        e.set_active_chart_group(Some("ge")).unwrap();
        assert_eq!(e.view_coverage(here(), z), ViewCoverage::Nothing);
        assert_eq!(e.chart_card(here(), z), None);
        assert_eq!(e.chart_card(nowhere(), z), Some(ChartCard::NoChartHere));
        // Switched off, or hidden in Settings: still loaded, and here.
        e.set_active_chart_group(None).unwrap();
        e.set_chart_on(&pa, false, here()).unwrap();
        e.set_chart_hidden(&pa, true).unwrap();
        e.set_chart_on(&pb, false, nowhere()).unwrap();
        assert_eq!(e.chart_card(here(), z), None);
    }

    #[test]
    fn chart_card_waits_until_the_charts_are_read() {
        let f = fixture();
        let dir = f.dir.path().join("data");
        let mut cfg = config(&dir, &f.clock);
        cfg.chart_dirs = vec![f.charts.clone()];
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        let e = Engine::open_with_hooks(
            cfg,
            OpenHooks {
                before_chart_scan: Some(std::sync::Arc::new(move || {
                    let _ = held
                        .lock()
                        .unwrap()
                        .recv_timeout(std::time::Duration::from_secs(30));
                })),
                ..OpenHooks::default()
            },
        )
        .unwrap();
        // Nothing is read yet: no "No charts yet" flash.
        assert_eq!(e.chart_card(here(), CHART_EXPECTED_ZOOM), None);
        assert_eq!(e.chart_card(nowhere(), CHART_EXPECTED_ZOOM), None);
        release.send(()).unwrap();
        assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
        assert_eq!(e.chart_card(here(), CHART_EXPECTED_ZOOM), None);
        assert_eq!(
            e.chart_card(nowhere(), CHART_EXPECTED_ZOOM),
            Some(ChartCard::NoChartHere)
        );
    }

    /// A pack with tiles at zoom 16 only, of one colour, around `at`:
    /// the shape many export tools write. Returns its bounds.
    fn single_zoom_pack(path: &Path, at: LatLon, colour: [u8; 4], overlay: bool) -> Bounds {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE metadata (name TEXT, value TEXT);
             CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);
             INSERT INTO metadata VALUES ('minzoom', '16');
             INSERT INTO metadata VALUES ('maxzoom', '16');
             INSERT INTO metadata VALUES ('format', 'png');",
        )
        .unwrap();
        if overlay {
            db.execute("INSERT INTO metadata VALUES ('type', 'overlay')", [])
                .unwrap();
        }
        let (cx, cy) = tile_at(at, 16);
        // 3 x 3 tiles around the point.
        let tb = |x, y| dhruva_core::tile_bounds(dhruva_core::TileId { z: 16, x, y });
        let (nw, se) = (tb(cx - 1, cy - 1), tb(cx + 1, cy + 1));
        let bounds = Bounds {
            south: se.south,
            west: nw.west,
            north: nw.north,
            east: se.east,
        };
        db.execute(
            "INSERT INTO metadata VALUES ('bounds', ?1)",
            params![format!(
                "{},{},{},{}",
                bounds.west, bounds.south, bounds.east, bounds.north
            )],
        )
        .unwrap();
        let mut png = Cursor::new(Vec::new());
        RgbaImage::from_pixel(256, 256, Rgba(colour))
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        for x in cx - 1..=cx + 1 {
            for y in cy - 1..=cy + 1 {
                let row = (1u32 << 16) - 1 - y;
                db.execute(
                    "INSERT INTO tiles VALUES (16, ?1, ?2, ?3)",
                    params![x, row, png],
                )
                .unwrap();
            }
        }
        bounds
    }

    /// The tile holding `at` at zoom `z`.
    fn tile_at(at: LatLon, z: u8) -> (u32, u32) {
        let (px, py) = dhruva_core::lonlat_to_world_px(at, z);
        ((px / 256.0) as u32, (py / 256.0) as u32)
    }

    fn near(a: Bounds, b: Bounds) -> bool {
        (a.south - b.south).abs() < 1e-6
            && (a.west - b.west).abs() < 1e-6
            && (a.north - b.north).abs() < 1e-6
            && (a.east - b.east).abs() < 1e-6
    }

    #[test]
    fn single_zoom_on_top_pack_shows_a_few_levels_out_then_says_zoom_in() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let charts = dir.path().join("charts");
        let at = LatLon {
            lat: 12.3456,
            lon: -45.6789,
        };
        let folder = charts.join("sat");
        let path = folder.join("z16.mbtiles");
        let bounds = single_zoom_pack(&path, at, GREEN, true);
        let e = open(config(dir.path(), &clock));
        assert!(e.set_chart_dirs(vec![charts.clone()]).is_empty());
        // Drawn at its own zoom and down to four levels out.
        for z in [16u8, 14, 12] {
            let (x, y) = tile_at(at, z);
            let tile = e
                .render_overlay_tile(z, x, y, ColourMode::Day)
                .unwrap()
                .unwrap_or_else(|| panic!("no overlay tile at zoom {z}"));
            let img = image::load_from_memory(&tile).unwrap().to_rgba8();
            let (px, py) = dhruva_core::lonlat_to_world_px(at, z);
            let p = img.get_pixel((px % 256.0) as u32, (py % 256.0) as u32).0;
            assert_eq!(p, GREEN, "zoom {z}");
            assert_eq!(e.view_coverage(at, z), ViewCoverage::Shown, "zoom {z}");
        }
        // Further out it keeps its limit, and the empty map says to zoom in,
        // with the folder and its area.
        let (x, y) = tile_at(at, 11);
        assert!(
            e.render_overlay_tile(11, x, y, ColourMode::Day)
                .unwrap()
                .is_none()
        );
        for z in [11u8, 3] {
            match e.view_coverage(at, z) {
                ViewCoverage::ZoomIn {
                    zoom,
                    folder: f,
                    folder_name,
                    bounds: b,
                } => {
                    assert_eq!(zoom, 12);
                    assert_eq!(f, folder);
                    assert_eq!(folder_name, "sat");
                    assert!(near(b, bounds), "{b:?} {bounds:?}");
                }
                other => panic!("zoom {z}: {other:?}"),
            }
        }
        // The only chart here: it cannot go off from here.
        assert!(e.set_chart_on(&path, false, at).is_err());
        // Switched off (from elsewhere), the reason is the switch, at any
        // zoom.
        e.set_chart_on(&path, false, nowhere()).unwrap();
        let off = ViewCoverage::Off {
            folders: vec![(folder.clone(), "sat".to_string())],
        };
        assert_eq!(e.view_coverage(at, 11), off);
        assert_eq!(e.view_coverage(at, 16), off);
    }

    #[test]
    fn single_zoom_base_pack_says_zoom_in_too() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let charts = dir.path().join("charts");
        let at = LatLon {
            lat: -33.21,
            lon: 151.43,
        };
        single_zoom_pack(&charts.join("z16.mbtiles"), at, RED, false);
        let e = open(config(dir.path(), &clock));
        assert!(e.set_chart_dirs(vec![charts.clone()]).is_empty());
        assert_eq!(e.view_coverage(at, 12), ViewCoverage::Shown);
        assert!(matches!(
            e.view_coverage(at, 8),
            ViewCoverage::ZoomIn { zoom: 12, .. }
        ));
    }

    #[test]
    fn any_chart_switched_ignores_charts_hidden_in_settings() {
        let f = fixture();
        let e = open_fx(&f);
        let pa = f.a.join("pack.mbtiles");
        e.set_chart_on(&pa, false, here()).unwrap();
        assert!(e.any_chart_switched());
        e.set_chart_hidden(&pa, true).unwrap();
        assert!(!e.any_chart_switched());
        e.set_chart_hidden(&pa, false).unwrap();
        assert!(e.any_chart_switched());
    }

    #[test]
    fn unchanged_switch_sends_nothing() {
        let f = fixture();
        let e = open_fx(&f);
        let pa = f.a.join("pack.mbtiles");
        let rx = e.subscribe();
        // Already on.
        e.set_chart_on(&pa, true, here()).unwrap();
        e.set_folder_on(&f.a, true, here()).unwrap();
        assert!(drain(&rx).is_empty());
        // A real change sends one, repeating it sends none.
        e.set_chart_on(&pa, false, nowhere()).unwrap();
        assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
        e.set_chart_on(&pa, false, nowhere()).unwrap();
        e.set_folder_on(&f.a, false, nowhere()).unwrap();
        assert!(drain(&rx).is_empty());
        e.rename_chart_folder(&f.a, "A").unwrap();
        assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
        e.rename_chart_folder(&f.a, "A").unwrap();
        assert!(drain(&rx).is_empty());
    }

    #[test]
    #[ignore = "timing: run with `--release -- --ignored`"]
    fn charts_here_bounded() {
        // `--release -- --ignored`: z 18 over the whole world must stay
        // quick. Without `--release` only check that it returns.
        let f = fixture();
        let e = open_fx(&f);
        // The centre is over no chart: the list comes from the walked tiles.
        let view = ViewArea {
            centre: nowhere(),
            bounds: Bounds {
                south: -85.0,
                west: -180.0,
                north: 85.0,
                east: 180.0,
            },
            z: 18,
        };
        let t = std::time::Instant::now();
        let list = e.charts_here(view);
        let took = t.elapsed();
        eprintln!("charts_here at z18 over the world: {took:?}");
        assert_eq!(list.len(), 2);
        if !cfg!(debug_assertions) {
            assert!(took < std::time::Duration::from_millis(200), "{took:?}");
        }
    }

    #[test]
    fn charts_here_bounded_returns_in_debug_too() {
        let f = fixture();
        let e = open_fx(&f);
        let view = ViewArea {
            centre: nowhere(),
            bounds: Bounds {
                south: -85.0,
                west: 170.0,
                north: 85.0,
                east: -170.0,
            },
            z: 18,
        };
        // A box across 180 degrees returns too.
        assert_eq!(e.charts_here(view).len(), 2);
    }

    #[test]
    fn anchor_alarm_unaffected_by_switches() {
        let f = fixture();
        let e = open_fx(&f);
        e.set_boat_gps(true).unwrap();
        e.push_fix(fix_at(start(), &f.clock));
        e.arm_anchor(None, 30.0).unwrap();
        // Every chart off, an auto group on.
        for p in [f.a.join("pack.mbtiles"), f.b.join("pack.mbtiles")] {
            e.set_chart_on(&p, false, nowhere()).unwrap();
        }
        e.set_active_chart_group(Some(&auto_id(&f.a))).unwrap();
        assert!(e.any_chart_switched());
        assert_eq!(e.active_chart_group(), Some(auto_id(&f.a)));
        assert!(matches!(e.anchor_state(), AnchorState::Watching { .. }));
        // The boat drifts 100 m east.
        let far = dhruva_core::destination(start(), 90.0, 100.0 / 1852.0);
        for _ in 0..3 {
            e.push_fix(fix_at(far, &f.clock));
            f.clock.advance(3);
            e.tick();
        }
        e.push_fix(fix_at(far, &f.clock));
        assert!(
            matches!(e.anchor_state(), AnchorState::Dragging { .. }),
            "{:?}",
            e.anchor_state()
        );
    }
}

/// Vector charts: draw lists, S-52 settings and headless images.
mod vectors {
    use super::*;
    use crate::bsb_writer::write_bsb;
    use crate::s57_writer::{CellSpec, write_cell};
    use dhruva_core::{Bounds, TileId, lonlat_to_world_px, tile_bounds};
    use dhruva_s52::{DisplayCategory, DrawItem, DrawList, LOGICAL_PX_PER_MM, S52Settings};
    use std::path::PathBuf;
    use std::time::{Duration as StdDuration, SystemTime};

    /// The tile at zoom `z` holding `p`.
    fn tile_at(p: LatLon, z: u8) -> TileId {
        let (x, y) = lonlat_to_world_px(p, z);
        TileId {
            z,
            x: (x / 256.0) as u32,
            y: (y / 256.0) as u32,
        }
    }

    /// A z16 tile over the test cell's DEPARE and its 5 m contour.
    fn enc_tile() -> TileId {
        tile_at(
            LatLon {
                lat: 40.03,
                lon: -73.98,
            },
            16,
        )
    }

    /// A data folder plus a chart folder holding one ENC test cell (scale
    /// 1:22 000, DEPARE `depare_m`).
    struct Fx {
        _dir: TempDir,
        clock: FakeClock,
        root: PathBuf,
        charts: PathBuf,
    }

    fn fixture(depare_m: (f64, f64)) -> Fx {
        let dir = TempDir::new().unwrap();
        let root = dir.path().to_path_buf();
        let charts = root.join("charts");
        std::fs::create_dir_all(&charts).unwrap();
        write_cell(
            &charts.join("DH5TEST1.000"),
            CellSpec {
                depare_m,
                ..CellSpec::default()
            },
        );
        Fx {
            _dir: dir,
            clock: FakeClock::new(),
            root,
            charts,
        }
    }

    /// Open with the chart folder saved (the first open saves it through
    /// `set_chart_dirs`; later opens scan the saved setting).
    fn open_fx(f: &Fx) -> Engine {
        let e = open(config(&f.root, &f.clock));
        if e.chart_dirs() != vec![f.charts.clone()] {
            let errs = e.set_chart_dirs(vec![f.charts.clone()]);
            assert!(errs.is_empty(), "{errs:?}");
        }
        e
    }

    /// Charts other than the built-in world base map, which is always listed.
    fn enc_charts(e: &Engine) -> usize {
        e.charts()
            .iter()
            .filter(|c| c.kind != ChartKind::Basemap)
            .count()
    }

    fn tile_bytes(e: &Engine, t: TileId) -> Option<Arc<Vec<u8>>> {
        e.vector_tile(t.z, t.x, t.y, LOGICAL_PX_PER_MM).unwrap()
    }

    fn decode(png: &[u8]) -> image::RgbaImage {
        image::load_from_memory(png).unwrap().to_rgba8()
    }

    // Where "Show" of a pack goes when its area would draw nothing (#297).

    fn square(south: f64, west: f64, deg: f64) -> Bounds {
        Bounds {
            south,
            west,
            north: south + deg,
            east: west + deg,
        }
    }

    /// An engine whose chart folder holds these KAPs.
    fn pack_fixture(kaps: &[(&str, Bounds, u32)]) -> (Fx, Engine) {
        let f = fixture((0.0, 5.0));
        std::fs::remove_file(f.charts.join("DH5TEST1.000")).unwrap();
        for &(name, b, scale) in kaps {
            let path = f.charts.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            solid_kap(&path, b, scale);
        }
        let e = open_fx(&f);
        (f, e)
    }

    /// Two detailed charts with a gap between them, and the box of both.
    const GAP: [f64; 2] = [10.0, 10.4];

    fn detailed() -> ([(&'static str, Bounds, u32); 2], Bounds) {
        let [a, b] = GAP;
        let area = Bounds {
            south: 50.0,
            west: a,
            north: 50.1,
            east: b + 0.1,
        };
        let kaps = [
            ("set/a.kap", square(50.0, a, 0.1), 4_550),
            ("set/b.kap", square(50.0, b, 0.1), 4_560),
        ];
        (kaps, area)
    }

    #[test]
    fn pack_view_zooms_in_to_detailed_charts() {
        let (kaps, _) = detailed();
        let (f, e) = pack_fixture(&kaps);
        // Over the first chart: the middle of the area stays.
        let area = square(50.02, 10.02, 0.04);
        let (at, z) = e.pack_view(&f.charts.join("set"), area, 10).unwrap();
        assert_eq!(z, 13);
        assert!((at.lat - 50.04).abs() < 1e-9 && (at.lon - 10.04).abs() < 1e-9);
        // Near enough already, or closer: stay.
        for z in [13, 16] {
            assert_eq!(e.pack_view(&f.charts.join("set"), area, z), None);
        }
        // No chart of the folder in the area.
        let away = square(40.0, 10.0, 1.0);
        assert_eq!(e.pack_view(&f.charts.join("set"), away, 10), None);
    }

    #[test]
    fn pack_view_goes_to_the_nearest_chart_from_a_gap() {
        let (kaps, area) = detailed();
        let (f, e) = pack_fixture(&kaps);
        // The middle (10.25) is in no chart; make the second one nearer.
        let area = Bounds {
            west: 10.02,
            ..area
        };
        let (at, z) = e.pack_view(&f.charts.join("set"), area, 10).unwrap();
        assert_eq!(z, 13);
        assert!((at.lat - 50.05).abs() < 1e-3 && (at.lon - 10.45).abs() < 1e-3);
    }

    #[test]
    fn pack_view_leaves_a_pack_with_an_overview_chart() {
        let (kaps, area) = detailed();
        let over = ("set/over.kap", square(49.0, 9.0, 3.0), 700_000);
        let (f, e) = pack_fixture(&[kaps[0], kaps[1], over]);
        assert_eq!(e.pack_view(&f.charts.join("set"), area, 10), None);
    }

    #[test]
    fn pack_view_ignores_a_folder_switched_off_and_other_folders() {
        let (kaps, area) = detailed();
        // Another folder's chart draws over the area at any zoom here.
        let other = ("other/o.kap", square(49.0, 9.0, 3.0), 700_000);
        let (f, e) = pack_fixture(&[kaps[0], kaps[1], other]);
        let set = f.charts.join("set");
        // The other chart takes the far reach from these two.
        let (_, z) = e.pack_view(&set, area, 10).unwrap();
        assert_eq!(z, 16);
        let centre = LatLon {
            lat: 50.05,
            lon: 10.05,
        };
        e.set_folder_on(&set, false, centre).unwrap();
        assert_eq!(e.pack_view(&set, area, 10), None);
    }

    #[test]
    fn pack_view_handles_a_box_across_180() {
        let (f, e) = pack_fixture(&[("set/w.kap", square(10.0, 179.8, 0.1), 4_550)]);
        let area = Bounds {
            south: 10.0,
            west: 179.7,
            north: 10.1,
            east: -179.7,
        };
        // The middle of the box (180) is beside the chart, not at 0.
        let (at, z) = e.pack_view(&f.charts.join("set"), area, 9).unwrap();
        assert_eq!(z, 13);
        assert!((at.lon - 179.85).abs() < 1e-3, "{at:?}");
    }

    /// One-colour KAP over `b`.
    fn solid_kap(path: &Path, b: Bounds, scale: u32) {
        let refs = [
            (0.0, 0.0, b.north, b.west),
            (4.0, 0.0, b.north, b.east),
            (4.0, 4.0, b.south, b.east),
            (0.0, 4.0, b.south, b.west),
        ];
        write_bsb(
            path,
            4,
            4,
            1,
            &[[0, 0, 0], [200, 20, 20]],
            &[1u8; 16],
            &refs,
            scale,
        );
    }

    fn prepared_files(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .map(|rd| {
                rd.map(|e| e.unwrap().path())
                    .filter(|p| p.extension().is_some_and(|x| x == "dpc"))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn vector_tile_none_without_enc() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let e = open(config(dir.path(), &clock));
        let t = enc_tile();
        assert_eq!(
            e.vector_tile(t.z, t.x, t.y, LOGICAL_PX_PER_MM).unwrap(),
            None
        );
        // A raster chart alone gives no vector tile either.
        let charts = dir.path().join("charts");
        std::fs::create_dir_all(&charts).unwrap();
        solid_kap(&charts.join("a.kap"), tile_bounds(t), 20_000);
        assert!(e.set_chart_dirs(vec![charts]).is_empty());
        // The KAP, plus the built-in base map.
        let kinds: Vec<ChartKind> = e.charts().iter().map(|c| c.kind).collect();
        assert_eq!(kinds.len(), 2, "{kinds:?}");
        assert!(kinds.contains(&ChartKind::Basemap), "{kinds:?}");
        assert_eq!(
            e.vector_tile(t.z, t.x, t.y, LOGICAL_PX_PER_MM).unwrap(),
            None
        );
        // A tile off the world is refused.
        assert!(matches!(
            e.vector_tile(1, 5, 0, LOGICAL_PX_PER_MM),
            Err(EngineError::InvalidInput(_))
        ));
        assert!(matches!(
            e.vector_tile(23, 0, 0, LOGICAL_PX_PER_MM),
            Err(EngineError::InvalidInput(_))
        ));
    }

    #[test]
    fn vector_tile_some_over_enc() {
        let f = fixture((0.0, 5.0));
        let e = open_fx(&f);
        let t = enc_tile();
        let bytes = tile_bytes(&e, t).expect("a vector tile over the ENC");
        let list = DrawList::decode(&bytes).unwrap();
        assert!(
            list.items
                .iter()
                .any(|i| matches!(i, DrawItem::Triangles { .. })),
            "the DEPARE fills"
        );
        // A second request is a cache hit: the same bytes, not a copy.
        let again = tile_bytes(&e, t).unwrap();
        assert!(Arc::ptr_eq(&bytes, &again));
        // Away from the cell: none.
        let far = tile_at(
            LatLon {
                lat: 10.0,
                lon: 10.0,
            },
            16,
        );
        assert_eq!(tile_bytes(&e, far), None);
    }

    #[test]
    fn s52_settings_persist_across_restart() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let mine = S52Settings {
            shallow_m: 1.5,
            safety_m: 4.0,
            deep_m: 12.0,
            category: DisplayCategory::Other,
            text: false,
            show_names: true,
            show_light_descriptions: true,
            show_soundings: true,
        };
        {
            let e = open(config(dir.path(), &clock));
            assert_eq!(e.s52_settings(), S52Settings::default());
            e.set_s52_settings(mine.clone()).unwrap();
            assert_eq!(e.s52_settings(), mine);
        }
        let e = open(config(dir.path(), &clock));
        assert_eq!(e.s52_settings(), mine);
    }

    /// Store `json` as the saved S-52 settings of the engine in `dir`.
    fn store_s52(dir: &Path, json: &str) {
        let db = rusqlite::Connection::open(dir.join("data/dhruva.sqlite")).unwrap();
        db.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('s52', ?1)",
            [json],
        )
        .unwrap();
    }

    fn stored_s52(dir: &Path) -> Option<String> {
        let db = rusqlite::Connection::open(dir.join("data/dhruva.sqlite")).unwrap();
        db.query_row("SELECT value FROM settings WHERE key = 's52'", [], |r| {
            r.get(0)
        })
        .ok()
    }

    #[test]
    fn stored_s52_settings_missing_a_field_keep_the_others() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        drop(open(config(dir.path(), &clock)));
        // As an older version saved them: no "text" (a field added since).
        store_s52(
            dir.path(),
            r#"{"shallow_m":4.0,"safety_m":8.0,"deep_m":20.0,"category":"Other"}"#,
        );
        let e = open(config(dir.path(), &clock));
        assert_eq!(
            e.s52_settings(),
            S52Settings {
                shallow_m: 4.0,
                safety_m: 8.0,
                deep_m: 20.0,
                category: DisplayCategory::Other,
                ..S52Settings::default()
            }
        );
        assert_eq!(e.s52_restore_error(), None);
    }

    #[test]
    fn stored_s52_settings_without_text_switches_read_with_them_off() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        drop(open(config(dir.path(), &clock)));
        // As saved before the name and light description switches.
        store_s52(
            dir.path(),
            r#"{"shallow_m":1.0,"safety_m":4.0,"deep_m":9.0,"category":"Standard","text":true}"#,
        );
        let e = open(config(dir.path(), &clock));
        let s = e.s52_settings();
        assert_eq!((s.shallow_m, s.safety_m, s.deep_m), (1.0, 4.0, 9.0));
        assert!(s.text);
        assert!(!s.show_names && !s.show_light_descriptions);
        assert!(!s.show_soundings);
        assert_eq!(e.s52_restore_error(), None);
        // Turned on, they are kept across a restart.
        e.set_s52_settings(S52Settings {
            show_names: true,
            show_light_descriptions: true,
            ..s
        })
        .unwrap();
        drop(e);
        let e = open(config(dir.path(), &clock));
        let s = e.s52_settings();
        assert!(s.show_names && s.show_light_descriptions);
    }

    #[test]
    fn unreadable_stored_s52_settings_are_reported_and_kept_until_saved() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        drop(open(config(dir.path(), &clock)));
        // Unreadable, then readable but out of order.
        for bad in [
            "{not json",
            r#"{"shallow_m":5.0,"safety_m":3.0,"deep_m":6.0,"category":"Standard","text":true}"#,
        ] {
            store_s52(dir.path(), bad);
            {
                let e = open(config(dir.path(), &clock));
                // The defaults are used, and the app is told.
                assert_eq!(e.s52_settings(), S52Settings::default(), "{bad}");
                let err = e.s52_restore_error();
                assert!(err.is_some(), "{bad}");
            }
            // The stored value is untouched: a restart reports it again.
            assert_eq!(stored_s52(dir.path()).as_deref(), Some(bad));
            let e = open(config(dir.path(), &clock));
            assert!(e.s52_restore_error().is_some(), "{bad}");
            // Saving the depths (even the defaults, as they are) replaces
            // it and clears the error, for good.
            e.save_s52_depths(S52Settings::default()).unwrap();
            assert_eq!(e.s52_restore_error(), None);
            drop(e);
            let e = open(config(dir.path(), &clock));
            assert_eq!(e.s52_restore_error(), None);
            assert_ne!(stored_s52(dir.path()).as_deref(), Some(bad));
        }
    }

    #[test]
    fn restore_error_survives_category_change() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        drop(open(config(dir.path(), &clock)));
        store_s52(dir.path(), "{not json");
        {
            let e = open(config(dir.path(), &clock));
            // A category or text change sends the depths the engine has:
            // the defaults. It applies, but the depths are not confirmed.
            for s in [
                S52Settings {
                    category: DisplayCategory::Other,
                    ..S52Settings::default()
                },
                S52Settings {
                    category: DisplayCategory::Other,
                    text: false,
                    ..S52Settings::default()
                },
            ] {
                e.set_s52_settings(s.clone()).unwrap();
                assert_eq!(e.s52_settings(), s);
                assert!(e.s52_restore_error().is_some());
            }
        }
        // Nor is the stored value lost: a restart still reports it.
        assert_eq!(stored_s52(dir.path()).as_deref(), Some("{not json"));
        let e = open(config(dir.path(), &clock));
        assert!(e.s52_restore_error().is_some());
        // New depths count as confirmed, from any save.
        e.set_s52_settings(S52Settings {
            safety_m: 5.0,
            ..S52Settings::default()
        })
        .unwrap();
        assert_eq!(e.s52_restore_error(), None);
        drop(e);
        let e = open(config(dir.path(), &clock));
        assert_eq!(e.s52_restore_error(), None);
        assert_eq!(e.s52_settings().safety_m, 5.0);
    }

    #[test]
    fn invalid_s52_settings_rejected() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let with = |shallow_m: f64, safety_m: f64, deep_m: f64| S52Settings {
            shallow_m,
            safety_m,
            deep_m,
            ..S52Settings::default()
        };
        {
            let e = open(config(dir.path(), &clock));
            let rx = e.subscribe();
            for bad in [
                with(4.0, 3.0, 6.0),
                with(2.0, 7.0, 6.0),
                with(-1.0, 3.0, 6.0),
                with(f64::NAN, 3.0, 6.0),
                with(2.0, f64::NAN, 6.0),
                with(2.0, 3.0, f64::NAN),
                with(2.0, 3.0, f64::INFINITY),
                with(f64::NEG_INFINITY, 3.0, 6.0),
                with(2.0, 3.0, 1000.5),
            ] {
                assert!(
                    matches!(
                        e.set_s52_settings(bad.clone()),
                        Err(EngineError::InvalidInput(_))
                    ),
                    "{bad:?}"
                );
            }
            assert_eq!(e.s52_settings(), S52Settings::default());
            assert!(drain(&rx).is_empty(), "no ChartsChanged for a refusal");
            // The edges are allowed: all equal, 0 and 1000 m.
            e.set_s52_settings(with(0.0, 0.0, 0.0)).unwrap();
            e.set_s52_settings(with(1000.0, 1000.0, 1000.0)).unwrap();
        }
        let e = open(config(dir.path(), &clock));
        assert_eq!(e.s52_settings(), with(1000.0, 1000.0, 1000.0));
    }

    #[test]
    fn s52_settings_change_rebuilds_vector_tiles() {
        // A 3-6 m depth area holding the 5 m contour.
        let f = fixture((3.0, 6.0));
        let e = open_fx(&f);
        let t = enc_tile();
        let before = tile_bytes(&e, t).unwrap();
        let rx = e.subscribe();
        e.set_s52_settings(S52Settings {
            safety_m: 10.0,
            deep_m: 12.0,
            ..S52Settings::default()
        })
        .unwrap();
        assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
        let after = tile_bytes(&e, t).unwrap();
        assert_ne!(before, after, "no stale tile after a safety depth change");
        // Back to the old settings: the old drawing again.
        e.set_s52_settings(S52Settings::default()).unwrap();
        assert_eq!(tile_bytes(&e, t).unwrap(), before);
    }

    #[test]
    fn headless_tile_has_vector_content() {
        let f = fixture((0.0, 5.0));
        let e = open_fx(&f);
        let t = enc_tile();
        for mode in [ColourMode::Day, ColourMode::Night] {
            let raster = decode(&e.render_tile(t.z, t.x, t.y, mode).unwrap());
            let png = e
                .render_tile_with_vectors(t.z, t.x, t.y, mode, LOGICAL_PX_PER_MM)
                .unwrap();
            let with = decode(&png);
            assert_eq!(with.dimensions(), (256, 256));
            let differ = raster
                .pixels()
                .zip(with.pixels())
                .filter(|(a, b)| a != b)
                .count();
            assert!(differ > 1000, "{mode:?}: only {differ} pixels differ");
        }
        // Without an ENC it is the raster tile.
        let far = tile_at(
            LatLon {
                lat: 10.0,
                lon: 10.0,
            },
            16,
        );
        let raster = decode(&e.render_tile(far.z, far.x, far.y, ColourMode::Day).unwrap());
        let with = decode(
            &e.render_tile_with_vectors(far.z, far.x, far.y, ColourMode::Day, LOGICAL_PX_PER_MM)
                .unwrap(),
        );
        assert_eq!(raster, with);
    }

    /// A one-tile MBTiles pack holding a single solid tile of `colour`.
    fn write_pack(path: &Path, t: TileId, colour: [u8; 4]) {
        let db = rusqlite::Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE metadata (name TEXT, value TEXT);
             CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
        )
        .unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(256, 256, image::Rgba(colour))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        db.execute(
            "INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![t.z, t.x, (1u32 << t.z) - 1 - t.y, png.into_inner()],
        )
        .unwrap();
    }

    #[test]
    fn enc_hides_pack_in_headless_render() {
        const PACK: [u8; 4] = [255, 0, 255, 255];
        let f = fixture((0.0, 5.0));
        let e = open_fx(&f);
        let t = enc_tile();
        let render = |e: &Engine| {
            decode(
                &e.render_tile_with_vectors(t.z, t.x, t.y, ColourMode::Day, LOGICAL_PX_PER_MM)
                    .unwrap(),
            )
        };
        // Without the pack: the ENC drawing, and the tile under it.
        let before = render(&e);
        let under = decode(&e.render_tile(t.z, t.x, t.y, ColourMode::Day).unwrap());
        let enc_px: Vec<(u32, u32)> = before
            .enumerate_pixels()
            .filter(|(x, y, p)| under.get_pixel(*x, *y) != *p)
            .map(|(x, y, _)| (x, y))
            .collect();
        assert!(enc_px.len() > 1000, "the cell drew only {}", enc_px.len());
        // Add the pack and rescan.
        write_pack(&f.charts.join("sat.mbtiles"), t, PACK);
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.is_empty(), "{errs:?}");
        let after = render(&e);
        // The pack is in the tile under the vectors (not drawn over them) ...
        let under = decode(&e.render_tile(t.z, t.x, t.y, ColourMode::Day).unwrap());
        assert!(
            under.pixels().any(|p| p.0 == PACK),
            "the pack is not in the raster tile"
        );
        // ... so where the cell has data, the pixel is the ENC's.
        for &(x, y) in &enc_px {
            assert_eq!(after.get_pixel(x, y), before.get_pixel(x, y), "({x},{y})");
        }
        assert!(enc_px.iter().all(|&(x, y)| after.get_pixel(x, y).0 != PACK));
    }

    #[test]
    fn overlay_pack_over_enc_in_headless_render() {
        const OVER: [u8; 4] = [255, 0, 255, 255];
        let f = fixture((0.0, 5.0));
        let e = open_fx(&f);
        let t = enc_tile();
        let render = |e: &Engine| {
            decode(
                &e.render_tile_with_vectors(t.z, t.x, t.y, ColourMode::Day, LOGICAL_PX_PER_MM)
                    .unwrap(),
            )
        };
        assert!(!e.overlay_packs_on());
        let before = render(&e);
        let under = decode(&e.render_tile(t.z, t.x, t.y, ColourMode::Day).unwrap());
        let enc_px: Vec<(u32, u32)> = before
            .enumerate_pixels()
            .filter(|(x, y, p)| under.get_pixel(*x, *y) != *p)
            .map(|(x, y, _)| (x, y))
            .collect();
        assert!(enc_px.len() > 1000, "the cell drew only {}", enc_px.len());
        assert!(
            e.render_overlay_tile(t.z, t.x, t.y, ColourMode::Day)
                .unwrap()
                .is_none()
        );
        // Add an overlay pack and rescan.
        let path = f.charts.join("sea.mbtiles");
        write_pack(&path, t, OVER);
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("INSERT INTO metadata VALUES ('type', 'overlay')", [])
            .unwrap();
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.is_empty(), "{errs:?}");
        // A pack the user added shows.
        assert!(e.overlay_packs_on());
        // Not in the chart tile ...
        let under = decode(&e.render_tile(t.z, t.x, t.y, ColourMode::Day).unwrap());
        assert!(under.pixels().all(|p| p.0 != OVER));
        // ... but over the ENC where both have data.
        let after = render(&e);
        for &(x, y) in &enc_px {
            assert_eq!(after.get_pixel(x, y).0, OVER, "({x},{y})");
        }
    }

    /// An ENC, a KAP, a pack and a Settings-hidden KAP at one point.
    fn charts_here_fixture() -> (Fx, Engine) {
        let f = fixture((0.0, 5.0));
        let tb = tile_bounds(enc_tile_z15());
        let around = Bounds {
            south: tb.south - 0.05,
            west: tb.west - 0.05,
            north: tb.north + 0.05,
            east: tb.east + 0.05,
        };
        solid_kap(&f.charts.join("coarse.kap"), around, 50_000);
        solid_kap(&f.charts.join("hid.kap"), around, 100_000);
        write_pack(
            &f.charts.join("sea.mbtiles"),
            enc_tile_z15(),
            [255, 0, 255, 255],
        );
        let e = open_fx(&f);
        e.set_chart_hidden(&f.charts.join("hid.kap"), true).unwrap();
        (f, e)
    }

    fn here_at(z: u8) -> ViewArea {
        let centre = LatLon {
            lat: 40.03,
            lon: -73.98,
        };
        ViewArea {
            centre,
            bounds: tile_bounds(tile_at(centre, z)),
            z,
        }
    }

    /// File name and state of each listed chart, in list order.
    fn listed(e: &Engine, z: u8) -> Vec<(String, ChartHereState)> {
        e.charts_here(here_at(z))
            .into_iter()
            .map(|c| {
                (
                    c.info
                        .path
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    c.state,
                )
            })
            .collect()
    }

    #[test]
    fn charts_here_states_and_order() {
        use ChartHereState::*;
        let (f, e) = charts_here_fixture();
        let s = |n: &str, st| (n.to_string(), st);
        // Most detailed first. At z15 the pack, the ENC and the KAP draw.
        assert_eq!(
            listed(&e, 15),
            [
                s("sea.mbtiles", On),
                s("DH5TEST1.000", On),
                s("coarse.kap", On),
                s("hid.kap", HiddenInSettings),
            ]
        );
        // Zoomed far out, only the KAP is picked: the others are listed
        // (they cover the point) but not drawn at this zoom.
        assert_eq!(
            listed(&e, 11),
            [
                s("sea.mbtiles", NotDrawnAtThisZoom),
                s("DH5TEST1.000", NotDrawnAtThisZoom),
                s("coarse.kap", On),
                s("hid.kap", HiddenInSettings),
            ]
        );
        // Off beats the zoom; Settings beats off.
        let path = |n: &str| {
            e.charts()
                .into_iter()
                .find(|c| c.path.file_name().is_some_and(|f| f == n))
                .unwrap()
                .path
        };
        let at = here_at(15).centre;
        e.set_chart_on(&path("sea.mbtiles"), false, at).unwrap();
        e.set_chart_on(&path("DH5TEST1.000"), false, at).unwrap();
        e.set_chart_on(&path("hid.kap"), false, at).unwrap();
        // The KAP is now the only chart on here.
        assert_eq!(
            listed(&e, 15),
            [
                s("sea.mbtiles", Off),
                s("DH5TEST1.000", Off),
                s("coarse.kap", OnlyChartHere),
                s("hid.kap", HiddenInSettings),
            ]
        );
        assert_eq!(
            listed(&e, 11)[0],
            s("sea.mbtiles", Off),
            "off beats not drawn"
        );
        assert!(matches!(
            e.set_chart_on(&path("coarse.kap"), false, at),
            Err(EngineError::InvalidInput(m)) if m == "only chart here"
        ));
        e.set_folder_on(&f.charts, true, at).unwrap();
        assert!(listed(&e, 15).iter().all(|(_, st)| *st != Off));
    }

    #[test]
    fn switched_off_chart_stays_off_when_it_comes_back() {
        let (f, e) = charts_here_fixture();
        let at = here_at(15).centre;
        let pack = f.charts.join("sea.mbtiles");
        e.set_chart_on(&pack, false, at).unwrap();
        assert!(e.any_chart_switched());
        std::fs::remove_file(&pack).unwrap();
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.is_empty(), "{errs:?}");
        // Not in the catalog: not counted.
        assert!(!e.any_chart_switched());
        // A card pulled and put back: the choice is kept with the path.
        write_pack(&pack, enc_tile_z15(), [255, 0, 255, 255]);
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.is_empty(), "{errs:?}");
        assert!(e.any_chart_switched());
        assert!(
            listed(&e, 15)
                .iter()
                .any(|(n, st)| n == "sea.mbtiles" && *st == ChartHereState::Off)
        );
    }

    /// A KAP under the whole tile, and a coarser KAP over it, each of a
    /// different scale: `fine` 1:10 000, `coarse` 1:50 000.
    fn two_kaps() -> (Fx, Engine) {
        let f = fixture((0.0, 5.0));
        // Only the two KAPs: no cell among them.
        std::fs::remove_file(f.charts.join("DH5TEST1.000")).unwrap();
        let tb = tile_bounds(enc_tile_z15());
        let around = Bounds {
            south: tb.south - 0.2,
            west: tb.west - 0.2,
            north: tb.north + 0.2,
            east: tb.east + 0.2,
        };
        solid_kap(&f.charts.join("fine.kap"), around, 10_000);
        solid_kap(&f.charts.join("coarse.kap"), around, 50_000);
        let e = open_fx(&f);
        (f, e)
    }

    /// Like `listed`, but with the centre over no chart, so no chart is
    /// "only chart here" and the rows come from the tiles alone.
    fn listed_by_tiles(e: &Engine, z: u8) -> Vec<(String, ChartHereState)> {
        let view = ViewArea {
            centre: LatLon { lat: 0.0, lon: 0.0 },
            ..here_at(z)
        };
        e.charts_here(view)
            .into_iter()
            .map(|c| {
                (
                    c.info
                        .path
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    c.state,
                )
            })
            .collect()
    }

    #[test]
    fn switched_off_coarse_kap_lets_fine_kap_show_as_on() {
        use ChartHereState::*;
        let (f, e) = two_kaps();
        let s = |n: &str, st| (n.to_string(), st);
        let off = LatLon { lat: 0.0, lon: 0.0 };
        // Zoomed out, the coarse KAP holds the view; the fine one is too
        // small to draw (it is listed because the coarse one is not alone).
        let before = listed_by_tiles(&e, 12);
        assert!(before.contains(&s("coarse.kap", On)), "{before:?}");
        assert!(
            !before.contains(&s("fine.kap", On)),
            "the fine KAP is not drawn: {before:?}"
        );
        // With the coarse one off, nothing coarser limits the fine one: the
        // renderer draws it, so it is On.
        e.set_chart_on(&f.charts.join("coarse.kap"), false, off)
            .unwrap();
        assert_eq!(
            listed_by_tiles(&e, 12),
            [s("fine.kap", On), s("coarse.kap", Off)]
        );
        assert!(centre_is_kap(&e, tile_at(here_at(12).centre, 12)));
    }

    #[test]
    fn switched_off_fine_kap_lets_coarse_kap_show_as_on() {
        use ChartHereState::*;
        let (f, e) = two_kaps();
        let s = |n: &str, st| (n.to_string(), st);
        let off = LatLon { lat: 0.0, lon: 0.0 };
        // Zoomed far in, both draw (the fine one on top).
        assert_eq!(
            listed_by_tiles(&e, 18),
            [s("fine.kap", On), s("coarse.kap", On)]
        );
        e.set_chart_on(&f.charts.join("fine.kap"), false, off)
            .unwrap();
        assert_eq!(
            listed_by_tiles(&e, 18),
            [s("fine.kap", Off), s("coarse.kap", On)]
        );
    }

    #[test]
    fn on_top_pack_switched_off_stays_off_when_it_comes_back() {
        let f = fixture((0.0, 5.0));
        let e = open_fx(&f);
        let t = enc_tile();
        let path = f.charts.join("sea.mbtiles");
        let put = || {
            write_pack(&path, t, [255, 0, 255, 255]);
            rusqlite::Connection::open(&path)
                .unwrap()
                .execute("INSERT INTO metadata VALUES ('type', 'overlay')", [])
                .unwrap();
        };
        let at = LatLon {
            lat: 40.03,
            lon: -73.98,
        };
        put();
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        assert!(e.overlay_packs_on());
        e.set_chart_on(&path, false, at).unwrap();
        assert!(!e.overlay_packs_on());
        // A card pulled and put back: the choice is kept with the path.
        std::fs::remove_file(&path).unwrap();
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        put();
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        assert!(!e.overlay_packs_on());
    }

    #[test]
    fn switched_off_enc_cell_not_in_the_vector_layer_and_back() {
        let (f, e) = fixture_over_kap();
        let t = enc_tile();
        let cell = f.charts.join("DH5TEST1.000");
        let at = LatLon {
            lat: 40.03,
            lon: -73.98,
        };
        assert!(tile_bytes(&e, t).is_some(), "the cell draws to begin with");
        // The KAP under it stays on, so the cell may go off.
        e.set_chart_on(&cell, false, at).unwrap();
        assert!(tile_bytes(&e, t).is_none(), "the switched-off cell drew");
        e.set_chart_on(&cell, true, at).unwrap();
        assert!(tile_bytes(&e, t).is_some(), "the cell did not come back");
    }

    #[test]
    fn prepared_cells_kept_in_data_dir_across_restart() {
        let f = fixture((0.0, 5.0));
        let prepared = f.root.join("data").join("prepared");
        let first;
        {
            let e = open_fx(&f);
            assert!(tile_bytes(&e, enc_tile()).is_some());
            first = prepared_files(&prepared);
            assert_eq!(first.len(), 1, "one .dpc in {}", prepared.display());
        }
        // Mark the .dpc with an old time: a rewrite would move it.
        let old = SystemTime::UNIX_EPOCH + StdDuration::from_secs(1_000_000_000);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&first[0])
            .unwrap()
            .set_modified(old)
            .unwrap();
        let e = open_fx(&f);
        assert!(tile_bytes(&e, enc_tile()).is_some());
        assert_eq!(prepared_files(&prepared), first);
        let mtime = std::fs::metadata(&first[0]).unwrap().modified().unwrap();
        assert_eq!(mtime, old, "the prepared cell was reused, not rewritten");
    }

    #[test]
    fn cached_vector_tile_rebuilt_after_rescan_adds_finer_kap() {
        let f = fixture((0.0, 5.0));
        let e = open_fx(&f);
        let t = enc_tile();
        let clip_outs = |b: &[u8]| {
            DrawList::decode(b)
                .unwrap()
                .items
                .iter()
                .filter(|i| matches!(i, DrawItem::ClipOut { .. }))
                .count()
        };
        let before = tile_bytes(&e, t).unwrap();
        assert_eq!(clip_outs(&before), 0);
        // A KAP more detailed than the cell over the tile's west half.
        let tb = tile_bounds(t);
        solid_kap(
            &f.charts.join("finer.kap"),
            Bounds {
                south: tb.south - 0.01,
                west: tb.west - 0.01,
                north: tb.north + 0.01,
                east: (tb.west + tb.east) / 2.0,
            },
            10_000,
        );
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        let after = tile_bytes(&e, t).unwrap();
        assert_ne!(before, after);
        assert!(clip_outs(&after) > 0, "the finer KAP cuts the cell");
    }

    /// `fixture`, plus a one-colour KAP coarser than the cell under the
    /// whole of `enc_tile_z15()`, opened with no prepared cell kept in
    /// memory (every tile loads its cells again).
    fn fixture_over_kap() -> (Fx, Engine) {
        let f = fixture((0.0, 5.0));
        let tb = tile_bounds(enc_tile_z15());
        solid_kap(
            &f.charts.join("coarse.kap"),
            Bounds {
                south: tb.south - 0.05,
                west: tb.west - 0.05,
                north: tb.north + 0.05,
                east: tb.east + 0.05,
            },
            50_000,
        );
        let mut cfg = config(&f.root, &f.clock);
        cfg.prepared_cache_bytes = Some(0);
        let e = open(cfg);
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.is_empty(), "{errs:?}");
        (f, e)
    }

    /// A z15 tile over the cell, where the quilt draws both the cell and
    /// a 1:50 000 KAP under it.
    fn enc_tile_z15() -> TileId {
        tile_at(
            LatLon {
                lat: 40.03,
                lon: -73.98,
            },
            15,
        )
    }

    fn centre_is_kap(e: &Engine, t: TileId) -> bool {
        let png = e.render_tile(t.z, t.x, t.y, ColourMode::Day).unwrap();
        let p = decode(&png).get_pixel(128, 128).0;
        // The KAP's colour (200, 20, 20), as drawn in Day.
        p[0] > 150 && p[1] < 60 && p[2] < 60
    }

    #[test]
    fn vector_chart_that_fails_to_load_is_reported_not_a_hole() {
        let (f, e) = fixture_over_kap();
        let t = enc_tile_z15();
        // The cell draws, and the KAP is cut under it.
        assert!(tile_bytes(&e, t).is_some());
        assert!(!centre_is_kap(&e, t), "the KAP is cut under the cell");
        assert!(e.chart_errors().is_empty());
        // The card is pulled: the cell and its prepared copy are gone.
        let cell = f.charts.join("DH5TEST1.000");
        std::fs::remove_file(&cell).unwrap();
        for p in prepared_files(&f.root.join("data").join("prepared")) {
            std::fs::remove_file(p).unwrap();
        }
        let rx = e.subscribe();
        // A tile not yet cached, so the cell must be loaded again.
        let n = tile_at(
            LatLon {
                lat: 40.08,
                lon: -73.92,
            },
            15,
        );
        assert_ne!(n, t);
        let first = tile_bytes(&e, n);
        assert!(first.is_none(), "the only cell is gone: nothing to draw");
        // Named in the chart errors.
        let errors = e.chart_errors();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].0, cell);
        assert!(errors[0].1.contains("DH5TEST1"), "{errors:?}");
        // The list built without the cell was not cached.
        assert_eq!(e.cached_vector_tiles(), 0);
        // The KAP shows where the cell was, instead of open sea, and the
        // cell's old list is gone too.
        assert!(centre_is_kap(&e, t), "the KAP is no longer cut");
        assert!(tile_bytes(&e, t).is_none());
        // More tiles over the cell: no second error, no second event.
        let _ = tile_bytes(&e, n);
        let _ = tile_bytes(&e, t);
        assert_eq!(e.chart_errors().len(), 1);
        let changed = drain(&rx)
            .into_iter()
            .filter(|ev| *ev == EngineEvent::ChartsChanged)
            .count();
        assert_eq!(changed, 1, "one ChartsChanged for the newly failed cell");
        // The file is gone, so a rescan drops the failure with the chart.
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.iter().all(|(p, _)| *p != cell), "{errs:?}");
        assert!(e.chart_errors().iter().all(|(p, _)| *p != cell));
    }

    #[test]
    fn a_vector_chart_found_bad_drawing_stays_listed_after_a_rescan() {
        let (f, e) = fixture_over_kap();
        let t = enc_tile_z15();
        let cell = f.charts.join("DH5TEST1.000");
        let good = std::fs::read(&cell).unwrap();
        // Damaged with its size and time kept: only drawing finds it.
        let old = std::fs::metadata(&cell).unwrap().modified().unwrap();
        std::fs::write(&cell, vec![b'x'; good.len()]).unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&cell).unwrap();
        file.set_modified(old).unwrap();
        drop(file);
        for p in prepared_files(&f.root.join("data").join("prepared")) {
            std::fs::remove_file(p).unwrap();
        }
        assert!(tile_bytes(&e, t).is_none());
        let errors = e.chart_errors();
        assert_eq!(errors.len(), 1, "{errors:?}");

        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.iter().any(|(p, _)| *p == cell), "{errs:?}");
        assert!(tile_bytes(&e, t).is_none());
        let errors = e.chart_errors();
        assert_eq!(errors.len(), 1, "no second line: {errors:?}");
        assert!(centre_is_kap(&e, t), "still not cut under it");

        // Put right: gone, and the cell draws.
        std::fs::write(&cell, &good).unwrap();
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.is_empty(), "{errs:?}");
        assert!(e.chart_errors().is_empty(), "{:?}", e.chart_errors());
        assert!(tile_bytes(&e, t).is_some());
    }

    #[test]
    fn corrupt_prepared_copy_reloads_from_the_cell() {
        let (f, e) = fixture_over_kap();
        let t = enc_tile_z15();
        assert!(tile_bytes(&e, t).is_some());
        let dpc = prepared_files(&f.root.join("data").join("prepared"));
        assert_eq!(dpc.len(), 1);
        std::fs::write(&dpc[0], b"not a prepared cell").unwrap();
        // A new tile, so the cell is loaded again (nothing is kept).
        let n = tile_at(
            LatLon {
                lat: 40.08,
                lon: -73.92,
            },
            15,
        );
        assert!(tile_bytes(&e, n).is_some());
        assert!(e.chart_errors().is_empty());
        assert!(!centre_is_kap(&e, t));
        // The prepared copy was written again.
        assert_ne!(std::fs::read(&dpc[0]).unwrap(), b"not a prepared cell");
    }

    #[test]
    fn s52_colours_atlas_and_symbols() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let e = open(config(dir.path(), &clock));
        let lib = dhruva_s52::Library::builtin();
        for mode in [ColourMode::Day, ColourMode::Dusk, ColourMode::Night] {
            let colours = e.s52_colours(mode);
            assert_eq!(colours.len(), lib.colour_tokens().len());
            for (i, t) in lib.colour_tokens().iter().enumerate() {
                assert_eq!(colours[i], lib.colour(t, mode), "{t}");
            }
            assert_eq!(e.s52_atlas(mode), lib.atlas_png(mode));
        }
        let symbols = e.s52_symbols();
        assert_eq!(symbols.len(), lib.symbols().len());
        for (s, d) in symbols.iter().zip(lib.symbols()) {
            assert_eq!(*s, (d.id, d.atlas_rect, d.pivot, d.size_mm));
        }
        // A raster symbol is its bitmap at one logical pixel (1/96 inch) a
        // pixel (ruling R30).
        let d = lib.symbol("BOYLAT13").unwrap();
        let (_, rect, _, size_mm) = symbols[usize::from(d.id)];
        assert!(rect[2] > 0);
        assert!((size_mm[0] - f32::from(rect[2]) * 25.4 / 96.0).abs() < 1e-4);
        assert!((size_mm[1] - f32::from(rect[3]) * 25.4 / 96.0).abs() < 1e-4);
    }

    #[test]
    fn rescan_prunes_prepared() {
        let f = fixture((0.0, 5.0));
        let prepared = f.root.join("data").join("prepared");
        let e = open_fx(&f);
        assert_eq!(prepared_files(&prepared).len(), 1);
        let empty = f.root.join("empty");
        std::fs::create_dir(&empty).unwrap();
        let errs = e.set_chart_dirs(vec![empty]);
        assert!(errs.is_empty(), "{errs:?}");
        assert!(prepared_files(&prepared).is_empty());
    }

    #[test]
    fn first_scan_prunes_prepared() {
        let f = fixture((0.0, 5.0));
        let prepared = f.root.join("data").join("prepared");
        drop(open_fx(&f));
        // A prepared cell no chart uses any more.
        let orphan = prepared.join("0123456789abcdef.dpc");
        std::fs::write(&orphan, b"old").unwrap();
        let e = open_fx(&f);
        assert_eq!(enc_charts(&e), 1);
        assert!(!orphan.exists());
        assert_eq!(prepared_files(&prepared).len(), 1);
    }

    #[test]
    fn incomplete_scan_does_not_prune() {
        let f = fixture((0.0, 5.0));
        let prepared = f.root.join("data").join("prepared");
        let e = open_fx(&f);
        let before = prepared_files(&prepared);
        assert_eq!(before.len(), 1);
        // A chart folder that cannot be read (a card not mounted): its
        // cells may come back, so their prepared copies stay.
        let errs = e.set_chart_dirs(vec![f.root.join("not-mounted")]);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(enc_charts(&e), 0);
        assert_eq!(prepared_files(&prepared), before);
    }

    #[test]
    fn update_issue_in_chart_errors() {
        let f = fixture((0.0, 5.0));
        let bad = f.charts.join("DH5TEST1.001");
        std::fs::write(&bad, b"not an update file").unwrap();
        let e = open(config(&f.root, &f.clock));
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].0, bad);
        assert!(errs[0].1.contains("may be out of date"), "{}", errs[0].1);
        assert_eq!(e.chart_errors(), errs);
        // The cell is still listed and drawn.
        assert_eq!(enc_charts(&e), 1);
        assert!(tile_bytes(&e, enc_tile()).is_some());
    }

    /// The chart errors with an empty update `.001` of `edition` beside
    /// the cell.
    fn errors_with_update(edition: u32) -> Vec<(PathBuf, String)> {
        let f = fixture((0.0, 5.0));
        crate::s57_writer::write_update(
            &f.charts.join("DH5TEST1.001"),
            &crate::s57_writer::UpdateSpec {
                name: "DH5TEST1".into(),
                edition,
                update: 1,
                records: Vec::new(),
            },
        );
        let e = open(config(&f.root, &f.clock));
        e.set_chart_dirs(vec![f.charts.clone()])
    }

    #[test]
    fn ignored_update_not_called_corrupt() {
        let errs = errors_with_update(6);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(errs[0].0.ends_with("DH5TEST1.001"));
        let text = &errs[0].1;
        assert!(
            text.starts_with("update file ignored: DH5TEST1.001: "),
            "{text}"
        );
        assert!(!text.contains("corrupt"), "{text}");
    }

    #[test]
    fn cancelled_cell_not_called_corrupt() {
        let errs = errors_with_update(0);
        assert_eq!(errs.len(), 1, "{errs:?}");
        let text = &errs[0].1;
        assert!(
            text.starts_with("chart cancelled: DH5TEST1.001: "),
            "{text}"
        );
        assert!(!text.contains("corrupt"), "{text}");
    }

    // Objects under a point (`objects_at`).

    use crate::s57_writer::{BOYLAT_RCID, BUOY, SOUNDINGS, UpdateRecord, UpdateSpec, write_update};
    use dhruva_engine::{ChartObject, ObjectsAt, Prim};

    /// Attribute code of TXTDSC.
    const TXTDSC: u16 = 158;

    fn objects(e: &Engine, lat: f64, lon: f64, zoom: f64) -> ObjectsAt {
        e.objects_at(LatLon { lat, lon }, zoom, 16.0, LOGICAL_PX_PER_MM)
            .unwrap()
    }

    fn buoy_of(o: &ObjectsAt) -> &ChartObject {
        o.objects
            .iter()
            .find(|o| o.class == "BOYLAT")
            .unwrap_or_else(|| panic!("no buoy in {o:?}"))
    }

    #[test]
    fn objects_at_lists_buoy_with_decoded_colour() {
        let f = fixture((0.0, 5.0));
        let e = open_fx(&f);
        // The buoy has SCAMIN 22 000: shown at zoom 17.
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert!(o.on_object, "a buoy is drawn: {o:?}");
        let buoy = buoy_of(&o);
        assert_eq!(buoy.class_name, "Buoy, lateral");
        assert_eq!(buoy.prim, Prim::Point);
        // Only a national name (NOBJNM): no OBJNAM.
        assert_eq!(buoy.name, None);
        let colour = buoy
            .attributes
            .iter()
            .find(|a| a.acronym == "COLOUR")
            .expect("COLOUR listed");
        assert_eq!(colour.name, "Colour");
        assert_eq!(colour.value, "red");
        // By acronym.
        let acronyms: Vec<&str> = buoy.attributes.iter().map(|a| a.acronym.as_str()).collect();
        let mut sorted = acronyms.clone();
        sorted.sort();
        assert_eq!(acronyms, sorted);
        assert_eq!(buoy.text, None);
        let cell = o.cell.as_ref().expect("cell summary");
        assert_eq!(cell.name, "DH5TEST1");
        assert_eq!(cell.edition, 7);
        assert_eq!(cell.update, 0);
        assert_eq!(cell.scale, Some(22_000));
        assert_eq!(cell.warning, None);
        // The depth area under it is listed too, after the points.
        assert!(o.objects.iter().any(|o| o.class == "DEPARE"), "{o:?}");
        // Hidden at zoom 13 (SCAMIN), as on the chart.
        let far_out = objects(&e, BUOY.0, BUOY.1, 13.0);
        assert!(far_out.objects.iter().all(|o| o.class != "BOYLAT"));
    }

    #[test]
    fn objects_at_joins_a_buoys_light_and_depth() {
        let f = fixture((0.0, 5.0));
        let e = open_fx(&f);
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert!(buoy_of(&o).light_lines.is_empty(), "unlit: {o:?}");
        assert_eq!(buoy_of(&o).kind, "Red buoy");
        // LIGHTS (object class 75) on a node of its own at the buoy's place:
        // LITCHR, COLOUR, SIGPER, VALNMR.
        write_update(
            &f.charts.join("DH5TEST1.001"),
            &UpdateSpec {
                name: "DH5TEST1".into(),
                edition: 7,
                update: 1,
                records: vec![UpdateRecord::InsertPoint {
                    rcid: 100,
                    objl: 75,
                    attrs: vec![
                        (107, "2".into()),
                        (75, "3".into()),
                        (142, "4".into()),
                        (178, "4".into()),
                    ],
                    at: BUOY,
                }],
            },
        );
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert_eq!(buoy_of(&o).light_lines, ["Fl R 4s 4M"], "{o:?}");
        let main = &o.objects[o.main.expect("a main object")];
        assert_eq!(main.class, "BOYLAT");
        let area = o.objects.iter().find(|o| o.class == "DEPARE").unwrap();
        assert!(area.depth_min_m.is_some());
        let depth = o.depth.expect("a depth");
        assert_eq!(Some(depth.min_m), area.depth_min_m);
        assert_eq!(depth.max_m, area.depth_max_m);
    }

    #[test]
    fn objects_at_normalises_longitude() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let charts = dir.path().join("charts");
        std::fs::create_dir_all(&charts).unwrap();
        write_cell(
            &charts.join("DH5TEST1.000"),
            CellSpec {
                shift_deg: (-57.0, 253.95),
                ..CellSpec::default()
            },
        );
        let e = open(config(dir.path(), &clock));
        let errs = e.set_chart_dirs(vec![charts]);
        assert!(errs.is_empty(), "{errs:?}");
        let west = objects(&e, -16.95, -179.97, 14.0);
        let east = objects(&e, -16.95, 180.03, 14.0);
        let name = |o: &ObjectsAt| o.cell.as_ref().map(|c| c.name.clone());
        assert_eq!(name(&west).as_deref(), Some("DH5TEST1"), "{west:?}");
        assert!(west.objects.iter().any(|o| o.class == "DEPARE"), "{west:?}");
        assert_eq!(name(&east), name(&west));
        assert_eq!(east.objects, west.objects);
        for lon in [540.03, -539.97] {
            let far = objects(&e, -16.95, lon, 14.0);
            assert_eq!(name(&far), name(&west), "lon {lon}: {far:?}");
            assert_eq!(far.objects, west.objects, "lon {lon}");
        }
    }

    #[test]
    fn objects_at_whole_turn_away_finds_west_cell() {
        // A cell wholly west of 180 deg (-179.9 .. -179.8). Longitude 540.15
        // is the same place, but unnormalised it falls in the last tile
        // column, east of 180, where this cell is not.
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let charts = dir.path().join("charts");
        std::fs::create_dir_all(&charts).unwrap();
        write_cell(
            &charts.join("DH5TEST1.000"),
            CellSpec {
                shift_deg: (-57.0, -105.9),
                ..CellSpec::default()
            },
        );
        let e = open(config(dir.path(), &clock));
        let errs = e.set_chart_dirs(vec![charts]);
        assert!(errs.is_empty(), "{errs:?}");
        let home = objects(&e, -16.95, -179.85, 14.0);
        assert!(home.cell.is_some(), "{home:?}");
        for lon in [540.15, -539.85] {
            let far = objects(&e, -16.95, lon, 14.0);
            assert_eq!(far.cell, home.cell, "lon {lon}");
            assert_eq!(far.objects, home.objects, "lon {lon}");
        }
    }

    #[test]
    fn objects_at_cell_without_scale_has_none() {
        // A cell with no compilation scale (CSCL 0) is drawn as the
        // smallest scale, but its scale is not known: not 1:100000000.
        let f = fixture((0.0, 5.0));
        write_cell(
            &f.charts.join("DH5TEST1.000"),
            CellSpec {
                compilation_scale: 0,
                ..CellSpec::default()
            },
        );
        let e = open_fx(&f);
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert_eq!(o.cell.expect("cell summary").scale, None);
    }

    #[test]
    fn objects_at_empty_without_enc() {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let e = open(config(dir.path(), &clock));
        let empty = ObjectsAt {
            cell: None,
            objects: Vec::new(),
            areas: Vec::new(),
            main: None,
            on_object: false,
            depth: None,
        };
        assert_eq!(objects(&e, BUOY.0, BUOY.1, 17.0), empty);
        // Away from the cell, also with one.
        let f = fixture((0.0, 5.0));
        let e = open_fx(&f);
        assert_eq!(objects(&e, 10.0, 10.0, 17.0), empty);
        // Odd input finds nothing and never fails.
        assert_eq!(objects(&e, f64::NAN, BUOY.1, 17.0), empty);
        assert_eq!(objects(&e, BUOY.0, BUOY.1, f64::INFINITY), empty);
        assert_eq!(objects(&e, 90.0, 180.0, 30.0), empty);
    }

    #[test]
    fn objects_at_reports_out_of_date_cell() {
        let f = fixture((0.0, 5.0));
        std::fs::write(f.charts.join("DH5TEST1.001"), b"not an update file").unwrap();
        let e = open(config(&f.root, &f.clock));
        assert_eq!(e.set_chart_dirs(vec![f.charts.clone()]).len(), 1);
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        buoy_of(&o);
        assert_eq!(
            o.cell.unwrap().warning.as_deref(),
            Some("Some updates could not be applied; this chart may be out of date.")
        );
    }

    /// The cell's warning in `objects_at` with `update` (edition `edition`)
    /// beside it as DH5TEST1.001.
    fn warning_with_update(edition: u32) -> Option<String> {
        let f = fixture((0.0, 5.0));
        write_update(
            &f.charts.join("DH5TEST1.001"),
            &UpdateSpec {
                name: "DH5TEST1".into(),
                edition,
                update: 1,
                records: Vec::new(),
            },
        );
        let e = open(config(&f.root, &f.clock));
        // Listed in the chart errors either way.
        assert_eq!(e.set_chart_dirs(vec![f.charts.clone()]).len(), 1);
        objects(&e, BUOY.0, BUOY.1, 17.0).cell.unwrap().warning
    }

    #[test]
    fn objects_at_no_warning_for_ignored_update() {
        // A leftover update of another edition is harmless.
        assert_eq!(warning_with_update(6), None);
    }

    #[test]
    fn objects_at_warns_of_cancelled_cell() {
        assert_eq!(
            warning_with_update(0).as_deref(),
            Some("This chart has been cancelled by its producer and should not be used.")
        );
    }

    #[test]
    fn objects_at_reads_txtdsc() {
        let f = fixture((0.0, 5.0));
        let set_txtdsc = |update: u32, rver: u16, value: &str| {
            write_update(
                &f.charts.join(format!("DH5TEST1.{update:03}")),
                &UpdateSpec {
                    name: "DH5TEST1".into(),
                    edition: 7,
                    update,
                    records: vec![UpdateRecord::ModifyAttrs {
                        rcid: BOYLAT_RCID,
                        rver,
                        set: vec![(TXTDSC, value.into())],
                    }],
                },
            );
        };
        set_txtdsc(1, 2, "DH5NOTE.TXT");
        std::fs::write(f.charts.join("DH5NOTE.TXT"), "Lit at night.\n").unwrap();
        let e = open_fx(&f);
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        let buoy = buoy_of(&o);
        assert_eq!(buoy.text.as_deref(), Some("Lit at night.\n"));
        let txtdsc = buoy.attributes.iter().find(|a| a.acronym == "TXTDSC");
        assert_eq!(txtdsc.unwrap().value, "DH5NOTE.TXT");

        // A long file: its first 16 KiB, read lossily.
        let mut long = vec![b'a'; 20 * 1024];
        long[0] = 0xff;
        std::fs::write(f.charts.join("DH5LONG.TXT"), &long).unwrap();
        set_txtdsc(2, 3, "DH5LONG.TXT");
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        let text = buoy_of(&o).text.clone().expect("text");
        assert!(text.starts_with('\u{fffd}'), "{:?}", &text[..8]);
        assert_eq!(text.chars().count(), 16 * 1024);

        // A name with a path in it is read from the cell's folder only.
        let outside = f.root.join("DH5OUT.TXT");
        std::fs::write(&outside, "outside").unwrap();
        std::fs::write(f.charts.join("DH5OUT.TXT"), "inside").unwrap();
        set_txtdsc(3, 4, r"..\DH5OUT.TXT");
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert_eq!(buoy_of(&o).text.as_deref(), Some("inside"));

        set_txtdsc(4, 5, "../DH5OUT.TXT");
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert_eq!(buoy_of(&o).text.as_deref(), Some("inside"));

        // A missing file: no text.
        set_txtdsc(5, 6, "DH5NONE.TXT");
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert_eq!(buoy_of(&o).text, None);
    }

    #[test]
    fn objects_at_skips_fifo_text_file() {
        // A FIFO named as the TXTDSC file, in the same case or another:
        // opening it would block the tap for good.
        for fifo_name in ["DH5NOTE.TXT", "dh5note.txt"] {
            let f = fixture((0.0, 5.0));
            write_update(
                &f.charts.join("DH5TEST1.001"),
                &UpdateSpec {
                    name: "DH5TEST1".into(),
                    edition: 7,
                    update: 1,
                    records: vec![UpdateRecord::ModifyAttrs {
                        rcid: BOYLAT_RCID,
                        rver: 2,
                        set: vec![(TXTDSC, "DH5NOTE.TXT".into())],
                    }],
                },
            );
            let fifo = f.charts.join(fifo_name);
            match std::process::Command::new("mkfifo").arg(&fifo).status() {
                Ok(s) => assert!(s.success()),
                Err(_) => {
                    eprintln!("mkfifo not found: skipped");
                    return;
                }
            }
            let e = std::sync::Arc::new(open_fx(&f));
            let (tx, rx) = std::sync::mpsc::channel();
            let worker = std::sync::Arc::clone(&e);
            std::thread::spawn(move || {
                let o = objects(&worker, BUOY.0, BUOY.1, 17.0);
                let _ = tx.send(buoy_of(&o).text.clone());
            });
            match rx.recv_timeout(std::time::Duration::from_secs(20)) {
                Ok(text) => assert_eq!(text, None, "{fifo_name}"),
                Err(_) => {
                    // Let the blocked reader go before failing.
                    drop(std::fs::OpenOptions::new().write(true).open(&fifo));
                    panic!("objects_at blocked on the FIFO {fifo_name}");
                }
            }
        }
    }

    #[test]
    fn objects_at_reads_txtdsc_any_case() {
        let f = fixture((0.0, 5.0));
        let set_txtdsc = |update: u32, rver: u16, value: &str| {
            write_update(
                &f.charts.join(format!("DH5TEST1.{update:03}")),
                &UpdateSpec {
                    name: "DH5TEST1".into(),
                    edition: 7,
                    update,
                    records: vec![UpdateRecord::ModifyAttrs {
                        rcid: BOYLAT_RCID,
                        rver,
                        set: vec![(TXTDSC, value.into())],
                    }],
                },
            );
        };
        // The chart names the file in capitals; the copy is in lower case.
        set_txtdsc(1, 2, "DH5NOTE.TXT");
        std::fs::write(f.charts.join("dh5note.txt"), "lower").unwrap();
        let e = open_fx(&f);
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert_eq!(buoy_of(&o).text.as_deref(), Some("lower"));

        // An exact match wins over one in another case.
        std::fs::write(f.charts.join("DH5NOTE.TXT"), "exact").unwrap();
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert_eq!(buoy_of(&o).text.as_deref(), Some("exact"));

        // No exact match and two in other cases: which is meant is not
        // known, so none is read.
        set_txtdsc(2, 3, "Dh5Two.Txt");
        std::fs::write(f.charts.join("dh5two.txt"), "a").unwrap();
        std::fs::write(f.charts.join("DH5TWO.TXT"), "b").unwrap();
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert_eq!(buoy_of(&o).text, None);
    }

    #[test]
    fn objects_at_lists_sounding_depth() {
        let f = fixture((0.0, 5.0));
        let e = open_fx(&f);
        // Soundings are in the Other category.
        e.set_s52_settings(S52Settings {
            category: DisplayCategory::Other,
            ..e.s52_settings()
        })
        .unwrap();
        let (lat, lon, _) = SOUNDINGS[1];
        let o = objects(&e, lat, lon, 17.0);
        let sounding = o
            .objects
            .iter()
            .find(|o| o.class == "SOUNDG")
            .unwrap_or_else(|| panic!("no sounding in {o:?}"));
        let valsou = sounding
            .attributes
            .iter()
            .find(|a| a.acronym == "VALSOU")
            .expect("VALSOU listed");
        assert_eq!(valsou.name, "Value of sounding");
        assert_eq!(valsou.value, "7.5 m");
        assert_eq!(sounding.sounding_m, Some(7.5));
    }

    #[test]
    fn objects_at_reports_a_cell_that_fails_to_load() {
        let f = fixture((0.0, 5.0));
        // No cell kept in memory, so it is loaded again for each pick.
        let mut cfg = config(&f.root, &f.clock);
        cfg.prepared_cache_bytes = Some(0);
        let e = open(cfg);
        assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
        buoy_of(&objects(&e, BUOY.0, BUOY.1, 17.0));
        let rx = e.subscribe();
        // The card is pulled: the cell and its prepared copy are gone.
        std::fs::remove_file(f.charts.join("DH5TEST1.000")).unwrap();
        for p in prepared_files(&f.root.join("data").join("prepared")) {
            std::fs::remove_file(p).unwrap();
        }
        let o = objects(&e, BUOY.0, BUOY.1, 17.0);
        assert_eq!(o.cell, None);
        assert!(o.objects.is_empty());
        assert!(
            e.chart_errors()
                .iter()
                .any(|(p, _)| p == &f.charts.join("DH5TEST1.000")),
            "{:?}",
            e.chart_errors()
        );
        assert!(drain(&rx).contains(&EngineEvent::ChartsChanged));
    }
}

#[test]
fn track_reads_run_beside_fixes() {
    // `list_tracks` and `get_track` use the second connection, not `core`:
    // they finish while fixes are pushed and a track is recorded.
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = Arc::new(open(config(dir.path(), &clock)));
    let id = e.start_track("busy").unwrap();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reader = {
        let (e, stop) = (e.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut reads = 0;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) || reads < 20 {
                let list = e.list_tracks().unwrap();
                assert_eq!(list.len(), 1);
                e.get_track(id).unwrap();
                reads += 1;
            }
            reads
        })
    };
    let mut pos = start();
    for _ in 0..200 {
        pos.lat += 0.0002;
        clock.advance(1);
        let mut f = fix_at(pos, &clock);
        f.sog_kn = Some(5.0);
        e.push_fix(f);
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(reader.join().unwrap() >= 20);
    let list = e.list_tracks().unwrap();
    assert_eq!(list[0].points, e.get_track(id).unwrap().points.len());
    assert!(list[0].points >= 100, "points={}", list[0].points);
    assert!(list[0].length_nm > 1.0, "{}", list[0].length_nm);
}

#[test]
fn delete_track_of_the_recording_stops_it_and_removes_it() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let id = e.start_track("gone").unwrap();
    e.push_fix(fix_at(start(), &clock));
    assert_eq!(e.get_track(id).unwrap().points.len(), 1);
    e.delete_track(id).unwrap();
    assert_eq!(e.recording_track(), None);
    assert!(matches!(e.get_track(id), Err(EngineError::NotFound)));
    assert!(e.list_tracks().unwrap().is_empty());
    // The recording is not restored after a restart either.
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.recording_track(), None);
}

// The recording's newest points, for the line behind the boat.

/// Where the points of `recording_path` are.
fn positions(e: &Engine, max: usize) -> Vec<LatLon> {
    let path = e.recording_path(max).unwrap();
    path.iter().map(|p| p.pos).collect()
}

/// Record `n` points going north from `start()`, one every 11 s.
fn record_north(e: &Engine, clock: &FakeClock, n: u32) -> Vec<LatLon> {
    (0..n)
        .map(|i| {
            clock.advance(11);
            let pos = dhruva_core::destination(start(), 0.0, 0.01 * f64::from(i + 1));
            e.push_fix(fix_at(pos, clock));
            pos
        })
        .collect()
}

#[test]
fn recording_path_is_the_newest_points_in_order() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let id = e.start_track("Sail").unwrap();
    let pushed = record_north(&e, &clock, 6);
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    assert_eq!(positions(&e, 3), pushed[3..]);
    assert_eq!(positions(&e, 6), pushed);
    assert_eq!(positions(&e, usize::MAX), pushed);
    assert!(e.recording_path(0).unwrap().is_empty());
    // A track from an older version has its first points in the old table.
    let old = [
        dhruva_core::destination(start(), 180.0, 0.02),
        dhruva_core::destination(start(), 180.0, 0.01),
    ];
    let c = rusqlite::Connection::open(dir.path().join("data").join("dhruva.sqlite")).unwrap();
    for p in old {
        c.execute(
            "INSERT INTO track_points (track_id, lat, lon, time) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![id.to_string(), p.lat, p.lon, "2026-12-19T00:00:00Z"],
        )
        .unwrap();
    }
    let all: Vec<LatLon> = old.iter().chain(&pushed).copied().collect();
    assert_eq!(positions(&e, 100), all);
    assert_eq!(positions(&e, 7), all[1..]);
    assert_eq!(positions(&e, 2), pushed[4..]);
}

#[test]
fn recording_path_is_empty_when_nothing_records() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    assert!(e.recording_path(10).unwrap().is_empty());
    e.start_track("Sail").unwrap();
    assert!(e.recording_path(10).unwrap().is_empty(), "no point yet");
    record_north(&e, &clock, 2);
    e.stop_track().unwrap();
    assert!(e.recording_path(10).unwrap().is_empty());
}

#[test]
fn recording_path_includes_queued_points() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.start_track("Sail").unwrap();
    // No `flush_tracks`: the call writes what is queued first.
    let pushed = record_north(&e, &clock, 20);
    assert_eq!(positions(&e, 100), pushed);
}

#[test]
fn background_backfill_fills_old_tracks() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let id = {
        let e = open(config(dir.path(), &clock));
        let id = e.start_track("old").unwrap();
        let mut pos = start();
        for _ in 0..3 {
            pos.lat += 1.0 / 60.0;
            // Not more than 30 s apart: no gap, so the length runs through.
            clock.advance(30);
            e.push_fix(fix_at(pos, &clock));
        }
        e.stop_track().unwrap();
        id
    };
    let db = dir.path().join("data").join("dhruva.sqlite");
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute("UPDATE tracks SET length_nm = NULL, points = NULL", [])
            .unwrap();
    }
    let _e = open(config(dir.path(), &clock));
    let c = rusqlite::Connection::open(&db).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let (len, n): (Option<f64>, Option<i64>) = c
            .query_row(
                "SELECT length_nm, points FROM tracks WHERE id = ?1",
                [id.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        if let (Some(len), Some(n)) = (len, n) {
            assert_eq!(n, 3);
            assert!((len - 2.0).abs() < 0.05, "{len}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "backfill did not run");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn big_track_delete_does_not_stall_arming_the_anchor() {
    // A cascade delete of a huge track would hold main's write lock for its
    // whole run. The delete runs on the second connection in chunks, and
    // arming and fixes save only to the safety file: they take no way to
    // main, so the delete cannot make them wait. Counted, not timed.
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = Arc::new(open(config(dir.path(), &clock)));
    let id = e.start_track("huge").unwrap();
    // The track row is written by the track writer.
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    {
        let c = rusqlite::Connection::open(dir.path().join("data").join("dhruva.sqlite")).unwrap();
        c.execute_batch("BEGIN").unwrap();
        {
            let mut ins = c
                .prepare(
                    "INSERT INTO track_points (track_id, lat, lon, time)
                     VALUES (?1, ?2, 73.8, '2026-12-20T02:00:00Z')",
                )
                .unwrap();
            for i in 0..30_000 {
                ins.execute(rusqlite::params![id.to_string(), 15.0 + i as f64 * 1e-6])
                    .unwrap();
            }
        }
        c.execute_batch("COMMIT").unwrap();
    }
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(start(), &clock));
    let deleter = {
        let e = e.clone();
        std::thread::spawn(move || {
            let before = Engine::aux_gets_on_this_thread();
            e.delete_track(id).unwrap();
            Engine::aux_gets_on_this_thread() - before
        })
    };
    let mut armed = false;
    while !deleter.is_finished() || !armed {
        common::timing::off_main("push_fix", || e.push_fix(fix_at(start(), &clock)));
        if !armed {
            common::timing::off_main("arm_anchor", || e.arm_anchor(None, 30.0).unwrap());
            armed = true;
        }
    }
    let gets = deleter.join().unwrap();
    // 30,000 points in chunks of at most 5,000, each its own turn on `aux`
    // (with begin and finish): a delete in one statement would take 2.
    assert!(gets > 30_000 / 5_000, "the delete took `aux` {gets} times");
    assert!(e.anchor_config().is_some());
    assert!(matches!(e.get_track(id), Err(EngineError::NotFound)));
}

#[test]
fn unfinished_import_cleaned_after_restart_not_in_open() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    drop(open(config(dir.path(), &clock)));
    let db = dir.path().join("data").join("dhruva.sqlite");
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch("BEGIN").unwrap();
        c.execute(
            "INSERT INTO tracks (id, name, started, length_nm, points, import_id)
             VALUES ('half', 'half', '2026-12-20T02:00:00Z', 0.0, 0, 'imp1')",
            [],
        )
        .unwrap();
        {
            let mut ins = c
                .prepare(
                    "INSERT INTO track_points2 (track_id, lat, lon, time, segment, import_id)
                     VALUES ('half', ?1, 73.8, NULL, 0, 'imp1')",
                )
                .unwrap();
            for i in 0..200_000 {
                ins.execute(rusqlite::params![15.0 + i as f64 * 1e-7])
                    .unwrap();
            }
        }
        c.execute_batch("COMMIT").unwrap();
    }
    let count = |sql: &str| -> i64 {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    };
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    // The cleanup did not run inside `open`: the hidden points are still
    // there when it returns. (Counted, not timed.)
    assert!(count("SELECT COUNT(*) FROM track_points2") > 0);
    assert!(e.list_tracks().unwrap().is_empty(), "hidden while it lasts");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while count("SELECT COUNT(*) FROM tracks WHERE id = 'half'") > 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "cleanup did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(count("SELECT COUNT(*) FROM track_points2"), 0);
}

/// A file with one hidden track of `points` points under import id `imp1`.
fn hidden_import_file(
    dir: &std::path::Path,
    clock: &FakeClock,
    points: usize,
) -> std::path::PathBuf {
    drop(open(config(dir, clock)));
    let db = dir.join("data").join("dhruva.sqlite");
    let c = rusqlite::Connection::open(&db).unwrap();
    insert_hidden_track(&c, "half", "imp1", points);
    db
}

fn insert_hidden_track(c: &rusqlite::Connection, id: &str, import: &str, points: usize) {
    c.execute_batch("BEGIN").unwrap();
    c.execute(
        "INSERT INTO tracks (id, name, started, length_nm, points, import_id)
         VALUES (?1, ?1, '2026-12-20T02:00:00Z', 0.0, 0, ?2)",
        rusqlite::params![id, import],
    )
    .unwrap();
    {
        let mut ins = c
            .prepare(
                "INSERT INTO track_points2 (track_id, lat, lon, time, segment, import_id)
                 VALUES (?1, ?2, 73.8, NULL, 0, ?3)",
            )
            .unwrap();
        for i in 0..points {
            ins.execute(rusqlite::params![id, 15.0 + i as f64 * 1e-7, import])
                .unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
}

#[test]
fn import_started_after_open_survives_cleanup() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let db = hidden_import_file(dir.path(), &clock, 60_000);
    let _e = Engine::open(config(dir.path(), &clock)).unwrap();
    // A new import starts while the cleanup of the old one runs.
    let c = rusqlite::Connection::open(&db).unwrap();
    c.busy_timeout(std::time::Duration::from_secs(30)).unwrap();
    insert_hidden_track(&c, "fresh", "imp2", 100);
    let count = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while count("SELECT COUNT(*) FROM tracks WHERE id = 'half'") > 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "cleanup did not finish"
        );
        std::thread::yield_now();
    }
    assert_eq!(count("SELECT COUNT(*) FROM tracks WHERE id = 'fresh'"), 1);
    assert_eq!(
        count("SELECT COUNT(*) FROM track_points2 WHERE track_id = 'fresh'"),
        100
    );
}

#[test]
fn cleanup_resumes_after_drop() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let db = hidden_import_file(dir.path(), &clock, 30_000);
    // The engine goes away right after `open`, at whatever point the cleanup
    // has reached (it holds only a Weak, so it stops with the engine).
    drop(Engine::open(config(dir.path(), &clock)).unwrap());
    let _e = Engine::open(config(dir.path(), &clock)).unwrap();
    let c = rusqlite::Connection::open(&db).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let left: i64 = c
            .query_row("SELECT COUNT(*) FROM tracks WHERE id = 'half'", [], |r| {
                r.get(0)
            })
            .unwrap();
        if left == 0 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "cleanup did not resume"
        );
        std::thread::yield_now();
    }
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM track_points2", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
}

/// As `config`, on a device whose own GPS is carried (a phone or tablet).
fn portable_config(dir: &Path, clock: &FakeClock) -> EngineConfig {
    EngineConfig {
        own_gps_portable: true,
        ..config(dir, clock)
    }
}

#[test]
fn portable_device_is_never_the_boat_gps() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    {
        // A v0.1.0 phone that was marked as the Boat GPS.
        let e = open(config(dir.path(), &clock));
        e.set_boat_gps(true).unwrap();
    }
    let e = open(portable_config(dir.path(), &clock));
    assert_eq!(e.boat_gps(), Some(false));
    assert!(matches!(e.set_boat_gps(true), Err(EngineError::NotBoatGps)));
    assert_eq!(e.boat_gps(), Some(false));
    e.set_boat_gps(false).unwrap();
    e.push_fix(fix_at(start(), &clock));
    assert!(matches!(
        e.arm_anchor(None, 30.0),
        Err(EngineError::NotBoatGps)
    ));
    assert!(matches!(
        e.arm_anchor(Some(start()), 30.0),
        Err(EngineError::NotBoatGps)
    ));
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);
    assert!(!e.anchor_allowed());
}

#[test]
fn watch_restored_on_a_portable_device_alarms_and_says_why() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    {
        // Armed on v0.1.0, which let a phone be the Boat GPS.
        let e = open(config(dir.path(), &clock));
        e.set_boat_gps(true).unwrap();
        e.arm_anchor(Some(start()), 40.0).unwrap();
    }
    let e = open(portable_config(dir.path(), &clock));
    // Never disarmed silently: an alarm that says why, with the anchor kept.
    assert_eq!(e.anchor_state(), AnchorState::NotOnThisDevice);
    assert!(e.anchor_state().is_alarm());
    assert_eq!(e.anchor_config().unwrap().anchor, start());
    assert_eq!(e.anchor_restore_error(), None);
    // Fixes and time do not turn it into anything quieter.
    for _ in 0..40 {
        clock.advance(1);
        e.push_fix(fix_at(start(), &clock));
        e.tick();
    }
    assert_eq!(e.anchor_state(), AnchorState::NotOnThisDevice);
    drop(e);
    // A restart before anyone stopped it alarms again.
    let e = open(portable_config(dir.path(), &clock));
    assert_eq!(e.anchor_state(), AnchorState::NotOnThisDevice);
    // Stop (disarm) is the only way out, and it sticks.
    e.disarm_anchor().unwrap();
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);
    drop(e);
    let e = open(portable_config(dir.path(), &clock));
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);
    assert_eq!(e.anchor_config(), None);
}

#[test]
fn fixed_device_keeps_the_anchor_watch() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    {
        let e = open(config(dir.path(), &clock));
        assert!(e.anchor_allowed());
        e.set_boat_gps(true).unwrap();
        e.arm_anchor(Some(start()), 40.0).unwrap();
    }
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.boat_gps(), Some(true));
    assert!(matches!(
        e.anchor_state(),
        AnchorState::GpsLost { .. } | AnchorState::Watching { .. }
    ));
}

// Smoothed motion (#151): shown beside the raw fix.

fn moving_fix(pos: LatLon, sog: f64, cog: f64, clock: &FakeClock) -> PositionFix {
    PositionFix {
        sog_kn: Some(sog),
        cog_deg: Some(cog),
        ..fix_at(pos, clock)
    }
}

fn last_fix_event(rx: &Receiver<EngineEvent>) -> (PositionFix, Motion) {
    drain(rx)
        .into_iter()
        .rev()
        .find_map(|ev| match ev {
            EngineEvent::Fix { fix, shown, .. } => Some((fix, shown)),
            _ => None,
        })
        .expect("a Fix event")
}

#[test]
fn fix_event_carries_raw_fix_and_smoothed_motion() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    e.push_fix(moving_fix(start(), 6.0, 90.0, &clock));
    drain(&rx);
    clock.advance(1);
    e.push_fix(moving_fix(start(), 6.0, 110.0, &clock));
    let (fix, shown) = last_fix_event(&rx);
    assert_eq!(fix.cog_deg, Some(110.0));
    let c = shown.cog_deg.unwrap();
    assert!(c > 90.0 && c < 110.0, "{c}");
}

#[test]
fn raw_fixes_still_feed_track_mob_and_follow() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let id = e.start_track("Noisy").unwrap();
    let mut pushed = vec![];
    for i in 0..8 {
        clock.advance(2);
        let pos = dhruva_core::destination(start(), 0.0, 0.01 * f64::from(i + 1));
        let cog = if i % 2 == 0 { 20.0 } else { 340.0 };
        pushed.push(pos);
        e.push_fix(moving_fix(pos, 6.0, cog, &clock));
    }
    assert!(e.flush_tracks(std::time::Duration::from_secs(5)));
    let t = e.get_track(id).unwrap();
    assert!(t.points.len() >= 2, "points={}", t.points.len());
    for p in &t.points {
        assert!(
            pushed.contains(&p.pos),
            "{:?} is not a pushed position",
            p.pos
        );
    }
    // A MOB press marks the raw fix position.
    let last = *pushed.last().unwrap();
    let MobState::Active(a) = e.mark_mob() else {
        panic!("MOB not active");
    };
    assert_eq!(a.marks[0].pos, Some(last));
}

#[test]
fn mob_guidance_uses_smoothed_course() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.push_fix(moving_fix(start(), 5.0, 90.0, &clock));
    e.mark_mob();
    let mut last = start();
    for i in 0..20 {
        clock.advance(1);
        last = dhruva_core::destination(start(), 90.0, 0.002 * f64::from(i + 1));
        let cog = if i % 2 == 0 { 80.0 } else { 100.0 };
        e.push_fix(moving_fix(last, 5.0, cog, &clock));
    }
    let MobState::Active(a) = e.mob_state() else {
        panic!("MOB not active");
    };
    let g = a.guidance.unwrap();
    let c = g.cog_deg.unwrap();
    assert!((c - 90.0).abs() < 5.0, "{c}");
    let mark = a.marks[0].pos.unwrap();
    assert!((g.bearing_deg - dhruva_core::bearing_deg(last, mark)).abs() < 1e-9);
    assert_eq!(g.boat, last);
}

#[test]
fn simulator_start_resets_motion() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    e.push_fix(moving_fix(start(), 6.0, 90.0, &clock));
    drain(&rx);
    e.set_simulator(Some(SimConfig {
        start: start(),
        sog_kn: 6.0,
        cog_deg: 270.0,
    }));
    clock.advance(1);
    e.tick();
    let (fix, shown) = last_fix_event(&rx);
    assert_eq!(fix.source, FixSource::Simulator);
    assert_eq!(shown.cog_deg, Some(270.0));
}

#[test]
fn last_motion_matches_last_event() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.last_motion(), Motion::default());
    let rx = e.subscribe();
    for cog in [90.0, 110.0, 130.0] {
        clock.advance(1);
        e.push_fix(moving_fix(start(), 6.0, cog, &clock));
    }
    let (_, shown) = last_fix_event(&rx);
    assert_eq!(e.last_motion(), shown);
}

#[test]
fn mob_guidance_stays_raw_when_its_fix_is_not_the_one_shown() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.push_fix(moving_fix(start(), 5.0, 90.0, &clock));
    e.set_simulator(Some(SimConfig {
        start: start(),
        sog_kn: 6.0,
        cog_deg: 270.0,
    }));
    e.mark_mob();
    // The simulator fix is shown and smoothed (course 270).
    clock.advance(1);
    e.tick();
    assert_eq!(e.last_fix().unwrap().source, FixSource::Simulator);
    // A device fix latches the simulator out of the MOB path: guidance now
    // comes from the device, while the simulator stays on screen.
    clock.advance(1);
    e.push_fix(moving_fix(
        dhruva_core::destination(start(), 0.0, 0.01),
        3.0,
        45.0,
        &clock,
    ));
    assert_eq!(e.last_fix().unwrap().source, FixSource::Simulator);
    let MobState::Active(a) = e.mob_state() else {
        panic!("MOB not active");
    };
    let g = a.guidance.unwrap();
    assert_eq!(g.source, FixSource::Device);
    assert_eq!(g.cog_deg, Some(45.0));
    assert_eq!(g.sog_kn, Some(3.0));
}

// GPS rate (#152).

fn gps_requests(rx: &Receiver<EngineEvent>) -> Vec<dhruva_engine::GpsRequest> {
    drain(rx)
        .into_iter()
        .filter_map(|ev| match ev {
            EngineEvent::GpsRequest(r) => Some(r),
            _ => None,
        })
        .collect()
}

fn gps_test_route() -> dhruva_engine::Route {
    use dhruva_engine::{Route, Waypoint};
    let wp = |name: &str, lat: f64| Waypoint {
        id: uuid::Uuid::new_v4(),
        name: name.into(),
        pos: LatLon { lat, lon: 73.8 },
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    Route {
        id: uuid::Uuid::new_v4(),
        name: "North".into(),
        points: vec![wp("A", 15.5), wp("B", 15.6)],
    }
}

#[test]
fn hidden_app_asks_5s_and_shown_asks_1s() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.gps_request().interval_ms, 1000);
    let rx = e.subscribe();
    e.set_app_visible(false);
    let got = gps_requests(&rx);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].interval_ms, 5000);
    e.set_app_visible(true);
    let got = gps_requests(&rx);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].interval_ms, 1000);
    // No change: no event.
    e.set_app_visible(true);
    assert!(gps_requests(&rx).is_empty());
}

#[test]
fn mob_press_asks_1s_at_once_while_hidden() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_app_visible(false);
    e.push_fix(fix_at(start(), &clock));
    let rx = e.subscribe();
    e.mark_mob();
    let got = gps_requests(&rx);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].interval_ms, 1000);
    e.clear_mob(0).unwrap();
    let got = gps_requests(&rx);
    assert_eq!(got.last().map(|r| r.interval_ms), Some(5000), "{got:?}");
}

/// Failure path: a hidden app with a slow GPS must still raise the MOB's
/// GPS-lost cause at 30 s.
#[test]
fn mob_hidden_gps_lost_still_sounds_at_30s() {
    use dhruva_engine::MobCause;
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    e.set_app_visible(false);
    clock.advance(1);
    e.push_fix(fix_at(start(), &clock));
    e.mark_mob();
    let lost = |e: &Engine| match e.mob_state() {
        MobState::Active(a) => a
            .causes
            .iter()
            .any(|c| matches!(c.cause, MobCause::GpsLost { .. })),
        MobState::Inactive => panic!("MOB ended"),
    };
    for _ in 0..20 {
        clock.advance(1);
        e.tick();
    }
    assert!(!lost(&e));
    for _ in 0..12 {
        clock.advance(1);
        e.tick();
    }
    assert!(lost(&e), "{:?}", e.mob_state());
}

#[test]
fn track_and_route_set_flags() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    e.start_track("Sail").unwrap();
    let got = gps_requests(&rx);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].recording && !got[0].following);
    let r = gps_test_route();
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    let got = gps_requests(&rx);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].recording && got[0].following);
    e.stop_track().unwrap();
    let got = gps_requests(&rx);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(!got[0].recording && got[0].following);
    e.deactivate_route();
    let got = gps_requests(&rx);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(!got[0].recording && !got[0].following);
}

#[test]
fn restored_recording_sets_flag_on_start() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    {
        let e = open(config(dir.path(), &clock));
        e.start_track("Sail").unwrap();
        assert!(e.gps_request().recording);
    }
    // The app was killed while recording and is opened again.
    let e = open(config(dir.path(), &clock));
    assert!(e.recording_track().is_some());
    let r = e.gps_request();
    assert!(r.recording, "{r:?}");
    assert!(!r.following);
}

#[test]
fn fix_interval_from_device_fixes_only() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.fix_interval_s(), None);
    e.set_simulator(parked_sim(start()));
    for _ in 0..10 {
        clock.advance(1);
        e.tick();
        if clock.now().timestamp() % 2 == 0 {
            e.push_fix(device_fix_east(1.0, &clock));
        }
    }
    assert_eq!(e.fix_interval_s(), Some(2.0));
}
