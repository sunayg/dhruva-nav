// SPDX-License-Identifier: GPL-3.0-or-later
//! The MOB watch inside the engine: fixes, events, track, route and ticks.

mod common;

use chrono::{Duration, TimeZone, Utc};
use common::timing::off_main;
use common::{FakeClock, config, drain, fix_at, open};
use dhruva_core::{LatLon, bearing_deg, distance_nm};
use dhruva_engine::{
    AnchorState, Engine, EngineError, EngineEvent, FixSource, MobActive, MobCause, MobClearReport,
    MobClearTrack, MobState, Route, SimConfig, TickStage, Waypoint,
};
use rusqlite::OptionalExtension;
use std::path::PathBuf;
use tempfile::TempDir;
use uuid::Uuid;

fn dev() -> LatLon {
    LatLon {
        lat: 15.4,
        lon: 73.8,
    }
}

fn dev2() -> LatLon {
    LatLon {
        lat: 15.41,
        lon: 73.81,
    }
}

fn sim_cfg() -> SimConfig {
    SimConfig {
        start: LatLon {
            lat: 16.5,
            lon: 74.5,
        },
        sog_kn: 6.0,
        cog_deg: 90.0,
    }
}

fn setup() -> (TempDir, FakeClock, Engine) {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    (dir, clock, e)
}

fn active(s: MobState) -> MobActive {
    match s {
        MobState::Active(a) => a,
        MobState::Inactive => panic!("MOB is not active"),
    }
}

/// `secs` seconds of one-second ticks with no fix.
fn tick_for(e: &Engine, clock: &FakeClock, secs: i64) {
    for _ in 0..secs {
        clock.advance(1);
        e.tick();
    }
}

fn has_gps_lost(a: &MobActive) -> bool {
    a.causes
        .iter()
        .any(|c| matches!(c.cause, MobCause::GpsLost { .. }))
}

fn waypoint(name: &str, lat: f64) -> Waypoint {
    Waypoint {
        id: Uuid::new_v4(),
        name: name.into(),
        pos: LatLon { lat, lon: 73.8 },
        sym: None,
        note: None,
        created: None,
        eta: None,
    }
}

fn saved_route(e: &Engine) -> Uuid {
    let r = Route {
        id: Uuid::new_v4(),
        name: "Harbour run".into(),
        points: vec![waypoint("A", 15.5), waypoint("B", 15.6)],
    };
    e.save_route(&r).unwrap();
    r.id
}

#[test]
fn press_never_refused_with_no_fix_no_boat_gps() {
    let (_d, _c, e) = setup();
    assert_eq!(e.boat_gps(), None);
    assert_eq!(e.mob_state(), MobState::Inactive);
    let a = active(e.mark_mob());
    assert_eq!(a.marks.len(), 1);
    assert_eq!(a.marks[0].pos, None, "no fix: the position is pending");
    assert!(a.sounding);
    assert_eq!(a.guidance, None);
    assert_eq!(active(e.mob_state()).marks.len(), 1);
}

#[test]
fn non_boat_gps_device_fixes_reach_mob_and_no_gps_lost() {
    let (_d, clock, e) = setup();
    e.set_boat_gps(false).unwrap();
    e.push_fix(fix_at(dev(), &clock));
    let a = active(e.mark_mob());
    assert_eq!(a.marks[0].pos, Some(dev()));
    for i in 1..=40 {
        clock.advance(1);
        if i % 5 == 0 {
            e.push_fix(fix_at(dev2(), &clock));
        }
        e.tick();
        assert!(!has_gps_lost(&active(e.mob_state())), "lost at {i} s");
    }
    let g = active(e.mob_state()).guidance.expect("guidance");
    assert_eq!(g.boat, dev2());
}

#[test]
fn arming_anchor_or_starting_sim_during_mob_keeps_sim_out() {
    let (_d, clock, e) = setup();
    e.set_boat_gps(true).unwrap();
    e.set_simulator(Some(sim_cfg()));
    clock.advance(1);
    e.tick();
    e.push_fix(fix_at(dev(), &clock));
    let a = active(e.mark_mob());
    assert_eq!(a.marks[0].pos, Some(dev()));
    // Neither of these may let simulator fixes back into the MOB path.
    e.arm_anchor(Some(dev()), 50.0).unwrap();
    e.set_simulator(None);
    e.set_simulator(Some(sim_cfg()));
    for i in 1..=40 {
        clock.advance(1);
        if i % 5 == 0 {
            e.push_fix(fix_at(dev(), &clock));
        }
        e.tick();
        let a = active(e.mob_state());
        assert!(!has_gps_lost(&a), "GpsLost at {i} s");
        if let Some(g) = a.guidance {
            assert_eq!(g.boat, dev(), "a simulator fix changed the guidance");
            assert_eq!(g.source, FixSource::Device);
        }
    }
    assert!(active(e.mob_state()).guidance.is_some());
}

#[test]
fn press_while_sim_runs_and_device_fixes_arrive_uses_device() {
    let (_d, clock, e) = setup();
    e.set_simulator(Some(sim_cfg()));
    clock.advance(1);
    e.tick();
    e.push_fix(fix_at(dev(), &clock));
    let a = active(e.mark_mob());
    assert_eq!(a.marks[0].pos, Some(dev()));
    assert_eq!(a.marks[0].source, Some(FixSource::Device));
    assert!(a.simulator_note, "SIMULATOR ON note");
    // Thirty-one seconds without a device fix: the note goes.
    tick_for(&e, &clock, 31);
    assert!(!active(e.mob_state()).simulator_note);
}

#[test]
fn press_on_land_uses_simulator() {
    let (_d, clock, e) = setup();
    e.set_simulator(Some(sim_cfg()));
    tick_for(&e, &clock, 5);
    let sim_pos = e.last_fix().unwrap().pos;
    let a = active(e.mark_mob());
    assert_eq!(a.marks[0].source, Some(FixSource::Simulator));
    assert_eq!(a.marks[0].pos, Some(sim_pos));
    assert!(!a.simulator_note, "no device fix ever");
    tick_for(&e, &clock, 2);
    let g = active(e.mob_state()).guidance.expect("guidance");
    assert_eq!(g.source, FixSource::Simulator);
    assert!(!has_gps_lost(&active(e.mob_state())));
}

#[test]
fn guidance_uses_one_source() {
    let (_d, clock, e) = setup();
    e.set_simulator(Some(sim_cfg()));
    clock.advance(1);
    e.tick();
    let mut f1 = fix_at(dev(), &clock);
    f1.cog_deg = Some(123.0);
    f1.sog_kn = Some(4.5);
    e.push_fix(f1);
    let a = active(e.mark_mob());
    let mark = a.marks[0].pos.unwrap();
    clock.advance(1);
    let mut f2 = fix_at(dev2(), &clock);
    f2.cog_deg = Some(200.0);
    f2.sog_kn = Some(3.0);
    e.push_fix(f2);
    // Simulator fixes (cog 90, 6 kn) arrive too, and must not mix in.
    tick_for(&e, &clock, 3);
    let g = active(e.mob_state()).guidance.expect("guidance");
    assert_eq!(g.boat, dev2());
    assert_eq!(g.cog_deg, Some(200.0));
    assert_eq!(g.sog_kn, Some(3.0));
    assert_eq!(g.source, FixSource::Device);
    assert_eq!(g.distance_nm, distance_nm(dev2(), mark));
    assert_eq!(g.bearing_deg, bearing_deg(dev2(), mark));
}

#[test]
fn guidance_carries_variation_at_the_boat() {
    let (_d, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    active(e.mark_mob());
    clock.advance(1);
    e.push_fix(fix_at(dev2(), &clock));
    let g = active(e.mob_state()).guidance.expect("guidance");
    let v = g.var.expect("variation");
    assert_eq!(v.var_deg, e.variation_at(dev2()).var_deg);
    assert_eq!(g.bearing_mag_deg, v.to_magnetic(g.bearing_deg));
    assert!(g.bearing_mag_deg.is_some());
}

#[test]
fn guidance_is_none_right_after_the_first_press() {
    // The mark is placed by the engine; guidance needs a fix given to the
    // watch afterwards.
    let (_d, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    let a = active(e.mark_mob());
    assert!(a.marks[0].pos.is_some());
    assert_eq!(a.guidance, None);
    clock.advance(1);
    e.push_fix(fix_at(dev(), &clock));
    assert!(active(e.mob_state()).guidance.is_some());
}

#[test]
fn mob_event_sent_once_per_tick_while_active() {
    let (_d, clock, e) = setup();
    let rx = e.subscribe();
    e.mark_mob();
    let sent = drain(&rx);
    assert_eq!(
        sent.iter()
            .filter(|ev| matches!(ev, EngineEvent::Mob(MobState::Active(_))))
            .count(),
        1,
        "one Mob event for the press: {sent:?}"
    );
    // Before the event, nothing else may stand in for it.
    assert!(matches!(
        sent.iter().find(|ev| matches!(ev, EngineEvent::Mob(_))),
        Some(EngineEvent::Mob(MobState::Active(a))) if a.sounding
    ));
    let mut elapsed = Vec::new();
    for _ in 0..3 {
        clock.advance(1);
        e.tick();
        let evs = drain(&rx);
        let mobs: Vec<_> = evs
            .iter()
            .filter_map(|ev| match ev {
                EngineEvent::Mob(MobState::Active(a)) => Some(a.elapsed_s),
                _ => None,
            })
            .collect();
        assert_eq!(mobs.len(), 1, "one Mob event per tick: {evs:?}");
        elapsed.push(mobs[0]);
    }
    assert_eq!(elapsed, vec![1, 2, 3]);
}

#[test]
fn no_mob_event_while_inactive() {
    let (_d, clock, e) = setup();
    let rx = e.subscribe();
    e.push_fix(fix_at(dev(), &clock));
    tick_for(&e, &clock, 3);
    assert!(
        !drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Mob(_)))
    );
}

#[test]
fn press_starts_track_when_none_records() {
    let (_d, _c, e) = setup();
    assert_eq!(e.recording_track(), None);
    e.mark_mob();
    let id = e.recording_track().expect("a track records");
    let t = e.get_track(id).unwrap();
    assert!(t.name.starts_with("MOB "), "{}", t.name);
    assert_eq!(t.name, "MOB 2026-12-20 02:00Z");
}

#[test]
fn press_keeps_running_track() {
    let (_d, _c, e) = setup();
    let id = e.start_track("Passage").unwrap();
    e.mark_mob();
    assert_eq!(e.recording_track(), Some(id));
    e.mark_mob();
    assert_eq!(e.recording_track(), Some(id));
    assert_eq!(e.list_tracks().unwrap().len(), 1);
}

#[test]
fn mob_track_records_mob_path_fixes_only() {
    let (_d, clock, e) = setup();
    e.set_simulator(Some(sim_cfg()));
    clock.advance(1);
    e.tick();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let id = e.recording_track().unwrap();
    // 20 s apart, so each fix is due for the track. The simulator moves
    // 6 kn east the whole time.
    for _ in 0..3 {
        clock.advance(20);
        e.tick();
        e.push_fix(fix_at(dev2(), &clock));
    }
    let t = e.get_track(id).unwrap();
    assert!(!t.points.is_empty());
    for p in &t.points {
        assert!(
            p.pos == dev() || p.pos == dev2(),
            "a simulator point was recorded: {:?}",
            p.pos
        );
    }
}

#[test]
fn press_suspends_active_route() {
    let (_d, clock, e) = setup();
    let id = saved_route(&e);
    e.activate_route(id).unwrap();
    e.push_fix(fix_at(dev(), &clock));
    assert!(e.follow_status().is_some());
    let rx = e.subscribe();
    let a = active(e.mark_mob());
    assert_eq!(a.suspended_route.as_deref(), Some("Harbour run"));
    assert_eq!(e.follow_status(), None);
    assert_eq!(e.active_route_id(), None);
    assert!(
        drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Follow(None)))
    );
    clock.advance(1);
    e.push_fix(fix_at(dev2(), &clock));
    tick_for(&e, &clock, 2);
    assert_eq!(e.follow_status(), None);
    assert!(
        !drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Follow(Some(_))))
    );
    // A second press keeps the route suspended.
    let a = active(e.mark_mob());
    assert_eq!(a.suspended_route.as_deref(), Some("Harbour run"));
}

#[test]
fn activate_route_refused_during_mob() {
    let (_d, _c, e) = setup();
    let id = saved_route(&e);
    e.mark_mob();
    match e.activate_route(id) {
        Err(EngineError::InvalidInput(m)) => assert_eq!(m, "Clear the MOB first"),
        other => panic!("expected InvalidInput, got {other:?}"),
    }
    assert_eq!(e.active_route_id(), None);
}

#[test]
fn anchor_and_mob_run_together() {
    let (_d, clock, e) = setup();
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(dev(), &clock));
    e.arm_anchor(None, 50.0).unwrap();
    e.mark_mob();
    tick_for(&e, &clock, 31);
    assert!(matches!(e.anchor_state(), AnchorState::GpsLost { .. }));
    let a = active(e.mob_state());
    assert!(has_gps_lost(&a));
    assert!(a.sounding);
}

#[test]
fn panic_in_mob_tick_does_not_skip_anchor_tick() {
    let (_d, clock, e) = setup();
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(dev(), &clock));
    e.arm_anchor(None, 50.0).unwrap();
    e.mark_mob();
    e.inject_tick_panic(TickStage::Mob);
    clock.advance(31);
    e.tick();
    // The MOB stage panicked (holding the engine lock) ...
    assert!(!has_gps_lost(&active(e.mob_state())));
    // ... the anchor stage still ran in the same tick ...
    assert!(matches!(e.anchor_state(), AnchorState::GpsLost { .. }));
    // ... and the next tick works: the panic is one-shot, the lock is usable.
    clock.advance(1);
    e.tick();
    assert!(has_gps_lost(&active(e.mob_state())));
}

#[test]
fn panic_in_anchor_tick_does_not_skip_mob_tick() {
    let (_d, clock, e) = setup();
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(dev(), &clock));
    e.arm_anchor(None, 50.0).unwrap();
    e.mark_mob();
    e.inject_tick_panic(TickStage::Anchor);
    clock.advance(31);
    e.tick();
    assert!(has_gps_lost(&active(e.mob_state())));
    assert!(!matches!(e.anchor_state(), AnchorState::GpsLost { .. }));
    clock.advance(1);
    e.tick();
    assert!(matches!(e.anchor_state(), AnchorState::GpsLost { .. }));
}

#[test]
fn stale_device_fix_after_backward_clock_step_is_not_used_as_mark() {
    let (_d, clock, e) = setup();
    let t0 = clock.now();
    e.push_fix(fix_at(dev(), &clock));
    // Five minutes pass (the engine sees them), then the clock jumps back
    // an hour. The device fix is now five minutes old, not "from the future".
    clock.advance(300);
    e.tick();
    clock.set(t0 - Duration::hours(1));
    let a = active(e.mark_mob());
    assert_eq!(a.marks[0].pos, None, "a stale fix became the mark");
    // It is still the last known position, shown as such.
    let lk = a.marks[0].last_known.as_ref().expect("last known");
    assert_eq!(lk.pos, dev());
}

#[test]
fn press_last_known_ignores_non_finite_fix() {
    let (_d, clock, e) = setup();
    let mut bad = fix_at(dev(), &clock);
    bad.pos = LatLon {
        lat: f64::NAN,
        lon: 73.8,
    };
    e.push_fix(bad);
    let a = active(e.mark_mob());
    assert_eq!(a.marks[0].pos, None);
    assert_eq!(a.marks[0].last_known, None);
}

#[test]
fn first_press_time_is_the_clock() {
    // Sanity for the name test: the fake clock starts at 2026-12-20 02:00Z.
    let clock = FakeClock::new();
    assert_eq!(
        clock.now(),
        Utc.with_ymd_and_hms(2026, 12, 20, 2, 0, 0).unwrap()
    );
}

#[test]
fn second_press_after_sim_restart_never_marks_from_sim() {
    let (_d, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    active(e.mark_mob());
    e.set_simulator(None);
    e.set_simulator(Some(sim_cfg()));
    // No device fix for over 30 s; the simulator runs.
    tick_for(&e, &clock, 31);
    let a = active(e.mark_mob());
    assert_eq!(a.marks.len(), 2);
    let m2 = &a.marks[1];
    assert_ne!(m2.source, Some(FixSource::Simulator));
    assert_eq!(m2.pos, None, "mark 2 is pending");
}

#[test]
fn press_with_device_mark_latches_sim_out() {
    let (_d, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.set_simulator(Some(sim_cfg()));
    let a = active(e.mark_mob());
    assert_eq!(a.marks[0].source, Some(FixSource::Device));
    for i in 1..=31 {
        clock.advance(1);
        e.tick();
        let a = active(e.mob_state());
        assert_eq!(a.guidance, None, "a simulator fix fed the MOB at {i} s");
    }
    assert!(has_gps_lost(&active(e.mob_state())));
}

#[test]
fn last_known_is_device_not_sim() {
    let (_d, clock, e) = setup();
    e.set_simulator(Some(sim_cfg()));
    clock.advance(1);
    e.tick();
    e.push_fix(fix_at(dev(), &clock));
    tick_for(&e, &clock, 60);
    let a = active(e.mark_mob());
    assert_eq!(a.marks[0].pos, None);
    let lk = a.marks[0].last_known.as_ref().expect("last known");
    assert_eq!(lk.pos, dev());
}

// ---- Saving, restore and clear (Task 9) ----

/// The safety file: it holds the MOB (`state` table) and its unreadable
/// copies. These tests lock it, read it and break it, not the main file.
fn db_path(dir: &TempDir) -> PathBuf {
    dir.path().join("data").join("dhruva-safety.sqlite")
}

fn read_setting(dir: &TempDir, key: &str) -> Option<String> {
    let c = rusqlite::Connection::open(db_path(dir)).unwrap();
    c.query_row("SELECT value FROM state WHERE key = ?1", [key], |r| {
        r.get(0)
    })
    .optional()
    .unwrap()
}

fn write_setting(dir: &TempDir, key: &str, value: &str) {
    let c = rusqlite::Connection::open(db_path(dir)).unwrap();
    c.execute(
        "INSERT INTO state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = ?2",
        rusqlite::params![key, value],
    )
    .unwrap();
}

/// Runs `f` and returns how many safety-file writes it tried. Each try
/// on a busy file waits its short busy time, so counting tries bounds the
/// wait with no clock.
fn safety_tries<T>(e: &Engine, f: impl FnOnce() -> T) -> (T, u64) {
    let before = e.safety_write_attempts();
    let r = f();
    (r, e.safety_write_attempts() - before)
}

/// A second connection that holds the database's write lock.
fn lock_db(dir: &TempDir) -> rusqlite::Connection {
    let c = rusqlite::Connection::open(db_path(dir)).unwrap();
    c.execute_batch("BEGIN IMMEDIATE").unwrap();
    c
}

/// A second connection that holds the main data file's write lock (tracks,
/// marks and routes live there).
fn lock_main(dir: &TempDir) -> rusqlite::Connection {
    let c = rusqlite::Connection::open(dir.path().join("data").join("dhruva.sqlite")).unwrap();
    c.execute_batch("BEGIN IMMEDIATE").unwrap();
    c
}

fn unlock(c: rusqlite::Connection) {
    c.execute_batch("ROLLBACK").unwrap();
}

fn saved_json(dir: &TempDir) -> serde_json::Value {
    serde_json::from_str(&read_setting(dir, "mob").expect("mob is saved")).unwrap()
}

/// Close the engine (a kill: nothing is cleared) and open it again.
fn restart(dir: &TempDir, clock: &FakeClock, e: Engine) -> Engine {
    drop(e);
    open(config(dir.path(), clock))
}

fn is_state_lost(a: &MobActive) -> Option<bool> {
    a.causes
        .iter()
        .find(|c| c.cause == MobCause::StateLost)
        .map(|c| c.acknowledged)
}

fn press_acknowledged(a: &MobActive) -> Option<bool> {
    a.causes
        .iter()
        .find(|c| c.cause == MobCause::Press)
        .map(|c| c.acknowledged)
}

#[test]
fn locked_database_press_emits_first_and_tick_is_not_delayed() {
    let (dir, clock, e) = setup();
    let rx = e.subscribe();
    let lock = lock_db(&dir);
    // Counted, not timed: the press tries the busy file once (one short
    // wait) and takes no way to main.
    let (st, tries) = safety_tries(&e, || off_main("the press", || e.mark_mob()));
    let st = active(st);
    assert_eq!(tries, 1, "the press tried the busy file {tries} times");
    assert!(st.sounding);
    // The press event is in the channel when mark_mob returns, and it is
    // the first Mob event, sent before the save was tried.
    let evs = drain(&rx);
    let mobs: Vec<&MobActive> = evs
        .iter()
        .filter_map(|ev| match ev {
            EngineEvent::Mob(MobState::Active(a)) => Some(a),
            _ => None,
        })
        .collect();
    assert!(!mobs.is_empty(), "no Mob event: {evs:?}");
    assert!(mobs[0].sounding);
    assert_eq!(mobs[0].save_error, None);
    assert!(
        mobs.last().unwrap().save_error.is_some(),
        "the failed save is sent again"
    );
    assert!(active(e.mob_state()).save_error.is_some());
    let mut lock = Some(lock);
    for i in 1..=9 {
        clock.advance(1);
        // The retry is due at +10 s: no tick before that waits on the file.
        let ((), tries) = safety_tries(&e, || off_main("tick", || e.tick()));
        assert_eq!(tries, 0, "tick {i} tried the file");
        if i == 5 {
            unlock(lock.take().unwrap());
        }
    }
    // The file was free from +5 s but no tick before +10 s tried again.
    assert_eq!(read_setting(&dir, "mob"), None);
    assert!(active(e.mob_state()).save_error.is_some());
    clock.advance(1);
    e.tick();
    assert!(read_setting(&dir, "mob").is_some(), "saved at +10 s");
    assert_eq!(active(e.mob_state()).save_error, None);
    // The track start that failed with it is retried then too.
    assert!(e.recording_track().is_some());
}

#[test]
fn locked_database_user_change_still_tries_at_once() {
    let (dir, clock, e) = setup();
    let lock = lock_db(&dir);
    e.mark_mob();
    assert!(active(e.mob_state()).save_error.is_some());
    clock.advance(2);
    unlock(lock);
    // Not yet 10 s, but a user change is saved straight away.
    e.silence_mob();
    let a = active(e.mob_state());
    assert_eq!(a.save_error, None);
    assert_eq!(saved_json(&dir)["silenced"], true);
}

#[test]
fn failed_retry_waits_another_10s() {
    let (dir, clock, e) = setup();
    let lock = lock_db(&dir);
    e.mark_mob();
    clock.advance(10);
    e.tick(); // retry fails again, still locked
    assert!(active(e.mob_state()).save_error.is_some());
    unlock(lock);
    tick_for(&e, &clock, 9);
    assert_eq!(read_setting(&dir, "mob"), None, "retried inside 10 s");
    tick_for(&e, &clock, 1);
    assert!(read_setting(&dir, "mob").is_some());
    assert_eq!(active(e.mob_state()).save_error, None);
}

#[test]
fn every_change_is_saved_and_plain_fixes_are_not() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    let a = active(e.mark_mob());
    let first = a.marks[0].id;
    let j = saved_json(&dir);
    assert_eq!(j["marks"].as_array().unwrap().len(), 1);
    assert_eq!(j["silenced"], false);
    assert_eq!(j["target"], first.to_string());

    e.silence_mob();
    assert_eq!(saved_json(&dir)["silenced"], true);

    clock.advance(5);
    let a = active(e.mark_mob());
    let second = a.marks[1].id;
    let j = saved_json(&dir);
    assert_eq!(j["marks"].as_array().unwrap().len(), 2);
    assert_eq!(j["target"], second.to_string());
    assert_eq!(j["silenced"], false, "a new press sounds again");

    e.set_mob_target(first).unwrap();
    assert_eq!(saved_json(&dir)["target"], first.to_string());

    e.move_mob_mark(first, dev2()).unwrap();
    let j = saved_json(&dir);
    assert_eq!(j["marks"][0]["pos"]["lat"], dev2().lat);
    assert_eq!(j["marks"][0]["history"].as_array().unwrap().len(), 1);

    // A failed change is not saved: unknown mark.
    assert!(e.set_mob_target(Uuid::new_v4()).is_err());

    // Plain MOB fixes and ticks do not write. A sentinel shows it.
    write_setting(&dir, "mob", "sentinel");
    for _ in 0..3 {
        clock.advance(1);
        e.push_fix(fix_at(dev2(), &clock));
        e.tick();
    }
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("sentinel"));
    // The next change does.
    e.silence_mob();
    assert_eq!(saved_json(&dir)["silenced"], true);
}

#[test]
fn undoing_a_move_is_saved_and_sent_and_survives_a_restart() {
    let (dir, clock, e) = setup();
    let id = active(e.mark_mob()).marks[0].id;
    e.move_mob_mark(id, dev2()).unwrap();
    let rx = e.subscribe();
    clock.advance(3);
    e.undo_mob_move(id).unwrap();
    assert!(
        drain(&rx).iter().any(
            |ev| matches!(ev, EngineEvent::Mob(MobState::Active(a)) if a.marks[0].pos.is_none())
        ),
        "the undo is sent"
    );
    assert!(saved_json(&dir)["marks"][0]["pos"].is_null());

    // Nothing left to take back, and a mark that is not there.
    assert!(matches!(
        e.undo_mob_move(id),
        Err(EngineError::InvalidInput(_))
    ));
    assert!(matches!(
        e.undo_mob_move(Uuid::new_v4()),
        Err(EngineError::NotFound)
    ));

    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(active(e.mob_state()).marks[0].pos, None);
}

#[test]
fn filling_a_pending_mark_is_saved() {
    let (dir, clock, e) = setup();
    e.mark_mob();
    assert!(saved_json(&dir)["marks"][0]["pos"].is_null());
    clock.advance(5);
    e.push_fix(fix_at(dev(), &clock));
    let j = saved_json(&dir);
    assert_eq!(j["marks"][0]["pos"]["lat"], dev().lat);
    assert!(!j["marks"][0]["filled_at"].is_null());
}

#[test]
fn unreadable_setting_sounds_state_lost() {
    let (dir, clock, e) = setup();
    drop(e);
    write_setting(&dir, "mob", "{ not json");
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert!(a.marks.is_empty());
    assert!(a.sounding);
    assert_eq!(is_state_lost(&a), Some(false));
    assert!(!a.restored);
    assert_eq!(
        e.mob_restore_error().as_deref(),
        Some("MOB STATE LOST ON RESTART \u{2014} mark again if still needed")
    );
    assert_eq!(
        read_setting(&dir, "mob_unreadable").as_deref(),
        Some("{ not json")
    );
}

#[test]
fn unreadable_setting_then_silence_keeps_original_json() {
    let (dir, clock, e) = setup();
    drop(e);
    write_setting(&dir, "mob", "{ not json");
    let e = open(config(dir.path(), &clock));
    e.silence_mob();
    let a = active(e.mob_state());
    assert!(!a.sounding);
    assert_eq!(a.save_error, None);
    assert_eq!(
        read_setting(&dir, "mob_unreadable").as_deref(),
        Some("{ not json")
    );
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("{ not json"));
    // Ticks do not touch it either.
    tick_for(&e, &clock, 12);
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("{ not json"));
}

#[test]
fn restore_with_bad_target_id_sounds_state_lost() {
    // JSON that parses but that restore cannot use safely.
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    e.silence_mob();
    let good = saved_json(&dir);
    let mark = good["marks"][0].clone();
    let cases: Vec<(&str, serde_json::Value)> = vec![
        ("bad target", {
            let mut j = good.clone();
            j["target"] = serde_json::json!(Uuid::new_v4().to_string());
            j
        }),
        ("empty marks with a target", {
            let mut j = good.clone();
            j["marks"] = serde_json::json!([]);
            j
        }),
        ("empty marks, silenced", {
            let mut j = good.clone();
            j["marks"] = serde_json::json!([]);
            j["target"] = serde_json::Value::Null;
            j["silenced"] = serde_json::json!(true);
            j
        }),
        ("unknown version", {
            let mut j = good.clone();
            j["version"] = serde_json::json!(99);
            j
        }),
        ("duplicate mark ids", {
            let mut j = good.clone();
            j["marks"] = serde_json::json!([mark.clone(), mark.clone()]);
            j
        }),
        ("silenced flag lost", {
            let mut j = good.clone();
            j.as_object_mut().unwrap().remove("silenced");
            j
        }),
        ("truncated", serde_json::json!("{\"version\":1,\"marks\":[")),
    ];
    let mut e = Some(e);
    for (name, j) in cases {
        drop(e.take());
        let text = match j {
            serde_json::Value::String(s) => s,
            other => other.to_string(),
        };
        // Each case starts without an older copy (one that differs would be
        // kept, not overwritten).
        rusqlite::Connection::open(db_path(&dir))
            .unwrap()
            .execute("DELETE FROM state WHERE key LIKE 'mob_unreadable%'", [])
            .unwrap();
        write_setting(&dir, "mob", &text);
        let e2 = open(config(dir.path(), &clock));
        let a = active(e2.mob_state());
        assert!(a.sounding, "{name}: must sound");
        assert_eq!(is_state_lost(&a), Some(false), "{name}: StateLost");
        assert_eq!(press_acknowledged(&a), None, "{name}: no press cause");
        assert!(a.marks.is_empty(), "{name}");
        assert!(e2.mob_restore_error().is_some(), "{name}");
        assert_eq!(
            read_setting(&dir, "mob_unreadable").as_deref(),
            Some(text.as_str()),
            "{name}: original copied"
        );
        e = Some(e2);
    }
}

#[test]
fn restore_after_kill_before_silence_sounds() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    let before = active(e.mark_mob());
    clock.advance(30);
    let e = restart(&dir, &clock, e);
    let a = active(e.mob_state());
    assert!(a.sounding);
    assert!(a.restored);
    assert_eq!(press_acknowledged(&a), Some(false));
    assert_eq!(a.marks.len(), 1);
    assert_eq!(a.marks[0].id, before.marks[0].id);
    assert_eq!(a.marks[0].pressed_at, before.marks[0].pressed_at);
    assert_eq!(a.marks[0].pos, Some(dev()));
    assert_eq!(a.target, Some(before.marks[0].id));
    assert_eq!(e.mob_restore_error(), None);
    assert_eq!(a.save_error, None);
}

#[test]
fn restore_after_silence_is_quiet_with_restored_note() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    e.silence_mob();
    let e = restart(&dir, &clock, e);
    let a = active(e.mob_state());
    assert!(!a.sounding);
    assert!(a.restored);
    assert_eq!(press_acknowledged(&a), Some(true));
    // Without GPS the timers started at open still raise GpsLost after 30 s.
    tick_for(&e, &clock, 31);
    let a = active(e.mob_state());
    assert!(has_gps_lost(&a));
    assert!(a.sounding);
}

#[test]
fn restore_keeps_pressed_at_and_fill_window() {
    let (dir, clock, e) = setup();
    let before = active(e.mark_mob());
    assert_eq!(before.marks[0].pos, None);
    clock.advance(11 * 60);
    let e = restart(&dir, &clock, e);
    e.push_fix(fix_at(dev(), &clock));
    let a = active(e.mob_state());
    assert_eq!(a.marks[0].pressed_at, before.marks[0].pressed_at);
    assert_eq!(a.marks[0].pos, None, "11 min after the press: not filled");
}

#[test]
fn restore_pending_mark_within_window_is_filled_and_saved() {
    let (dir, clock, e) = setup();
    e.mark_mob();
    clock.advance(120);
    let e = restart(&dir, &clock, e);
    e.push_fix(fix_at(dev(), &clock));
    let a = active(e.mob_state());
    assert_eq!(a.marks[0].pos, Some(dev()));
    assert_eq!(saved_json(&dir)["marks"][0]["pos"]["lat"], dev().lat);
}

#[test]
fn clear_with_pending_mark_uses_last_known_with_note() {
    let (_d, clock, e) = setup();
    let t0 = clock.now();
    e.push_fix(fix_at(dev(), &clock));
    clock.advance(360);
    e.tick();
    let a = active(e.mark_mob());
    let id = a.marks[0].id;
    assert_eq!(a.marks[0].pos, None);
    clock.advance(60);
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.saved, vec![id]);
    assert!(report.skipped.is_empty());
    assert_eq!(e.mob_state(), MobState::Inactive);
    let w = e.list_waypoints().unwrap();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].id, id);
    assert_eq!(w[0].pos, dev());
    assert_eq!(w[0].name, "MOB 1 02:06");
    assert_eq!(w[0].sym.as_deref(), Some("mob"));
    assert_eq!(w[0].created, Some(t0 + Duration::seconds(360)));
    assert_eq!(
        w[0].note.as_deref(),
        Some("MOB position never fixed; last known position, 6 min old")
    );
}

#[test]
fn clear_with_no_position_at_all_skips_and_reports() {
    let (dir, _c, e) = setup();
    e.mark_mob();
    let report = e.clear_mob(0).unwrap();
    assert!(report.saved.is_empty());
    assert_eq!(report.skipped, vec![1]);
    assert!(e.list_waypoints().unwrap().is_empty());
    assert_eq!(e.mob_state(), MobState::Inactive);
    assert_eq!(read_setting(&dir, "mob"), None);
}

#[test]
fn clear_transaction_fails_no_waypoints_and_still_active() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    let id = active(e.mark_mob()).marks[0].id;
    let saved_before = read_setting(&dir, "mob").unwrap();
    let rx = e.subscribe();
    let lock = lock_main(&dir);
    let locks = Engine::data_locks_on_this_thread();
    assert!(e.clear_mob(0).is_err());
    // Main waits its usual 5 s once, with `core` released
    // (tests/safety.rs): one turn on `data`, no retry. Counted, not timed.
    assert_eq!(
        Engine::data_locks_on_this_thread() - locks,
        1,
        "the clear waited on main more than once"
    );
    unlock(lock);
    assert!(e.list_waypoints().unwrap().is_empty());
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some(&*saved_before));
    let a = active(e.mob_state());
    assert!(a.sounding, "still active and sounding");
    assert_eq!(a.marks[0].id, id);
    assert!(
        !drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Mob(MobState::Inactive)))
    );
    // A retry works and uses the mark id, so it never duplicates.
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.saved, vec![id]);
}

#[test]
fn cleared_waypoint_ids_equal_mark_ids() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    let id = active(e.mark_mob()).marks[0].id;
    // A waypoint with that id already exists (an earlier clear that wrote
    // it but whose delete was lost): the clear upserts it.
    e.save_waypoint(&Waypoint {
        id,
        name: "old".into(),
        pos: dev2(),
        sym: None,
        note: None,
        created: None,
        eta: None,
    })
    .unwrap();
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.saved, vec![id]);
    let w = e.list_waypoints().unwrap();
    assert_eq!(w.len(), 1, "no duplicate");
    assert_eq!(w[0].id, id);
    assert_eq!(w[0].pos, dev());
    assert_eq!(w[0].name, "MOB 1 02:00");
    assert_eq!(read_setting(&dir, "mob"), None);
}

/// The saved mark's name after a clear with `offset_min`; the press is at
/// 02:00 UTC.
fn cleared_name(offset_min: i32) -> String {
    let (_d, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    let id = active(e.mark_mob()).marks[0].id;
    let report = e.clear_mob(offset_min).unwrap();
    assert_eq!(report.saved, vec![id], "offset {offset_min}");
    assert_eq!(e.mob_state(), MobState::Inactive, "offset {offset_min}");
    e.list_waypoints().unwrap()[0].name.clone()
}

#[test]
fn saved_mark_is_named_in_local_time() {
    assert_eq!(cleared_name(5 * 60 + 30), "MOB 1 07:30");
    // West of Greenwich: the local time is on the day before.
    assert_eq!(cleared_name(-(3 * 60 + 15)), "MOB 1 22:45");
    assert_eq!(cleared_name(0), "MOB 1 02:00");
    assert_eq!(cleared_name(14 * 60), "MOB 1 16:00");
    assert_eq!(cleared_name(-12 * 60), "MOB 1 14:00");
}

#[test]
fn an_absurd_offset_still_clears_and_names_in_utc() {
    for offset in [
        18 * 60 + 1,
        -(18 * 60 + 1),
        1440,
        100_000,
        i32::MAX,
        i32::MIN,
    ] {
        assert_eq!(cleared_name(offset), "MOB 1 02:00Z", "offset {offset}");
    }
}

#[test]
fn two_marks_both_saved_as_waypoints_with_sym_mob() {
    let (_d, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    let a1 = active(e.mark_mob());
    clock.advance(75);
    e.push_fix(fix_at(dev2(), &clock));
    let a2 = active(e.mark_mob());
    let (id1, id2) = (a1.marks[0].id, a2.marks[1].id);
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.saved, vec![id1, id2]);
    let mut w = e.list_waypoints().unwrap();
    w.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(w.len(), 2);
    assert_eq!(w[0].name, "MOB 1 02:00");
    assert_eq!(w[1].name, "MOB 2 02:01");
    assert!(w.iter().all(|x| x.sym.as_deref() == Some("mob")));
    assert!(w.iter().all(|x| x.note.is_none()));
    assert_eq!(w[0].pos, dev());
    assert_eq!(w[1].pos, dev2());
}

#[test]
fn clear_sends_inactive_and_removes_the_setting() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let rx = e.subscribe();
    e.clear_mob(0).unwrap();
    assert!(
        drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Mob(MobState::Inactive)))
    );
    assert_eq!(read_setting(&dir, "mob"), None);
    // Inactive: ticks send nothing and a restart finds nothing.
    tick_for(&e, &clock, 2);
    assert!(
        !drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Mob(_)))
    );
    let e = restart(&dir, &clock, e);
    assert_eq!(e.mob_state(), MobState::Inactive);
}

fn data_changes(rx: &std::sync::mpsc::Receiver<EngineEvent>) -> usize {
    drain(rx)
        .iter()
        .filter(|ev| matches!(ev, EngineEvent::DataChanged))
        .count()
}

#[test]
fn clear_that_saves_marks_says_the_data_changed() {
    let (_d, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    clock.advance(1);
    e.push_fix(fix_at(dev2(), &clock));
    e.mark_mob();
    let rx = e.subscribe();
    e.clear_mob(0).unwrap();
    assert_eq!(data_changes(&rx), 1, "once, however many marks");
}

#[test]
fn clear_that_saves_nothing_says_no_data_change() {
    let (_d, _c, e) = setup();
    e.mark_mob();
    let rx = e.subscribe();
    e.clear_mob(0).unwrap();
    assert_eq!(data_changes(&rx), 0);
}

#[test]
fn a_clear_that_fails_after_saving_says_the_data_changed() {
    let (_d, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let e = std::sync::Arc::new(e);
    let inner = std::sync::Arc::downgrade(&e);
    e.pause_clear_after_waypoints(Some(std::sync::Arc::new(move || {
        inner.upgrade().unwrap().mark_mob();
    })));
    let rx = e.subscribe();
    assert!(e.clear_mob(0).is_err(), "a newer press is never cleared");
    assert_eq!(e.list_waypoints().unwrap().len(), 1, "the first mark stays");
    assert_eq!(data_changes(&rx), 1);
}

#[test]
fn clear_when_inactive_is_ok_and_writes_nothing() {
    let (dir, _c, e) = setup();
    write_setting(&dir, "mob", "sentinel");
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report, MobClearReport::default());
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("sentinel"));
    assert!(e.list_waypoints().unwrap().is_empty());
}

#[test]
fn clear_after_state_lost_removes_mob_keeps_unreadable_copy() {
    let (dir, clock, e) = setup();
    drop(e);
    write_setting(&dir, "mob", "{ not json");
    let e = open(config(dir.path(), &clock));
    assert!(e.mob_restore_error().is_some());
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report, MobClearReport::default());
    assert_eq!(e.mob_state(), MobState::Inactive);
    assert_eq!(e.mob_restore_error(), None);
    assert_eq!(read_setting(&dir, "mob"), None);
    assert_eq!(
        read_setting(&dir, "mob_unreadable").as_deref(),
        Some("{ not json")
    );
}

#[test]
fn clear_offers_route_back_and_resume_works() {
    let (_d, clock, e) = setup();
    let route = saved_route(&e);
    e.activate_route(route).unwrap();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    // Resuming during the MOB is refused.
    assert!(matches!(
        e.resume_suspended_route(),
        Err(EngineError::InvalidInput(_))
    ));
    let report = e.clear_mob(0).unwrap();
    assert_eq!(
        report.resume_route,
        Some((route, "Harbour run".to_string()))
    );
    assert_eq!(e.active_route_id(), None);
    e.resume_suspended_route().unwrap();
    assert_eq!(e.active_route_id(), Some(route));
    assert!(matches!(
        e.resume_suspended_route(),
        Err(EngineError::NotFound)
    ));
    // Following works again.
    clock.advance(1);
    e.push_fix(fix_at(dev(), &clock));
    assert!(e.follow_status().is_some());
}

#[test]
fn discard_suspended_route_drops_the_offer() {
    let (_d, _c, e) = setup();
    let route = saved_route(&e);
    e.activate_route(route).unwrap();
    e.mark_mob();
    e.clear_mob(0).unwrap();
    e.discard_suspended_route();
    assert!(matches!(
        e.resume_suspended_route(),
        Err(EngineError::NotFound)
    ));
    assert_eq!(e.active_route_id(), None);
}

#[test]
fn an_unanswered_route_offer_comes_back_at_the_next_clear() {
    let (_d, _c, e) = setup();
    let route = saved_route(&e);
    e.activate_route(route).unwrap();
    e.mark_mob();
    e.clear_mob(0).unwrap();
    e.mark_mob();
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.resume_route.map(|(id, _)| id), Some(route));
    e.resume_suspended_route().unwrap();
    assert_eq!(e.active_route_id(), Some(route));
}

#[test]
fn restart_during_mob_keeps_the_route_to_resume() {
    let (dir, clock, e) = setup();
    let route = saved_route(&e);
    e.activate_route(route).unwrap();
    e.mark_mob();
    let e = restart(&dir, &clock, e);
    assert!(
        active(e.mob_state()).suspended_route.is_some(),
        "the suspended route is saved in the safety file"
    );
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.resume_route.map(|(id, _)| id), Some(route));
    e.resume_suspended_route().unwrap();
    assert_eq!(e.active_route_id(), Some(route));
}

#[test]
fn clear_stops_and_saves_the_mob_track() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let id = e.recording_track().expect("the press starts a track");
    clock.advance(20);
    e.push_fix(fix_at(dev2(), &clock));
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.track, MobClearTrack::Saved);
    assert_eq!(e.recording_track(), None);
    let points = e.get_track(id).unwrap().points.len();
    assert!(points >= 1, "it is kept with its points");
    // Stopped: a later fix adds nothing.
    clock.advance(20);
    e.push_fix(fix_at(dev(), &clock));
    assert_eq!(e.get_track(id).unwrap().points.len(), points);
    let e = restart(&dir, &clock, e);
    assert_eq!(e.recording_track(), None, "no record after a restart");
    // A second press starts a new track.
    e.mark_mob();
    let second = e.recording_track().expect("a new track");
    assert_ne!(second, id);
    assert_eq!(e.list_tracks().unwrap().len(), 2);
}

#[test]
fn a_second_press_after_a_clear_starts_a_new_track() {
    let (_d, _clock, e) = setup();
    e.mark_mob();
    let id = e.recording_track().unwrap();
    e.clear_mob(0).unwrap();
    e.mark_mob();
    assert_ne!(e.recording_track().expect("a new track"), id);
}

#[test]
fn a_mob_track_with_no_points_is_not_reported() {
    let (_d, _clock, e) = setup();
    e.mark_mob();
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.track, MobClearTrack::None);
    assert_eq!(e.recording_track(), None);
}

#[test]
fn a_persons_track_carries_on_after_a_clear() {
    for restarted in [false, true] {
        let (dir, clock, mut e) = setup();
        let mine = e.start_track("Passage").unwrap();
        e.push_fix(fix_at(dev(), &clock));
        e.mark_mob();
        if restarted {
            e = restart(&dir, &clock, e);
        }
        let report = e.clear_mob(0).unwrap();
        assert_eq!(report.track, MobClearTrack::None, "{restarted}");
        assert_eq!(e.recording_track(), Some(mine), "{restarted}");
        let e = restart(&dir, &clock, e);
        assert_eq!(e.recording_track(), Some(mine), "{restarted}");
    }
}

#[test]
fn a_track_started_during_the_mob_carries_on_after_a_clear() {
    let (dir, clock, e) = setup();
    e.mark_mob();
    let mine = e.start_track("Mine").unwrap();
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.track, MobClearTrack::None);
    assert_eq!(e.recording_track(), Some(mine));
    let e = restart(&dir, &clock, e);
    assert_eq!(e.recording_track(), Some(mine));
}

#[test]
fn a_mob_track_the_person_stopped_is_not_reported_by_clear() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let ours = e.recording_track().unwrap().to_string();
    e.stop_track().unwrap();
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.track, MobClearTrack::None);
    assert_eq!(e.recording_track(), None);
    let key = read_setting(&dir, "mob_track").expect("the ended key stays");
    assert!(
        key.contains(&ours) && key.contains("\"ended\":true"),
        "{key}"
    );
    let e = restart(&dir, &clock, e);
    assert_eq!(e.recording_track(), None);
}

/// A person's track that main names only after man overboard started its
/// own: the MOB's is ours, the person's is to be recorded again.
fn displaced_track(dir: &TempDir, clock: &FakeClock, e: Engine) -> (Engine, Uuid, Uuid) {
    let mine = e.start_track("Passage").unwrap();
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    drop(e);
    let held = lock_main(dir);
    let e = open(config(dir.path(), clock));
    e.set_data_retry(std::time::Duration::from_millis(100));
    e.mark_mob();
    let ours = e.recording_track().expect("a MOB track");
    unlock(held);
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(30)));
    assert_eq!(e.recording_track(), Some(ours));
    (e, ours, mine)
}

#[test]
fn clear_records_the_displaced_persons_track_again() {
    let (dir, clock, e) = setup();
    let (e, ours, mine) = displaced_track(&dir, &clock, e);
    e.clear_mob(0).unwrap();
    assert_eq!(e.recording_track(), Some(mine));
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    let e = restart(&dir, &clock, e);
    assert_eq!(e.recording_track(), Some(mine));
    assert_ne!(e.recording_track(), Some(ours));
}

/// The MOB is still on and the same track records, also after a restart.
fn assert_still_on_with_track(dir: &TempDir, clock: &FakeClock, e: Engine, id: Uuid) {
    assert!(matches!(e.mob_state(), MobState::Active(_)));
    assert_eq!(e.recording_track(), Some(id));
    tick_for(&e, clock, 12);
    let e = restart(dir, clock, e);
    assert!(matches!(e.mob_state(), MobState::Active(_)));
    assert_eq!(e.recording_track(), Some(id));
}

#[test]
fn a_clear_that_cannot_save_the_marks_leaves_the_track_going() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let id = e.recording_track().unwrap();
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    let held = lock_main(&dir);
    assert!(e.clear_mob(0).is_err());
    unlock(held);
    assert_still_on_with_track(&dir, &clock, e, id);
}

#[test]
fn a_clear_the_safety_file_refuses_leaves_the_track_going() {
    // Every write refused, then only the MOB's delete.
    for only_delete in [false, true] {
        let (dir, clock, e) = setup();
        e.mark_mob();
        let id = e.recording_track().unwrap();
        let c = rusqlite::Connection::open(db_path(&dir)).unwrap();
        if only_delete {
            c.execute_batch(
                "CREATE TRIGGER keep_mob BEFORE DELETE ON state WHEN OLD.key = 'mob'
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        } else {
            e.fail_safety_writes(true);
        }
        assert!(e.clear_mob(0).is_err(), "{only_delete}");
        if only_delete {
            c.execute_batch("DROP TRIGGER keep_mob").unwrap();
        } else {
            e.fail_safety_writes(false);
        }
        let key = read_setting(&dir, "mob_track").expect("saved");
        assert!(key.contains("\"ended\":false"), "{key}");
        assert_still_on_with_track(&dir, &clock, e, id);
    }
}

#[test]
fn a_clear_that_cannot_remove_the_backup_file_leaves_the_track_going() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let (e, c) = pending_backup_mob(&dir, &clock);
    c.execute_batch("DROP TRIGGER refuse_mob").unwrap();
    let id = e.recording_track().expect("a MOB track");
    std::fs::remove_file(sidecar(&dir)).unwrap();
    std::fs::create_dir_all(sidecar(&dir).join("x")).unwrap();
    assert!(e.clear_mob(0).is_err());
    let key = read_setting(&dir, "mob_track").expect("written back");
    assert!(key.contains("\"ended\":false"), "{key}");
    assert_still_on_with_track(&dir, &clock, e, id);
}

#[test]
fn a_refused_track_key_never_fails_the_clear() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let id = e.recording_track().unwrap();
    clock.advance(20);
    e.push_fix(fix_at(dev2(), &clock));
    refuse_key(&dir, "mob_track", true);
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.track, MobClearTrack::Saved);
    assert_eq!(e.mob_state(), MobState::Inactive);
    assert_eq!(e.recording_track(), None);
    assert_eq!(read_setting(&dir, "mob"), None);
    // The track's end is written once the file takes it.
    refuse_key(&dir, "mob_track", false);
    tick_for(&e, &clock, 12);
    let key = read_setting(&dir, "mob_track").expect("saved");
    assert!(
        key.contains(&id.to_string()) && key.contains("\"ended\":true"),
        "{key}"
    );
}

#[test]
fn a_press_during_a_clear_leaves_the_track_going() {
    let (_d, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let id = e.recording_track().unwrap();
    let e = std::sync::Arc::new(e);
    let inner = std::sync::Arc::downgrade(&e);
    e.pause_clear_after_waypoints(Some(std::sync::Arc::new(move || {
        inner.upgrade().unwrap().mark_mob();
    })));
    assert!(e.clear_mob(0).is_err());
    assert_eq!(e.recording_track(), Some(id));
}

/// Clear while another program takes main just before the MOB is deleted:
/// the returned connection holds it. A fix is queued meanwhile.
fn clear_with_main_taken(
    dir: &TempDir,
    clock: &FakeClock,
    e: &std::sync::Arc<Engine>,
) -> (dhruva_engine::MobClearReport, rusqlite::Connection) {
    let held = std::sync::Arc::new(std::sync::Mutex::new(None));
    let inner = std::sync::Arc::downgrade(e);
    let (slot, path, clock) = (held.clone(), dir.path().to_path_buf(), clock.clone());
    e.pause_clear_after_waypoints(Some(std::sync::Arc::new(move || {
        let c = rusqlite::Connection::open(path.join("data").join("dhruva.sqlite")).unwrap();
        c.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        c.execute_batch("BEGIN IMMEDIATE").unwrap();
        *slot.lock().unwrap() = Some(c);
        clock.advance(20);
        inner.upgrade().unwrap().push_fix(fix_at(dev2(), &clock));
    })));
    let report = e.clear_mob(0).unwrap();
    e.pause_clear_after_waypoints(None);
    let c = held.lock().unwrap().take().expect("the hook ran");
    (report, c)
}

#[test]
fn a_busy_main_file_gives_not_yet_and_the_points_come_later() {
    let (dir, clock, e) = setup();
    e.set_track_retry(std::time::Duration::from_millis(100));
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let id = e.recording_track().unwrap();
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    let e = std::sync::Arc::new(e);
    let (report, held) = clear_with_main_taken(&dir, &clock, &e);
    assert_eq!(report.track, MobClearTrack::NotYet);
    assert_eq!(e.mob_state(), MobState::Inactive);
    assert_eq!(e.recording_track(), None);
    unlock(held);
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    assert!(
        e.get_track(id)
            .unwrap()
            .points
            .iter()
            .any(|p| p.pos == dev2())
    );
}

#[test]
fn a_kill_before_main_hears_of_the_stop_does_not_take_the_track_up() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    let e = std::sync::Arc::new(e);
    let (_report, held) = clear_with_main_taken(&dir, &clock, &e);
    // Closed while main still names the track.
    drop(std::sync::Arc::into_inner(e).expect("the only owner"));
    let named: String = held
        .query_row(
            "SELECT value FROM settings WHERE key = 'recording_track'",
            [],
            |r| r.get(0),
        )
        .expect("main still names a track");
    assert!(!named.is_empty());
    unlock(held);
    let e = open(config(dir.path(), &clock));
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(30)));
    assert_eq!(e.recording_track(), None);
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    let e = restart(&dir, &clock, e);
    assert_eq!(e.recording_track(), None);
}

#[test]
fn clear_resets_save_error_and_retry() {
    let (dir, clock, e) = setup();
    let lock = lock_db(&dir);
    e.mark_mob();
    assert!(active(e.mob_state()).save_error.is_some());
    unlock(lock);
    e.clear_mob(0).unwrap();
    // After the clear and before any press, ticks past 10 s write nothing.
    write_setting(&dir, "mob", "sentinel");
    tick_for(&e, &clock, 12);
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("sentinel"));
    // The next MOB starts clean: no stale error, not "restored".
    let rx = e.subscribe();
    e.mark_mob();
    let a = active(e.mob_state());
    assert_eq!(a.save_error, None);
    assert!(!a.restored);
    assert!(
        drain(&rx).iter().all(|ev| !matches!(
            ev,
            EngineEvent::Mob(MobState::Active(a)) if a.save_error.is_some()
        )),
        "a stale save error was sent"
    );
    assert_ne!(read_setting(&dir, "mob").as_deref(), Some("sentinel"));
}

fn junk_then_open(dir: &TempDir, clock: &FakeClock, e: Engine, junk: &str) -> Engine {
    drop(e);
    write_setting(dir, "mob", junk);
    open(config(dir.path(), clock))
}

/// Make the copy of an unreadable MOB fail (or work again).
fn refuse_copy(dir: &TempDir, on: bool) {
    let c = rusqlite::Connection::open(db_path(dir)).unwrap();
    if on {
        c.execute_batch(
            "CREATE TRIGGER refuse_copy BEFORE INSERT ON state
             WHEN NEW.key = 'mob_unreadable'
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    } else {
        c.execute_batch("DROP TRIGGER refuse_copy").unwrap();
    }
}

#[test]
fn press_after_state_lost_is_saved_and_restored() {
    let (dir, clock, e) = setup();
    let e = junk_then_open(&dir, &clock, e, "{ junk");
    e.push_fix(fix_at(dev(), &clock));
    let id = active(e.mark_mob()).marks[0].id;
    assert_eq!(active(e.mob_state()).save_error, None);
    assert_eq!(saved_json(&dir)["marks"].as_array().unwrap().len(), 1);
    // Restart twice: the new marks come back and StateLost does not.
    let mut e = e;
    for _ in 0..2 {
        e = restart(&dir, &clock, e);
        let a = active(e.mob_state());
        assert_eq!(a.marks.len(), 1);
        assert_eq!(a.marks[0].id, id);
        assert_eq!(is_state_lost(&a), None, "StateLost came back");
        assert!(a.restored);
        assert_eq!(e.mob_restore_error(), None);
    }
    // The old JSON is kept.
    assert_eq!(
        read_setting(&dir, "mob_unreadable").as_deref(),
        Some("{ junk")
    );
}

#[test]
fn state_lost_silence_without_marks_keeps_junk() {
    let (dir, clock, e) = setup();
    let e = junk_then_open(&dir, &clock, e, "{ junk");
    e.silence_mob();
    assert!(!active(e.mob_state()).sounding);
    assert_eq!(active(e.mob_state()).save_error, None);
    tick_for(&e, &clock, 12);
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("{ junk"));
    let e = restart(&dir, &clock, e);
    let a = active(e.mob_state());
    assert_eq!(is_state_lost(&a), Some(false), "StateLost sounds again");
    assert!(a.sounding);
}

#[test]
fn failed_unreadable_copy_keeps_original_and_warns() {
    let (dir, clock, e) = setup();
    drop(e);
    write_setting(&dir, "mob", "{ junk");
    refuse_copy(&dir, true);
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert!(a.sounding);
    assert_eq!(is_state_lost(&a), Some(false));
    let err = e.mob_restore_error().expect("restore error");
    assert!(err.contains("copy could not be kept"), "{err}");
    // A press cannot be saved: the junk is the only copy.
    e.push_fix(fix_at(dev(), &clock));
    let a = active(e.mark_mob());
    assert!(a.sounding);
    assert!(active(e.mob_state()).save_error.is_some());
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("{ junk"));
    assert_eq!(read_setting(&dir, "mob_unreadable"), None);
    // The copy works again; the tick retries it at +10 s, then saves.
    refuse_copy(&dir, false);
    tick_for(&e, &clock, 9);
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("{ junk"));
    tick_for(&e, &clock, 1);
    assert_eq!(
        read_setting(&dir, "mob_unreadable").as_deref(),
        Some("{ junk")
    );
    assert_eq!(saved_json(&dir)["marks"].as_array().unwrap().len(), 1);
    assert_eq!(active(e.mob_state()).save_error, None);
}

#[test]
fn clear_after_failed_copy_keeps_unreadable_json() {
    let (dir, clock, e) = setup();
    drop(e);
    write_setting(&dir, "mob", "{ junk");
    refuse_copy(&dir, true);
    let e = open(config(dir.path(), &clock));
    // The copy cannot be written in the clear's transaction either: the
    // clear fails and changes nothing.
    assert!(e.clear_mob(0).is_err());
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("{ junk"));
    assert!(matches!(e.mob_state(), MobState::Active(_)));
    refuse_copy(&dir, false);
    // Straight away, before any tick: the copy goes in with the clear.
    e.clear_mob(0).unwrap();
    assert_eq!(read_setting(&dir, "mob"), None);
    assert_eq!(
        read_setting(&dir, "mob_unreadable").as_deref(),
        Some("{ junk")
    );
    assert_eq!(e.mob_state(), MobState::Inactive);
}

#[test]
fn restore_does_not_overwrite_different_mob_unreadable() {
    let (dir, clock, e) = setup();
    drop(e);
    write_setting(&dir, "mob_unreadable", "OLD");
    write_setting(&dir, "mob", "{ junk");
    let e = open(config(dir.path(), &clock));
    assert_eq!(read_setting(&dir, "mob_unreadable").as_deref(), Some("OLD"));
    let err = e.mob_restore_error().expect("restore error");
    assert!(err.contains("mob_unreadable"), "{err}");
    // The new junk is kept apart, so a press can still be saved.
    assert_eq!(
        read_setting(&dir, "mob_unreadable_2").as_deref(),
        Some("{ junk")
    );
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    assert_eq!(active(e.mob_state()).save_error, None);
    assert_eq!(saved_json(&dir)["marks"].as_array().unwrap().len(), 1);
}

#[test]
fn restored_mob_starts_a_track_when_none_records() {
    let (dir, clock, e) = setup();
    e.mark_mob();
    e.stop_track().unwrap();
    assert_eq!(e.recording_track(), None);
    let e = restart(&dir, &clock, e);
    let id = e.recording_track().expect("a track records");
    assert!(e.get_track(id).unwrap().name.starts_with("MOB "));
    assert_eq!(e.list_tracks().unwrap().len(), 2, "the first one is kept");
}

#[test]
fn press_starts_one_named_track_in_main() {
    let (_d, _clock, e) = setup();
    e.mark_mob();
    let id = e.recording_track().expect("a track records");
    assert!(e.get_track(id).unwrap().name.starts_with("MOB "));
    assert_eq!(e.list_tracks().unwrap().len(), 1, "no orphan row");
}

#[test]
fn locked_file_tick_event_first_and_waits_do_not_stack() {
    let (dir, clock, e) = setup();
    let lock = lock_db(&dir);
    e.mark_mob(); // the save meets the lock (the track start is queued)
    let rx = e.subscribe();
    clock.advance(10);
    let before = e.safety_write_attempts();
    e.tick(); // the save retry is due
    // Counted, not timed: wall time flakes under load.
    assert_eq!(e.safety_write_attempts() - before, 1, "one try per tick");
    assert!(
        drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Mob(MobState::Active(_)))),
        "no Mob event"
    );
    // The save waits 10 s: the next tick does not touch the file.
    clock.advance(1);
    let before = e.safety_write_attempts();
    e.tick();
    assert_eq!(e.safety_write_attempts(), before);
    unlock(lock);
}

/// A followed route and a MOB: the press, the save retry and the follow
/// retry all meet the lock. One tick tries the file once, not twice.
#[test]
fn locked_file_tick_with_a_followed_route_tries_the_file_once() {
    let (dir, clock, e) = setup();
    let route = saved_route(&e);
    e.activate_route(route).unwrap();
    let lock = lock_db(&dir);
    e.mark_mob(); // save fails; the follow move fails too: both are due later
    let rx = e.subscribe();
    clock.advance(10);
    let before = e.safety_write_attempts();
    e.tick();
    assert_eq!(
        e.safety_write_attempts() - before,
        1,
        "tick tried the file twice"
    );
    assert!(
        drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::Mob(MobState::Active(_)))),
        "no Mob event"
    );
    // The follow retry runs on the next tick, with the file free.
    unlock(lock);
    clock.advance(1);
    let before = e.safety_write_attempts();
    e.tick();
    assert_eq!(e.safety_write_attempts() - before, 1, "follow retry");
    // The save retry is due 10 s after its failed try.
    clock.advance(10);
    e.tick();
    assert_eq!(active(e.mob_state()).save_error, None);
    clock.advance(1);
    let before = e.safety_write_attempts();
    e.tick();
    assert_eq!(e.safety_write_attempts(), before, "nothing left to retry");
}

#[test]
fn failed_save_on_a_fill_sets_save_error() {
    let (dir, clock, e) = setup();
    e.mark_mob(); // pending, saved
    assert_eq!(active(e.mob_state()).save_error, None);
    let lock = lock_db(&dir);
    clock.advance(5);
    let rx = e.subscribe();
    e.push_fix(fix_at(dev(), &clock));
    let evs = drain(&rx);
    let a = active(e.mob_state());
    assert_eq!(a.marks[0].pos, Some(dev()));
    assert!(a.save_error.is_some());
    // The fill event came first, without the error.
    let first = evs.iter().find_map(|ev| match ev {
        EngineEvent::Mob(MobState::Active(a)) => Some(a),
        _ => None,
    });
    assert_eq!(first.expect("event").save_error, None);
    unlock(lock);
    clock.advance(10);
    e.tick();
    assert_eq!(active(e.mob_state()).save_error, None);
    assert_eq!(saved_json(&dir)["marks"][0]["pos"]["lat"], dev().lat);
}

#[test]
fn resume_after_the_route_was_deleted_is_not_found() {
    let (_d, _c, e) = setup();
    let route = saved_route(&e);
    e.activate_route(route).unwrap();
    e.mark_mob();
    e.delete_route(route).unwrap();
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.resume_route, None);
    assert!(matches!(
        e.resume_suspended_route(),
        Err(EngineError::NotFound)
    ));
}

#[test]
fn restore_rejects_positions_out_of_range() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let good = saved_json(&dir);
    let cases: Vec<(&str, Vec<&str>, serde_json::Value)> = vec![
        ("pos lat", vec!["pos", "lat"], serde_json::json!(123.0)),
        ("pos lon", vec!["pos", "lon"], serde_json::json!(-200.0)),
        (
            "last_known lat",
            vec!["last_known"],
            serde_json::json!({"pos": {"lat": 91.0, "lon": 0.0}, "received_at": "2026-12-20T02:00:00Z"}),
        ),
        (
            "history lon",
            vec!["history"],
            serde_json::json!([{"lat": 0.0, "lon": 181.0}]),
        ),
    ];
    let mut e = Some(e);
    for (name, path, value) in cases {
        drop(e.take());
        let mut j = good.clone();
        let mut node = &mut j["marks"][0];
        for k in &path[..path.len() - 1] {
            node = &mut node[*k];
        }
        node[path[path.len() - 1]] = value;
        write_setting(&dir, "mob", &j.to_string());
        let e2 = open(config(dir.path(), &clock));
        let a = active(e2.mob_state());
        assert_eq!(is_state_lost(&a), Some(false), "{name}: StateLost");
        assert!(a.marks.is_empty(), "{name}");
        e = Some(e2);
    }
}

fn refuse_key(dir: &TempDir, key: &str, on: bool) {
    let c = rusqlite::Connection::open(db_path(dir)).unwrap();
    if on {
        c.execute_batch(&format!(
            "CREATE TRIGGER refuse_key BEFORE INSERT ON state
             WHEN NEW.key = '{key}'
             BEGIN SELECT RAISE(ABORT, 'refused'); END;"
        ))
        .unwrap();
    } else {
        c.execute_batch("DROP TRIGGER refuse_key").unwrap();
    }
}

#[test]
fn failed_copy_to_numbered_key_never_overwrites_older_copy() {
    let (dir, clock, e) = setup();
    drop(e);
    write_setting(&dir, "mob_unreadable", "OLD");
    write_setting(&dir, "mob", "{ junk");
    refuse_key(&dir, "mob_unreadable_2", true);
    let e = open(config(dir.path(), &clock));
    let err = e.mob_restore_error().expect("restore error");
    assert!(err.contains("copy could not be kept"), "{err}");
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    assert!(active(e.mob_state()).save_error.is_some());
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("{ junk"));
    refuse_key(&dir, "mob_unreadable_2", false);
    tick_for(&e, &clock, 10);
    assert_eq!(read_setting(&dir, "mob_unreadable").as_deref(), Some("OLD"));
    assert_eq!(
        read_setting(&dir, "mob_unreadable_2").as_deref(),
        Some("{ junk")
    );
    assert_eq!(saved_json(&dir)["marks"].as_array().unwrap().len(), 1);
    assert_eq!(active(e.mob_state()).save_error, None);
    // The error no longer says the copy failed; StateLost still shows.
    let err = e.mob_restore_error().expect("still state lost");
    assert!(err.contains("MOB STATE LOST"), "{err}");
    assert!(!err.contains("could not be kept"), "{err}");
}

#[test]
fn clear_after_failed_numbered_copy_never_overwrites_older_copy() {
    let (dir, clock, e) = setup();
    drop(e);
    write_setting(&dir, "mob_unreadable", "OLD");
    write_setting(&dir, "mob", "{ junk");
    refuse_key(&dir, "mob_unreadable_2", true);
    let e = open(config(dir.path(), &clock));
    assert!(e.clear_mob(0).is_err());
    assert_eq!(read_setting(&dir, "mob").as_deref(), Some("{ junk"));
    assert_eq!(read_setting(&dir, "mob_unreadable").as_deref(), Some("OLD"));
    refuse_key(&dir, "mob_unreadable_2", false);
    // Before any tick retry: the copy goes in with the clear.
    e.clear_mob(0).unwrap();
    assert_eq!(read_setting(&dir, "mob"), None);
    assert_eq!(read_setting(&dir, "mob_unreadable").as_deref(), Some("OLD"));
    assert_eq!(
        read_setting(&dir, "mob_unreadable_2").as_deref(),
        Some("{ junk")
    );
}

// ---- A busy file holds track points in the queue, never stalls `core` ----

#[test]
fn track_point_on_locked_db_does_not_stall_ticks() {
    let (dir, clock, e) = setup();
    e.set_boat_gps(true).unwrap();
    let id = e.start_track("Passage").unwrap();
    e.push_fix(fix_at(dev(), &clock));
    e.arm_anchor(None, 50.0).unwrap();
    clock.advance(20);
    let lock = lock_main(&dir);
    // Counted, not timed: the point goes to the queue; neither call takes
    // a way to main.
    off_main("push_fix", || e.push_fix(fix_at(dev2(), &clock)));
    clock.advance(1);
    off_main("tick", || e.tick());
    unlock(lock);
    clock.advance(20);
    e.push_fix(fix_at(dev(), &clock));
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    let pts = e.get_track(id).unwrap().points;
    assert_eq!(pts.len(), 3, "the queued point is stored after the lock");
    assert_eq!(pts[1].pos, dev2());
    assert_eq!(pts[2].pos, dev());
}

#[test]
fn mob_track_point_on_locked_db_does_not_stall_ticks() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    let id = e.recording_track().expect("MOB track");
    clock.advance(20);
    let lock = lock_main(&dir);
    off_main("push_fix", || e.push_fix(fix_at(dev2(), &clock)));
    let a = active(off_main("the press", || e.mark_mob()));
    assert!(a.sounding);
    clock.advance(1);
    off_main("tick", || e.tick());
    unlock(lock);
    clock.advance(20);
    e.push_fix(fix_at(dev(), &clock));
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    let pts = e.get_track(id).unwrap().points;
    assert_eq!(pts.last().map(|p| p.pos), Some(dev()));
    assert!(
        pts.iter().any(|p| p.pos == dev2()),
        "the queued point was lost"
    );
}

/// Every Mob event's `tick_seq`, in order.
fn tick_seqs(evs: &[EngineEvent]) -> Vec<u64> {
    evs.iter()
        .filter_map(|ev| match ev {
            EngineEvent::Mob(MobState::Active(a)) => Some(a.tick_seq),
            _ => None,
        })
        .collect()
}

#[test]
fn tick_seq_advances_per_tick_not_per_action() {
    let (_d, clock, e) = setup();
    let rx = e.subscribe();
    e.mark_mob();
    let first = *tick_seqs(&drain(&rx)).last().unwrap();
    // Actions leave it alone, however many events they send.
    e.mark_mob();
    e.silence_mob();
    let id = active(e.mob_state()).marks[0].id;
    e.set_mob_target(id).unwrap();
    e.move_mob_mark(id, dev2()).unwrap();
    let after_actions = tick_seqs(&drain(&rx));
    assert!(!after_actions.is_empty());
    assert!(
        after_actions.iter().all(|s| *s == first),
        "actions must not tick: {first} {after_actions:?}"
    );
    // Each tick moves it on by exactly one, with or without marks' time.
    let mut seen = Vec::new();
    for _ in 0..3 {
        clock.advance(1);
        e.tick();
        let s = tick_seqs(&drain(&rx));
        assert_eq!(s.len(), 1, "one event per tick");
        seen.push(s[0]);
    }
    assert_eq!(seen, vec![first + 1, first + 2, first + 3]);
    assert_eq!(active(e.mob_state()).tick_seq, first + 3);
}

// ---- A busy database never loses a MOB, also across a kill ----

fn sidecar(dir: &TempDir) -> PathBuf {
    dir.path().join("data").join("mob.json")
}

fn mark_of(a: &MobActive) -> (Uuid, Option<LatLon>, chrono::DateTime<Utc>) {
    let m = &a.marks[0];
    (m.id, m.pos, m.pressed_at)
}

/// Another connection holds the write lock for `hold`; returns once it has
/// the lock. The sleep is the holder's own beat, not a wait for a job.
fn hold_lock_for(dir: &TempDir, hold: std::time::Duration) -> std::thread::JoinHandle<()> {
    let path = db_path(dir);
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let h = std::thread::spawn(move || {
        let c = rusqlite::Connection::open(path).unwrap();
        c.execute_batch("BEGIN IMMEDIATE").unwrap();
        ready_tx.send(()).unwrap();
        std::thread::sleep(hold);
        c.execute_batch("ROLLBACK").unwrap();
    });
    ready_rx.recv().unwrap();
    h
}

#[test]
fn mob_press_during_a_two_second_write_lock_is_kept_and_saved_later() {
    let (dir, clock, e) = setup();
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(dev(), &clock));
    e.arm_anchor(None, 50.0).unwrap();
    let rx = e.subscribe();
    let holder = hold_lock_for(&dir, std::time::Duration::from_secs(2));
    // (a) quick (one short wait on the busy file, no way to main), active,
    // the position captured.
    let (st, tries) = safety_tries(&e, || off_main("the press", || e.mark_mob()));
    let st = active(st);
    assert_eq!(tries, 1, "the press tried the busy file {tries} times");
    assert!(st.sounding);
    let (id, pos, _) = mark_of(&st);
    assert_eq!(pos, Some(dev()));
    // (b) the save error is in the state and in the event the app gets.
    assert!(active(e.mob_state()).save_error.is_some());
    assert!(drain(&rx).iter().any(|ev| matches!(
        ev,
        EngineEvent::Mob(MobState::Active(a)) if a.save_error.is_some()
    )));
    // (a, d) guidance is live on the next fixes; the tick and the anchor
    // watch run on time while the lock is held.
    // (Dragging needs 3 fixes outside over 5 s; the retry is due at 10 s.)
    for i in 1..=7 {
        clock.advance(1);
        let ((), tries) = safety_tries(&e, || {
            off_main("push_fix", || e.push_fix(fix_at(dev2(), &clock)));
            off_main("tick", || e.tick());
        });
        assert_eq!(tries, 0, "tick {i} waited on the busy file");
    }
    let g = active(e.mob_state()).guidance.expect("live guidance");
    assert!((g.distance_nm - distance_nm(dev2(), dev())).abs() < 1e-6);
    assert!((g.bearing_deg - bearing_deg(dev2(), dev())).abs() < 1e-6);
    assert!(
        matches!(e.anchor_state(), AnchorState::Dragging { .. }),
        "the anchor watch kept running: {:?}",
        e.anchor_state()
    );
    holder.join().unwrap();
    // The lock is free but the retry is not due yet (7 s of 10).
    assert!(active(e.mob_state()).save_error.is_some());
    assert_eq!(read_setting(&dir, "mob"), None);
    // (c) the retry saves it; the error clears.
    clock.advance(3);
    e.push_fix(fix_at(dev2(), &clock));
    e.tick();
    assert_eq!(active(e.mob_state()).save_error, None);
    assert!(read_setting(&dir, "mob").is_some());
    let e = restart(&dir, &clock, e);
    let a = active(e.mob_state());
    assert_eq!(mark_of(&a).0, id);
    assert_eq!(mark_of(&a).1, Some(dev()));
}

#[test]
fn sidecar_and_database_with_the_same_mob_give_one_mark() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    let first = mark_of(&active(e.mark_mob()));
    let json = read_setting(&dir, "mob").expect("saved");
    drop(e);
    // A kill between the write of the backup file and its removal.
    std::fs::write(sidecar(&dir), &json).unwrap();
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert_eq!(a.marks.len(), 1, "no duplicate mark");
    assert_eq!(mark_of(&a), first);
    assert!(!sidecar(&dir).exists(), "the backup file is removed");
    assert_eq!(saved_json(&dir)["marks"].as_array().unwrap().len(), 1);
}

#[test]
fn corrupt_sidecar_sounds_state_lost_and_is_kept() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    std::fs::write(sidecar(&dir), b"{\"version\": 1, \"marks\": [tru").unwrap();
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert_eq!(is_state_lost(&a), Some(false), "StateLost is sounding");
    assert!(a.sounding);
    let why = e.mob_restore_error().expect("the app is told");
    assert!(why.contains("MOB STATE LOST ON RESTART"), "{why}");
    let bad = dir.path().join("data").join("mob.json.bad");
    assert_eq!(
        std::fs::read(&bad).unwrap(),
        b"{\"version\": 1, \"marks\": [tru".to_vec()
    );
    assert!(!sidecar(&dir).exists());
}

#[test]
fn cleared_mob_does_not_come_back_database_path() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    e.mark_mob();
    assert!(read_setting(&dir, "mob").is_some());
    e.clear_mob(0).unwrap();
    let e = restart(&dir, &clock, e);
    assert!(matches!(e.mob_state(), MobState::Inactive));
    assert!(!sidecar(&dir).exists());
}

/// A MOB restored from the old backup file that the safety file has not
/// taken yet (it refuses the `mob` key). The engine is open; the returned
/// connection holds the refusing trigger.
fn pending_backup_mob(dir: &TempDir, clock: &FakeClock) -> (Engine, rusqlite::Connection) {
    let e = open(config(dir.path(), clock));
    e.push_fix(fix_at(dev(), clock));
    e.mark_mob();
    let older = read_setting(dir, "mob").expect("saved");
    clock.advance(5);
    e.mark_mob();
    let newer = read_setting(dir, "mob").expect("saved");
    drop(e);
    let c = rusqlite::Connection::open(db_path(dir)).unwrap();
    c.execute("UPDATE state SET value = ?1 WHERE key = 'mob'", [&older])
        .unwrap();
    c.execute_batch(
        "CREATE TRIGGER refuse_mob BEFORE INSERT ON state WHEN NEW.key = 'mob'
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    std::fs::write(sidecar(dir), newer).unwrap();
    let e = open(config(dir.path(), clock));
    assert!(sidecar(dir).exists(), "kept until a save succeeds");
    (e, c)
}

#[test]
fn cleared_mob_does_not_come_back_backup_file_path() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let (e, c) = pending_backup_mob(&dir, &clock);
    c.execute_batch("DROP TRIGGER refuse_mob").unwrap();
    e.clear_mob(0).unwrap();
    assert!(!sidecar(&dir).exists());
    let e = restart(&dir, &clock, e);
    assert!(matches!(e.mob_state(), MobState::Inactive));
}

#[test]
fn clear_fails_and_mob_stays_when_the_backup_file_cannot_go() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let (e, c) = pending_backup_mob(&dir, &clock);
    c.execute_batch("DROP TRIGGER refuse_mob").unwrap();
    // A folder in the file's place: it cannot be removed as a file.
    std::fs::remove_file(sidecar(&dir)).unwrap();
    std::fs::create_dir_all(sidecar(&dir).join("x")).unwrap();
    assert!(e.clear_mob(0).is_err());
    assert!(matches!(e.mob_state(), MobState::Active(_)));
}

#[test]
fn clear_fails_and_mob_stays_when_the_safety_file_refuses() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(dev(), &clock));
    let id = active(e.mark_mob()).marks[0].id;
    e.fail_safety_writes(true);
    assert!(e.clear_mob(0).is_err());
    assert!(active(e.mob_state()).sounding, "still active");
    assert!(read_setting(&dir, "mob").is_some(), "still saved");
    // Back to normal: the retry clears it, and the mark is saved once.
    e.fail_safety_writes(false);
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.saved, vec![id]);
    assert_eq!(e.list_waypoints().unwrap().len(), 1, "no duplicate mark");
    assert_eq!(read_setting(&dir, "mob"), None);
    let e = restart(&dir, &clock, e);
    assert!(matches!(e.mob_state(), MobState::Inactive));
}

// ---- An unusable backup file never hides a good database MOB ----

/// A pressed MOB saved in the database, then the engine is gone (a kill).
/// Returns the mark.
fn saved_mob_then_kill(
    dir: &TempDir,
    clock: &FakeClock,
) -> (Uuid, Option<LatLon>, chrono::DateTime<Utc>) {
    let e = open(config(dir.path(), clock));
    e.push_fix(fix_at(dev(), clock));
    let m = mark_of(&active(e.mark_mob()));
    assert!(read_setting(dir, "mob").is_some());
    drop(e);
    m
}

#[test]
fn corrupt_backup_with_a_good_database_mob_restores_the_database_mob() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let first = saved_mob_then_kill(&dir, &clock);
    std::fs::write(sidecar(&dir), b"{\"version\": 1, \"mar").unwrap();
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert_eq!(a.marks.len(), 1);
    assert_eq!(mark_of(&a), first);
    assert!(a.sounding);
    assert_eq!(is_state_lost(&a), None, "the database MOB is not lost");
    let why = e.mob_restore_error().expect("the app is told");
    assert!(why.contains("backup file"), "{why}");
    assert!(dir.path().join("data").join("mob.json.bad").exists());
}

#[test]
fn folder_in_place_of_the_backup_with_a_good_database_mob_restores_it() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let first = saved_mob_then_kill(&dir, &clock);
    std::fs::create_dir_all(sidecar(&dir)).unwrap();
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert_eq!(mark_of(&a), first);
    assert_eq!(is_state_lost(&a), None);
    let why = e.mob_restore_error().expect("the app is told");
    assert!(why.contains("backup file"), "{why}");
}

#[test]
fn corrupt_backup_and_unreadable_database_mob_is_state_lost_with_a_copy() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    {
        let e = open(config(dir.path(), &clock));
        drop(e);
    }
    write_setting(&dir, "mob", "{not json");
    std::fs::write(sidecar(&dir), b"garbage").unwrap();
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert_eq!(is_state_lost(&a), Some(false));
    assert_eq!(
        read_setting(&dir, "mob_unreadable").as_deref(),
        Some("{not json"),
        "the database junk is kept as a copy"
    );
    assert!(dir.path().join("data").join("mob.json.bad").exists());
}

// ---- The man overboard track over restarts (#336) ----

#[test]
fn restarts_during_a_mob_go_on_with_the_same_mob_track() {
    let (dir, clock, e) = setup();
    e.mark_mob();
    let id = e.recording_track().expect("a track records");
    e.rename_track(id, "Search").unwrap();
    let e = restart(&dir, &clock, e);
    assert_eq!(e.recording_track(), Some(id));
    let e = restart(&dir, &clock, e);
    assert_eq!(e.recording_track(), Some(id));
    let tracks = e.list_tracks().unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(e.get_track(id).unwrap().name, "Search");
}

#[test]
fn a_persons_track_from_before_the_press_records_after_a_restart() {
    let (dir, clock, e) = setup();
    let mine = e.start_track("Passage").unwrap();
    e.mark_mob();
    let e = restart(&dir, &clock, e);
    assert_eq!(e.recording_track(), Some(mine));
    assert_eq!(e.list_tracks().unwrap().len(), 1, "no MOB track");
}

#[test]
fn press_before_main_opens_keeps_the_persons_track_to_resume() {
    let (dir, clock, e) = setup();
    let mine = e.start_track("Passage").unwrap();
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    drop(e);
    let held = lock_main(&dir);
    let e = open(config(dir.path(), &clock));
    e.set_data_retry(std::time::Duration::from_millis(100));
    assert!(e.data_store_error().is_some(), "main is held");
    e.mark_mob();
    let ours = e.recording_track().expect("a MOB track");
    unlock(held);
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(30)));
    assert_eq!(e.recording_track(), Some(ours));
    let resume = |dir: &TempDir| {
        let j: serde_json::Value =
            serde_json::from_str(&read_setting(dir, "mob_track").expect("saved")).unwrap();
        j["resume"].as_str().map(String::from)
    };
    assert_eq!(resume(&dir), Some(mine.to_string()));
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    let e = restart(&dir, &clock, e);
    assert_eq!(e.recording_track(), Some(ours));
    assert_eq!(resume(&dir), Some(mine.to_string()));
}

#[test]
fn a_track_the_person_starts_during_a_mob_is_the_one_that_goes_on() {
    let (dir, clock, e) = setup();
    e.mark_mob();
    let first = e.recording_track().unwrap();
    let mine = e.start_track("Mine").unwrap();
    let e = restart(&dir, &clock, e);
    assert_eq!(e.recording_track(), Some(mine));
    e.stop_track().unwrap();
    let e = restart(&dir, &clock, e);
    let new = e.recording_track().expect("a new MOB track");
    assert!(new != mine && new != first);
    assert!(e.get_track(new).unwrap().name.starts_with("MOB "));
}

#[test]
fn deleting_the_recording_mob_track_does_not_bring_it_back() {
    let (dir, clock, e) = setup();
    e.mark_mob();
    let first = e.recording_track().unwrap();
    e.delete_track(first).unwrap();
    assert_eq!(e.recording_track(), None);
    let e = restart(&dir, &clock, e);
    let new = e.recording_track().expect("a new MOB track");
    assert_ne!(new, first);
    assert_eq!(e.list_tracks().unwrap().len(), 1);
}

#[test]
fn unreadable_or_missing_track_key_still_restores_the_mob_and_records() {
    for junk in [Some("{not json"), Some("{\"id\": 3}"), None] {
        let (dir, clock, e) = setup();
        e.mark_mob();
        let first = e.recording_track().unwrap();
        drop(e);
        match junk {
            Some(j) => write_setting(&dir, "mob_track", j),
            None => {
                rusqlite::Connection::open(db_path(&dir))
                    .unwrap()
                    .execute("DELETE FROM state WHERE key = 'mob_track'", [])
                    .unwrap();
            }
        }
        let e = open(config(dir.path(), &clock));
        assert!(active(e.mob_state()).sounding, "{junk:?}");
        let new = e.recording_track().expect("a track records");
        assert_ne!(new, first);
        let e = restart(&dir, &clock, e);
        assert_eq!(e.recording_track(), Some(new), "{junk:?}");
    }
}

#[test]
fn a_failing_track_key_write_never_fails_the_press_or_the_save() {
    let (dir, clock, e) = setup();
    refuse_key(&dir, "mob_track", true);
    let a = active(e.mark_mob());
    assert_eq!(a.marks.len(), 1);
    assert_eq!(a.save_error, None);
    assert!(read_setting(&dir, "mob").is_some(), "the MOB is saved");
    assert_eq!(read_setting(&dir, "mob_track"), None);
    assert!(e.recording_track().is_some());
    tick_for(&e, &clock, 12);
    assert_eq!(active(e.mob_state()).save_error, None);
    e.stop_track().unwrap();
    e.start_track("Mine").unwrap();
    assert_eq!(active(e.mob_state()).save_error, None);
    refuse_key(&dir, "mob_track", false);
    tick_for(&e, &clock, 12);
    let mine = e.recording_track().unwrap().to_string();
    assert!(read_setting(&dir, "mob_track").unwrap().contains(&mine));
}
