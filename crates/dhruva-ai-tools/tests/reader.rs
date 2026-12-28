// SPDX-License-Identifier: GPL-3.0-or-later

//! The MCP server's own engine on Dhruva's charts and tides.

#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{TimeZone, Utc};
use dhruva_ai_tools::reader::{NotReady, Reader, ReaderConfig, ReaderHooks};
use dhruva_core::{Bounds, ColourMode, LatLon};
use dhruva_engine::{
    AnchorState, Engine, EngineConfig, FixSource, MobState, OpenHooks, PositionFix,
};
use dhruva_plugin_protocol as protocol;
use protocol::{ChartOptions, ChartSegment, SegmentClass};
use s57_writer::{CellSpec, write_cell};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(120);

/// Where the invented stations of `small.IDX` are (inland: no built-in one).
const INVENTED: Bounds = Bounds {
    south: -13.0,
    west: -62.0,
    north: -12.0,
    east: -61.0,
};

/// Water with built-in stations.
const SF_BAY: Bounds = Bounds {
    south: 37.4,
    west: -122.7,
    north: 38.0,
    east: -122.2,
};

fn dhruva_engine(dir: &Path) -> Engine {
    let mut cfg = EngineConfig::new(dir.to_path_buf(), Vec::new());
    cfg.no_tick_thread = true;
    cfg.plugins_disabled = true;
    let e = Engine::open(cfg).unwrap();
    assert!(e.wait_for_data_open(WAIT));
    assert!(e.wait_for_first_chart_scan(WAIT));
    e
}

/// A test cell in `folder`, moved `east_deg` east.
fn chart(folder: &Path, name: &str, east_deg: f64) {
    std::fs::create_dir_all(folder).unwrap();
    write_cell(
        &folder.join(format!("{name}.000")),
        CellSpec {
            name: name.into(),
            depare_m: (10.0, 20.0),
            shift_deg: (0.0, east_deg),
            ..CellSpec::default()
        },
    );
}

/// A leg over the water of the test cell moved `east_deg` east.
fn leg(east_deg: f64) -> ChartSegment {
    let at = |lon| protocol::LatLon {
        lat_deg: 40.02,
        lon_deg: lon + east_deg,
    };
    ChartSegment {
        from: at(-73.96),
        to: at(-73.93),
    }
}

fn class(r: &Reader, east_deg: f64) -> SegmentClass {
    let o = ChartOptions {
        min_depth_m: 5.0,
        clearance_m: 0.0,
    };
    r.check(&[leg(east_deg)], &o).unwrap()[0].class
}

struct Folders {
    tmp: TempDir,
}

impl Folders {
    fn new() -> Folders {
        Folders {
            tmp: TempDir::new().unwrap(),
        }
    }
    fn dhruva(&self) -> PathBuf {
        self.tmp.path().join("dhruva")
    }
    fn own(&self) -> PathBuf {
        self.tmp.path().join("own")
    }
    fn charts(&self) -> PathBuf {
        self.tmp.path().join("charts")
    }
    fn config(&self) -> ReaderConfig {
        ReaderConfig {
            own_dir: self.own(),
            dhruva_data: Some(self.dhruva()),
            charts: Vec::new(),
            tides: Vec::new(),
        }
    }
    /// Dhruva with one chart folder holding one cell, then closed.
    fn set_up_dhruva(&self) {
        chart(&self.charts(), "DH5TEST1", 0.0);
        let e = dhruva_engine(&self.dhruva());
        assert!(e.set_chart_dirs(vec![self.charts()]).is_empty());
    }
}

fn reader(cfg: ReaderConfig) -> Reader {
    let r = Reader::new(cfg);
    assert_eq!(r.ready(WAIT), Ok(()));
    r
}

fn failure(r: &Reader) -> String {
    match r.ready(WAIT) {
        Err(NotReady::Failed(text)) => text,
        other => panic!("expected a failure, got {other:?}"),
    }
}

fn idx_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-tides/tests/fixtures/idx")
}

fn station_ids(stations: Vec<dhruva_engine::StationState>) -> Vec<String> {
    let mut ids: Vec<String> = stations.into_iter().map(|s| s.info.id.0).collect();
    ids.sort();
    ids
}

#[test]
fn sees_dhruvas_charts_and_tides() {
    let f = Folders::new();
    f.set_up_dhruva();
    let at = Utc.with_ymd_and_hms(2026, 12, 20, 12, 0, 0).unwrap();
    let e = dhruva_engine(&f.dhruva());
    let mut s52 = e.s52_settings();
    s52.safety_m = 5.5;
    e.set_s52_settings(s52).unwrap();
    e.add_tide_files(&[idx_fixtures().join("small.IDX")])
        .unwrap();
    assert!(e.wait_for_tides(WAIT));
    let user = station_ids(e.tide_stations_in(INVENTED, at, 100));
    let builtin = station_ids(e.tide_stations_in(SF_BAY, at, 100));
    assert!(!user.is_empty() && !builtin.is_empty());
    drop(e);

    let r = reader(f.config());
    assert_eq!(r.safety_depth_m(), 5.5);
    assert!(r.missing_folders().is_empty());
    assert_eq!(class(&r, 0.0), SegmentClass::Clear);
    let found = r
        .objects_at(
            LatLon {
                lat: 40.02,
                lon: -73.95,
            },
            14.0,
            10.0,
        )
        .unwrap();
    assert!(
        found.objects.iter().any(|o| o.class == "DEPARE"),
        "{found:?}"
    );
    let png = r.tile_png(3, 2, 3, ColourMode::Night).unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    assert_eq!(station_ids(r.stations_in(INVENTED, at, 100)), user);
    assert_eq!(station_ids(r.stations_in(SF_BAY, at, 100)), builtin);
    let id = &builtin[0];
    let p = r
        .prediction(id, at, at + chrono::Duration::days(1))
        .unwrap();
    assert!(!p.events.is_empty());
}

#[test]
fn picks_up_a_chart_folder_added_later() {
    let f = Folders::new();
    f.set_up_dhruva();
    let r = reader(f.config());
    assert_eq!(class(&r, 1.0), SegmentClass::Unknown);
    assert_eq!(class(&r, 2.0), SegmentClass::Unknown);

    let more = f.tmp.path().join("more");
    chart(&more, "DH5TEST2", 1.0);
    let e = dhruva_engine(&f.dhruva());
    assert!(e.set_chart_dirs(vec![f.charts(), more]).is_empty());
    drop(e);
    assert_eq!(r.ready(WAIT), Ok(()));
    assert_eq!(class(&r, 1.0), SegmentClass::Clear);

    // A chart downloaded into Dhruva's own Charts folder.
    chart(&f.dhruva().join("Charts/pack"), "DH5TEST3", 2.0);
    assert_eq!(r.ready(WAIT), Ok(()));
    assert_eq!(class(&r, 2.0), SegmentClass::Clear);
}

#[test]
fn an_unplugged_chart_folder_is_named() {
    let f = Folders::new();
    f.set_up_dhruva();
    let disk = f.tmp.path().join("disk");
    chart(&disk, "DH5TEST2", 1.0);
    let e = dhruva_engine(&f.dhruva());
    assert!(e.set_chart_dirs(vec![f.charts(), disk.clone()]).is_empty());
    drop(e);
    let r = reader(f.config());
    assert!(r.missing_folders().is_empty());
    assert_eq!(class(&r, 1.0), SegmentClass::Clear);

    std::fs::rename(&disk, f.tmp.path().join("unplugged")).unwrap();
    assert_eq!(r.missing_folders(), std::slice::from_ref(&disk));
    assert_eq!(r.ready(WAIT), Ok(()));
    assert_eq!(r.missing_folders(), [disk]);
    assert_eq!(class(&r, 1.0), SegmentClass::Unknown);
}

#[test]
fn preparing_is_said_in_time_and_carries_on() {
    let f = Folders::new();
    f.set_up_dhruva();
    let scans = Arc::new(AtomicUsize::new(0));
    let nice = Arc::new(Mutex::new(None));
    let (go, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let (count, seen) = (scans.clone(), nice.clone());
    let hooks = ReaderHooks {
        open: OpenHooks {
            before_chart_scan: Some(Arc::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
                *seen.lock().unwrap() = rustix::process::getpriority_process(None).ok();
                let _ = wait.lock().unwrap().recv();
            })),
            ..OpenHooks::default()
        },
        ..ReaderHooks::default()
    };
    let r = Reader::with_hooks(f.config(), hooks);
    for _ in 0..2 {
        let start = Instant::now();
        assert_eq!(r.ready(Duration::from_secs(1)), Err(NotReady::Preparing));
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    go.send(()).unwrap();
    assert_eq!(r.ready(WAIT), Ok(()));
    assert_eq!(r.ready(Duration::ZERO), Ok(()));
    assert_eq!(scans.load(Ordering::SeqCst), 1);
    assert_eq!(*nice.lock().unwrap(), Some(10));
}

#[test]
fn unfinished_import_in_dhruvas_charts_survives() {
    let f = Folders::new();
    f.set_up_dhruva();
    let left = [".importing-abc", ".download-abc"].map(|n| {
        let dir = f.dhruva().join("Charts").join(n);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("part"), b"half").unwrap();
        dir.join("part")
    });
    let _r = reader(f.config());
    for file in left {
        assert_eq!(std::fs::read(&file).unwrap(), b"half", "{file:?}");
    }
}

/// Arm the watch in Dhruva's data folder and close Dhruva.
fn arm(dir: &Path) {
    let e = dhruva_engine(dir);
    e.set_boat_gps(true).unwrap();
    e.push_fix(PositionFix {
        pos: LatLon {
            lat: 40.02,
            lon: -73.95,
        },
        sog_kn: Some(0.0),
        cog_deg: None,
        accuracy_m: Some(5.0),
        time: Utc::now(),
        source: FixSource::Device,
    });
    e.arm_anchor(None, 50.0).unwrap();
}

#[test]
fn an_armed_watch_in_dhruva_is_not_restored_here() {
    let f = Folders::new();
    f.set_up_dhruva();
    arm(&f.dhruva());
    let r = reader(f.config());
    assert_eq!(
        r.safety_state_for_tests(),
        Some((AnchorState::Disarmed, None, MobState::Inactive))
    );
    // A second open of the same folder restores nothing either.
    drop(r);
    let r = reader(f.config());
    assert_eq!(
        r.safety_state_for_tests(),
        Some((AnchorState::Disarmed, None, MobState::Inactive))
    );
    assert_ne!(
        dhruva_engine(&f.dhruva()).anchor_state(),
        AnchorState::Disarmed
    );
}

/// The median time Dhruva takes to open with its watch armed again.
fn median_start(dir: &Path) -> Duration {
    let mut times: Vec<Duration> = (0..5)
        .map(|_| {
            let mut cfg = EngineConfig::new(dir.to_path_buf(), Vec::new());
            cfg.plugins_disabled = true;
            let start = Instant::now();
            let e = Engine::open(cfg).unwrap();
            assert_ne!(e.anchor_state(), AnchorState::Disarmed);
            start.elapsed()
        })
        .collect();
    times.sort();
    times[2]
}

#[test]
fn dhruva_starts_as_fast_with_a_busy_reader() {
    let f = Folders::new();
    let many = f.charts();
    for i in 0..200 {
        chart(&many, &format!("DH5T{i:04}"), f64::from(i % 20) * 0.2);
    }
    let e = dhruva_engine(&f.dhruva());
    assert!(e.set_chart_dirs(vec![many]).is_empty());
    drop(e);
    arm(&f.dhruva());

    let stop = AtomicBool::new(false);
    let slower = (0..3).map(|_| {
        stop.store(false, Ordering::SeqCst);
        let alone = median_start(&f.dhruva());
        let busy = std::thread::scope(|scope| {
            let (started, first) = mpsc::channel();
            scope.spawn(|| {
                let started = started;
                // Each new folder has every chart to prepare again.
                while !stop.load(Ordering::SeqCst) {
                    let own = TempDir::new().unwrap();
                    let mut cfg = f.config();
                    cfg.own_dir = own.path().to_path_buf();
                    let r = Reader::new(cfg);
                    let _ = r.ready(Duration::ZERO);
                    let _ = started.send(());
                    assert_eq!(r.ready(WAIT), Ok(()));
                    // Checking legs is what prepares the cells.
                    for i in 0..20 {
                        class(&r, f64::from(i) * 0.2);
                    }
                }
            });
            first.recv().unwrap();
            let busy = median_start(&f.dhruva());
            stop.store(true, Ordering::SeqCst);
            busy
        });
        busy.saturating_sub(alone)
    });
    let mut seen = Vec::new();
    for extra in slower {
        if extra <= Duration::from_millis(250) {
            return;
        }
        seen.push(extra);
    }
    panic!("Dhruva started slower with a busy reader: {seen:?}");
}

#[test]
fn refuses_dhruvas_own_folder() {
    let f = Folders::new();
    f.set_up_dhruva();
    let names = || {
        let mut v: Vec<_> = std::fs::read_dir(f.dhruva())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .filter(|n| !n.to_string_lossy().ends_with("-shm"))
            .filter(|n| !n.to_string_lossy().ends_with("-wal"))
            .collect();
        v.sort();
        v
    };
    let before = names();
    let link = f.tmp.path().join("link");
    std::os::unix::fs::symlink(f.dhruva(), &link).unwrap();
    for own in [f.dhruva(), f.dhruva().join("sub"), link.join("sub")] {
        let mut cfg = f.config();
        cfg.own_dir = own;
        let text = failure(&Reader::new(cfg));
        assert!(text.contains("Dhruva's folder"), "{text}");
        assert_eq!(names(), before);
    }
    // The engine folder alone may point there too.
    std::fs::create_dir_all(f.own()).unwrap();
    std::os::unix::fs::symlink(f.dhruva(), f.own().join("engine")).unwrap();
    let text = failure(&Reader::new(f.config()));
    assert!(text.contains("Dhruva's folder"), "{text}");
}

#[test]
fn two_readers_use_two_folders() {
    use std::os::unix::fs::PermissionsExt;
    let f = Folders::new();
    f.set_up_dhruva();
    let one = reader(f.config());
    let two = reader(f.config());
    assert!(f.own().join("engine/dhruva.sqlite").is_file());
    assert!(f.own().join("engine-2/dhruva.sqlite").is_file());
    let mode = std::fs::metadata(f.own()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let three = Reader::new(f.config());
    assert_eq!(
        failure(&three),
        "Two AI apps are using Dhruva's charts already."
    );
    assert_eq!(class(&one, 0.0), class(&two, 0.0));
    // When one closes, the third gets its folder.
    drop(one);
    assert_eq!(three.ready(WAIT), Ok(()));
}

#[test]
fn too_little_space_is_said_and_nothing_is_written() {
    let f = Folders::new();
    f.set_up_dhruva();
    // Room for 1 GiB, but not for Dhruva's prepared charts as well.
    let prepared = f.dhruva().join("prepared");
    std::fs::create_dir_all(&prepared).unwrap();
    std::fs::write(prepared.join("big.dpc"), vec![0; 4096]).unwrap();
    let hooks = ReaderHooks {
        free_bytes: Some(|_| Ok((1 << 30) + 100)),
        ..ReaderHooks::default()
    };
    let r = Reader::with_hooks(f.config(), hooks);
    assert_eq!(failure(&r), "Not enough free space to prepare the charts.");
    assert!(!f.own().join("engine").exists());
}

#[test]
fn another_schema_version_is_said() {
    let f = Folders::new();
    f.set_up_dhruva();
    let r = reader(f.config());
    rusqlite::Connection::open(f.dhruva().join("dhruva.sqlite"))
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    assert_eq!(failure(&r), "Open Dhruva once, then ask again.");
}

#[test]
fn named_charts_and_tides_need_no_dhruva() {
    let f = Folders::new();
    chart(&f.charts(), "DH5TEST1", 0.0);
    let gone = f.tmp.path().join("gone");
    let r = reader(ReaderConfig {
        own_dir: f.own(),
        dhruva_data: None,
        charts: vec![f.charts(), gone.clone()],
        tides: vec![idx_fixtures().join("small.IDX")],
    });
    assert_eq!(class(&r, 0.0), SegmentClass::Clear);
    assert_eq!(r.missing_folders(), [gone]);
    assert!(f.own().join("engine/user-tides/small.IDX").is_file());
    assert!(f.own().join("engine/user-tides/small").is_file());
    let at = Utc.with_ymd_and_hms(2026, 12, 20, 12, 0, 0).unwrap();
    assert!(!r.stations_in(INVENTED, at, 100).is_empty());
}
