// SPDX-License-Identifier: GPL-3.0-or-later
//! Gaps in recorded tracks, "recording paused", renaming routes and tracks,
//! and the name suggested for a new route.

mod common;

use std::time::Duration as StdDuration;

use chrono::Duration;
use common::{FakeClock, config, drain, fix_at, open};
use dhruva_core::{LatLon, destination, distance_nm};
use dhruva_engine::{
    Engine, EngineError, EngineEvent, ExportSelection, GpxSelection, MobState, Route, SimConfig,
    Track, TrackPoint, Waypoint,
};
use tempfile::TempDir;
use uuid::Uuid;

fn start() -> LatLon {
    LatLon {
        lat: 15.4,
        lon: 73.8,
    }
}

/// `nm` north of the start.
fn north(nm: f64) -> LatLon {
    destination(start(), 0.0, nm)
}

fn setup() -> (TempDir, FakeClock, Engine) {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    (dir, clock, e)
}

/// Move the clock on by `secs`, then give a fix at `nm` north.
fn fix_after(e: &Engine, clock: &FakeClock, secs: i64, nm: f64) {
    clock.advance(secs);
    e.push_fix(fix_at(north(nm), clock));
}

fn segments(e: &Engine) -> Vec<u32> {
    e.recording_path(1000)
        .unwrap()
        .iter()
        .map(|p| p.segment)
        .collect()
}

fn length_of(e: &Engine, id: Uuid) -> f64 {
    e.list_tracks()
        .unwrap()
        .iter()
        .find(|t| t.id == id)
        .unwrap()
        .length_nm
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}

// ---- Gaps ----

#[test]
fn a_gap_only_after_more_than_30_seconds() {
    let (_d, clock, e) = setup();
    e.start_track("Sail").unwrap();
    fix_after(&e, &clock, 1, 0.00);
    fix_after(&e, &clock, 30, 0.01);
    fix_after(&e, &clock, 31, 0.02);
    fix_after(&e, &clock, 5, 0.03);
    fix_after(&e, &clock, 120, 0.04);
    assert_eq!(segments(&e), [0, 0, 1, 1, 2]);
    let path = e.recording_path(1000).unwrap();
    assert_eq!(path[1].pos, north(0.01));
    assert_eq!(path[1].time, Some(clock.now() - Duration::seconds(156)));
    // The newest points keep their segment numbers.
    assert_eq!(e.recording_path(2).unwrap(), path[3..]);
}

#[test]
fn a_clock_that_jumps_back_is_a_gap_too() {
    let (_d, clock, e) = setup();
    e.start_track("Sail").unwrap();
    fix_after(&e, &clock, 1, 0.00);
    fix_after(&e, &clock, -3600, 0.01);
    assert_eq!(segments(&e), [0, 1]);
}

#[test]
fn a_gap_after_a_restart() {
    let (d, clock, e) = setup();
    e.start_track("Sail").unwrap();
    fix_after(&e, &clock, 1, 0.00);
    fix_after(&e, &clock, 11, 0.01);
    drop(e);
    clock.advance(60);
    let e = open(config(d.path(), &clock));
    fix_after(&e, &clock, 1, 0.50);
    fix_after(&e, &clock, 11, 0.51);
    assert_eq!(segments(&e), [0, 0, 1, 1]);
}

#[test]
fn the_length_leaves_out_the_gap() {
    let (d, clock, e) = setup();
    let id = e.start_track("Sail").unwrap();
    fix_after(&e, &clock, 1, 0.00);
    fix_after(&e, &clock, 11, 0.01);
    fix_after(&e, &clock, 600, 1.00);
    fix_after(&e, &clock, 11, 1.01);
    let want = distance_nm(north(0.0), north(0.01)) + distance_nm(north(1.0), north(1.01));
    close(length_of(&e, id), want);
    // Worked out again from the stored points (the backfill).
    let c = rusqlite::Connection::open(d.path().join("data").join("dhruva.sqlite")).unwrap();
    c.execute("UPDATE tracks SET length_nm = NULL, points = NULL", [])
        .unwrap();
    close(length_of(&e, id), want);
}

#[test]
fn a_saved_track_leaves_out_its_gaps() {
    let (_d, _clock, e) = setup();
    let id = Uuid::new_v4();
    let p = |nm: f64, segment: u32| TrackPoint {
        pos: north(nm),
        time: None,
        segment,
    };
    e.save_track(&Track {
        id,
        name: "Saved".into(),
        points: vec![p(0.0, 0), p(1.0, 0), p(5.0, 1), p(6.0, 1)],
    })
    .unwrap();
    close(
        length_of(&e, id),
        distance_nm(north(0.0), north(1.0)) + distance_nm(north(5.0), north(6.0)),
    );
}

#[test]
fn a_gpx_import_leaves_out_the_gap_between_segments() {
    let (d, _clock, e) = setup();
    let src = d.path().join("seg.gpx");
    std::fs::write(
        &src,
        "<?xml version=\"1.0\"?><gpx version=\"1.1\" creator=\"t\" xmlns=\"http://www.topografix.com/GPX/1/1\">\
         <trk><name>Two</name><trkseg><trkpt lat=\"15\" lon=\"73\"/><trkpt lat=\"15.1\" lon=\"73\"/></trkseg>\
         <trkseg><trkpt lat=\"16\" lon=\"73\"/><trkpt lat=\"16.1\" lon=\"73\"/></trkseg></trk></gpx>",
    )
    .unwrap();
    let p = e.gpx_preview(&src).unwrap();
    let sel = GpxSelection {
        waypoints: vec![],
        routes: vec![],
        tracks: p.tracks.iter().map(|t| t.index).collect(),
    };
    e.gpx_import(&src, &sel).unwrap();
    let id = e.list_tracks().unwrap()[0].id;
    let at = |lat| LatLon { lat, lon: 73.0 };
    close(
        length_of(&e, id),
        distance_nm(at(15.0), at(15.1)) + distance_nm(at(16.0), at(16.1)),
    );
}

#[test]
fn a_gap_is_a_new_trkseg_in_an_export() {
    let (d, clock, e) = setup();
    e.start_track("Sail").unwrap();
    fix_after(&e, &clock, 1, 0.00);
    fix_after(&e, &clock, 11, 0.01);
    fix_after(&e, &clock, 100, 0.02);
    fix_after(&e, &clock, 11, 0.03);
    let out = d.path().join("out.gpx");
    e.gpx_export(&ExportSelection::default(), &out).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert_eq!(text.matches("<trkseg>").count(), 2, "{text}");
}

// ---- Recording paused ----

#[test]
fn not_paused_when_nothing_records() {
    let (_d, clock, e) = setup();
    assert!(!e.recording_paused());
    fix_after(&e, &clock, 1, 0.0);
    clock.advance(100);
    assert!(!e.recording_paused());
    e.start_track("Sail").unwrap();
    e.stop_track().unwrap();
    assert!(!e.recording_paused());
}

#[test]
fn paused_with_no_fix_yet_and_when_the_last_one_is_old() {
    let (_d, clock, e) = setup();
    e.start_track("Sail").unwrap();
    assert!(e.recording_paused(), "no fix yet");
    fix_after(&e, &clock, 1, 0.0);
    assert!(!e.recording_paused());
    clock.advance(14);
    assert!(!e.recording_paused());
    clock.advance(1);
    assert!(e.recording_paused());
    // At rest: no new point is stored, but the recording goes on.
    fix_after(&e, &clock, 1, 0.0);
    fix_after(&e, &clock, 1, 0.0);
    assert!(!e.recording_paused());
}

#[test]
fn a_fix_just_before_the_start_counts() {
    let (_d, clock, e) = setup();
    fix_after(&e, &clock, 1, 0.0);
    e.start_track("Sail").unwrap();
    assert!(!e.recording_paused());
}

#[test]
fn paused_when_only_rough_fixes_come() {
    let (_d, clock, e) = setup();
    e.start_track("Sail").unwrap();
    fix_after(&e, &clock, 1, 0.0);
    for i in 0..20 {
        clock.advance(1);
        let mut f = fix_at(north(0.01 * f64::from(i)), &clock);
        f.accuracy_m = Some(101.0);
        e.push_fix(f);
    }
    assert!(e.recording_paused());
    assert!(!e.position_is_old(), "positions come, but too rough");
}

#[test]
fn not_paused_during_a_mob_while_fixes_come() {
    let (_d, clock, e) = setup();
    e.mark_mob();
    assert!(e.recording_track().is_some());
    assert!(e.recording_paused());
    fix_after(&e, &clock, 1, 0.0);
    assert!(!e.recording_paused());
    clock.advance(20);
    assert!(e.recording_paused());
    fix_after(&e, &clock, 1, 0.01);
    assert!(!e.recording_paused());
}

#[test]
fn a_simulator_fix_latched_out_of_the_mob_track_does_not_count() {
    let (_d, clock, e) = setup();
    e.mark_mob();
    fix_after(&e, &clock, 1, 0.0);
    e.set_simulator(Some(SimConfig {
        start: start(),
        sog_kn: 3.0,
        cog_deg: 90.0,
    }));
    for _ in 0..20 {
        clock.advance(1);
        e.tick();
    }
    assert!(e.recording_paused(), "the simulator is not recorded here");
}

#[test]
fn paused_after_a_backward_clock_step() {
    let (_d, clock, e) = setup();
    e.start_track("Sail").unwrap();
    fix_after(&e, &clock, 1, 0.0);
    clock.advance(10);
    assert!(!e.recording_paused());
    clock.set(clock.now() - Duration::hours(1));
    assert!(!e.recording_paused());
    clock.advance(5);
    assert!(e.recording_paused());
}

// ---- Rename ----

fn mark(name: &str, pos: LatLon) -> Waypoint {
    Waypoint {
        id: Uuid::new_v4(),
        name: name.into(),
        pos,
        sym: None,
        note: None,
        created: None,
        eta: None,
    }
}

fn save_route(e: &Engine, name: &str) -> Uuid {
    let r = Route {
        id: Uuid::new_v4(),
        name: name.into(),
        points: vec![
            mark("A", north(1.0)),
            mark("B", north(2.0)),
            mark("C", north(3.0)),
        ],
    };
    e.save_route(&r).unwrap();
    r.id
}

#[test]
fn rename_route_trims_and_refuses_blank_and_unknown() {
    let (_d, _c, e) = setup();
    let id = save_route(&e, "Old");
    let before = e.get_route(id).unwrap();
    e.rename_route(id, "  New name ").unwrap();
    let after = e.get_route(id).unwrap();
    assert_eq!(after.name, "New name");
    assert_eq!(after.points, before.points);
    assert!(matches!(
        e.rename_route(id, "   "),
        Err(EngineError::InvalidInput(_))
    ));
    assert_eq!(e.get_route(id).unwrap().name, "New name");
    assert!(matches!(
        e.rename_route(Uuid::new_v4(), "X"),
        Err(EngineError::NotFound)
    ));
    assert_eq!(e.active_route_id(), None);
}

#[test]
fn renaming_the_followed_route_keeps_its_place_also_after_a_restart() {
    let (d, clock, e) = setup();
    let id = save_route(&e, "Old");
    e.activate_route(id).unwrap();
    e.go_to_route_point(id, 0, 2).unwrap();
    fix_after(&e, &clock, 1, 1.5);
    let before = e.follow_status().unwrap();
    e.rename_route(id, "New").unwrap();
    assert_eq!(e.active_route_id(), Some(id));
    assert_eq!(e.active_route().unwrap().name, "New");
    assert_eq!(e.active_route_next(), Some(2));
    assert_eq!(e.follow_status().unwrap(), before);
    drop(e);
    let e = open(config(d.path(), &clock));
    assert_eq!(e.active_route().unwrap().name, "New");
    assert_eq!(e.active_route_next(), Some(2));
    assert_eq!(e.follow_note().as_deref(), Some("Following New (restored)"));
    // The note of a restored route takes a later name too.
    let rx = e.subscribe();
    e.rename_route(id, "Newer").unwrap();
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Following Newer (restored)")
    );
    assert!(drain(&rx).contains(&EngineEvent::DataChanged));
}

#[test]
fn renaming_the_route_a_mob_suspended() {
    let (d, clock, e) = setup();
    let id = save_route(&e, "Old");
    e.activate_route(id).unwrap();
    e.go_to_route_point(id, 0, 2).unwrap();
    e.mark_mob();
    e.rename_route(id, "New").unwrap();
    let suspended = |s: MobState| match s {
        MobState::Active(a) => a.suspended_route,
        MobState::Inactive => panic!("MOB is not active"),
    };
    assert_eq!(suspended(e.mob_state()).as_deref(), Some("New"));
    assert_eq!(e.active_route_id(), None, "still suspended");
    drop(e);
    let e = open(config(d.path(), &clock));
    assert_eq!(suspended(e.mob_state()).as_deref(), Some("New"));
    assert_eq!(e.active_route_id(), None);
    e.clear_mob(0).unwrap();
    e.resume_suspended_route().unwrap();
    assert_eq!(e.active_route().unwrap().name, "New");
    assert_eq!(e.active_route_next(), Some(2));
}

#[test]
fn rename_track_keeps_it_recording() {
    let (d, clock, e) = setup();
    let id = e.start_track("Track").unwrap();
    fix_after(&e, &clock, 1, 0.0);
    e.rename_track(id, "  Morning sail ").unwrap();
    assert_eq!(e.recording_track(), Some(id));
    fix_after(&e, &clock, 11, 0.01);
    let t = e.get_track(id).unwrap();
    assert_eq!(t.name, "Morning sail");
    assert_eq!(t.points.len(), 2);
    drop(e);
    let e = open(config(d.path(), &clock));
    assert_eq!(e.recording_track(), Some(id));
    assert_eq!(e.get_track(id).unwrap().name, "Morning sail");
}

#[test]
fn rename_a_mob_track_still_in_the_queue() {
    let (_d, _clock, e) = setup();
    e.mark_mob();
    let id = e.recording_track().unwrap();
    // No flush here: the rename writes what is queued first.
    e.rename_track(id, "The day we lost the hat").unwrap();
    assert!(e.flush_tracks(StdDuration::from_secs(10)));
    assert_eq!(e.get_track(id).unwrap().name, "The day we lost the hat");
}

#[test]
fn rename_track_refuses_blank_unknown_and_unfinished_imports() {
    let (d, _clock, e) = setup();
    let id = e.start_track("Track").unwrap();
    assert!(matches!(
        e.rename_track(id, " \t"),
        Err(EngineError::InvalidInput(_))
    ));
    assert_eq!(e.get_track(id).unwrap().name, "Track");
    assert!(matches!(
        e.rename_track(Uuid::new_v4(), "X"),
        Err(EngineError::NotFound)
    ));
    let hidden = Uuid::new_v4();
    let c = rusqlite::Connection::open(d.path().join("data").join("dhruva.sqlite")).unwrap();
    c.execute(
        "INSERT INTO tracks (id, name, started, length_nm, points, import_id)
         VALUES (?1, 'h', '2026-12-20T02:00:00Z', 0.0, 0, 'imp')",
        [hidden.to_string()],
    )
    .unwrap();
    assert!(matches!(
        e.rename_track(hidden, "X"),
        Err(EngineError::NotFound)
    ));
}

// ---- Suggested names ----

fn suggest(e: &Engine, from: LatLon, to: LatLon) -> String {
    e.suggest_route_name(from, to, "Route 30 Dec 14:32")
        .unwrap()
}

#[test]
fn route_names_come_from_the_marks_at_the_ends() {
    let (_d, _c, e) = setup();
    let (a, b) = (north(0.0), north(5.0));
    assert_eq!(suggest(&e, a, b), "Route 30 Dec 14:32");
    e.save_waypoint(&mark("Mark 1", destination(a, 90.0, 0.2)))
        .unwrap();
    assert_eq!(suggest(&e, a, b), "From Mark 1");
    assert_eq!(suggest(&e, b, a), "To Mark 1");
    assert_eq!(suggest(&e, a, a), "Mark 1 round trip");
    e.save_waypoint(&mark("Fuel dock", destination(b, 180.0, 0.24)))
        .unwrap();
    assert_eq!(suggest(&e, a, b), "Mark 1 to Fuel dock");
}

#[test]
fn the_nearest_mark_wins_and_far_mob_and_blank_ones_never_count() {
    let (_d, _c, e) = setup();
    let (a, b) = (north(0.0), north(5.0));
    e.save_waypoint(&mark("Far", destination(a, 90.0, 0.26)))
        .unwrap();
    for sym in ["mob", "MOB", "Man Overboard"] {
        let mut m = mark("Lost", a);
        m.sym = Some(sym.into());
        e.save_waypoint(&m).unwrap();
    }
    e.save_waypoint(&mark("  ", a)).unwrap();
    assert_eq!(suggest(&e, a, b), "Route 30 Dec 14:32");
    e.save_waypoint(&mark("Second", destination(a, 90.0, 0.2)))
        .unwrap();
    e.save_waypoint(&mark(" Nearest ", destination(a, 270.0, 0.1)))
        .unwrap();
    assert_eq!(suggest(&e, a, b), "From Nearest");
}

#[test]
fn route_names_near_180_degrees_and_at_high_latitude() {
    let (_d, _c, e) = setup();
    let west = LatLon {
        lat: 10.0,
        lon: 179.999,
    };
    let east = LatLon {
        lat: 80.0,
        lon: 20.0,
    };
    e.save_waypoint(&mark(
        "Line",
        LatLon {
            lat: 10.0,
            lon: -179.999,
        },
    ))
    .unwrap();
    e.save_waypoint(&mark("North", destination(east, 90.0, 0.24)))
        .unwrap();
    assert_eq!(suggest(&e, west, east), "Line to North");
    let pole = LatLon {
        lat: 89.999,
        lon: 0.0,
    };
    e.save_waypoint(&mark(
        "Pole",
        LatLon {
            lat: 89.999,
            lon: 180.0,
        },
    ))
    .unwrap();
    assert_eq!(suggest(&e, pole, west), "Pole to Line");
}

#[test]
fn a_name_in_use_gets_a_number() {
    let (_d, _c, e) = setup();
    let (a, b) = (north(0.0), north(5.0));
    save_route(&e, "Route 30 Dec 14:32");
    save_route(&e, "route 30 dec 14:32 (2)");
    assert_eq!(suggest(&e, a, b), "Route 30 Dec 14:32 (2)");
    save_route(&e, "Route 30 Dec 14:32 (2)");
    assert_eq!(suggest(&e, a, b), "Route 30 Dec 14:32 (3)");
}
