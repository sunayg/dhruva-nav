// SPDX-License-Identifier: GPL-3.0-or-later

//! Start-up from the saved chart list (issue #89): the charts and the base
//! map show before the chart folders are checked, the check never holds up
//! the alarms, and a list that is wrong or damaged never stops the charts.

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, TimeZone, Utc};
use dhruva_charts::ChartKind;
use dhruva_core::{Bounds, ColourMode, LatLon, lonlat_to_world_px};
use dhruva_engine::{
    AnchorState, Engine, EngineConfig, EngineEvent, FixSource, OpenHooks, PositionFix,
};
use tempfile::TempDir;

type Clock = Arc<Mutex<DateTime<Utc>>>;

fn config(data: &Path, clock: &Clock) -> EngineConfig {
    let c = clock.clone();
    EngineConfig {
        clock: Some(Arc::new(move || *c.lock().unwrap())),
        no_tick_thread: true,
        no_tides: true,
        ..EngineConfig::new(data.to_path_buf(), vec![])
    }
}

fn clock() -> Clock {
    Arc::new(Mutex::new(
        Utc.with_ymd_and_hms(2026, 12, 20, 2, 0, 0).unwrap(),
    ))
}

fn solid_kap(path: &Path, b: Bounds, scale: u32) {
    let refs = [
        (0.0, 0.0, b.north, b.west),
        (4.0, 0.0, b.north, b.east),
        (4.0, 4.0, b.south, b.east),
        (0.0, 4.0, b.south, b.west),
    ];
    bsb_writer::write_bsb(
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

const AREA: Bounds = Bounds {
    south: 15.0,
    west: 73.0,
    north: 16.0,
    east: 74.0,
};

/// A data folder whose saved chart folder holds `a.kap` and `b.kap`, and
/// whose chart list was saved by a scan.
struct Fixture {
    dir: TempDir,
    charts: PathBuf,
    clock: Clock,
}

fn fixture() -> Fixture {
    let dir = TempDir::new().unwrap();
    let charts = dir.path().join("charts");
    std::fs::create_dir_all(&charts).unwrap();
    solid_kap(&charts.join("a.kap"), AREA, 50_000);
    solid_kap(
        &charts.join("b.kap"),
        Bounds {
            south: 15.2,
            west: 73.2,
            north: 15.4,
            east: 73.4,
        },
        12_000,
    );
    let clock = clock();
    let e = Engine::open(config(&dir.path().join("data"), &clock)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    let errs = e.set_chart_dirs(vec![charts.clone()]);
    assert!(errs.is_empty(), "{errs:?}");
    drop(e);
    Fixture { dir, charts, clock }
}

impl Fixture {
    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }
    fn list(&self) -> PathBuf {
        self.data().join("charts.list")
    }
}

/// An engine whose first scan waits, after the list is shown, until the
/// returned sender is dropped or sent to.
fn open_paused(f: &Fixture) -> (Engine, Sender<()>, Receiver<EngineEvent>) {
    let (go, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let (shown_tx, shown) = mpsc::channel::<()>();
    let shown_tx = Mutex::new(shown_tx);
    let hooks = OpenHooks {
        before_chart_scan: Some(Arc::new(move || {
            let _ = shown_tx.lock().unwrap().send(());
            let _ = wait.lock().unwrap().recv();
        })),
        ..OpenHooks::default()
    };
    let e = Engine::open_with_hooks(config(&f.data(), &f.clock), hooks).unwrap();
    let rx = e.subscribe();
    shown
        .recv_timeout(Duration::from_secs(10))
        .expect("the list is shown before the scan");
    (e, go, rx)
}

fn names(e: &Engine) -> Vec<String> {
    let mut v: Vec<String> = e
        .charts()
        .iter()
        .filter(|c| c.kind != ChartKind::Basemap)
        .map(|c| c.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn tile_at(lat: f64, lon: f64, z: u8) -> (u8, u32, u32) {
    let (x, y) = lonlat_to_world_px(LatLon { lat, lon }, z);
    (z, (x / 256.0) as u32, (y / 256.0) as u32)
}

/// Red pixels of the KAPs in a tile.
fn chart_pixels(e: &Engine, (z, x, y): (u8, u32, u32)) -> usize {
    let png = e.render_tile(z, x, y, ColourMode::Day).unwrap();
    image::load_from_memory(&png)
        .unwrap()
        .to_rgba8()
        .pixels()
        .filter(|p| p.0 == [200, 20, 20, 255])
        .count()
}

#[test]
fn the_saved_charts_show_before_the_folders_are_checked() {
    let f = fixture();
    let (e, go, _rx) = open_paused(&f);
    assert!(!e.wait_for_first_chart_scan(Duration::from_millis(50)));
    assert_eq!(names(&e), ["a.kap", "b.kap"]);
    // And they draw.
    assert!(chart_pixels(&e, tile_at(15.5, 73.5, 9)) > 1000);
    drop(go);
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert_eq!(names(&e), ["a.kap", "b.kap"]);
}

#[test]
fn with_no_list_the_base_map_shows_before_the_scan() {
    let f = fixture();
    std::fs::remove_file(f.list()).unwrap();
    let (e, go, _rx) = open_paused(&f);
    let charts = e.charts();
    assert_eq!(charts.len(), 1, "{charts:?}");
    assert_eq!(charts[0].kind, ChartKind::Basemap);
    drop(go);
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert_eq!(names(&e), ["a.kap", "b.kap"]);
}

#[test]
fn a_damaged_list_falls_back_to_a_full_scan() {
    let f = fixture();
    std::fs::write(f.list(), b"DHCLIST\0 damaged").unwrap();
    let (e, go, _rx) = open_paused(&f);
    assert_eq!(names(&e), Vec::<String>::new());
    drop(go);
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert_eq!(names(&e), ["a.kap", "b.kap"]);
    assert!(e.chart_errors().is_empty(), "{:?}", e.chart_errors());
}

#[test]
fn the_check_adds_new_charts_and_drops_deleted_ones() {
    let f = fixture();
    std::fs::remove_file(f.charts.join("b.kap")).unwrap();
    solid_kap(&f.charts.join("c.kap"), AREA, 200_000);
    let (e, go, rx) = open_paused(&f);
    assert_eq!(names(&e), ["a.kap", "b.kap"]);
    drop(go);
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert_eq!(names(&e), ["a.kap", "c.kap"]);
    assert!(
        rx.try_iter().any(|ev| ev == EngineEvent::ChartsChanged),
        "the screen is told"
    );
}

#[test]
fn a_listed_chart_gone_before_the_check_is_named_and_skipped() {
    let f = fixture();
    std::fs::remove_file(f.charts.join("b.kap")).unwrap();
    let (e, go, rx) = open_paused(&f);
    // b.kap is on top here: drawing it finds it gone.
    let t = tile_at(15.3, 73.3, 16);
    let _ = chart_pixels(&e, t);
    let errors = e.chart_errors();
    assert!(
        errors
            .iter()
            .any(|(p, m)| p.ends_with("b.kap") && m.contains("b.kap")),
        "{errors:?}"
    );
    assert!(rx.try_iter().any(|ev| ev == EngineEvent::ChartsChanged));
    // Left out: the chart under it shows instead.
    assert!(chart_pixels(&e, t) > 1000);
    drop(go);
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
}

#[test]
fn alarms_run_while_the_folders_are_checked() {
    let f = fixture();
    let (e, go, _rx) = open_paused(&f);
    let at = LatLon {
        lat: 15.5,
        lon: 73.5,
    };
    e.set_boat_gps(true).unwrap();
    let now = *f.clock.lock().unwrap();
    e.push_fix(PositionFix {
        pos: at,
        sog_kn: Some(0.0),
        cog_deg: None,
        accuracy_m: Some(5.0),
        time: now,
        source: FixSource::Device,
    });
    e.arm_anchor(None, 30.0).unwrap();
    // The GPS goes quiet: the alarm sounds, scan or no scan.
    *f.clock.lock().unwrap() += chrono::Duration::seconds(120);
    e.tick();
    assert!(
        matches!(e.anchor_state(), AnchorState::GpsLost { .. }),
        "{:?}",
        e.anchor_state()
    );
    assert!(!e.wait_for_first_chart_scan(Duration::from_millis(10)));
    drop(go);
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
}

#[test]
fn an_unchanged_set_keeps_the_charts_shown() {
    let f = fixture();
    let (e, go, _rx) = open_paused(&f);
    let t = tile_at(15.5, 73.5, 9);
    assert!(chart_pixels(&e, t) > 1000);
    let generation = e.chart_generation();
    drop(go);
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert_eq!(
        e.chart_generation(),
        generation,
        "nothing changed: no redraw"
    );
}

#[test]
fn rebuild_chart_list_opens_every_chart_again() {
    let f = fixture();
    let e = Engine::open(config(&f.data(), &f.clock)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    // b.kap rewritten with its old size and time: the list cannot see it.
    let b = f.charts.join("b.kap");
    let old = std::fs::metadata(&b).unwrap();
    let mut bytes = std::fs::read(&b).unwrap();
    let at = bytes
        .windows(8)
        .position(|w| w == b"SC=12000")
        .expect("the scale is in the header");
    bytes[at..at + 8].copy_from_slice(b"SC=24000");
    std::fs::write(&b, &bytes).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&b).unwrap();
    file.set_modified(old.modified().unwrap()).unwrap();
    drop(file);
    let scale = |e: &Engine| {
        e.charts()
            .into_iter()
            .find(|c| c.path.ends_with("b.kap"))
            .unwrap()
            .scale
    };

    let errs = e.set_chart_dirs(vec![f.charts.clone()]);
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(scale(&e), 12_000, "a plain check keeps the listed chart");

    let rx = e.subscribe();
    let errs = e.rebuild_chart_list();
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(scale(&e), 24_000);
    assert_eq!(e.chart_dirs(), vec![f.charts.clone()]);
    assert!(
        rx.try_iter()
            .any(|ev| matches!(ev, EngineEvent::ChartsChanged))
    );
}

#[test]
fn rebuild_chart_list_prepares_enc_cells_again() {
    let f = fixture();
    s57_writer::write_cell(
        &f.charts.join("DH5TEST1.000"),
        s57_writer::CellSpec::default(),
    );
    let e = Engine::open(config(&f.data(), &f.clock)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    let errs = e.set_chart_dirs(vec![f.charts.clone()]);
    assert!(errs.is_empty(), "{errs:?}");
    let prepared = f.data().join("prepared");
    let dpc = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|d| d.path())
            .filter(|p| p.extension().is_some_and(|x| x == "dpc"))
            .collect()
    };
    let before = dpc(&prepared);
    assert_eq!(before.len(), 1, "the cell was prepared");
    let good = std::fs::read(&before[0]).unwrap();
    // Mark the prepared file. Only preparing the cell again replaces the
    // mark; an inode check is not enough, as the system can reuse one.
    std::fs::write(&before[0], b"stale prepared file").unwrap();

    let errs = e.rebuild_chart_list();
    assert!(errs.is_empty(), "{errs:?}");
    let after = dpc(&prepared);
    assert_eq!(after.len(), 1, "the cell was prepared again");
    assert_eq!(
        std::fs::read(&after[0]).unwrap(),
        good,
        "a new prepared file, not the old one"
    );
}

#[test]
fn the_start_skips_unchanged_folders_and_a_rescan_reads_them() {
    // Issue #107. c.kap is damaged when the list is saved, then mended
    // with its old size and time: the folder looks unchanged, so the
    // start keeps what the list says (the error, by name). "Rescan
    // charts" reads every folder and opens c.kap again.
    let f = fixture();
    let c = f.charts.join("c.kap");
    solid_kap(&c, AREA, 80_000);
    let good = std::fs::read(&c).unwrap();
    let when = std::fs::metadata(&c).unwrap().modified().unwrap();
    let set_time = |path: &Path| {
        let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(when).unwrap();
    };
    std::fs::write(&c, vec![0u8; good.len()]).unwrap();
    set_time(&c);
    {
        let e = Engine::open(config(&f.data(), &f.clock)).unwrap();
        assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
        e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(e.chart_errors().iter().any(|(p, _)| *p == c));
    }
    std::fs::write(&c, &good).unwrap();
    set_time(&c);

    let e = Engine::open(config(&f.data(), &f.clock)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert_eq!(names(&e), ["a.kap", "b.kap"]);
    let errors = e.chart_errors();
    assert!(errors.iter().any(|(p, _)| *p == c), "{errors:?}");

    let errs = e.set_chart_dirs(vec![f.charts.clone()]);
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(names(&e), ["a.kap", "b.kap", "c.kap"]);
}

/// Write `bytes` over `path`, keeping its modified time.
fn overwrite_keeping_time(path: &Path, bytes: &[u8]) {
    let old = std::fs::metadata(path).unwrap().modified().unwrap();
    std::fs::write(path, bytes).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(old).unwrap();
}

/// A chart that only drawing finds bad (same size and time as the list
/// has) stays listed when the folders are checked again, until the file
/// is put right.
#[test]
fn a_problem_found_drawing_outlives_a_rescan() {
    let f = fixture();
    let b = f.charts.join("b.kap");
    let good = std::fs::read(&b).unwrap();
    overwrite_keeping_time(&b, &vec![b'x'; good.len()]);
    let e = Engine::open(config(&f.data(), &f.clock)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    let listed = |e: &Engine| {
        e.chart_errors()
            .into_iter()
            .filter(|(p, _)| *p == b)
            .map(|(_, m)| m)
            .collect::<Vec<_>>()
    };
    assert!(listed(&e).is_empty(), "only drawing finds it");
    let t = tile_at(15.3, 73.3, 16);
    let _ = chart_pixels(&e, t);
    assert_eq!(listed(&e).len(), 1, "{:?}", e.chart_errors());

    let errs = e.set_chart_dirs(vec![f.charts.clone()]);
    assert!(errs.iter().any(|(p, _)| *p == b), "{errs:?}");
    assert_eq!(listed(&e).len(), 1);
    // Still left out, and drawing it again adds no second line.
    assert!(chart_pixels(&e, t) > 1000);
    assert_eq!(listed(&e).len(), 1);
    assert!(listed(&e)[0].starts_with("chart could not be opened: "));

    // Reload opens every chart: it is still named.
    let errs = e.rebuild_chart_list();
    assert!(errs.iter().any(|(p, _)| *p == b), "{errs:?}");
    assert_eq!(listed(&e).len(), 1);

    // A good file in its place: gone.
    std::fs::write(&b, &good).unwrap();
    let errs = e.set_chart_dirs(vec![f.charts.clone()]);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(listed(&e).is_empty(), "{:?}", e.chart_errors());
}

#[test]
fn a_chart_file_in_the_list_opens_stays_and_can_be_removed() {
    // A path to one file, typed under "Add files".
    let dir = TempDir::new().unwrap();
    let a = dir.path().join("a.kap");
    solid_kap(&a, AREA, 50_000);
    solid_kap(&dir.path().join("b.kap"), AREA, 12_000);
    let clock = clock();
    let charts = |e: &Engine| -> Vec<PathBuf> {
        e.charts()
            .into_iter()
            .filter(|c| c.kind != ChartKind::Basemap)
            .map(|c| c.path)
            .collect()
    };
    let e = Engine::open(config(&dir.path().join("data"), &clock)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    let errs = e.set_chart_dirs(vec![a.clone()]);
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(charts(&e), std::slice::from_ref(&a));
    assert_eq!(e.chart_dirs(), std::slice::from_ref(&a));
    drop(e);

    let e = Engine::open(config(&dir.path().join("data"), &clock)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert!(e.chart_errors().is_empty(), "{:?}", e.chart_errors());
    assert_eq!(charts(&e), std::slice::from_ref(&a));
    assert_eq!(e.chart_dirs(), [a]);

    let errs = e.set_chart_dirs(vec![]);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(charts(&e).is_empty());
    assert!(e.chart_dirs().is_empty());
}
