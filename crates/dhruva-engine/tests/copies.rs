// SPDX-License-Identifier: GPL-3.0-or-later

//! The same ENC cell in two folders: the engine uses only the newest copy
//! that can be read.

#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::path::{Path, PathBuf};
use std::time::Duration;

use dhruva_core::{Bounds, LatLon, lonlat_to_world_px};
use dhruva_engine::{ChartCard, ChartHereState, Engine, EngineConfig, ViewArea, ViewCoverage};
use dhruva_plugin_protocol::MaskArea;
use dhruva_plugin_protocol::{ChartOptions, ChartSegment, SegmentClass};
use dhruva_s52::LOGICAL_PX_PER_MM;
use s57_writer::{CellSpec, UpdateSpec, write_cell, write_update};
use tempfile::TempDir;

const CELL: &str = "DH5TEST1.000";
/// Depths of the DEPARE: too shallow for the check, and deep enough.
const SHALLOW: (f64, f64) = (1.0, 2.0);
const DEEP: (f64, f64) = (20.0, 30.0);
/// Moves the test cell out to sea, clear of the built-in base map's land.
const EAST_DEG: f64 = 20.0;
/// A point in the DEPARE.
const AT: LatLon = LatLon {
    lat: 40.03,
    lon: -73.98 + EAST_DEG,
};

/// A data folder and a chart folder with the sub-folders `a` and `z`.
struct Fx {
    _dir: TempDir,
    root: PathBuf,
    a: PathBuf,
    z: PathBuf,
}

fn spec(edition: u32, depare_m: (f64, f64)) -> CellSpec {
    CellSpec {
        edition,
        depare_m,
        shift_deg: (0.0, EAST_DEG),
        ..CellSpec::default()
    }
}

/// Folder `a` holds `a`, folder `z` holds `z`.
fn fixture(a: CellSpec, z: CellSpec) -> Fx {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_path_buf();
    let charts = root.join("charts");
    let (fa, fz) = (charts.join("a"), charts.join("z"));
    for (f, spec) in [(&fa, a), (&fz, z)] {
        std::fs::create_dir_all(f).unwrap();
        write_cell(&f.join(CELL), spec);
    }
    Fx {
        _dir: dir,
        root,
        a: fa,
        z: fz,
    }
}

fn config(f: &Fx) -> EngineConfig {
    EngineConfig {
        data_dir: f.root.join("data"),
        chart_dirs: vec![],
        clock: None,
        no_tick_thread: true,
        // No cell stays in memory: each use reads it again.
        prepared_cache_bytes: Some(0),
        no_tides: true,
        storage_limited: false,
        plugin_launcher: None,
        plugins_disabled: false,
        plugin_hooks: Default::default(),
        own_gps_portable: false,
        library_dirs: vec![],
        free_bytes_for_tests: None,
        download_http_for_tests: false,
    }
}

fn open(f: &Fx) -> Engine {
    let e = Engine::open(config(f)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    let errs = e.set_chart_dirs(vec![f.root.join("charts")]);
    assert!(errs.is_empty(), "{errs:?}");
    e
}

/// The least depth of the area tapped at [`AT`].
fn tapped(e: &Engine) -> Option<f64> {
    let o = e.objects_at(AT, 16.0, 16.0, LOGICAL_PX_PER_MM).unwrap();
    o.depth.map(|d| d.min_m)
}

fn vector_tile(e: &Engine) -> Vec<u8> {
    let (x, y) = lonlat_to_world_px(AT, 16);
    let t = e.vector_tile(
        16,
        (x / 256.0) as u32,
        (y / 256.0) as u32,
        LOGICAL_PX_PER_MM,
    );
    t.unwrap().expect("a chart here").to_vec()
}

/// The class of a leg over the DEPARE, clear of everything else.
fn checked(e: &Engine) -> SegmentClass {
    let p = |lon| dhruva_plugin_protocol::LatLon {
        lat_deg: 40.092,
        lon_deg: lon + EAST_DEG,
    };
    let seg = ChartSegment {
        from: p(-73.99),
        to: p(-73.965),
    };
    let o = ChartOptions {
        min_depth_m: 5.0,
        clearance_m: 0.0,
    };
    let q = e.chart_query_for_tests().expect("the chart-query service");
    q.check_segments(&[seg], &o).expect("checked")[0].class
}

fn view_at(centre: LatLon) -> ViewArea {
    ViewArea {
        centre,
        bounds: Bounds {
            south: centre.lat - 0.005,
            west: centre.lon - 0.005,
            north: centre.lat + 0.005,
            east: centre.lon + 0.005,
        },
        z: 14,
    }
}

/// "Charts here" as (path, state), top first.
fn here(e: &Engine, at: LatLon) -> Vec<(PathBuf, ChartHereState)> {
    e.charts_here(view_at(at))
        .into_iter()
        .map(|c| (c.info.path, c.state))
        .collect()
}

fn under(e: &Engine, at: LatLon) -> Vec<(PathBuf, PathBuf)> {
    e.charts_under(view_at(at)).into_iter().collect()
}

#[test]
fn the_tap_and_the_tile_come_from_the_newer_copy() {
    let (old, new) = (spec(7, SHALLOW), spec(8, DEEP));
    for (a, z) in [(old.clone(), new.clone()), (new, old)] {
        let newer_is_a = a.edition == 8;
        let f = fixture(a, z);
        let e = open(&f);
        assert_eq!(tapped(&e), Some(DEEP.0));
        let both = vector_tile(&e);
        e.set_folder_on(if newer_is_a { &f.z } else { &f.a }, false)
            .unwrap();
        assert_eq!(vector_tile(&e), both, "the old copy added nothing");
    }
}

#[test]
fn switching_the_newer_folder_off_shows_the_older() {
    let f = fixture(spec(8, DEEP), spec(7, SHALLOW));
    let e = open(&f);
    assert_eq!(tapped(&e), Some(DEEP.0));
    e.set_folder_on(&f.a, false).unwrap();
    assert_eq!(tapped(&e), Some(SHALLOW.0));
}

#[test]
fn a_newer_copy_that_fails_when_drawn_hands_over() {
    let f = fixture(spec(8, DEEP), spec(7, SHALLOW));
    let e = open(&f);
    // The card is pulled: the newer cell and the prepared copies are gone.
    std::fs::remove_file(f.a.join(CELL)).unwrap();
    for entry in std::fs::read_dir(f.root.join("data").join("prepared")).unwrap() {
        std::fs::remove_file(entry.unwrap().path()).unwrap();
    }
    assert_eq!(tapped(&e), None);
    assert!(e.chart_errors().iter().any(|(p, _)| p == &f.a.join(CELL)));
    // Drawn again, as the app does on `ChartsChanged`.
    assert_eq!(tapped(&e), Some(SHALLOW.0));
}

#[test]
fn a_chart_check_reads_the_newer_copy_only() {
    for (old, new, want) in [
        // A danger only in the old copy, then only in the new one.
        (SHALLOW, DEEP, SegmentClass::Clear),
        (DEEP, SHALLOW, SegmentClass::Shallow),
    ] {
        for newer_is_a in [true, false] {
            let (old, new) = (spec(7, old), spec(8, new));
            let f = if newer_is_a {
                fixture(new, old)
            } else {
                fixture(old, new)
            };
            let e = open(&f);
            assert_eq!(checked(&e), want, "newer in a: {newer_is_a}");
            // Switched off is about what is drawn: the check still reads it.
            e.set_folder_on(if newer_is_a { &f.a } else { &f.z }, false)
                .unwrap();
            assert_eq!(checked(&e), want, "switched off, newer in a: {newer_is_a}");
        }
    }
}

#[test]
fn a_chart_check_reads_the_older_copy_when_the_newer_cannot_be_read() {
    let f = fixture(spec(8, DEEP), spec(7, SHALLOW));
    let e = open(&f);
    std::fs::remove_file(f.a.join(CELL)).unwrap();
    for entry in std::fs::read_dir(f.root.join("data").join("prepared")).unwrap() {
        std::fs::remove_file(entry.unwrap().path()).unwrap();
    }
    assert_eq!(checked(&e), SegmentClass::Shallow);
}

#[test]
fn charts_here_lists_the_older_copy_under_the_newer() {
    use ChartHereState::{Off, On, ZoomIn};
    let f = fixture(spec(8, DEEP), spec(7, SHALLOW));
    let e = open(&f);
    let (new, old) = (f.a.join(CELL), f.z.join(CELL));
    assert_eq!(here(&e, AT), [(new.clone(), On), (old.clone(), On)]);
    assert_eq!(under(&e, AT), [(old.clone(), f.a.clone())]);
    // Far out, both say the same.
    let far = e.charts_here(ViewArea {
        z: 3,
        ..view_at(AT)
    });
    assert!(far.iter().all(|c| c.state == ZoomIn), "{far:?}");
    e.set_folder_on(&f.a, false).unwrap();
    // The old one is in the quilt again: equal charts list by path.
    assert_eq!(here(&e, AT), [(old.clone(), On), (new.clone(), Off)]);
    assert_eq!(under(&e, AT), []);
    e.set_folder_on(&f.a, true).unwrap();
    e.set_folder_on(&f.z, false).unwrap();
    assert_eq!(here(&e, AT), [(old, Off), (new, On)]);
}

/// Where only the old copy reaches, nothing is drawn, and the old copy still
/// names the folder that is used instead.
#[test]
fn where_only_the_old_copy_reaches_no_chart_is_drawn() {
    let wide = CellSpec {
        coverage_override: Some(vec![
            (39.9, -74.0),
            (40.1, -74.0),
            (40.1, -73.9),
            (39.9, -73.9),
            (39.9, -74.0),
        ]),
        ..spec(7, SHALLOW)
    };
    let f = fixture(spec(8, DEEP), wide);
    let e = open(&f);
    let at = LatLon {
        lat: 39.95,
        lon: -73.95 + EAST_DEG,
    };
    assert_eq!(here(&e, at), [(f.z.join(CELL), ChartHereState::On)]);
    assert_eq!(under(&e, at), [(f.z.join(CELL), f.a.clone())]);
    assert_eq!(e.view_coverage(view_at(at)), ViewCoverage::Nothing);
    assert_eq!(e.chart_card(at, 14), Some(ChartCard::NoChartHere));
}

#[test]
fn a_rescan_after_a_new_edition_arrives_makes_it_win() {
    let f = fixture(spec(7, SHALLOW), spec(8, DEEP));
    let e = open(&f);
    assert_eq!(tapped(&e), Some(DEEP.0));
    write_cell(&Path::new(&f.a).join(CELL), spec(10, (7.0, 8.0)));
    let errs = e.set_chart_dirs(vec![f.root.join("charts")]);
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(tapped(&e), Some(7.0));
}

/// The producer cancels the cell in `folder`.
fn cancel(folder: &Path) {
    write_update(
        &folder.join("DH5TEST1.001"),
        &UpdateSpec {
            name: "DH5TEST1".into(),
            edition: 0,
            update: 1,
            records: Vec::new(),
        },
    );
}

/// The charts in the list, the built-in base map aside.
fn charts(e: &Engine) -> Vec<PathBuf> {
    e.charts()
        .into_iter()
        .filter(|c| c.kind != dhruva_charts::ChartKind::Basemap)
        .map(|c| c.path)
        .collect()
}

/// The safety mask over the DEPARE.
fn mask(e: &Engine) -> Vec<u8> {
    let area = MaskArea {
        south_deg: 40.085,
        west_deg: -73.99 + EAST_DEG,
        north_deg: 40.095,
        east_deg: -73.965 + EAST_DEG,
    };
    let o = ChartOptions {
        min_depth_m: 5.0,
        clearance_m: 0.0,
    };
    let q = e.chart_query_for_tests().expect("the chart-query service");
    q.safety_mask(&area, 0.001, &o).expect("a mask").cells
}

/// Nothing uses a cancelled cell, nor an older copy of it, and its area is
/// uncharted, never clear.
fn assert_left_out(e: &Engine) {
    assert_eq!(charts(e), Vec::<PathBuf>::new());
    assert_eq!(tapped(e), None);
    assert_eq!(here(e, AT), []);
    assert_eq!(under(e, AT), []);
    assert_eq!(e.view_coverage(view_at(AT)), ViewCoverage::Nothing);
    assert_eq!(checked(e), SegmentClass::Unknown);
}

#[test]
fn a_cancelled_cell_and_its_older_copy_are_used_nowhere() {
    let f = fixture(spec(8, DEEP), spec(7, DEEP));
    cancel(&f.a);
    let e = Engine::open(config(&f)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    let errs = e.set_chart_dirs(vec![f.root.join("charts")]);
    assert!(
        matches!(&errs[..], [(p, m)] if p == &f.a.join("DH5TEST1.001")
            && m.starts_with("chart cancelled: ")),
        "{errs:?}"
    );
    assert_left_out(&e);
    assert!(
        e.pack_view(&f.root.join("charts"), view_at(AT).bounds, 3)
            .is_none()
    );
    // The same after a restart, from the saved chart list.
    drop(e);
    let e = Engine::open(config(&f)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert_left_out(&e);
    assert_eq!(e.chart_errors().len(), 1);
}

#[test]
fn a_cancel_that_arrives_later_is_noticed_by_a_kept_mask() {
    let f = fixture(spec(7, DEEP), spec(6, DEEP));
    let e = open(&f);
    let before = mask(&e);
    assert_eq!(checked(&e), SegmentClass::Clear);
    cancel(&f.a);
    e.set_chart_dirs(vec![f.root.join("charts")]);
    assert_left_out(&e);
    assert_ne!(mask(&e), before);
}

#[test]
fn a_newer_edition_replaces_a_cancelled_cell() {
    let f = fixture(spec(7, DEEP), spec(7, DEEP));
    cancel(&f.a);
    let e = Engine::open(config(&f)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    write_cell(&f.z.join(CELL), spec(8, DEEP));
    e.set_chart_dirs(vec![f.root.join("charts")]);
    assert_eq!(charts(&e), [f.z.join(CELL)]);
    assert_eq!(tapped(&e), Some(DEEP.0));
}
