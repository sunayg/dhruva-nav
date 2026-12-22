// SPDX-License-Identifier: GPL-3.0-or-later
//! GPX import and export in the engine: preview, duplicates, chunked import
//! off the watch lock, and export through a temp file.

mod common;

use chrono::{Duration, TimeZone, Utc};
use common::{FakeClock, config, drain, fix_at, open};
use dhruva_core::LatLon;
use dhruva_engine::{
    Engine, EngineConfig, EngineError, EngineEvent, ExportSelection, GpxSelection, MobState, Route,
    Waypoint,
};
use dhruva_gpx::{Collect, GpxPoint, GpxTrackHead, GpxWriter, Limits, read_file};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tempfile::TempDir;
use uuid::Uuid;

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="test" xmlns="http://www.topografix.com/GPX/1/1" xmlns:opencpn="http://www.opencpn.org">
"#;

fn write_gpx(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, format!("{HEAD}{body}\n</gpx>\n")).unwrap();
    p
}

fn wpt(name: &str, lat: f64, lon: f64, guid: Option<Uuid>) -> String {
    let g = guid
        .map(|g| format!("<extensions><opencpn:guid>{g}</opencpn:guid></extensions>"))
        .unwrap_or_default();
    format!("<wpt lat=\"{lat}\" lon=\"{lon}\"><name>{name}</name>{g}</wpt>\n")
}

fn trk(name: &str, guid: Option<Uuid>, pts: &[(f64, f64)]) -> String {
    let g = guid
        .map(|g| format!("<extensions><opencpn:guid>{g}</opencpn:guid></extensions>"))
        .unwrap_or_default();
    let p: String = pts
        .iter()
        .map(|(la, lo)| format!("<trkpt lat=\"{la}\" lon=\"{lo}\"/>"))
        .collect();
    format!("<trk><name>{name}</name>{g}<trkseg>{p}</trkseg></trk>\n")
}

fn rte(name: &str, guid: Option<Uuid>, pts: &[(f64, f64)]) -> String {
    let g = guid
        .map(|g| format!("<extensions><opencpn:guid>{g}</opencpn:guid></extensions>"))
        .unwrap_or_default();
    let p: String = pts
        .iter()
        .map(|(la, lo)| format!("<rtept lat=\"{la}\" lon=\"{lo}\"><name>p</name></rtept>"))
        .collect();
    format!("<rte><name>{name}</name>{g}{p}</rte>\n")
}

/// Everything the file's preview lists.
fn sel_all(e: &Engine, file: &Path) -> GpxSelection {
    let p = e.gpx_preview(file).unwrap();
    GpxSelection {
        waypoints: p.waypoints.iter().map(|i| i.index).collect(),
        routes: p.routes.iter().map(|i| i.index).collect(),
        tracks: p.tracks.iter().map(|i| i.index).collect(),
    }
}

fn mark(name: &str, lat: f64, lon: f64) -> Waypoint {
    Waypoint {
        id: Uuid::new_v4(),
        name: name.into(),
        pos: LatLon { lat, lon },
        sym: None,
        note: None,
        created: None,
    }
}

fn setup() -> (TempDir, FakeClock, Engine) {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    (dir, clock, e)
}

fn db_path(dir: &TempDir) -> PathBuf {
    dir.path().join("data").join("dhruva.sqlite")
}

/// Rows in every table an import writes, hidden ones included.
fn all_rows(dir: &TempDir) -> i64 {
    let c = rusqlite::Connection::open(db_path(dir)).unwrap();
    [
        "waypoints",
        "routes",
        "route_points",
        "tracks",
        "track_points2",
    ]
    .iter()
    .map(|t| {
        c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    })
    .sum()
}

fn read_back(path: &Path) -> Collect {
    let mut c = Collect::default();
    read_file(path, &Limits::default(), &mut c).unwrap();
    c
}

// ---- Preview ----

#[test]
fn preview_counts_names_duplicates_problems() {
    let (dir, _clock, e) = setup();
    let known = mark("Known", 15.4, 73.8);
    e.save_waypoint(&known).unwrap();
    let body = format!(
        "{}{}{}{}{}",
        wpt("Known", 15.4, 73.8, Some(known.id)),
        wpt("New", 16.0, 74.0, None),
        wpt("Bad", 95.0, 74.0, None),
        rte("Run", None, &[(15.0, 73.0), (15.1, 73.1)]),
        trk("Leg", None, &[(15.0, 73.0), (15.1, 73.1), (15.2, 73.2)]),
    );
    let f = write_gpx(dir.path(), "p.gpx", &body);
    let p = e.gpx_preview(&f).unwrap();
    assert_eq!(p.file_name, "p.gpx");
    assert_eq!(p.waypoints.len(), 2, "{p:?}");
    assert_eq!(p.waypoints[0].name, "Known");
    assert_eq!(p.waypoints[0].index, 0);
    assert_eq!(
        p.waypoints[0].skip_reason.as_deref(),
        Some("already in Dhruva")
    );
    assert_eq!(p.waypoints[1].name, "New");
    assert_eq!(p.waypoints[1].skip_reason, None);
    assert_eq!(p.routes.len(), 1);
    assert_eq!(p.routes[0].name, "Run");
    assert_eq!(p.routes[0].points, 2);
    assert_eq!(p.tracks.len(), 1);
    assert_eq!(p.tracks[0].points, 3);
    assert_eq!(p.problems.len(), 1, "{:?}", p.problems);
    assert!(p.problems[0].contains("latitude"), "{:?}", p.problems);
    assert_eq!(p.truncated, None);
    // A preview writes nothing.
    assert_eq!(all_rows(&dir), 1);
}

#[test]
fn preview_flags_a_known_track_and_names_the_file_on_a_whole_file_error() {
    let (dir, _clock, e) = setup();
    let body = trk("Leg", Some(Uuid::new_v4()), &[(15.0, 73.0), (15.1, 73.1)]);
    let f = write_gpx(dir.path(), "t.gpx", &body);
    e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    let p = e.gpx_preview(&f).unwrap();
    assert_eq!(
        p.tracks[0].skip_reason.as_deref(),
        Some("already in Dhruva")
    );
    let bad = dir.path().join("notgpx.gpx");
    std::fs::write(&bad, "hello").unwrap();
    match e.gpx_preview(&bad) {
        Err(EngineError::BadFile(m)) => assert!(m.contains("notgpx.gpx"), "{m}"),
        other => panic!("{other:?}"),
    }
    match e.gpx_import(&bad, &all_with_track(0)) {
        Err(EngineError::BadFile(m)) => assert!(m.contains("notgpx.gpx"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(all_rows(&dir), 3);
}

// ---- Import ----

#[test]
fn import_selected_only() {
    let (_dir, _clock, e) = setup();
    let dir = TempDir::new().unwrap();
    let body = format!(
        "{}{}{}{}{}{}",
        wpt("A", 15.0, 73.0, None),
        wpt("B", 15.1, 73.1, None),
        rte("R0", None, &[(15.0, 73.0), (15.1, 73.1)]),
        rte("R1", None, &[(16.0, 73.0), (16.1, 73.1)]),
        trk("T0", None, &[(15.0, 73.0), (15.1, 73.1)]),
        trk("T1", None, &[(17.0, 73.0), (17.1, 73.1)]),
    );
    let f = write_gpx(dir.path(), "s.gpx", &body);
    let rx = e.subscribe();
    let sel = GpxSelection {
        waypoints: vec![1],
        routes: vec![0],
        tracks: vec![1],
    };
    let r = e.gpx_import(&f, &sel).unwrap();
    assert_eq!((r.waypoints, r.routes, r.tracks), (1, 1, 1));
    assert_eq!(r.truncated, None);
    let b = r.bounds.unwrap();
    assert!(
        b.south <= 15.0 && b.north >= 17.1 && b.west <= 73.0 && b.east >= 73.1,
        "{b:?}"
    );
    let w = e.list_waypoints().unwrap();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].name, "B");
    let routes = e.list_routes().unwrap();
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].name, "R0");
    assert_eq!(routes[0].points, 2);
    let tracks = e.list_tracks().unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].name, "T1");
    assert_eq!(tracks[0].points, 2);
    assert!(tracks[0].length_nm > 5.0, "{}", tracks[0].length_nm);
    assert_eq!(e.get_track(tracks[0].id).unwrap().points.len(), 2);
    let evs = drain(&rx);
    assert_eq!(
        evs.iter()
            .filter(|ev| **ev == EngineEvent::DataChanged)
            .count(),
        1,
        "{evs:?}"
    );
}

#[test]
fn nothing_selected_imports_nothing_and_sends_no_event() {
    let (dir, _clock, e) = setup();
    let f = write_gpx(dir.path(), "n.gpx", &wpt("A", 15.0, 73.0, None));
    let rx = e.subscribe();
    let r = e.gpx_import(&f, &GpxSelection::default()).unwrap();
    assert_eq!((r.waypoints, r.routes, r.tracks), (0, 0, 0));
    assert!(drain(&rx).is_empty());
    assert_eq!(all_rows(&dir), 0);
}

#[test]
fn import_names_notes_and_bad_items() {
    let (dir, _clock, e) = setup();
    let body = "<wpt lat=\"15\" lon=\"73\"><desc>the desc</desc><cmt>the cmt</cmt><sym>anchor</sym><time>2026-05-01T10:00:00Z</time></wpt>\n\
                <wpt lat=\"15.5\" lon=\"73\"><cmt>only cmt</cmt></wpt>\n\
                <rte><name>Empty</name></rte>\n\
                <trk><name>One</name><trkseg><trkpt lat=\"15\" lon=\"73\"/></trkseg></trk>\n\
                <trk><name>Two</name><trkseg><trkpt lat=\"15\" lon=\"73\"/><trkpt lat=\"15.1\" lon=\"73\"/></trkseg></trk>";
    let f = write_gpx(dir.path(), "q.gpx", body);
    let r = e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    assert_eq!((r.waypoints, r.routes, r.tracks), (2, 0, 1));
    let w = e.list_waypoints().unwrap();
    assert_eq!(w[0].name, "Mark 1");
    assert_eq!(w[0].note.as_deref(), Some("the desc"));
    assert_eq!(w[0].sym.as_deref(), Some("anchor"));
    assert_eq!(
        w[0].created,
        Some(Utc.with_ymd_and_hms(2026, 5, 1, 10, 0, 0).unwrap())
    );
    assert_eq!(w[1].name, "Mark 2");
    assert_eq!(w[1].note.as_deref(), Some("only cmt"));
    assert!(e.list_routes().unwrap().is_empty());
    let t = e.list_tracks().unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].name, "Two");
    assert_eq!(r.skipped.len(), 2, "{:?}", r.skipped);
    assert!(
        r.skipped.iter().any(|s| s.contains("Empty")),
        "{:?}",
        r.skipped
    );
    assert!(
        r.skipped.iter().any(|s| s.contains("One")),
        "{:?}",
        r.skipped
    );
    // Skipped items leave no rows behind.
    assert_eq!(all_rows(&dir), 2 + 1 + 2);
    assert_eq!(r.skipped_count, 2, "an empty route and a one-point track");
}

#[test]
fn skipped_count_counts_dropped_points_not_notes() {
    let (dir, _clock, e) = setup();
    // A point whose time is bad is kept (only the time goes: a note); a
    // point off the globe is dropped (counted).
    let body = "<trk><name>T</name><trkseg>\
                <trkpt lat=\"10\" lon=\"20\"><time>not a time</time></trkpt>\
                <trkpt lat=\"10.1\" lon=\"20\"/>\
                <trkpt lat=\"99\" lon=\"20\"/></trkseg></trk>";
    let f = write_gpx(dir.path(), "t.gpx", body);
    let r = e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    assert_eq!(r.tracks, 1);
    assert_eq!(r.skipped_count, 1, "{:?}", r.skipped);
    assert!(r.skipped.len() >= 2, "both are told: {:?}", r.skipped);
    // Only a dropped time: nothing was skipped.
    let g = write_gpx(
        dir.path(),
        "u.gpx",
        "<wpt lat=\"1\" lon=\"2\"><name>Z</name><time>never</time></wpt>",
    );
    let r = e.gpx_import(&g, &sel_all(&e, &g)).unwrap();
    assert_eq!(r.waypoints, 1);
    assert_eq!(r.skipped_count, 0, "{:?}", r.skipped);
    assert!(!r.skipped.is_empty(), "the note is still there");
}

#[test]
fn import_twice_skips_duplicates() {
    let (_d, _clock, e) = setup();
    let dir = TempDir::new().unwrap();
    let body = format!(
        "{}{}{}{}",
        wpt("A", 15.0, 73.0, Some(Uuid::new_v4())),
        wpt("B", 15.1, 73.1, Some(Uuid::new_v4())),
        trk("T", Some(Uuid::new_v4()), &[(15.0, 73.0), (15.1, 73.1)]),
        rte("R", Some(Uuid::new_v4()), &[(15.0, 73.0), (15.1, 73.1)]),
    );
    let f = write_gpx(dir.path(), "d.gpx", &body);
    let r1 = e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    assert_eq!((r1.waypoints, r1.routes, r1.tracks), (2, 1, 1));
    let r2 = e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    assert_eq!((r2.waypoints, r2.routes, r2.tracks), (0, 0, 0));
    assert_eq!(r2.skipped.len(), 4, "{:?}", r2.skipped);
    assert_eq!(e.list_waypoints().unwrap().len(), 2);
    assert_eq!(e.list_tracks().unwrap().len(), 1);
    assert_eq!(e.list_routes().unwrap().len(), 1);
}

#[test]
fn moved_mark_same_guid_gets_new_id_and_dup_name() {
    let (dir, _clock, e) = setup(); // the fake clock reads 2026-12-20
    let gid = Uuid::new_v4();
    let f = write_gpx(dir.path(), "m1.gpx", &wpt("Pier", 15.0, 73.0, Some(gid)));
    e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    // The same guid and the same name, 0.01 degrees away.
    let f2 = write_gpx(dir.path(), "m2.gpx", &wpt("Pier", 15.01, 73.0, Some(gid)));
    let r = e.gpx_import(&f2, &sel_all(&e, &f2)).unwrap();
    assert_eq!(r.waypoints, 1);
    let w = e.list_waypoints().unwrap();
    assert_eq!(w.len(), 2);
    assert_eq!(w[0].id, gid);
    assert_eq!(w[0].name, "Pier");
    assert_ne!(w[1].id, gid);
    assert_eq!(w[1].name, "Pier-Dup-2026-12-20");
    // Another name: only the id changes.
    let f3 = write_gpx(dir.path(), "m3.gpx", &wpt("Quay", 15.02, 73.0, Some(gid)));
    e.gpx_import(&f3, &sel_all(&e, &f3)).unwrap();
    assert_eq!(e.list_waypoints().unwrap()[2].name, "Quay");
}

#[test]
fn known_track_id_with_other_points_gets_a_new_id() {
    let (dir, _clock, e) = setup();
    let gid = Uuid::new_v4();
    let f = write_gpx(
        dir.path(),
        "a.gpx",
        &trk("T", Some(gid), &[(15.0, 73.0), (15.1, 73.1)]),
    );
    e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    // Same id; a different last point.
    let f2 = write_gpx(
        dir.path(),
        "b.gpx",
        &trk("T", Some(gid), &[(15.0, 73.0), (15.3, 73.3)]),
    );
    let r = e.gpx_import(&f2, &sel_all(&e, &f2)).unwrap();
    assert_eq!(r.tracks, 1, "{:?}", r.skipped);
    let t = e.list_tracks().unwrap();
    assert_eq!(t.len(), 2);
    assert_eq!(t[0].id, gid);
    assert_ne!(t[1].id, gid);
    // Nothing of the skipped copy is left over.
    assert_eq!(all_rows(&dir), 2 + 2 + 2);
}

// ---- Failure ----

#[test]
fn cut_file_keeps_complete_items_and_reports_it() {
    let (dir, _clock, e) = setup();
    let full = format!(
        "{}{}{}",
        trk("T0", None, &[(15.0, 73.0), (15.1, 73.1)]),
        trk("T1", None, &[(16.0, 73.0), (16.1, 73.1)]),
        trk("T2", None, &[(17.0, 73.0), (17.1, 73.1), (17.2, 73.2)]),
    );
    let f = write_gpx(dir.path(), "c.gpx", &full);
    let p = e.gpx_preview(&f).unwrap();
    assert_eq!(p.tracks.len(), 3);
    // Cut the file inside the third track, between preview and import.
    let text = std::fs::read_to_string(&f).unwrap();
    let cut = text.find("<name>T2</name>").unwrap();
    std::fs::write(&f, &text[..cut]).unwrap();
    let r = e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    assert!(
        r.truncated.as_deref().is_some_and(|t| t.contains("early")),
        "{r:?}"
    );
    assert_eq!(e.list_tracks().unwrap().len(), r.tracks);
    assert!(r.tracks >= 2, "{r:?}");
    // The preview of the cut file says so too.
    assert!(e.gpx_preview(&f).unwrap().truncated.is_some());
}

#[test]
fn file_changed_since_the_preview_leaves_nothing() {
    let (dir, _clock, e) = setup();
    let full = format!(
        "{}{}{}",
        wpt("A", 15.0, 73.0, None),
        trk("T0", None, &[(15.0, 73.0), (15.1, 73.1)]),
        trk("T1", None, &[(16.0, 73.0), (16.1, 73.1)]),
    );
    let f = write_gpx(dir.path(), "x.gpx", &full);
    assert_eq!(e.gpx_preview(&f).unwrap().tracks.len(), 2);
    // The file now holds one track only; track 1 is still selected.
    write_gpx(
        dir.path(),
        "x.gpx",
        &format!(
            "{}{}",
            wpt("A", 15.0, 73.0, None),
            trk("T0", None, &[(15.0, 73.0), (15.1, 73.1)])
        ),
    );
    match e.gpx_import(&f, &all_with_track(1)) {
        Err(EngineError::BadFile(m)) => {
            assert!(
                m.contains("x.gpx") && m.contains("changed since the preview"),
                "{m}"
            )
        }
        other => panic!("{other:?}"),
    }
    assert!(e.list_waypoints().unwrap().is_empty());
    assert!(e.list_tracks().unwrap().is_empty());
    // The rows written before the check are gone, not only hidden.
    assert_eq!(all_rows(&dir), 0);
}

fn all_with_track(i: usize) -> GpxSelection {
    GpxSelection {
        waypoints: vec![0],
        routes: vec![],
        tracks: vec![i],
    }
}

#[test]
fn store_failure_part_way_deletes_the_rows_at_once() {
    let (dir, _clock, e) = setup();
    let pts: Vec<(f64, f64)> = (0..12_000)
        .map(|i| (10.0 + i as f64 * 1e-5, 70.0))
        .collect();
    let f = write_gpx(
        dir.path(),
        "f.gpx",
        &format!("{}{}", wpt("A", 15.0, 73.0, None), trk("Big", None, &pts)),
    );
    e.inject_import_failure(7_000);
    let t = Instant::now();
    match e.gpx_import(&f, &sel_all(&e, &f)) {
        Err(EngineError::Store(m)) => assert!(m.contains("injected"), "{m}"),
        other => panic!("{other:?}"),
    }
    let took = t.elapsed();
    assert!(took.as_secs() < 30, "{took:?}");
    assert!(e.list_waypoints().unwrap().is_empty());
    assert!(e.list_tracks().unwrap().is_empty());
    // Deleted before the call returned: no hidden row waits for a restart.
    assert_eq!(all_rows(&dir), 0);
}

#[test]
fn crash_mid_import_never_deletes_existing_rows() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let x = mark("Mine", 15.0, 73.0);
    let xr = Route {
        id: Uuid::new_v4(),
        name: "My route".into(),
        points: vec![mark("a", 15.0, 73.0), mark("b", 15.1, 73.1)],
    };
    {
        let e = open(config(dir.path(), &clock));
        e.save_waypoint(&x).unwrap();
        e.save_route(&xr).unwrap();
        // The file holds the user's own ids (X at the same place, and a
        // moved copy of X, and X's route) plus new items.
        let body = format!(
            "{}{}{}{}{}",
            wpt("Mine", 15.0, 73.0, Some(x.id)),
            wpt("Mine", 15.5, 73.0, Some(x.id)),
            wpt("Fresh", 16.0, 73.0, None),
            rte("My route", Some(xr.id), &[(15.0, 73.0), (15.1, 73.1)]),
            trk("T", None, &[(15.0, 73.0), (15.1, 73.1)]),
        );
        let f = write_gpx(dir.path(), "k.gpx", &body);
        e.inject_import_crash();
        assert!(e.gpx_import(&f, &sel_all(&e, &f)).is_err());
        // The crash left hidden rows, as a killed process would.
        assert!(all_rows(&dir) > 2 + 2);
        assert_eq!(e.list_waypoints().unwrap().len(), 1);
    }
    // After the restart the cleanup runs. Do its steps here, through the
    // store, so no test waits on the background thread.
    let store = dhruva_engine::Store::open(&db_path(&dir)).unwrap();
    let ids = store.unfinished_import_ids().unwrap();
    assert_eq!(ids.len(), 1, "{ids:?}");
    while store.delete_unfinished_imports(5_000, &ids).unwrap() > 0 {}
    drop(store);
    let e = open(config(dir.path(), &clock));
    let w = e.list_waypoints().unwrap();
    assert_eq!(w, vec![x.clone()]);
    let r = e.get_route(xr.id).unwrap();
    assert_eq!(r.points.len(), 2);
    assert_eq!(e.list_routes().unwrap().len(), 1);
    assert!(e.list_tracks().unwrap().is_empty());
    assert_eq!(all_rows(&dir), 1 + 1 + 2);
}

// ---- Export ----

fn sample_export_data(e: &Engine) -> (Waypoint, Route, Uuid) {
    let w = Waypoint {
        id: Uuid::new_v4(),
        name: "Café ø".into(),
        pos: LatLon {
            lat: 15.25,
            lon: 73.5,
        },
        sym: Some("anchor".into()),
        note: Some("deep & quiet".into()),
        created: Some(Utc.with_ymd_and_hms(2026, 5, 1, 10, 0, 0).unwrap()),
    };
    e.save_waypoint(&w).unwrap();
    let r = Route {
        id: Uuid::new_v4(),
        name: "Run".into(),
        points: vec![mark("p1", 15.0, 73.0), mark("p2", 15.1, 73.1)],
    };
    e.save_route(&r).unwrap();
    (w, r, Uuid::nil())
}

#[test]
fn export_round_trip_ids_and_segments() {
    let (dir, _clock, e) = setup();
    let (w, r, _) = sample_export_data(&e);
    // A track with two segments, as an import would make it.
    let src = write_gpx(
        dir.path(),
        "seg.gpx",
        "<trk><name>Two segs</name><trkseg><trkpt lat=\"15\" lon=\"73\"><time>2026-05-01T10:00:00Z</time></trkpt><trkpt lat=\"15.1\" lon=\"73\"/></trkseg>\
         <trkseg><trkpt lat=\"16\" lon=\"73\"/><trkpt lat=\"16.1\" lon=\"73\"/></trkseg></trk>",
    );
    e.gpx_import(&src, &sel_all(&e, &src)).unwrap();
    let tid = e.list_tracks().unwrap()[0].id;
    let out = dir.path().join("out.gpx");
    let skipped = e.gpx_export(&ExportSelection::default(), &out).unwrap();
    assert_eq!(skipped, 0);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains(&format!("creator=\"Dhruva {}\"", env!("CARGO_PKG_VERSION"))));
    // A fresh engine reads it back with the same ids and segments.
    let dir2 = TempDir::new().unwrap();
    let clock2 = FakeClock::new();
    let e2 = open(config(dir2.path(), &clock2));
    let p = e2.gpx_preview(&out).unwrap();
    assert_eq!(
        (p.waypoints.len(), p.routes.len(), p.tracks.len()),
        (1, 1, 1)
    );
    let rep = e2.gpx_import(&out, &sel_all(&e2, &out)).unwrap();
    assert_eq!((rep.waypoints, rep.routes, rep.tracks), (1, 1, 1));
    assert_eq!(e2.list_waypoints().unwrap(), vec![w]);
    let r2 = e2.get_route(r.id).unwrap();
    assert_eq!(r2.name, "Run");
    assert_eq!(r2.points.len(), 2);
    assert_eq!(r2.points[0].id, r.points[0].id);
    let t1 = e.get_track(tid).unwrap();
    let t2 = e2.get_track(tid).unwrap();
    assert_eq!(t2.points.len(), 4);
    assert_eq!(
        t2.points.iter().map(|p| p.segment).collect::<Vec<_>>(),
        vec![0, 0, 1, 1]
    );
    assert_eq!(t2.points[0].time, t1.points[0].time);
    assert_eq!(t2.points[1].time, None);
}

#[test]
fn export_all_and_selection() {
    let (dir, _clock, e) = setup();
    let (w, r, _) = sample_export_data(&e);
    let extra = mark("Other", 16.0, 73.0);
    e.save_waypoint(&extra).unwrap();
    let src = write_gpx(
        dir.path(),
        "t.gpx",
        &trk("T", None, &[(15.0, 73.0), (15.1, 73.0)]),
    );
    e.gpx_import(&src, &sel_all(&e, &src)).unwrap();
    let tid = e.list_tracks().unwrap()[0].id;

    let all_out = dir.path().join("all.gpx");
    e.gpx_export(&ExportSelection::default(), &all_out).unwrap();
    let c = read_back(&all_out);
    assert_eq!(
        (c.waypoints.len(), c.routes.len(), c.tracks.len()),
        (2, 1, 1)
    );

    let one = dir.path().join("one.gpx");
    let sel = ExportSelection {
        waypoints: Some(vec![w.id]),
        routes: Some(vec![]),
        tracks: None,
    };
    e.gpx_export(&sel, &one).unwrap();
    let c = read_back(&one);
    assert_eq!(c.waypoints.len(), 1);
    assert_eq!(c.waypoints[0].name.as_deref(), Some("Café ø"));
    assert!(c.routes.is_empty());
    assert_eq!(c.tracks.len(), 1);

    let only_route = dir.path().join("r.gpx");
    let sel = ExportSelection {
        waypoints: Some(vec![]),
        routes: Some(vec![r.id]),
        tracks: Some(vec![]),
    };
    e.gpx_export(&sel, &only_route).unwrap();
    let c = read_back(&only_route);
    assert_eq!(
        (c.waypoints.len(), c.routes.len(), c.tracks.len()),
        (0, 1, 0)
    );

    assert_eq!(
        e.gpx_export_point_count(&ExportSelection::default())
            .unwrap(),
        2
    );
    let none = ExportSelection {
        waypoints: None,
        routes: None,
        tracks: Some(vec![]),
    };
    assert_eq!(e.gpx_export_point_count(&none).unwrap(), 0);
    let one_track = ExportSelection {
        tracks: Some(vec![tid]),
        ..Default::default()
    };
    assert_eq!(e.gpx_export_point_count(&one_track).unwrap(), 2);
}

#[test]
fn export_leaves_no_partial_file() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, _clock, e) = setup();
    sample_export_data(&e);
    // A folder that cannot be written to.
    let ro = dir.path().join("ro");
    std::fs::create_dir(&ro).unwrap();
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
    let target = ro.join("out.gpx");
    let res = e.gpx_export(&ExportSelection::default(), &target);
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(res, Err(EngineError::BadFile(_))), "{res:?}");
    assert_eq!(std::fs::read_dir(&ro).unwrap().count(), 0);

    // A failure after the temp file is made (the target is a folder): the
    // temp file is removed and the target is untouched.
    let blocked = dir.path().join("blocked.gpx");
    std::fs::create_dir(&blocked).unwrap();
    std::fs::write(blocked.join("keep"), "x").unwrap();
    assert!(e.gpx_export(&ExportSelection::default(), &blocked).is_err());
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|d| d.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert!(!names.iter().any(|n| n.ends_with(".tmp")), "{names:?}");
    assert!(blocked.join("keep").exists());
}

#[test]
fn export_replaces_an_existing_file_whole() {
    let (dir, _clock, e) = setup();
    sample_export_data(&e);
    let out = dir.path().join("out.gpx");
    std::fs::write(&out, "old").unwrap();
    e.gpx_export(&ExportSelection::default(), &out).unwrap();
    assert_eq!(read_back(&out).waypoints.len(), 1);
    assert_eq!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|d| {
                d.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")
            })
            .count(),
        0
    );
}

#[test]
fn export_skips_points_it_cannot_write() {
    let (dir, _clock, e) = setup();
    let good = mark("Good", 15.0, 73.0);
    e.save_waypoint(&good).unwrap();
    let src = write_gpx(
        dir.path(),
        "t.gpx",
        &trk("T", None, &[(15.0, 73.0), (15.1, 73.0), (15.2, 73.0)]),
    );
    e.gpx_import(&src, &sel_all(&e, &src)).unwrap();
    let tid = e.list_tracks().unwrap()[0].id;
    {
        // Stored values that a GPX file cannot hold (an older bug, or a
        // damaged file): the export must not stop for them.
        let c = rusqlite::Connection::open(db_path(&dir)).unwrap();
        for (name, lat, lon) in [
            ("Far east", 10.0, 190.0),
            ("Bad lat", 95.0, 10.0),
            ("Infinite", 10.0, f64::INFINITY),
        ] {
            c.execute(
                "INSERT INTO waypoints (id, name, lat, lon) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![Uuid::new_v4().to_string(), name, lat, lon],
            )
            .unwrap();
        }
        c.execute(
            "INSERT INTO track_points2 (track_id, lat, lon, segment) VALUES (?1, 100.0, 5.0, 0)",
            [tid.to_string()],
        )
        .unwrap();
    }
    let out = dir.path().join("out.gpx");
    let skipped = e.gpx_export(&ExportSelection::default(), &out).unwrap();
    assert_eq!(skipped, 3);
    let c = read_back(&out);
    let names: Vec<_> = c
        .waypoints
        .iter()
        .map(|w| w.name.clone().unwrap())
        .collect();
    assert_eq!(names, vec!["Good", "Far east"]);
    // 190 degrees east is -170.
    assert!(
        (c.waypoints[1].pos.lon + 170.0).abs() < 1e-9,
        "{:?}",
        c.waypoints[1].pos
    );
    assert_eq!(c.tracks[0].1.len(), 3);
}

// ---- Timing: an import must not delay the watches ----

fn write_big_track(path: &Path, points: usize) {
    let f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut w = GpxWriter::new(f, "test").unwrap();
    w.begin_track(&GpxTrackHead {
        name: Some("Big".into()),
        guid: None,
    })
    .unwrap();
    let t0 = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    for i in 0..points {
        let pos = LatLon {
            lat: 10.0 + i as f64 * 1e-6,
            lon: 70.0 + (i % 1000) as f64 * 1e-5,
        };
        w.track_point(0, pos, Some(t0 + Duration::seconds(i as i64)))
            .unwrap();
    }
    w.end_track().unwrap();
    w.finish().unwrap().flush().unwrap();
}

fn real_clock_engine(dir: &TempDir) -> Arc<Engine> {
    let cfg = EngineConfig {
        no_tick_thread: true,
        no_tides: true,
        storage_limited: false,
        ..EngineConfig::new(dir.path().join("data"), vec![])
    };
    let e = Engine::open(cfg).unwrap();
    assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
    Arc::new(e)
}

fn live_fix(pos: LatLon) -> dhruva_engine::PositionFix {
    dhruva_engine::PositionFix {
        pos,
        sog_kn: Some(0.0),
        cog_deg: None,
        accuracy_m: Some(5.0),
        time: Utc::now(),
        source: dhruva_engine::FixSource::Device,
    }
}

/// Ticks every 100 ms on a real clock until stopped; keeps the slowest tick.
struct Ticker {
    stop: Arc<AtomicBool>,
    worst: Arc<Mutex<std::time::Duration>>,
    ticks: Arc<std::sync::atomic::AtomicUsize>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Ticker {
    fn start(e: &Arc<Engine>) -> Ticker {
        let stop = Arc::new(AtomicBool::new(false));
        let worst = Arc::new(Mutex::new(std::time::Duration::ZERO));
        let ticks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let handle = {
            let (e, stop, worst, ticks) = (e.clone(), stop.clone(), worst.clone(), ticks.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    // The 100 ms beat of the test clock, not a wait for a job.
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    let t = Instant::now();
                    e.tick();
                    let d = t.elapsed();
                    let mut w = worst.lock().unwrap();
                    *w = (*w).max(d);
                    ticks.fetch_add(1, Ordering::Relaxed);
                }
            })
        };
        Ticker {
            stop,
            worst,
            ticks,
            handle: Some(handle),
        }
    }
    fn finish(mut self) -> (std::time::Duration, usize) {
        self.stop.store(true, Ordering::Relaxed);
        self.handle.take().unwrap().join().unwrap();
        (
            *self.worst.lock().unwrap(),
            self.ticks.load(Ordering::Relaxed),
        )
    }
}

fn timed<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    assert!(
        t.elapsed().as_secs_f64() < 1.0,
        "{what} took {:?}",
        t.elapsed()
    );
    r
}

/// Spin until the import has written `rows` rows, or ends.
fn wait_for_rows(e: &Engine, rows: usize, imp: &std::thread::JoinHandle<()>) {
    let deadline = Instant::now() + std::time::Duration::from_secs(120);
    while e.import_rows_written() < rows && !imp.is_finished() {
        assert!(Instant::now() < deadline, "the import did not start");
        std::thread::yield_now();
    }
}

/// The 100k-row timing tests measure the machine as well as the code, so
/// they never run beside each other.
static TIMING: Mutex<()> = Mutex::new(());

fn one_timing_test_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    TIMING.lock().unwrap_or_else(|e| e.into_inner())
}

fn timing_scenario(points: usize) {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let file = dir.path().join("big.gpx");
    write_big_track(&file, points);
    let here = LatLon {
        lat: 15.4,
        lon: 73.8,
    };
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(here));
    let ticker = Ticker::start(&e);

    let imp = {
        let e = e.clone();
        let f = file.clone();
        std::thread::spawn(move || {
            let sel = GpxSelection {
                tracks: vec![0],
                ..Default::default()
            };
            let r = e.gpx_import(&f, &sel).unwrap();
            assert_eq!(r.tracks, 1);
        })
    };
    wait_for_rows(&e, 6_000, &imp);
    assert!(
        !imp.is_finished(),
        "the import ended before the watches were used"
    );
    // Both writes go through `core` while the import is writing.
    timed("arm_anchor", || e.arm_anchor(None, 30.0).unwrap());
    let st = timed("mark_mob", || e.mark_mob());
    assert!(matches!(st, MobState::Active(_)));
    assert!(
        !imp.is_finished(),
        "the import ended too soon to prove anything"
    );
    timed("push_fix", || e.push_fix(live_fix(here)));
    imp.join().unwrap();
    assert!(matches!(e.mob_state(), MobState::Active(ref a) if a.save_error.is_none()));
    assert!(e.anchor_config().is_some());

    // The big track: list, open and delete keep the same bound.
    let list = timed("list_tracks", || e.list_tracks().unwrap());
    // The MOB press recorded a short track of its own.
    let big: Vec<_> = list.iter().filter(|t| t.points == points).collect();
    assert_eq!(big.len(), 1, "{list:?}");
    let id = big[0].id;
    let t = e.get_track(id).unwrap();
    assert_eq!(t.points.len(), points);
    drop(t);
    e.delete_track(id).unwrap();
    assert!(matches!(e.get_track(id), Err(EngineError::NotFound)));
    let (worst, ticks) = ticker.finish();
    assert!(ticks >= 5, "only {ticks} ticks ran");
    assert!(worst.as_secs_f64() < 1.0, "a tick took {worst:?}");
    // The delete is chunked, but it removes every point.
    assert_eq!(
        points_of(&dir.path().join("data").join("dhruva.sqlite"), id),
        0
    );
}

fn points_of(db: &Path, track: Uuid) -> i64 {
    rusqlite::Connection::open(db)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM track_points2 WHERE track_id = ?1",
            [track.to_string()],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn import_does_not_delay_ticks() {
    timing_scenario(100_000);
}

#[test]
#[ignore = "2,000,000 points; run with --release"]
fn import_does_not_delay_ticks_2m() {
    timing_scenario(2_000_000);
}

#[test]
fn mob_pressed_during_import_sounds_at_once() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = Arc::new(open(config(dir.path(), &clock)));
    let here = LatLon {
        lat: 15.4,
        lon: 73.8,
    };
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(here, &clock));
    let file = dir.path().join("big.gpx");
    write_big_track(&file, 100_000);
    let rx = e.subscribe();
    let imp = {
        let e = e.clone();
        std::thread::spawn(move || {
            e.gpx_import(
                &file,
                &GpxSelection {
                    tracks: vec![0],
                    ..Default::default()
                },
            )
            .map(|_| ())
        })
    };
    // Wait until the import is writing.
    let deadline = Instant::now() + std::time::Duration::from_secs(120);
    while e.import_rows_written() < 6_000 {
        assert!(Instant::now() < deadline, "the import did not start");
        assert!(!imp.is_finished(), "the import ended early");
        std::thread::yield_now();
    }
    drain(&rx);
    let t = Instant::now();
    let st = e.mark_mob();
    assert!(
        t.elapsed().as_secs_f64() < 1.0,
        "the press waited {:?}",
        t.elapsed()
    );
    let MobState::Active(a) = st else {
        panic!("not active")
    };
    assert!(a.sounding);
    // The Mob event is in the channel as `mark_mob` returns.
    let evs = drain(&rx);
    assert!(
        evs.iter()
            .any(|ev| matches!(ev, EngineEvent::Mob(MobState::Active(a)) if a.sounding)),
        "{evs:?}"
    );
    assert!(!imp.is_finished(), "the import ended before the press");
    imp.join().unwrap().unwrap();
    clock.advance(1);
    e.tick();
    match e.mob_state() {
        MobState::Active(a) => assert_eq!(a.save_error, None),
        MobState::Inactive => panic!("MOB is not active"),
    }

    // If the file is busy at that moment (an import commit holds the lock)
    // the press still sounds, and the tick's retry saves it.
    let c = rusqlite::Connection::open(db_path(&dir)).unwrap();
    c.execute_batch("BEGIN IMMEDIATE").unwrap();
    let st = e.mark_mob();
    assert!(matches!(st, MobState::Active(_)));
    match e.mob_state() {
        MobState::Active(a) => assert!(a.save_error.is_some()),
        MobState::Inactive => panic!("MOB is not active"),
    }
    c.execute_batch("COMMIT").unwrap();
    clock.advance(11);
    e.tick();
    match e.mob_state() {
        MobState::Active(a) => assert_eq!(a.save_error, None),
        MobState::Inactive => panic!("MOB is not active"),
    }
}

// ---- Fix round 1: the write lock is held for milliseconds, whatever the file holds ----

/// A file of `n` marks with fixed guids (so a second import finds them),
/// then, if `track_points > 0`, one track.
fn write_marks_file(path: &Path, n: usize, track_points: usize) {
    write_marks_at(path, n, track_points, 0.0, 0.0, None);
}

/// Like `write_marks_file`, with the marks `shift` degrees north of where
/// they were, and the track (if any) with the guid `track_guid`.
fn write_marks_at(
    path: &Path,
    n: usize,
    track_points: usize,
    shift: f64,
    lon_shift: f64,
    track_guid: Option<Uuid>,
) {
    let f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut w = GpxWriter::new(f, "test").unwrap();
    for i in 0..n {
        w.waypoint(&GpxPoint {
            pos: LatLon {
                lat: 10.0 + shift + (i / 1000) as f64 * 1e-3,
                lon: 70.0 + lon_shift + (i % 1000) as f64 * 1e-4,
            },
            name: Some(format!("M{i}")),
            time: None,
            sym: None,
            desc: None,
            cmt: None,
            guid: Some(Uuid::from_u128(i as u128 + 1).to_string()),
        })
        .unwrap();
    }
    if track_points > 0 {
        w.begin_track(&GpxTrackHead {
            name: Some("Big".into()),
            guid: track_guid.map(|g| g.to_string()),
        })
        .unwrap();
        for i in 0..track_points {
            let pos = LatLon {
                lat: 20.0 + i as f64 * 1e-6,
                lon: 70.0,
            };
            w.track_point(0, pos, None).unwrap();
        }
        w.end_track().unwrap();
    }
    w.finish().unwrap().flush().unwrap();
}

/// Tries to take the write lock with no wait, over and over, until `done`.
/// Returns how often it got it and the longest stretch it was refused.
fn lock_probe(
    db: PathBuf,
    done: Arc<AtomicBool>,
) -> std::thread::JoinHandle<(usize, std::time::Duration)> {
    std::thread::spawn(move || {
        let c = rusqlite::Connection::open(db).unwrap();
        c.busy_timeout(std::time::Duration::ZERO).unwrap();
        let (mut got, mut longest) = (0usize, std::time::Duration::ZERO);
        let mut busy_since: Option<Instant> = None;
        let mut last_try = Instant::now();
        while !done.load(Ordering::Relaxed) {
            // A gap between two tries (the probe was not scheduled) is not
            // time the lock was held.
            if last_try.elapsed() > std::time::Duration::from_millis(50) {
                busy_since = None;
            }
            last_try = Instant::now();
            if c.execute_batch("BEGIN IMMEDIATE").is_ok() {
                c.execute_batch("ROLLBACK").unwrap();
                got += 1;
                if let Some(t) = busy_since.take() {
                    longest = longest.max(t.elapsed());
                }
            } else {
                busy_since.get_or_insert_with(Instant::now);
            }
            std::thread::yield_now();
        }
        if let Some(t) = busy_since {
            longest = longest.max(t.elapsed());
        }
        (got, longest)
    })
}

/// A writer like the MOB save: every 100 ms it writes with a 250 ms busy
/// wait. One refusal is allowed (the save retries); two in a row are not.
/// Returns its writes and whether it was refused twice running.
fn write_waiter(db: PathBuf, done: Arc<AtomicBool>) -> std::thread::JoinHandle<(usize, bool)> {
    std::thread::spawn(move || {
        let c = rusqlite::Connection::open(db).unwrap();
        c.busy_timeout(std::time::Duration::from_millis(250))
            .unwrap();
        let (mut writes, mut in_row, mut twice) = (0usize, 0usize, false);
        while !done.load(Ordering::Relaxed) {
            let r = c.execute(
                "INSERT INTO settings (key, value) VALUES ('waiter', 'x')
                 ON CONFLICT(key) DO UPDATE SET value = 'y'",
                [],
            );
            if r.is_ok() {
                writes += 1;
                in_row = 0;
            } else {
                in_row += 1;
                twice |= in_row >= 2;
            }
            // The 100 ms beat of the test, not a wait for a job.
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        (writes, twice)
    })
}

/// Run `sel` on `file` while the watches work: ticks every 100 ms, an
/// anchor arm, a MOB press and a fix, each under a second, and the write
/// lock never refused for a stretch near the MOB save's 250 ms.
fn watched_import(e: &Arc<Engine>, db: &Path, file: &Path, sel: GpxSelection, wait_calls: usize) {
    let _one = one_timing_test_at_a_time();
    watched_import_locked(e, db, file, sel, wait_calls);
}

/// `watched_import` for a caller that already holds the timing lock.
fn watched_import_locked(
    e: &Arc<Engine>,
    db: &Path,
    file: &Path,
    sel: GpxSelection,
    wait_calls: usize,
) {
    let here = LatLon {
        lat: 15.4,
        lon: 73.8,
    };
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(here));
    let ticker = Ticker::start(e);
    let done = Arc::new(AtomicBool::new(false));
    let imp = {
        let (e, f, done) = (e.clone(), file.to_path_buf(), done.clone());
        std::thread::spawn(move || {
            let r = e.gpx_import(&f, &sel).map(|_| ());
            done.store(true, Ordering::Relaxed);
            r
        })
    };
    let deadline = Instant::now() + std::time::Duration::from_secs(120);
    while e.import_calls_seen() < wait_calls {
        assert!(Instant::now() < deadline, "the import did not start");
        assert!(!imp.is_finished(), "the import ended early");
        std::thread::yield_now();
    }
    let probe = lock_probe(db.to_path_buf(), done.clone());
    let waiter = write_waiter(db.to_path_buf(), done.clone());
    timed("arm_anchor", || e.arm_anchor(None, 30.0).unwrap());
    let st = timed("mark_mob", || e.mark_mob());
    assert!(matches!(st, MobState::Active(_)));
    timed("push_fix", || e.push_fix(live_fix(here)));
    imp.join().unwrap().unwrap();
    let (writes, failed_twice) = waiter.join().unwrap();
    assert!(writes >= 3, "the waiting writer made only {writes} writes");
    assert!(
        !failed_twice,
        "a writer with a 250 ms wait failed twice in a row"
    );
    let (got, longest) = probe.join().unwrap();
    assert!(got > 0, "the write lock was never free");
    assert!(
        longest.as_millis() < 200,
        "the write lock was held for {longest:?} at a stretch"
    );
    let (worst, ticks) = ticker.finish();
    assert!(ticks >= 3, "only {ticks} ticks ran");
    assert!(worst.as_secs_f64() < 1.0, "a tick took {worst:?}");
    e.tick();
    assert!(matches!(e.mob_state(), MobState::Active(ref a) if a.save_error.is_none()));
}

fn db_in(dir: &TempDir) -> PathBuf {
    dir.path().join("data").join("dhruva.sqlite")
}

#[test]
fn reimport_100k_duplicate_marks_does_not_delay_ticks() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let file = dir.path().join("marks.gpx");
    write_marks_file(&file, 100_000, 0);
    let first = e.gpx_import(&file, &sel_all(&e, &file)).unwrap();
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
// The import paces its write transactions by the wall clock (50 ms). In a
// release build this small import finishes before the waiting writer gets
// enough turns, so the count proves nothing there. It runs in debug, which
// is how the gates run it.
#[cfg_attr(
    not(debug_assertions),
    ignore = "timing proof only holds in debug: a release import ends too fast"
)]
fn selected_mark_then_big_unselected_track_does_not_delay_ticks() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let file = dir.path().join("mark_track.gpx");
    write_marks_file(&file, 1, 300_000);
    let sel = GpxSelection {
        waypoints: vec![0],
        ..Default::default()
    };
    watched_import(&e, &db_in(&dir), &file, sel, 6_000);
    assert_eq!(e.list_waypoints().unwrap().len(), 1);
}

#[test]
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
fn reimport_same_files_adds_nothing() {
    let (dir, _clock, e) = setup();
    // The user's mark, which the file has moved.
    let mine = mark("Pier", 15.0, 73.0);
    e.save_waypoint(&mine).unwrap();
    let body = format!(
        "{}{}{}",
        wpt("Pier", 15.01, 73.0, Some(mine.id)),
        rte(
            "R",
            Some(Uuid::new_v4()),
            &[(15.0, 73.0), (15.1, 73.1), (15.2, 73.2)]
        ),
        trk("T", Some(Uuid::new_v4()), &[(15.0, 73.0), (15.1, 73.1)]),
    );
    let f = write_gpx(dir.path(), "again.gpx", &body);
    let r1 = e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    assert_eq!((r1.waypoints, r1.routes, r1.tracks), (1, 1, 1));
    let p = e.gpx_preview(&f).unwrap();
    assert!(p.waypoints[0].skip_reason.is_some(), "{p:?}");
    assert!(p.routes[0].skip_reason.is_some(), "{p:?}");
    let r2 = e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    assert_eq!((r2.waypoints, r2.routes, r2.tracks), (0, 0, 0), "{r2:?}");
    assert_eq!(r2.skipped.len(), 3, "{:?}", r2.skipped);
    let r3 = e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    assert_eq!((r3.waypoints, r3.routes, r3.tracks), (0, 0, 0), "{r3:?}");
    assert_eq!(e.list_waypoints().unwrap().len(), 2);
    assert_eq!(e.list_routes().unwrap().len(), 1);
    assert_eq!(e.list_tracks().unwrap().len(), 1);
    // A route with a known id but other points is still imported, as a copy.
    let g = Uuid::new_v4();
    let a = write_gpx(
        dir.path(),
        "ra.gpx",
        &rte("R", Some(g), &[(15.0, 73.0), (15.1, 73.1)]),
    );
    let b = write_gpx(
        dir.path(),
        "rb.gpx",
        &rte("R", Some(g), &[(15.0, 73.0), (15.5, 73.5)]),
    );
    e.gpx_import(&a, &sel_all(&e, &a)).unwrap();
    assert_eq!(e.gpx_import(&b, &sel_all(&e, &b)).unwrap().routes, 1);
}

#[test]
fn preview_names_are_cut_to_200_chars_on_a_char_boundary() {
    let (dir, _clock, e) = setup();
    let long = "é".repeat(1000);
    let f = write_gpx(dir.path(), "long.gpx", &wpt(&long, 15.0, 73.0, None));
    let p = e.gpx_preview(&f).unwrap();
    assert_eq!(p.waypoints[0].name.chars().count(), 200);
    assert!(p.waypoints[0].name.chars().all(|c| c == 'é'));
}

#[test]
fn import_id_columns_are_indexed() {
    let (dir, _clock, _e) = setup();
    let c = rusqlite::Connection::open(db_path(&dir)).unwrap();
    for table in ["waypoints", "routes", "tracks"] {
        let n: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM pragma_index_list(?1) i
                 JOIN pragma_index_info(i.name) x WHERE x.name = 'import_id'",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        assert!(n >= 1, "{table} has no import_id index");
    }
}

/// `n` marks as `write_marks_file` makes them, saved straight into the store.
fn store_marks(db: &Path, n: usize, name_of: impl Fn(usize) -> String) {
    let mut c = rusqlite::Connection::open(db).unwrap();
    let tx = c.transaction().unwrap();
    {
        let mut ins = tx
            .prepare("INSERT INTO waypoints (id, name, lat, lon) VALUES (?1, ?2, ?3, ?4)")
            .unwrap();
        for i in 0..n {
            ins.execute(rusqlite::params![
                Uuid::from_u128(i as u128 + 1).to_string(),
                name_of(i),
                10.0 + (i / 1000) as f64 * 1e-3,
                70.0 + (i % 1000) as f64 * 1e-4
            ])
            .unwrap();
        }
    }
    tx.commit().unwrap();
}

#[test]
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
fn moved_mark_lookups_use_the_position_index_and_stay_fast() {
    let _one = one_timing_test_at_a_time();
    let (dir, _clock, e) = setup();
    let db = db_path(&dir);
    store_marks(&db, 100_000, |i| format!("M{i}"));
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        let plan: Vec<String> = c
            .prepare(&format!(
                "EXPLAIN QUERY PLAN {}",
                dhruva_engine::gpx::MOVED_MARK_SCAN_SQL
            ))
            .unwrap()
            .query_map([1.0, 2.0, 3.0, 4.0], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(
            plan.iter().any(|p| p.contains("idx_waypoints_pos")),
            "{plan:?}"
        );
    }
    // The same 1,000 guids, each now 0.5 degrees north: all moved marks.
    let file = dir.path().join("moved.gpx");
    write_marks_at(&file, 1_000, 0, 0.5, 0.0, None);
    let t = Instant::now();
    let p = e.gpx_preview(&file).unwrap();
    assert!(t.elapsed().as_secs_f64() < 1.0, "{:?}", t.elapsed());
    assert_eq!(p.waypoints.len(), 1_000);
    assert!(p.waypoints.iter().all(|w| w.skip_reason.is_none()));
}

#[test]
fn preview_and_import_judge_a_long_named_moved_mark_alike() {
    let (dir, _clock, e) = setup();
    let long = "x".repeat(300);
    let gid = Uuid::new_v4();
    let f1 = write_gpx(dir.path(), "l1.gpx", &wpt(&long, 15.0, 73.0, Some(gid)));
    e.gpx_import(&f1, &sel_all(&e, &f1)).unwrap();
    // Moved: a copy named "<long>-Dup-<date>" is made.
    let f2 = write_gpx(dir.path(), "l2.gpx", &wpt(&long, 15.01, 73.0, Some(gid)));
    assert_eq!(e.gpx_import(&f2, &sel_all(&e, &f2)).unwrap().waypoints, 1);
    // The preview says what the import will do: nothing.
    let p = e.gpx_preview(&f2).unwrap();
    assert!(p.waypoints[0].skip_reason.is_some(), "{p:?}");
    assert_eq!(p.waypoints[0].name.chars().count(), 200);
    assert_eq!(e.gpx_import(&f2, &sel_all(&e, &f2)).unwrap().waypoints, 0);
}

#[test]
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
fn preview_memory_is_bounded_for_long_names() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("long_names.gpx");
    {
        let f = std::io::BufWriter::new(std::fs::File::create(&file).unwrap());
        let mut w = GpxWriter::new(f, "test").unwrap();
        for i in 0..5_000usize {
            // A name of about 4 KiB, different for every mark.
            let name = format!("{i:06}{}", "n".repeat(4_000));
            w.waypoint(&GpxPoint {
                pos: LatLon {
                    lat: 10.0 + (i / 1000) as f64 * 1e-3,
                    lon: 70.0 + (i % 1000) as f64 * 1e-4,
                },
                name: Some(name),
                time: None,
                sym: None,
                desc: None,
                cmt: None,
                guid: None,
            })
            .unwrap();
        }
        w.finish().unwrap().flush().unwrap();
    }
    // What the preview holds while it parses (it must not keep the names).
    let kept = dhruva_engine::gpx::preview_retained_name_bytes(&file).unwrap();
    let cap = 5_000 * 200 * 4;
    assert!(kept <= cap, "the preview kept {kept} bytes of names");
    // And what it returns.
    let dir2 = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir2.path(), &clock));
    let p = e.gpx_preview(&file).unwrap();
    assert_eq!(p.waypoints.len(), 5_000);
    let total: usize = p.waypoints.iter().map(|w| w.name.len()).sum();
    assert!(total <= cap, "{total}");
    assert!(p.waypoints.iter().all(|w| w.name.chars().count() <= 200));
}

#[test]
fn reimport_dup_named_mark_three_times_adds_one() {
    let (dir, _clock, e) = setup();
    // A stored mark, and a file that has it elsewhere under a name that
    // already ends in a -Dup- date.
    let mine = mark("Pier", 15.0, 73.0);
    e.save_waypoint(&mine).unwrap();
    let f = write_gpx(
        dir.path(),
        "dup.gpx",
        &wpt("Pier-Dup-2026-01-01", 15.01, 73.0, Some(mine.id)),
    );
    let r1 = e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
    assert_eq!(r1.waypoints, 1);
    for _ in 0..2 {
        let p = e.gpx_preview(&f).unwrap();
        assert!(p.waypoints[0].skip_reason.is_some(), "{p:?}");
        let r = e.gpx_import(&f, &sel_all(&e, &f)).unwrap();
        assert_eq!(r.waypoints, 0, "{r:?}");
    }
    assert_eq!(e.list_waypoints().unwrap().len(), 2);
}

// ---- Reads and deletes stay off the watch lock ----

/// Insert `points` points into a new track straight on the file.
fn insert_big_track(db: &Path, id: Uuid, points: usize) {
    let c = rusqlite::Connection::open(db).unwrap();
    c.execute(
        "INSERT INTO tracks (id, name, started, length_nm, points) VALUES (?1, 'huge', '2026-12-20T02:00:00Z', 0.0, ?2)",
        rusqlite::params![id.to_string(), points as i64],
    )
    .unwrap();
    c.execute_batch("BEGIN").unwrap();
    {
        let mut ins = c
            .prepare(
                "INSERT INTO track_points (track_id, lat, lon, time)
                 VALUES (?1, ?2, 73.8, '2026-12-20T02:00:00Z')",
            )
            .unwrap();
        for i in 0..points {
            ins.execute(rusqlite::params![id.to_string(), 15.0 + i as f64 * 1e-7])
                .unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
}

#[test]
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
    let mut calls = 0;
    let mut worst = std::time::Duration::ZERO;
    while !deleter.is_finished() {
        let t = Instant::now();
        let _ = e.list_tracks().unwrap();
        worst = worst.max(t.elapsed());
        calls += 1;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    deleter.join().unwrap();
    assert!(
        worst < std::time::Duration::from_secs(1),
        "list_tracks waited {worst:?} behind the delete ({calls} calls)"
    );
    assert!(calls >= 5, "the delete ended after only {calls} calls");
}

#[test]
fn big_mark_list_does_not_delay_the_tick_or_mob() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    {
        let c = rusqlite::Connection::open(db_in(&dir)).unwrap();
        c.execute_batch("BEGIN").unwrap();
        {
            let mut ins = c
                .prepare(
                    "INSERT INTO waypoints (id, name, lat, lon, sym, note, created)
                     VALUES (?1, ?2, ?3, 73.8, 'x', ?4, '2026-12-20T02:00:00Z')",
                )
                .unwrap();
            let note = "n".repeat(2_000);
            for i in 0..100_000 {
                ins.execute(rusqlite::params![
                    Uuid::new_v4().to_string(),
                    format!("mark {i}"),
                    15.0 + i as f64 * 1e-6,
                    note
                ])
                .unwrap();
            }
        }
        c.execute_batch("COMMIT").unwrap();
    }
    let here = LatLon {
        lat: 15.4,
        lon: 73.8,
    };
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(here));
    let ticker = Ticker::start(&e);
    let done = Arc::new(AtomicBool::new(false));
    let lister = {
        let (e, done) = (e.clone(), done.clone());
        std::thread::spawn(move || {
            let mut total = std::time::Duration::ZERO;
            for _ in 0..10 {
                let t = Instant::now();
                assert_eq!(e.list_waypoints().unwrap().len(), 100_000);
                total += t.elapsed();
            }
            done.store(true, Ordering::Relaxed);
            total
        })
    };
    let mut mob_worst = std::time::Duration::ZERO;
    let mut presses = 0;
    while !done.load(Ordering::Relaxed) {
        let t = Instant::now();
        let _ = e.anchor_config();
        if presses == 0 {
            let st = e.mark_mob();
            assert!(matches!(st, MobState::Active(_)));
        }
        mob_worst = mob_worst.max(t.elapsed());
        presses += 1;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    lister.join().unwrap();
    let (worst, ticks) = ticker.finish();
    assert!(ticks >= 3, "only {ticks} ticks ran");
    assert!(worst.as_secs_f64() < 1.0, "a tick took {worst:?}");
    assert!(mob_worst.as_secs_f64() < 1.0, "mark_mob took {mob_worst:?}");
    // A list of 100k marks takes about half a second; a call that needs
    // `core` must not wait for it.
    assert!(
        mob_worst < std::time::Duration::from_millis(250),
        "a call on `core` waited {mob_worst:?} behind the list"
    );
}

// ---- Marks in a box, pages of marks and routes ----

fn plain_mark(name: &str, lat: f64, lon: f64) -> Waypoint {
    Waypoint {
        id: Uuid::new_v4(),
        name: name.into(),
        pos: LatLon { lat, lon },
        sym: None,
        note: None,
        created: None,
    }
}

fn names(v: &[Waypoint]) -> Vec<&str> {
    v.iter().map(|m| m.name.as_str()).collect()
}

#[test]
fn marks_in_box_gives_the_nearest_first_and_the_total() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    for (n, lat, lon) in [
        ("far", 18.99, 72.99),
        ("near", 18.5, 72.5),
        ("mid", 18.7, 72.7),
        ("outside", 25.0, 72.5),
        ("also outside", 18.5, 10.0),
    ] {
        e.save_waypoint(&plain_mark(n, lat, lon)).unwrap();
    }
    let (got, total) = e.marks_in_box(18.0, 72.0, 19.0, 73.0, 2).unwrap();
    assert_eq!(names(&got), ["near", "mid"]);
    assert_eq!(total, 3);
    let (all, total) = e.marks_in_box(18.0, 72.0, 19.0, 73.0, 10).unwrap();
    assert_eq!(names(&all), ["near", "mid", "far"]);
    assert_eq!(total, 3);
}

#[test]
fn marks_in_box_crossing_the_date_line() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    for (n, lat, lon) in [
        ("east side", -17.0, 179.5),
        ("centre east", -17.0, 179.95),
        ("centre west", -17.0, -179.95),
        ("west side", -17.0, -179.0),
        ("not in box", -17.0, 170.0),
        ("not in box 2", -17.0, -170.0),
    ] {
        e.save_waypoint(&plain_mark(n, lat, lon)).unwrap();
    }
    // Centre of the box is 180°.
    let (got, total) = e.marks_in_box(-18.0, 179.0, -16.0, -179.0, 3).unwrap();
    assert_eq!(total, 4);
    assert_eq!(got.len(), 3);
    let mut first_two = names(&got)[..2].to_vec();
    first_two.sort_unstable();
    assert_eq!(first_two, ["centre east", "centre west"]);
}

#[test]
fn marks_in_box_leaves_out_hidden_import_rows() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    e.save_waypoint(&plain_mark("shown", 18.5, 72.5)).unwrap();
    {
        let c = rusqlite::Connection::open(db_in(&dir)).unwrap();
        c.execute(
            "INSERT INTO waypoints (id, name, lat, lon, import_id) VALUES (?1, 'hidden', 18.5, 72.5, 'imp1')",
            [Uuid::new_v4().to_string()],
        )
        .unwrap();
    }
    let (got, total) = e.marks_in_box(18.0, 72.0, 19.0, 73.0, 10).unwrap();
    assert_eq!(names(&got), ["shown"]);
    assert_eq!(total, 1);
    let (page, total) = e.list_marks_page(0, 10, None).unwrap();
    assert_eq!(names(&page), ["shown"]);
    assert_eq!(total, 1);
}

#[test]
fn marks_page_sorts_by_name_and_searches_in_sql() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    for n in [
        "banana", "Apple", "cherry", "50% off", "a_b", "axb", "Apricot",
    ] {
        e.save_waypoint(&plain_mark(n, 10.0, 10.0)).unwrap();
    }
    let (p, total) = e.list_marks_page(0, 3, None).unwrap();
    assert_eq!(total, 7);
    assert_eq!(names(&p), ["50% off", "a_b", "Apple"]);
    let (p, _) = e.list_marks_page(3, 3, None).unwrap();
    assert_eq!(names(&p), ["Apricot", "axb", "banana"]);
    let (p, total) = e.list_marks_page(0, 10, Some("AP")).unwrap();
    assert_eq!(names(&p), ["Apple", "Apricot"]);
    assert_eq!(total, 2);
    // LIKE wildcards in the query are plain characters.
    let (p, total) = e.list_marks_page(0, 10, Some("a_b")).unwrap();
    assert_eq!(names(&p), ["a_b"]);
    assert_eq!(total, 1);
    let (p, total) = e.list_marks_page(0, 10, Some("%")).unwrap();
    assert_eq!(names(&p), ["50% off"]);
    assert_eq!(total, 1);
    let (p, total) = e.list_marks_page(0, 10, Some("zzz")).unwrap();
    assert!(p.is_empty());
    assert_eq!(total, 0);
}

#[test]
fn routes_page_has_summaries_and_the_total() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    for i in 0..5 {
        e.save_route(&Route {
            id: Uuid::new_v4(),
            name: format!("r{i}"),
            points: vec![plain_mark("A", 0.0, 0.0), plain_mark("B", 0.0, 1.0)],
        })
        .unwrap();
    }
    let (p, total) = e.list_routes_page(0, 2).unwrap();
    assert_eq!(total, 5);
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].points, 2);
    assert!((p[0].length_nm - 60.04).abs() < 0.01);
    let (p, _) = e.list_routes_page(4, 2).unwrap();
    assert_eq!(p.len(), 1);
}

fn insert_many_marks(db: &Path, n: usize) {
    let c = rusqlite::Connection::open(db).unwrap();
    c.execute_batch("BEGIN").unwrap();
    {
        let mut ins = c
            .prepare(
                "INSERT INTO waypoints (id, name, lat, lon, sym, note, created)
                 VALUES (?1, ?2, ?3, ?4, 'x', ?5, '2026-12-20T02:00:00Z')",
            )
            .unwrap();
        let note = "n".repeat(500);
        for i in 0..n {
            // A 1000 × 100 grid over 10° × 10°; one mark every 0.01°.
            let lat = 10.0 + (i / 1000 % 100) as f64 * 0.1;
            let lon = 70.0 + (i % 1000) as f64 * 0.01;
            ins.execute(rusqlite::params![
                Uuid::new_v4().to_string(),
                format!("mark {i}"),
                lat,
                lon,
                note
            ])
            .unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
}

#[test]
fn marks_in_a_city_box_of_100k_marks_is_quick_and_the_watches_stay_free() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    insert_many_marks(&db_in(&dir), 100_000);
    e.set_boat_gps(true).unwrap();
    let here = LatLon {
        lat: 15.4,
        lon: 73.8,
    };
    e.push_fix(live_fix(here));
    let ticker = Ticker::start(&e);
    let mut worst = std::time::Duration::ZERO;
    let mut pressed = false;
    let mut mob_took = std::time::Duration::ZERO;
    for round in 0..20 {
        let t = Instant::now();
        // About 0.3° × 0.3°: 30 × 3 marks of the grid, plus its neighbours.
        let (got, total) = e.marks_in_box(15.0, 73.0, 15.3, 73.3, 300).unwrap();
        worst = worst.max(t.elapsed());
        assert!(!got.is_empty() && got.len() <= 300);
        assert_eq!(got.len(), total.min(300));
        if round == 5 && !pressed {
            let t = Instant::now();
            let st = e.mark_mob();
            mob_took = t.elapsed();
            assert!(matches!(st, MobState::Active(_)));
            pressed = true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let (tick_worst, ticks) = ticker.finish();
    eprintln!("marks_in_box worst {worst:?}, tick {tick_worst:?}, mob {mob_took:?}");
    assert!(
        worst < std::time::Duration::from_millis(200),
        "a box of 100k marks took {worst:?}"
    );
    assert!(ticks >= 3, "only {ticks} ticks ran");
    assert!(tick_worst.as_secs_f64() < 1.0, "a tick took {tick_worst:?}");
    assert!(mob_took.as_secs_f64() < 1.0, "mark_mob took {mob_took:?}");
}

#[test]
fn a_page_of_100k_marks_and_a_search_are_quick() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    insert_many_marks(&db_in(&dir), 100_000);
    let t = Instant::now();
    let (p, total) = e.list_marks_page(50_000, 100, None).unwrap();
    let took = t.elapsed();
    assert_eq!((p.len(), total), (100, 100_000));
    assert!(took < std::time::Duration::from_millis(1500), "{took:?}");
    let (p, total) = e.list_marks_page(0, 100, Some("mark 99999")).unwrap();
    assert_eq!((names(&p), total), (vec!["mark 99999"], 1));
}

// ---- Clusters ----

use dhruva_engine::{MAX_EXACT_MARKS, MarkItem, MarkView};

/// A cell is about 0.31° at zoom 8 with 56 px cells.
fn view(south: f64, west: f64, north: f64, east: f64) -> MarkView {
    MarkView {
        south,
        west,
        north,
        east,
        zoom: 8.0,
        cell_px: 56.0,
    }
}

/// `n` marks on a 0.02° grid starting at (10, 70): they fall into few cells.
fn grid_marks(e: &Engine, n: usize) -> Vec<Waypoint> {
    let mut out = Vec::new();
    for i in 0..n {
        let w = plain_mark(
            &format!("g{i}"),
            10.0 + (i / 30) as f64 * 0.02,
            70.0 + (i % 30) as f64 * 0.02,
        );
        e.save_waypoint(&w).unwrap();
        out.push(w);
    }
    out
}

fn item_count(i: &MarkItem) -> usize {
    match i {
        MarkItem::Mark(_) => 1,
        MarkItem::Cluster { count, .. } => *count,
    }
}

#[test]
fn up_to_300_marks_are_sent_one_by_one_and_301_cluster() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let all = grid_marks(&e, MAX_EXACT_MARKS - 1);
    let v = view(9.0, 69.0, 12.0, 72.0);
    let got = e.marks_in_view(&v).unwrap();
    assert_eq!(got.total, 299);
    assert_eq!(got.items.len(), 299);
    assert!(got.items.iter().all(|i| matches!(i, MarkItem::Mark(_))));
    // 300: still every mark.
    let extra = plain_mark("g299", 10.0 + 9.0 * 0.02, 70.0 + 29.0 * 0.02);
    e.save_waypoint(&extra).unwrap();
    let got = e.marks_in_view(&v).unwrap();
    assert_eq!((got.total, got.items.len()), (300, 300));
    assert!(got.items.iter().all(|i| matches!(i, MarkItem::Mark(_))));
    // 301: clusters, whose counts add up to the total.
    e.save_waypoint(&plain_mark("g300", 11.0, 71.0)).unwrap();
    let got = e.marks_in_view(&v).unwrap();
    assert_eq!(got.total, 301);
    assert!(got.items.len() < 301);
    assert!(
        got.items
            .iter()
            .any(|i| matches!(i, MarkItem::Cluster { count, .. } if *count >= 2))
    );
    assert_eq!(got.items.iter().map(item_count).sum::<usize>(), 301);
    // Every mark lies in the bounds of exactly one cluster, or is a mark.
    let mut marks: Vec<Waypoint> = all;
    marks.push(extra);
    marks.push(plain_mark("g300", 11.0, 71.0));
    for m in &marks {
        let hits = got
            .items
            .iter()
            .filter(|i| match i {
                MarkItem::Cluster {
                    south,
                    west,
                    north,
                    east,
                    ..
                } => {
                    m.pos.lat >= *south - 1e-9
                        && m.pos.lat <= *north + 1e-9
                        && m.pos.lon >= *west - 1e-9
                        && m.pos.lon <= *east + 1e-9
                }
                MarkItem::Mark(w) => w.name == m.name,
            })
            .count();
        assert!(hits >= 1, "{} is in no cluster", m.name);
    }
    // A lone mark in a cell stays a mark.
    let lone = plain_mark("lone", 11.9, 71.9);
    e.save_waypoint(&lone).unwrap();
    let got = e.marks_in_view(&v).unwrap();
    assert!(
        got.items
            .iter()
            .any(|i| matches!(i, MarkItem::Mark(w) if w.name == "lone"))
    );
}

#[test]
fn mob_marks_are_never_clustered() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    grid_marks(&e, 400);
    // A MOB mark, saved among them.
    let mut mob = plain_mark("MOB 12:00", 10.01, 70.01);
    mob.sym = Some("mob".into());
    e.save_waypoint(&mob).unwrap();
    let mut garmin = plain_mark("Garmin", 10.02, 70.02);
    garmin.sym = Some("Man Overboard".into());
    e.save_waypoint(&garmin).unwrap();
    let got = e.marks_in_view(&view(9.0, 69.0, 12.0, 72.0)).unwrap();
    assert_eq!(got.total, 402);
    assert_eq!(got.items.iter().map(item_count).sum::<usize>(), 402);
    for name in ["MOB 12:00", "Garmin"] {
        assert!(
            got.items
                .iter()
                .any(|i| matches!(i, MarkItem::Mark(w) if w.name == name)),
            "{name} was clustered"
        );
    }
    assert!(
        got.items
            .iter()
            .any(|i| matches!(i, MarkItem::Cluster { .. }))
    );
}

#[test]
fn clusters_continue_across_the_date_line() {
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    // 200 marks each side, 0.01° apart, all within one cell around 180°.
    for i in 0..200 {
        e.save_waypoint(&plain_mark(
            &format!("e{i}"),
            -17.0,
            179.9 + i as f64 * 0.0005,
        ))
        .unwrap();
        e.save_waypoint(&plain_mark(
            &format!("w{i}"),
            -17.0,
            -179.9 - i as f64 * 0.0005,
        ))
        .unwrap();
    }
    let got = e.marks_in_view(&view(-18.0, 179.0, -16.0, -179.0)).unwrap();
    assert_eq!(got.total, 400);
    assert_eq!(got.items.iter().map(item_count).sum::<usize>(), 400);
    // The marks right on both sides of the line share cells: few clusters,
    // not one per side only.
    let big = got
        .items
        .iter()
        .filter_map(|i| match i {
            MarkItem::Cluster {
                count, west, east, ..
            } => Some((*count, *west, *east)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(!big.is_empty());
    assert!(
        big.iter().any(|(_, w, east)| *w < 180.0 && *east > 180.0),
        "no cluster spans the line: {big:?}"
    );
}

#[test]
fn clusters_of_100k_marks_are_quick_and_the_watches_stay_free() {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    insert_many_marks(&db_in(&dir), 100_000);
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(LatLon {
        lat: 15.4,
        lon: 73.8,
    }));
    let ticker = Ticker::start(&e);
    let mut worst = std::time::Duration::ZERO;
    let mut mob_took = std::time::Duration::ZERO;
    let mut pressed = false;
    for round in 0..10 {
        let t = Instant::now();
        // The whole 10° × 10° grid in view at zoom 5.
        let mut v = view(9.0, 69.0, 21.0, 81.0);
        v.zoom = 5.0;
        let got = e.marks_in_view(&v).unwrap();
        worst = worst.max(t.elapsed());
        assert_eq!(got.total, 100_000);
        assert_eq!(got.items.iter().map(item_count).sum::<usize>(), 100_000);
        assert!(got.items.len() < 5_000, "{} items", got.items.len());
        if round == 3 && !pressed {
            let t = Instant::now();
            assert!(matches!(e.mark_mob(), MobState::Active(_)));
            mob_took = t.elapsed();
            pressed = true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let (tick_worst, ticks) = ticker.finish();
    eprintln!("marks_in_view 100k: worst {worst:?}, tick {tick_worst:?}, mob {mob_took:?}");
    assert!(ticks >= 3, "only {ticks} ticks ran");
    assert!(tick_worst.as_secs_f64() < 1.0, "a tick took {tick_worst:?}");
    assert!(mob_took.as_secs_f64() < 1.0, "mark_mob took {mob_took:?}");
    assert!(worst.as_secs_f64() < 1.0, "the call took {worst:?}");
}

// ---- A slow CPU: the write lock is held for a time, not a row count ----

/// Every row of a big delete or reveal batch costs 40 µs more while its
/// transaction is open (a 5,000-row batch then holds the lock for over
/// 200 ms, as a slow shared CI runner does). The write lock must still never
/// be held near the 250 ms a MOB save waits.
struct SlowCpu;

impl SlowCpu {
    fn on() -> SlowCpu {
        dhruva_engine::store::set_test_row_cost_ns(40_000);
        SlowCpu
    }
}

impl Drop for SlowCpu {
    fn drop(&mut self) {
        dhruva_engine::store::set_test_row_cost_ns(0);
    }
}

#[test]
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
