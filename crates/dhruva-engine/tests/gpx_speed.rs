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
use dhruva_engine::GpxSelection;
use tempfile::TempDir;
use uuid::Uuid;

#[test]
#[ignore = "speed suite: cargo test --release -p dhruva-engine --test gpx_speed -- --ignored"]
fn import_does_not_delay_ticks_2m() {
    timing_scenario(2_000_000);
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
