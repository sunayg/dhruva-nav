// SPDX-License-Identifier: GPL-3.0-or-later
//! The MOB watch inside the engine: fixes, events, track, route and ticks.

mod common;

use chrono::{Duration, TimeZone, Utc};
use common::{FakeClock, config, drain, fix_at, open};
use dhruva_core::{LatLon, bearing_deg, distance_nm};
use dhruva_engine::{
    AnchorState, Engine, EngineError, EngineEvent, FixSource, MobActive, MobCause, MobState, Route,
    SimConfig, TickStage, Waypoint,
};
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

#[test]
fn mob_track_retried_after_busy_start() {
    let (_d, clock, e) = setup();
    e.inject_mob_track_failure();
    e.mark_mob();
    assert_eq!(e.recording_track(), None, "the first start failed");
    clock.advance(1);
    e.tick();
    let id = e.recording_track().expect("the tick retried");
    assert!(e.get_track(id).unwrap().name.starts_with("MOB "));
    assert_eq!(e.list_tracks().unwrap().len(), 1, "no orphan row");
    // Done: no further tracks are started.
    tick_for(&e, &clock, 3);
    assert_eq!(e.list_tracks().unwrap().len(), 1);
}
