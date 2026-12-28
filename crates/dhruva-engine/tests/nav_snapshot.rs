// SPDX-License-Identifier: GPL-3.0-or-later
//! `Engine::nav_snapshot`: position and alarm state in one copy, taken under
//! `core` once.

mod common;

use chrono::Duration;
use common::timing::core_takes;
use common::{FakeClock, config, fix_at, open};
use dhruva_core::LatLon;
use dhruva_engine::{AnchorState, Engine, MobState, Route, Waypoint};
use tempfile::TempDir;
use uuid::Uuid;

fn pos(lat: f64, lon: f64) -> LatLon {
    LatLon { lat, lon }
}

fn setup() -> (TempDir, FakeClock, Engine) {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    (dir, clock, e)
}

fn saved_route(e: &Engine) -> Uuid {
    let point = |name: &str, lat: f64| Waypoint {
        id: Uuid::new_v4(),
        name: name.into(),
        pos: pos(lat, 73.8),
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    let r = Route {
        id: Uuid::new_v4(),
        name: "Harbour run".into(),
        points: vec![point("A", 15.6), point("B", 15.7), point("C", 15.8)],
    };
    e.save_route(&r).unwrap();
    r.id
}

#[track_caller]
fn assert_agrees(e: &Engine) {
    // `mob_state` first: it works out the variation the snapshot then uses.
    let mob = e.mob_state();
    let s = e.nav_snapshot();
    assert!(s.safety_open);
    assert_eq!(s.fix, e.last_fix());
    assert_eq!(s.shown, e.last_motion());
    assert_eq!(s.anchor, e.anchor_state());
    assert_eq!(s.anchor_config, e.anchor_config());
    assert_eq!(s.anchor_error, e.anchor_restore_error());
    assert_eq!(s.mob, mob);
    assert_eq!(s.mob_error, e.mob_restore_error());
    assert_eq!(s.following.and_then(|f| f.status), e.follow_status());
}

#[test]
fn agrees_with_the_single_calls() {
    let (_d, clock, e) = setup();
    let empty = e.nav_snapshot();
    assert_eq!(empty.taken, clock.now());
    assert_eq!((empty.fix, empty.fix_age_s), (None, None));
    assert!(empty.following.is_none());

    let at = pos(15.5, 73.8);
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(at, &clock));
    e.arm_anchor(None, 40.0).unwrap();
    let route = saved_route(&e);
    e.activate_route(route).unwrap();
    clock.advance(1);
    e.push_fix(fix_at(at, &clock));
    let s = e.nav_snapshot();
    assert_ne!(s.anchor, AnchorState::Disarmed);
    let f = s.following.expect("following");
    assert_eq!((f.id, f.name.as_str(), f.points), (route, "Harbour run", 3));
    assert!(f.status.is_some());
    assert_agrees(&e);

    e.mark_mob();
    clock.advance(1);
    e.push_fix(fix_at(pos(15.501, 73.8), &clock));
    let s = e.nav_snapshot();
    assert!(matches!(s.mob, MobState::Active(_)));
    // The press suspended the route.
    assert!(s.following.is_none());
    assert_agrees(&e);
}

#[test]
fn age_is_from_the_receive_time() {
    let (_d, clock, e) = setup();
    let mut fix = fix_at(pos(15.5, 73.8), &clock);
    fix.time = clock.now() - Duration::hours(1);
    e.push_fix(fix);
    clock.advance(5);
    assert_eq!(e.nav_snapshot().fix_age_s, Some(5));
    // A clock set back never makes an old fix read as new.
    e.tick();
    clock.advance(-100);
    assert_eq!(e.nav_snapshot().fix_age_s, Some(5));
    // Nor once the engine has seen the step.
    e.tick();
    clock.advance(2);
    assert_eq!(e.nav_snapshot().fix_age_s, Some(7));
}

#[test]
fn takes_core_once_and_no_other_store_lock() {
    let (_d, clock, e) = setup();
    e.push_fix(fix_at(pos(15.5, 73.8), &clock));
    e.activate_route(saved_route(&e)).unwrap();
    e.mark_mob();
    let data = Engine::data_locks_on_this_thread();
    let ways = Engine::main_ways_on_this_thread();
    let (_, core) = core_takes(|| e.nav_snapshot());
    assert_eq!(core, 1);
    assert_eq!(Engine::data_locks_on_this_thread() - data, 0);
    assert_eq!(Engine::main_ways_on_this_thread() - ways, 0);
}

#[test]
fn a_locked_safety_file_is_not_open() {
    let (dir, clock, e) = setup();
    drop(e);
    let lock =
        rusqlite::Connection::open(dir.path().join("data").join("dhruva-safety.sqlite")).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(!e.nav_snapshot().safety_open);
    lock.execute_batch("ROLLBACK").unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(60)));
    assert!(e.nav_snapshot().safety_open);
}
