// SPDX-License-Identifier: GPL-3.0-or-later
//! A position with no successor is called old: once, by its own tick stage.

mod common;

use std::sync::mpsc::Receiver;

use chrono::Duration;
use common::{FakeClock, config, drain, fix_at, open};
use dhruva_core::LatLon;
use dhruva_engine::{
    AnchorState, Engine, EngineError, EngineEvent, MobCause, MobState, SimConfig, TickStage,
};
use tempfile::TempDir;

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
