// SPDX-License-Identifier: GPL-3.0-or-later
//! A position with no successor is called old: once, by its own tick stage.
//! No position at all while a route is followed or a MOB is on is called
//! missing, after the same wait and with the same event.

mod common;

use std::sync::mpsc::Receiver;

use chrono::Duration;
use common::{FakeClock, config, drain, fix_at, open};
use dhruva_core::LatLon;
use dhruva_engine::{
    AnchorState, Engine, EngineError, EngineEvent, MobCause, MobState, Route, SimConfig, TickStage,
    Waypoint,
};
use tempfile::TempDir;
use uuid::Uuid;

fn pos() -> LatLon {
    LatLon {
        lat: 15.4,
        lon: 73.8,
    }
}

fn setup() -> (TempDir, FakeClock, Engine, Receiver<EngineEvent>) {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    (dir, clock, e, rx)
}

fn tick_for(e: &Engine, clock: &FakeClock, seconds: i64) {
    for _ in 0..seconds {
        clock.advance(1);
        e.tick();
    }
}

fn old_events(rx: &Receiver<EngineEvent>) -> usize {
    drain(rx)
        .iter()
        .filter(|ev| **ev == EngineEvent::PositionOld)
        .count()
}

fn sim() -> SimConfig {
    SimConfig {
        start: pos(),
        sog_kn: 3.0,
        cog_deg: 90.0,
    }
}

#[test]
fn goes_old_after_15_seconds_once() {
    let (_d, clock, e, rx) = setup();
    assert!(!e.position_is_old(), "no fix is not an old fix");
    tick_for(&e, &clock, 20);
    assert_eq!(old_events(&rx), 0);
    e.push_fix(fix_at(pos(), &clock));
    tick_for(&e, &clock, 14);
    assert!(!e.position_is_old());
    assert_eq!(old_events(&rx), 0);
    tick_for(&e, &clock, 1);
    assert!(e.position_is_old());
    assert_eq!(old_events(&rx), 1);
    tick_for(&e, &clock, 60);
    assert_eq!(old_events(&rx), 0, "sent once per loss");
    // The last place is kept.
    assert_eq!(e.last_fix().map(|f| f.pos), Some(pos()));
}

#[test]
fn the_answer_does_not_wait_for_a_tick() {
    let (_d, clock, e, _rx) = setup();
    e.push_fix(fix_at(pos(), &clock));
    clock.advance(15);
    assert!(e.position_is_old());
}

#[test]
fn a_new_fix_ends_it_and_it_can_happen_again() {
    let (_d, clock, e, rx) = setup();
    e.push_fix(fix_at(pos(), &clock));
    tick_for(&e, &clock, 20);
    assert_eq!(old_events(&rx), 1);
    e.push_fix(fix_at(pos(), &clock));
    assert!(!e.position_is_old());
    tick_for(&e, &clock, 20);
    assert_eq!(old_events(&rx), 1);
}

#[test]
fn a_backward_clock_step_still_goes_old() {
    let (_d, clock, e, rx) = setup();
    e.push_fix(fix_at(pos(), &clock));
    tick_for(&e, &clock, 10);
    clock.set(clock.now() - Duration::hours(1));
    e.tick();
    assert!(!e.position_is_old());
    tick_for(&e, &clock, 5);
    assert!(e.position_is_old());
    assert_eq!(old_events(&rx), 1);
    // Also when already old: it stays old.
    clock.set(clock.now() - Duration::hours(1));
    assert!(e.position_is_old());
    tick_for(&e, &clock, 5);
    assert_eq!(old_events(&rx), 0);
}

#[test]
fn stopping_the_simulator_says_the_position_is_gone() {
    let (_d, clock, e, rx) = setup();
    e.set_simulator(Some(sim()));
    tick_for(&e, &clock, 30);
    assert!(!e.position_is_old(), "a running simulator is a live GPS");
    assert_eq!(old_events(&rx), 0);
    e.set_simulator(None);
    assert_eq!(e.last_fix(), None);
    assert_eq!(old_events(&rx), 1);
    assert!(!e.position_is_old(), "there is no position left to be old");
    tick_for(&e, &clock, 30);
    assert_eq!(old_events(&rx), 0);
}

#[test]
fn stopping_the_simulator_with_a_device_fix_shown_says_nothing() {
    let (_d, clock, e, rx) = setup();
    e.push_fix(fix_at(pos(), &clock));
    e.set_simulator(Some(sim()));
    e.set_simulator(None);
    assert_eq!(old_events(&rx), 0);
    assert!(e.last_fix().is_some());
}

#[test]
fn arm_at_an_old_position_is_refused_but_a_given_spot_arms() {
    let (_d, clock, e, _rx) = setup();
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(pos(), &clock));
    clock.advance(15);
    assert!(matches!(e.arm_anchor(None, 50.0), Err(EngineError::NoFix)));
    assert_eq!(e.anchor_state(), AnchorState::Disarmed);
    e.arm_anchor(Some(pos()), 50.0).unwrap();
    assert_ne!(e.anchor_state(), AnchorState::Disarmed);
}

fn armed() -> (TempDir, FakeClock, Engine, Receiver<EngineEvent>) {
    let (d, clock, e, rx) = setup();
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(pos(), &clock));
    e.arm_anchor(None, 50.0).unwrap();
    drain(&rx);
    (d, clock, e, rx)
}

fn gps_lost(e: &Engine) -> bool {
    matches!(e.anchor_state(), AnchorState::GpsLost { .. })
}

#[test]
fn the_anchor_alarm_still_comes_after_the_position_is_old() {
    let (_d, clock, e, rx) = armed();
    tick_for(&e, &clock, 15);
    assert_eq!(old_events(&rx), 1);
    assert!(!gps_lost(&e));
    tick_for(&e, &clock, 16);
    assert!(gps_lost(&e));
}

#[test]
fn a_panic_in_the_position_stage_skips_no_alarm() {
    let (_d, clock, e, rx) = armed();
    e.mark_mob();
    e.inject_tick_panic(TickStage::Position);
    clock.advance(31);
    e.tick();
    assert!(gps_lost(&e));
    assert!(
        matches!(e.mob_state(), MobState::Active(a) if a.causes.iter().any(|c| matches!(c.cause, MobCause::GpsLost { .. })))
    );
    assert_eq!(old_events(&rx), 0, "the position stage panicked");
    tick_for(&e, &clock, 1);
    assert_eq!(old_events(&rx), 1);
}

#[test]
fn a_panic_in_an_alarm_stage_does_not_skip_the_position_stage() {
    for stage in [TickStage::Anchor, TickStage::Mob] {
        let (_d, clock, e, rx) = armed();
        e.mark_mob();
        e.inject_tick_panic(stage);
        clock.advance(31);
        e.tick();
        assert_eq!(old_events(&rx), 1, "{stage:?}");
    }
}

// No position at all (issue 393).

fn saved_route(e: &Engine) -> Uuid {
    let point = |name: &str, lat: f64| Waypoint {
        id: Uuid::new_v4(),
        name: name.into(),
        pos: LatLon { lat, lon: 73.8 },
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    let r = Route {
        id: Uuid::new_v4(),
        name: "North".into(),
        points: vec![point("A", 15.5), point("B", 15.6)],
    };
    e.save_route(&r).unwrap();
    r.id
}

/// Follow a route, close, and open again on the same store.
fn restarted_following() -> (TempDir, FakeClock, Engine, Receiver<EngineEvent>) {
    let (dir, clock, e, _rx) = setup();
    e.activate_route(saved_route(&e)).unwrap();
    drop(e);
    clock.advance(3600);
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    assert!(e.active_route_id().is_some());
    (dir, clock, e, rx)
}

#[test]
fn followed_after_a_restart_with_no_fix_is_said_missing_once() {
    let (_d, clock, e, rx) = restarted_following();
    assert!(!e.position_missing());
    tick_for(&e, &clock, 14);
    assert!(!e.position_missing());
    assert_eq!(old_events(&rx), 0);
    tick_for(&e, &clock, 1);
    assert!(e.position_missing());
    assert!(!e.position_is_old(), "no fix is not an old fix");
    assert_eq!(old_events(&rx), 1);
    tick_for(&e, &clock, 60);
    assert_eq!(old_events(&rx), 0, "sent once");
}

#[test]
fn the_wait_is_counted_from_the_start_without_a_tick() {
    let (_d, clock, e, _rx) = restarted_following();
    clock.advance(15);
    assert!(e.position_missing());
}

#[test]
fn the_wait_is_counted_from_when_following_began() {
    let (_d, clock, e, rx) = setup();
    let id = saved_route(&e);
    tick_for(&e, &clock, 60);
    // Without a tick just before: the engine has not looked for a while.
    clock.advance(60);
    e.activate_route(id).unwrap();
    assert!(!e.position_missing());
    tick_for(&e, &clock, 14);
    assert!(!e.position_missing());
    tick_for(&e, &clock, 1);
    assert!(e.position_missing());
    assert_eq!(old_events(&rx), 1);
}

#[test]
fn a_fix_ends_missing_and_the_loss_after_it_is_old_not_missing() {
    let (_d, clock, e, rx) = restarted_following();
    tick_for(&e, &clock, 20);
    assert_eq!(old_events(&rx), 1);
    e.push_fix(fix_at(pos(), &clock));
    assert!(!e.position_missing());
    tick_for(&e, &clock, 20);
    assert!(!e.position_missing());
    assert!(e.position_is_old());
    assert_eq!(old_events(&rx), 1);
}

#[test]
fn the_end_of_following_ends_missing_and_it_can_come_again() {
    let (_d, clock, e, rx) = restarted_following();
    tick_for(&e, &clock, 20);
    assert_eq!(old_events(&rx), 1);
    let id = e.active_route_id().unwrap();
    e.deactivate_route();
    assert!(!e.position_missing());
    tick_for(&e, &clock, 30);
    assert_eq!(old_events(&rx), 0);
    e.activate_route(id).unwrap();
    assert!(!e.position_missing());
    tick_for(&e, &clock, 15);
    assert!(e.position_missing());
    assert_eq!(old_events(&rx), 1);
}

#[test]
fn a_mob_with_no_fix_is_said_missing_until_cleared() {
    let (_d, clock, e, rx) = setup();
    tick_for(&e, &clock, 30);
    e.mark_mob();
    tick_for(&e, &clock, 14);
    assert!(!e.position_missing());
    tick_for(&e, &clock, 1);
    assert!(e.position_missing());
    assert_eq!(old_events(&rx), 1);
    e.clear_mob(0).unwrap();
    assert!(!e.position_missing());
    tick_for(&e, &clock, 30);
    assert_eq!(old_events(&rx), 0);
}

#[test]
fn a_mob_over_a_followed_route_does_not_start_the_wait_again() {
    let (_d, clock, e, _rx) = restarted_following();
    tick_for(&e, &clock, 10);
    e.mark_mob();
    tick_for(&e, &clock, 5);
    assert!(e.position_missing());
}

#[test]
fn no_route_and_no_mob_is_never_missing() {
    let (_d, clock, e, rx) = setup();
    tick_for(&e, &clock, 120);
    assert!(!e.position_missing());
    assert_eq!(old_events(&rx), 0);
}

#[test]
fn a_backward_clock_step_still_says_missing() {
    let (_d, clock, e, rx) = restarted_following();
    tick_for(&e, &clock, 10);
    clock.set(clock.now() - Duration::hours(1));
    e.tick();
    assert!(!e.position_missing());
    tick_for(&e, &clock, 5);
    assert!(e.position_missing());
    assert_eq!(old_events(&rx), 1);
    clock.set(clock.now() - Duration::hours(1));
    assert!(e.position_missing());
    tick_for(&e, &clock, 5);
    assert_eq!(old_events(&rx), 0);
}

#[test]
fn stopping_the_simulator_on_a_route_counts_from_the_drop() {
    let (_d, clock, e, rx) = setup();
    e.activate_route(saved_route(&e)).unwrap();
    e.set_simulator(Some(sim()));
    tick_for(&e, &clock, 30);
    assert!(!e.position_missing());
    // No tick just before the stop: the wait still starts at the drop.
    clock.advance(10);
    e.set_simulator(None);
    assert_eq!(old_events(&rx), 1, "the boat is gone");
    assert!(!e.position_missing());
    tick_for(&e, &clock, 14);
    assert!(!e.position_missing());
    tick_for(&e, &clock, 1);
    assert!(e.position_missing());
    assert_eq!(old_events(&rx), 1);
}
