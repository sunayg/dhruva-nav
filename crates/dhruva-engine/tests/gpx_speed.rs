// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPX speed suite (issue #40): imports far beyond real use, with the
//! strict limits. The write lock is never refused for 200 ms at a stretch,
//! and a writer that waits 250 ms (like a MOB save) never fails twice in a
//! row. Run by hand, in a release build:
//!
//! `cargo test --release -p dhruva-engine --test gpx_speed -- --ignored --test-threads 1`
//!
//! Normal CI runs the realistic version in `gpx.rs`: during imports at five
//! times real use, every anchor tick and fix returns within 1 s.

mod common;

use common::timing::*;
use dhruva_core::LatLon;
use dhruva_engine::{GpxSelection, MarkItem, MarkView, MobState};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use uuid::Uuid;

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn import_does_not_delay_ticks_2m() {
    timing_scenario(2_000_000, Check::Strict);
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn reimport_100k_duplicate_marks_does_not_delay_ticks() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let file = dir.path().join("marks.gpx");
    write_marks_file(&file, 100_000, 0);
    let all = GpxSelection {
        waypoints: (0..100_000).collect(),
        ..Default::default()
    };
    let first = e.gpx_import(&file, &all).unwrap();
    assert_eq!(first.waypoints, 100_000);
    let sel = GpxSelection {
        waypoints: (0..100_000).collect(),
        ..Default::default()
    };
    watched_import(&e, &db_in(&dir), &file, sel, 2_000);
    // Nothing was added by the second import.
    assert_eq!(e.list_waypoints().unwrap().len(), 100_000);
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn selected_mark_then_big_unselected_track_does_not_delay_ticks() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let file = dir.path().join("mark_track.gpx");
    // The largest track Dhruva reads: in a release build a smaller file is
    // read before the waiting writer has had its turns.
    write_marks_file(&file, 1, dhruva_engine::gpx::TRACK_POINT_LIMIT);
    let sel = GpxSelection {
        waypoints: vec![0],
        ..Default::default()
    };
    watched_import(&e, &db_in(&dir), &file, sel, 6_000);
    assert_eq!(e.list_waypoints().unwrap().len(), 1);
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn fresh_import_of_100k_marks_does_not_delay_ticks() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let file = dir.path().join("marks.gpx");
    write_marks_file(&file, 100_000, 0);
    let sel = GpxSelection {
        waypoints: (0..100_000).collect(),
        ..Default::default()
    };
    watched_import(&e, &db_in(&dir), &file, sel, 6_000);
    assert_eq!(e.list_waypoints().unwrap().len(), 100_000);
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn selected_marks_then_known_big_track_does_not_delay_ticks() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let db = db_in(&dir);
    // A stored track of a million points, which the file's track names.
    let stored = Uuid::new_v4();
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute(
            "INSERT INTO tracks (id, name, started, length_nm, points)
             VALUES (?1, 'Stored', '2026-01-01T00:00:00Z', 1.0, 1000000)",
            [stored.to_string()],
        )
        .unwrap();
        c.execute(
            "WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 1000000)
             INSERT INTO track_points2 (track_id, lat, lon, segment)
             SELECT ?1, 10.0 + i * 1e-7, 70.0, 0 FROM c",
            [stored.to_string()],
        )
        .unwrap();
    }
    let file = dir.path().join("marks_known_track.gpx");
    write_marks_at(&file, 30_000, 3, 0.0, 0.0, Some(stored));
    let sel = GpxSelection {
        waypoints: (0..30_000).collect(),
        tracks: vec![0],
        ..Default::default()
    };
    watched_import(&e, &db, &file, sel, 5_000);
    // Same id, other points: it came in as a copy.
    assert_eq!(e.list_tracks().unwrap().len(), 2 + 1);
    assert_eq!(e.list_waypoints().unwrap().len(), 30_000);
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn reimport_20k_moved_marks_does_not_delay_ticks() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let db = db_in(&dir);
    // 20,000 stored marks, and a file with the same marks (same guids) at
    // the same latitudes, 0.00005 degrees east: every one is a moved mark,
    // and its position search reads the index entries of a real row of
    // 1,000 marks at that latitude.
    store_marks(&db, 20_000, |i| format!("M{i}"));
    let file = dir.path().join("moved.gpx");
    write_marks_at(&file, 20_000, 0, 0.0, 5e-5, None);
    let sel = GpxSelection {
        waypoints: (0..20_000).collect(),
        ..Default::default()
    };
    watched_import(&e, &db, &file, sel, 1_000);
    // Each came in as a copy with a -Dup- name.
    assert_eq!(e.list_waypoints().unwrap().len(), 40_000);
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn slow_cpu_fresh_import_of_100k_marks_keeps_lock_holds_short() {
    let _one = one_timing_test_at_a_time();
    let _slow = SlowCpu::on();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let file = dir.path().join("marks.gpx");
    write_marks_file(&file, 100_000, 0);
    let sel = GpxSelection {
        waypoints: (0..100_000).collect(),
        ..Default::default()
    };
    watched_import_locked(&e, &db_in(&dir), &file, sel, 6_000);
    assert_eq!(e.list_waypoints().unwrap().len(), 100_000);
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn slow_cpu_known_big_track_keeps_lock_holds_short() {
    let _one = one_timing_test_at_a_time();
    let _slow = SlowCpu::on();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let db = db_in(&dir);
    // A stored track the file's track names: it is dropped at the end, in
    // delete chunks, while marks are still coming in.
    let stored = Uuid::new_v4();
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute(
            "INSERT INTO tracks (id, name, started, length_nm, points)
             VALUES (?1, 'Stored', '2026-01-01T00:00:00Z', 1.0, 200000)",
            [stored.to_string()],
        )
        .unwrap();
        c.execute(
            "WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 200000)
             INSERT INTO track_points2 (track_id, lat, lon, segment)
             SELECT ?1, 10.0 + i * 1e-7, 70.0, 0 FROM c",
            [stored.to_string()],
        )
        .unwrap();
    }
    let file = dir.path().join("marks_known_track.gpx");
    write_marks_at(&file, 30_000, 3, 0.0, 0.0, Some(stored));
    let sel = GpxSelection {
        waypoints: (0..30_000).collect(),
        tracks: vec![0],
        ..Default::default()
    };
    watched_import_locked(&e, &db, &file, sel, 5_000);
    assert_eq!(e.list_waypoints().unwrap().len(), 30_000);
}

// ---- Reads of big lists (issue #48): the CI versions in `gpx.rs` count;
// these hold them to time limits.

fn here() -> LatLon {
    LatLon {
        lat: 15.4,
        lon: 73.8,
    }
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn list_tracks_is_quick_while_a_big_track_is_deleted() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let id = Uuid::new_v4();
    insert_big_track(&db_in(&dir), id, 150_000);
    let deleter = {
        let e = e.clone();
        std::thread::spawn(move || e.delete_track(id).unwrap())
    };
    let (mut calls, mut worst) = (0, Duration::ZERO);
    while !deleter.is_finished() {
        let t = Instant::now();
        let _ = e.list_tracks().unwrap();
        worst = worst.max(t.elapsed());
        calls += 1;
        std::thread::sleep(Duration::from_millis(20));
    }
    deleter.join().unwrap();
    assert!(
        worst < Duration::from_secs(1),
        "list_tracks waited {worst:?} behind the delete ({calls} calls)"
    );
    assert!(calls >= 5, "the delete ended after only {calls} calls");
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn big_mark_list_does_not_delay_the_tick_or_mob() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    insert_big_notes_marks(&db_in(&dir));
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(here()));
    let ticker = Ticker::start(&e);
    let lister = {
        let e = e.clone();
        std::thread::spawn(move || {
            for _ in 0..10 {
                assert_eq!(e.list_waypoints().unwrap().len(), 100_000);
            }
        })
    };
    let (mut worst, mut presses) = (Duration::ZERO, 0);
    while !lister.is_finished() {
        let t = Instant::now();
        let _ = e.anchor_config();
        if presses == 0 {
            assert!(matches!(e.mark_mob(), MobState::Active(_)));
        }
        worst = worst.max(t.elapsed());
        presses += 1;
        std::thread::sleep(Duration::from_millis(20));
    }
    lister.join().unwrap();
    let (tick_worst, ticks) = ticker.finish();
    assert!(ticks >= 3, "only {ticks} ticks ran");
    assert!(
        tick_worst < Duration::from_secs(1),
        "a tick took {tick_worst:?}"
    );
    // A list of 100k marks takes about half a second; a call that needs
    // `core` must not wait for it.
    assert!(
        worst < Duration::from_millis(250),
        "a call on `core` waited {worst:?} behind the list"
    );
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn marks_in_a_city_box_of_100k_marks_is_quick() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    insert_many_marks(&db_in(&dir), 100_000);
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(here()));
    let ticker = Ticker::start(&e);
    let (mut worst, mut mob) = (Duration::ZERO, Duration::ZERO);
    for round in 0..20 {
        let t = Instant::now();
        let (got, _) = e.marks_in_box(15.0, 73.0, 15.3, 73.3, 300).unwrap();
        worst = worst.max(t.elapsed());
        assert!(!got.is_empty());
        if round == 5 {
            let t = Instant::now();
            assert!(matches!(e.mark_mob(), MobState::Active(_)));
            mob = t.elapsed();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let (tick_worst, ticks) = ticker.finish();
    assert!(worst < Duration::from_millis(200), "a box took {worst:?}");
    assert!(ticks >= 3, "only {ticks} ticks ran");
    assert!(
        tick_worst < Duration::from_secs(1),
        "a tick took {tick_worst:?}"
    );
    assert!(mob < Duration::from_secs(1), "mark_mob took {mob:?}");
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn a_page_of_100k_marks_is_quick() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    insert_many_marks(&db_in(&dir), 100_000);
    let t = Instant::now();
    let (p, total) = e
        .list_marks_page(50_000, 100, None, dhruva_engine::MarkOrder::Newest)
        .unwrap();
    let took = t.elapsed();
    assert_eq!((p.len(), total), (100, 100_000));
    assert!(took < Duration::from_millis(1500), "{took:?}");
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn clusters_of_100k_marks_are_quick() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    insert_many_marks(&db_in(&dir), 100_000);
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(here()));
    let ticker = Ticker::start(&e);
    let (mut worst, mut mob) = (Duration::ZERO, Duration::ZERO);
    for round in 0..10 {
        let v = MarkView {
            south: 9.0,
            west: 69.0,
            north: 21.0,
            east: 81.0,
            zoom: 5.0,
            cell_px: 56.0,
        };
        let t = Instant::now();
        let got = e.marks_in_view(&v).unwrap();
        worst = worst.max(t.elapsed());
        let n: usize = got
            .items
            .iter()
            .map(|i| match i {
                MarkItem::Mark(_) => 1,
                MarkItem::Cluster { count, .. } => *count,
            })
            .sum();
        assert_eq!(n, 100_000);
        if round == 3 {
            let t = Instant::now();
            assert!(matches!(e.mark_mob(), MobState::Active(_)));
            mob = t.elapsed();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let (tick_worst, ticks) = ticker.finish();
    assert!(ticks >= 3, "only {ticks} ticks ran");
    assert!(
        tick_worst < Duration::from_secs(1),
        "a tick took {tick_worst:?}"
    );
    assert!(mob < Duration::from_secs(1), "mark_mob took {mob:?}");
    assert!(worst < Duration::from_secs(1), "the call took {worst:?}");
}

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn moved_mark_preview_against_100k_marks_is_quick() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    store_marks(&db_in(&dir), 100_000, |i| format!("M{i}"));
    let file = dir.path().join("moved.gpx");
    write_marks_at(&file, 1_000, 0, 0.5, 0.0, None);
    let t = Instant::now();
    let p = e.gpx_preview(&file).unwrap();
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    assert_eq!(p.waypoints.len(), 1_000);
}
