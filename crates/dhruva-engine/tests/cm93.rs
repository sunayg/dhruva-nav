// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine and CM93 sets: drawing, picking, bad cells and offsets.
//! Sets are written by the test writer from made-up data.

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-cm93/tests/support/cm93_writer.rs"]
mod cm93_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm93_writer::{CellWriter, write_set};
use dhruva_charts::ChartKind;
use dhruva_cm93::{Dictionary, Level, ReadContext, cell_index, cell_origin, cell_rel_path};
use dhruva_core::{ColourMode, LatLon, lonlat_to_world_px};
use dhruva_engine::{Engine, EngineConfig, EngineError, EngineEvent, ObjectsAt, Store};
use dhruva_s52::{DrawList, LOGICAL_PX_PER_MM, Library, paint};
use s57_writer::{BUOY, CellSpec, write_cell};
use tempfile::TempDir;

const M_COVR: u8 = 1;
const LIGHTS: u8 = 5;
const BOYLAT: u8 = 6;
const CATCOV: u8 = 12;
const RECDAT: u8 = 6;
/// Tile zoom everything is drawn and picked at. The walk from the finest
/// level up still reaches the E cells.
const Z: u8 = 15;

fn dict_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict")
}

fn le(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// An E cell at `index`: one data area (nearly all of the cell, RECDAT
/// 2015) and a buoy in the middle.
fn cell_writer(index: u32, buoy: bool) -> CellWriter {
    let mut w = CellWriter::new('E', index as i32);
    let (lo, hi) = (2000u16, 63000u16);
    let a = w.edge(&[(lo, lo), (lo, hi), (hi, hi)]);
    let b = w.edge(&[(hi, hi), (hi, lo), (lo, lo)]);
    let mut attrs = vec![CATCOV, 1, RECDAT];
    attrs.extend(b"20150312\0");
    w.object_n(M_COVR, 4 | 0x80, &le(&[2, a, b]), 2, &attrs);
    if buoy {
        let p = w.point2d(32000, 32000);
        w.object(BOYLAT, 1, &le(&[p]), &[]);
    }
    w
}

/// The file's bytes.
fn cell_bytes(index: u32, buoy: bool) -> Vec<u8> {
    cell_writer(index, buoy).bytes()
}

/// The E cell holding the ENC test cell's buoy.
fn home_index() -> u32 {
    cell_index(BUOY.0, BUOY.1, Level::E)
}

/// Where the buoy of `cell_bytes(index, true)` is.
fn buoy_at(index: u32) -> LatLon {
    let dict = Dictionary::load(&dict_dir()).unwrap();
    let off = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &dict,
        level: Level::E,
        cell_index: index,
        subcell: '0',
        set_id: "x",
        offsets: &off,
    };
    let cell = dhruva_cm93::read_cell(&cell_writer(index, true).raw(), &ctx).unwrap();
    let f = cell
        .cell
        .features
        .iter()
        .find(|f| f.class == "BOYLAT")
        .expect("buoy");
    match &f.geometry {
        dhruva_s57::Geometry::Point(p) => *p,
        other => panic!("buoy is {other:?}"),
    }
}

fn rel(index: u32, sub: char) -> String {
    cell_rel_path(index, Level::E, sub)
        .to_string_lossy()
        .into_owned()
}

fn tile_at(p: LatLon, z: u8) -> (u8, u32, u32) {
    let (x, y) = lonlat_to_world_px(p, z);
    (z, (x / 256.0) as u32, (y / 256.0) as u32)
}

struct Fx {
    _dir: TempDir,
    data: PathBuf,
    charts: PathBuf,
    set: PathBuf,
}

/// A chart folder with a CM93 set of the given cell files (plus the ENC
/// test cell when `enc`).
fn fixture(cells: &[(String, Vec<u8>)], enc: bool) -> Fx {
    let dir = TempDir::new().unwrap();
    let charts = dir.path().join("charts");
    let set = charts.join("cm93");
    let v: Vec<(&str, Vec<u8>)> = cells.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    write_set(&set, false, &v);
    // The writer finds the dictionary relative to the crate it is built
    // into, so copy it from here.
    for d in std::fs::read_dir(dict_dir()).unwrap() {
        let d = d.unwrap();
        std::fs::copy(d.path(), set.join(d.file_name())).unwrap();
    }
    if enc {
        write_cell(&charts.join("DH5TEST1.000"), CellSpec::default());
    }
    Fx {
        data: dir.path().join("data"),
        charts,
        set,
        _dir: dir,
    }
}

fn home_fixture(enc: bool) -> Fx {
    fixture(
        &[(rel(home_index(), '0'), cell_bytes(home_index(), true))],
        enc,
    )
}

fn config(f: &Fx) -> EngineConfig {
    EngineConfig {
        data_dir: f.data.clone(),
        chart_dirs: vec![],
        clock: None,
        no_tick_thread: true,
        prepared_cache_bytes: None,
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

/// Open and make sure the chart folder is saved and scanned.
fn open(f: &Fx) -> Engine {
    let e = Engine::open(config(f)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    if e.chart_dirs() != vec![f.charts.clone()] {
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.is_empty(), "{errs:?}");
    }
    e
}

fn tile(e: &Engine, t: (u8, u32, u32)) -> Option<Arc<Vec<u8>>> {
    e.vector_tile(t.0, t.1, t.2, LOGICAL_PX_PER_MM).unwrap()
}

fn pick(e: &Engine, at: LatLon, radius_px: f32) -> ObjectsAt {
    e.objects_at(at, f64::from(Z), radius_px, LOGICAL_PX_PER_MM)
        .unwrap()
}

fn cm93_errors(e: &Engine) -> Vec<(PathBuf, String)> {
    e.chart_errors()
        .into_iter()
        .filter(|(_, m)| m.starts_with("CM93 cell skipped") || m.ends_with("more CM93 cells"))
        .collect()
}

/// The area key of the home cell's area, found by tapping the buoy.
fn home_area_key(e: &Engine) -> String {
    let o = pick(e, buoy_at(home_index()), 16.0);
    o.areas.first().expect("an area").key.clone()
}

#[test]
fn cm93_tile_draws() {
    let f = home_fixture(false);
    let e = open(&f);
    assert!(e.charts().iter().any(|c| c.kind == ChartKind::Cm93));
    let t = tile_at(buoy_at(home_index()), Z);
    let bytes = tile(&e, t).expect("a CM93-only tile draws");
    assert!(!bytes.is_empty());
    // Away from the set's cells, nothing to draw.
    let far = tile_at(
        LatLon {
            lat: 10.0,
            lon: 10.0,
        },
        Z,
    );
    assert!(tile(&e, far).is_none());
}

#[test]
fn one_corrupt_cell_set_still_draws() {
    let idx = home_index();
    let f = fixture(
        &[
            (rel(idx, '0'), cell_bytes(idx, true)),
            (rel(idx, 'A'), b"not a cell at all".to_vec()),
        ],
        false,
    );
    let e = open(&f);
    let rx = e.subscribe();
    let t = tile_at(buoy_at(idx), Z);
    let first = tile(&e, t).expect("the good cell still draws");
    assert!(!first.is_empty());
    let errs = cm93_errors(&e);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        errs[0]
            .0
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with('A'),
        "{errs:?}"
    );
    assert!(errs[0].1.starts_with("CM93 cell skipped: "), "{errs:?}");
    assert_eq!(
        e.cached_vector_tiles(),
        1,
        "a bad cell does not block caching"
    );
    let changed = rx
        .try_iter()
        .filter(|ev| *ev == EngineEvent::ChartsChanged)
        .count();
    assert_eq!(changed, 1);
    // A second draw of a new key (other px/mm) with the same cells reads no
    // cell file again, and reports nothing new.
    let loads = e.cm93_loads();
    assert!(loads > 0, "the first draw read files");
    let again = e
        .vector_tile(t.0, t.1, t.2, LOGICAL_PX_PER_MM * 1.5)
        .unwrap();
    assert!(again.is_some());
    assert_eq!(e.cached_vector_tiles(), 2);
    assert_eq!(e.cm93_loads(), loads);
    assert_eq!(cm93_errors(&e).len(), 1);
    // The set is not hidden by it.
    assert!(e.charts().iter().any(|c| c.kind == ChartKind::Cm93));
}

/// A chart check (`chart-query`) that reads a bad cell first reports it by
/// name, as a draw does, and the draw after it does not report it again.
#[test]
fn a_chart_check_reports_a_bad_cell_it_read_first() {
    let idx = home_index();
    let f = fixture(
        &[
            (rel(idx, '0'), cell_bytes(idx, true)),
            (rel(idx, 'A'), b"not a cell at all".to_vec()),
        ],
        false,
    );
    let e = open(&f);
    let rx = e.subscribe();
    let q = e.chart_query_for_tests().expect("the chart-query service");
    let at = buoy_at(idx);
    let p = |dlat: f64| dhruva_plugin_protocol::LatLon {
        lat_deg: at.lat + dlat,
        lon_deg: at.lon,
    };
    let seg = dhruva_plugin_protocol::ChartSegment {
        from: p(-0.002),
        to: p(0.002),
    };
    let o = dhruva_plugin_protocol::ChartOptions {
        min_depth_m: 5.0,
        clearance_m: 0.0,
    };
    q.check_segments(&[seg], &o).expect("checked");
    let errs = cm93_errors(&e);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        errs[0]
            .0
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with('A'),
        "{errs:?}"
    );
    assert!(errs[0].1.starts_with("CM93 cell skipped: "), "{errs:?}");
    assert!(
        rx.try_iter().any(|ev| ev == EngineEvent::ChartsChanged),
        "the screen is told"
    );
    // The draw that follows finds the cell already reported.
    assert!(tile(&e, tile_at(at, Z)).is_some());
    assert_eq!(cm93_errors(&e).len(), 1);
}

#[test]
fn deleted_set_folder_caps_errors() {
    // 20 x 15 cells, one tile each. The files are found while the folder is
    // there (the answers are remembered), then the folder goes, and an
    // offset save makes every cell load again.
    let origin = cell_index(40.0, -74.0, Level::E);
    let (lat0, lon0) = cell_origin(origin, Level::E);
    let step = 1.0 / 3.0;
    let mut cells = Vec::new();
    let mut tiles = Vec::new();
    for i in 0..15 {
        for j in 0..20 {
            let at = LatLon {
                lat: lat0 + (f64::from(i) + 0.5) * step,
                lon: lon0 + (f64::from(j) + 0.5) * step,
            };
            let idx = cell_index(at.lat, at.lon, Level::E);
            cells.push((rel(idx, '0'), cell_bytes(idx, false)));
            tiles.push(tile_at(at, Z));
        }
    }
    let f = fixture(&cells, false);
    let e = open(&f);
    for t in &tiles {
        assert!(tile(&e, *t).is_some(), "{t:?} draws before the delete");
    }
    assert!(cm93_errors(&e).is_empty());
    // Any area key of the set will do for a save: take the first cell's.
    let key = {
        let set_id = std::fs::canonicalize(&f.set).unwrap();
        let idx = cell_index(lat0 + step / 2.0, lon0 + step / 2.0, Level::E);
        format!("{}|E{:08}0#0", set_id.display(), idx)
    };
    std::fs::remove_dir_all(&f.set).unwrap();
    // The first draws after the delete: no panic, no slow retries.
    e.set_cm93_offset(&key, 1.0, 0.0).unwrap();
    for t in &tiles {
        let _ = tile(&e, *t);
    }
    // And again: nothing new is listed.
    for t in &tiles {
        let _ = tile(&e, *t);
    }
    let errs = cm93_errors(&e);
    assert!(errs.len() <= 201, "{} lines", errs.len());
    assert!(errs.len() >= 200, "{} lines", errs.len());
    let last = errs.last().unwrap();
    assert_eq!(last.1, "and 100 more CM93 cells");
    assert_eq!(last.0, f.set);
    let mut paths: Vec<_> = errs.iter().map(|(p, _)| p.clone()).collect();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), errs.len(), "no cell listed twice");
}

#[test]
fn offset_moves_next_draw() {
    let f = home_fixture(false);
    let e = open(&f);
    let at = buoy_at(home_index());
    let t = tile_at(at, Z);
    let before = tile(&e, t).unwrap();
    let key = home_area_key(&e);
    // 2 px is about 7 m at this zoom.
    assert!(
        pick(&e, at, 2.0)
            .objects
            .iter()
            .any(|o| o.class == "BOYLAT")
    );
    let rx = e.subscribe();
    e.set_cm93_offset(&key, 100.0, 0.0).unwrap();
    assert!(rx.try_iter().any(|ev| ev == EngineEvent::ChartsChanged));
    let after = tile(&e, t).unwrap();
    assert_ne!(before, after, "the feature moved in the very next draw");
    let moved = LatLon {
        lat: at.lat,
        lon: at.lon + 100.0 / (111_320.0 * at.lat.to_radians().cos()),
    };
    let there = pick(&e, moved, 2.0);
    assert!(
        there.objects.iter().any(|o| o.class == "BOYLAT"),
        "{there:?}"
    );
    assert_eq!(there.areas[0].east_m, 100.0);
    assert!(
        pick(&e, at, 2.0)
            .objects
            .iter()
            .all(|o| o.class != "BOYLAT")
    );
    assert_eq!(e.cm93_adjusted_areas(&f.set), 1);
    // Reset: back to the first drawing, and the setting is gone.
    e.set_cm93_offset(&key, 0.0, 0.0).unwrap();
    assert_eq!(tile(&e, t).unwrap(), before);
    assert_eq!(e.cm93_adjusted_areas(&f.set), 0);
}

#[test]
fn offset_survives_restart() {
    let f = home_fixture(false);
    let at = buoy_at(home_index());
    let moved = LatLon {
        lat: at.lat + 50.0 / 111_320.0,
        lon: at.lon,
    };
    {
        let e = open(&f);
        let key = home_area_key(&e);
        e.set_cm93_offset(&key, 0.0, 50.0).unwrap();
        assert_eq!(e.cm93_adjusted_areas(&f.set), 1);
    }
    let e = open(&f);
    assert_eq!(e.cm93_adjusted_areas(&f.set), 1);
    let there = pick(&e, moved, 2.0);
    assert!(
        there.objects.iter().any(|o| o.class == "BOYLAT"),
        "{there:?}"
    );
    assert_eq!(there.areas[0].north_m, 50.0);
}

/// The chart list asks for this on the UI thread (issue #50): it reads the
/// offsets the set already holds and never takes a way to main, so a busy
/// main file cannot stall the screen.
#[test]
fn adjusted_area_count_never_waits_on_main() {
    let f = home_fixture(false);
    let e = open(&f);
    let key = home_area_key(&e);
    e.set_cm93_offset(&key, 0.0, 50.0).unwrap();
    let main = rusqlite::Connection::open(f.data.join("dhruva.sqlite")).unwrap();
    main.execute_batch("BEGIN IMMEDIATE").unwrap();
    let ways = Engine::main_ways_on_this_thread();
    assert_eq!(e.cm93_adjusted_areas(&f.set), 1);
    assert_eq!(
        Engine::main_ways_on_this_thread(),
        ways,
        "the count took a way to main"
    );
    main.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn unreadable_offsets_count_as_none() {
    let f = home_fixture(false);
    let at = buoy_at(home_index());
    let key = {
        let e = open(&f);
        home_area_key(&e)
    };
    let set_id = key.split('|').next().unwrap().to_string();
    {
        let store = Store::open(&f.data.join("dhruva.sqlite")).unwrap();
        store
            .set_setting(&format!("cm93_offsets/{set_id}"), "{not json")
            .unwrap();
    }
    let e = open(&f);
    assert_eq!(e.cm93_adjusted_areas(&f.set), 0);
    let o = pick(&e, at, 2.0);
    assert!(
        o.objects.iter().any(|o| o.class == "BOYLAT"),
        "the chart still works"
    );
}

#[test]
fn save_during_draw_not_cached_stale() {
    let f = home_fixture(false);
    let e = open(&f);
    let at = buoy_at(home_index());
    let t = tile_at(at, Z);
    let key = home_area_key(&e);
    assert!(tile(&e, t).is_some());
    assert_eq!(e.cached_vector_tiles(), 1);
    // A draw that started now ...
    let g = e.chart_generation();
    // ... and a save that lands before it finishes.
    e.set_cm93_offset(&key, 30.0, 0.0).unwrap();
    assert!(e.chart_generation() > g);
    assert_eq!(e.cached_vector_tiles(), 0);
    let late = e
        .vector_tile_at_generation(t.0, t.1, t.2, LOGICAL_PX_PER_MM, g)
        .unwrap();
    assert!(late.is_some(), "the late draw still answers");
    assert_eq!(e.cached_vector_tiles(), 0, "but is not kept");
    // A draw under the current generation is kept.
    assert!(tile(&e, t).is_some());
    assert_eq!(e.cached_vector_tiles(), 1);
}

#[test]
fn offset_clamped_and_non_finite_refused() {
    let f = home_fixture(false);
    let e = open(&f);
    let key = home_area_key(&e);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            e.set_cm93_offset(&key, bad, 0.0),
            Err(EngineError::InvalidInput(_))
        ));
        assert!(matches!(
            e.set_cm93_offset(&key, 0.0, bad),
            Err(EngineError::InvalidInput(_))
        ));
    }
    assert!(matches!(
        e.set_cm93_offset("nowhere|E000000000#0", 1.0, 1.0),
        Err(EngineError::InvalidInput(_))
    ));
    assert_eq!(e.cm93_adjusted_areas(&f.set), 0, "nothing was saved");
    e.set_cm93_offset(&key, 20_000.0, -20_000.0).unwrap();
    let at = buoy_at(home_index());
    let moved = LatLon {
        lat: at.lat - 10_000.0 / 111_320.0,
        lon: at.lon + 10_000.0 / (111_320.0 * at.lat.to_radians().cos()),
    };
    let o = pick(&e, moved, 8.0);
    let a = &o.areas[0];
    assert_eq!((a.east_m, a.north_m), (10_000.0, -10_000.0));
    // A trial outline clamps too, and a non-finite one is nothing.
    let ring = e.cm93_area_outline(&key, 0.0, 0.0).expect("outline");
    let moved = e.cm93_area_outline(&key, 99_999.0, 0.0).expect("outline");
    let same = e.cm93_area_outline(&key, 10_000.0, 0.0).expect("outline");
    assert_eq!(moved, same);
    assert_ne!(ring, same);
    assert!(e.cm93_area_outline(&key, f64::NAN, 0.0).is_none());
    assert!(e.cm93_area_outline("nowhere|x", 0.0, 0.0).is_none());
}

#[test]
fn objects_carry_area_and_source_label() {
    let f = home_fixture(false);
    let e = open(&f);
    let o = pick(&e, buoy_at(home_index()), 16.0);
    let cell = o.cell.as_ref().expect("a cell");
    let label = cell.source_label.as_deref().expect("a source label");
    assert!(
        label.starts_with("CM93 (not official), E ") && label.ends_with(", 2015"),
        "{label}"
    );
    let buoy = o
        .objects
        .iter()
        .find(|o| o.class == "BOYLAT")
        .expect("buoy");
    let area = &o.areas[buoy.area.expect("the buoy has an area")];
    assert!(area.label.starts_with("E "), "{}", area.label);
    assert_eq!(area.scale, 50_000);
    assert_eq!(area.year, 2015);
    assert_eq!((area.east_m, area.north_m), (0.0, 0.0));
    assert!(area.key.contains('|'));
    assert!(e.cm93_area_outline(&area.key, 0.0, 0.0).is_some());
}

#[test]
fn enc_over_cm93_pick_returns_enc() {
    let f = home_fixture(true);
    let e = open(&f);
    assert!(e.charts().iter().any(|c| c.kind == ChartKind::Cm93));
    let o = e
        .objects_at(
            LatLon {
                lat: BUOY.0,
                lon: BUOY.1,
            },
            17.0,
            16.0,
            LOGICAL_PX_PER_MM,
        )
        .unwrap();
    let cell = o.cell.as_ref().expect("a cell");
    assert_eq!(cell.name, "DH5TEST1");
    assert_eq!(cell.source_label, None);
    assert!(o.areas.is_empty());
    assert!(o.objects.iter().all(|o| o.area.is_none()));
}

#[test]
fn cm93_night_tile_no_white() {
    let f = home_fixture(false);
    let e = open(&f);
    let t = tile_at(buoy_at(home_index()), Z);
    let bytes = tile(&e, t).expect("a CM93 tile");
    let list = DrawList::decode(&bytes).unwrap();
    assert!(!list.items.is_empty(), "something to paint");
    let mut canvas = tiny_skia::Pixmap::new(256, 256).unwrap();
    canvas.fill(tiny_skia::Color::BLACK);
    paint(
        &list,
        Library::builtin(),
        ColourMode::Night,
        LOGICAL_PX_PER_MM,
        &mut canvas,
    );
    let lit = canvas
        .pixels()
        .iter()
        .filter(|p| p.red() > 0 || p.green() > 0 || p.blue() > 0)
        .count();
    assert!(lit > 0, "the tile paints something at Night");
    let white = canvas
        .pixels()
        .iter()
        .filter(|p| p.red() >= 0xF0 && p.green() >= 0xF0 && p.blue() >= 0xF0)
        .count();
    assert_eq!(white, 0, "near-white pixels at Night");
}

#[test]
fn cm93_only_folder_is_not_no_charts() {
    let f = home_fixture(false);
    let e = open(&f);
    let inside = buoy_at(home_index());
    assert!(e.group_covers(None, inside));
    let groups = e.list_auto_chart_groups();
    assert!(!groups.is_empty(), "the folder has an automatic group");
    for g in groups {
        assert!(e.group_covers(Some(&g.id), inside), "group {}", g.name);
    }
}

#[test]
fn unreadable_stored_offsets_are_not_overwritten_by_a_save() {
    let f = home_fixture(false);
    let (key, set_id) = {
        let e = open(&f);
        let k = home_area_key(&e);
        let id = k.split('|').next().unwrap().to_string();
        (k, id)
    };
    let setting = format!("cm93_offsets/{set_id}");
    let garbage = "{not json, but a person may want to look at it";
    {
        let store = Store::open(&f.data.join("dhruva.sqlite")).unwrap();
        store.set_setting(&setting, garbage).unwrap();
    }
    let e = open(&f);
    let err = e.set_cm93_offset(&key, 5.0, 5.0).unwrap_err();
    assert!(
        !err.to_string().is_empty()
            && !matches!(err, EngineError::InvalidInput(ref m) if m.is_empty()),
        "{err}"
    );
    let store = Store::open(&f.data.join("dhruva.sqlite")).unwrap();
    assert_eq!(
        store.get_setting(&setting).unwrap().as_deref(),
        Some(garbage)
    );
    // Drawing still works, with no offsets.
    assert_eq!(e.cm93_adjusted_areas(&f.set), 0);
    assert!(
        pick(&e, buoy_at(home_index()), 2.0)
            .objects
            .iter()
            .any(|o| o.class == "BOYLAT")
    );
}

#[test]
fn save_during_rescan_is_not_lost() {
    let f = home_fixture(false);
    let e = open(&f);
    let at = buoy_at(home_index());
    let key = home_area_key(&e);
    let old_catalog_sets = e.charts().len();
    // The rescan lands after the save found its set (in the old catalog)
    // and before it saved: the new catalog read no offset.
    e.set_cm93_offset_with(&key, 100.0, 0.0, &|| {
        let errs = e.set_chart_dirs(vec![f.charts.clone()]);
        assert!(errs.is_empty(), "{errs:?}");
    })
    .unwrap();
    assert_eq!(e.charts().len(), old_catalog_sets);
    let moved = LatLon {
        lat: at.lat,
        lon: at.lon + 100.0 / (111_320.0 * at.lat.to_radians().cos()),
    };
    let there = pick(&e, moved, 2.0);
    assert!(
        there.objects.iter().any(|o| o.class == "BOYLAT"),
        "{there:?}"
    );
    assert_eq!(e.cm93_adjusted_areas(&f.set), 1);
}

/// A CM93 buoy with a light object on its place that says nothing about the
/// light, and no depth: nothing is guessed.
#[test]
fn cm93_pick_says_nothing_it_is_not_told() {
    let index = home_index();
    let mut w = cell_writer(index, false);
    let p = w.point2d(32000, 32000);
    w.object(BOYLAT, 1, &le(&[p]), &[]);
    w.object(LIGHTS, 1, &le(&[p]), &[]);
    let f = fixture(&[(rel(index, '0'), w.bytes())], false);
    let e = open(&f);
    let o = pick(&e, buoy_at(index), 16.0);
    let main = &o.objects[o.main.expect("a main object")];
    assert_eq!(main.class, "BOYLAT", "{o:?}");
    assert_eq!(main.kind, "Buoy");
    assert!(main.light_lines.is_empty());
    assert_eq!(o.depth, None);
}

#[test]
fn a_bad_cell_stays_listed_after_a_rescan_until_replaced() {
    let idx = home_index();
    let f = fixture(
        &[
            (rel(idx, '0'), cell_bytes(idx, true)),
            (rel(idx, 'A'), b"not a cell at all".to_vec()),
        ],
        false,
    );
    let e = open(&f);
    let t = tile_at(buoy_at(idx), Z);
    assert!(tile(&e, t).is_some());
    let errs = cm93_errors(&e);
    assert_eq!(errs.len(), 1, "{errs:?}");
    let bad = errs[0].0.clone();

    let dirs = e.chart_dirs();
    let again = e.set_chart_dirs(dirs.clone());
    assert!(again.iter().any(|(p, _)| *p == bad), "{again:?}");
    assert_eq!(cm93_errors(&e), errs);
    // Drawing meets it again: no second line.
    assert!(tile(&e, t).is_some());
    assert_eq!(cm93_errors(&e), errs);
    e.rebuild_chart_list();
    assert_eq!(cm93_errors(&e), errs);

    // Replaced: dropped.
    std::fs::write(&bad, cell_bytes(idx, false)).unwrap();
    e.set_chart_dirs(dirs);
    assert!(cm93_errors(&e).is_empty(), "{:?}", cm93_errors(&e));
}

// Charts far too rough for the zoom (more than 4 times their own scale) go
// under finer CM93 cells. The CM93 set here has only E cells, 1:50 000.

/// Where the blue KAP is, in degrees round the CM93 buoy. It reaches well
/// past the CM93 cell.
const KAP_HALF_DEG: f64 = 0.6;
const KAP_BLUE: [u8; 4] = [0, 0, 255, 255];

/// A one-colour KAP of 1:`scale` round the home cell's buoy.
fn add_kap(f: &Fx, scale: u32) {
    let at = buoy_at(home_index());
    let (s, n) = (at.lat - KAP_HALF_DEG, at.lat + KAP_HALF_DEG);
    let (w, e) = (at.lon - KAP_HALF_DEG, at.lon + KAP_HALF_DEG);
    bsb_writer::write_bsb(
        &f.charts.join("rough.kap"),
        4,
        4,
        1,
        &[[0, 0, 0], [0, 0, 255]],
        &[1u8; 16],
        &[
            (0.0, 0.0, n, w),
            (4.0, 0.0, n, e),
            (4.0, 4.0, s, e),
            (0.0, 4.0, s, w),
        ],
        scale,
    );
}

/// Whether tapping the CM93 buoy at tile zoom `z` finds it: CM93 is what is
/// drawn there.
fn cm93_shows_at(e: &Engine, z: u8) -> bool {
    let o = e
        .objects_at(buoy_at(home_index()), f64::from(z), 16.0, LOGICAL_PX_PER_MM)
        .unwrap();
    o.objects.iter().any(|o| o.class == "BOYLAT")
}

/// The raster tile is the KAP from edge to edge.
fn all_kap(e: &Engine, t: (u8, u32, u32)) -> bool {
    let png = e.render_tile(t.0, t.1, t.2, ColourMode::Day).unwrap();
    let img = image::load_from_memory(&png).unwrap().to_rgba8();
    img.pixels().all(|p| p.0 == KAP_BLUE)
}

#[test]
fn a_kap_goes_under_cm93_once_it_is_too_rough() {
    let f = home_fixture(false);
    add_kap(&f, 100_000);
    let e = open(&f);
    let at = buoy_at(home_index());
    // Zoom 14: stretched less than 4 times, the KAP lies over CM93.
    assert!(!cm93_shows_at(&e, 14));
    // Zoom 15: past it, CM93 shows.
    assert!(cm93_shows_at(&e, 15));
    // The KAP is still drawn underneath, whole.
    assert!(all_kap(&e, tile_at(at, 15)));
    // Outside the CM93 cells nothing is drawn over it.
    let beside = LatLon {
        lat: at.lat,
        lon: at.lon + 0.5,
    };
    assert!(tile(&e, tile_at(beside, 15)).is_none());
    assert!(all_kap(&e, tile_at(beside, 15)));
}

#[test]
fn a_rough_kap_stays_over_a_coarser_cm93_cell() {
    let f = home_fixture(false);
    add_kap(&f, 20_000);
    let e = open(&f);
    // Zoom 18: too rough, but CM93 has only 1:50 000 here.
    assert!(!cm93_shows_at(&e, 18));
    assert!(all_kap(&e, tile_at(buoy_at(home_index()), 18)));
}

/// A pack with one z8 tile round the CM93 buoy and one z16 tile at
/// `harbour`.
fn add_patchy_pack(f: &Fx, harbour: LatLon) {
    let db = rusqlite::Connection::open(f.charts.join("patchy.mbtiles")).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )
    .unwrap();
    let at = buoy_at(home_index());
    let bounds = format!(
        "{},{},{},{}",
        at.lon - KAP_HALF_DEG,
        at.lat - KAP_HALF_DEG,
        at.lon + KAP_HALF_DEG,
        at.lat + KAP_HALF_DEG
    );
    db.execute("INSERT INTO metadata VALUES ('bounds', ?1)", [bounds])
        .unwrap();
    let img = image::RgbaImage::from_pixel(256, 256, image::Rgba(KAP_BLUE));
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    for (z, x, y) in [tile_at(buoy_at(home_index()), 8), tile_at(harbour, 16)] {
        db.execute(
            "INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![z, x, (1u32 << z) - 1 - y, png.get_ref()],
        )
        .unwrap();
    }
}

#[test]
fn a_pack_magnified_far_leaves_a_finer_cm93_cell_on_top() {
    let buoy = buoy_at(home_index());
    let elsewhere = LatLon {
        lat: buoy.lat,
        lon: buoy.lon + 0.05,
    };
    let f = home_fixture(false);
    add_patchy_pack(&f, elsewhere);
    let e = open(&f);
    // Only the z8 tile here, enlarged far: CM93 is finer.
    assert!(cm93_shows_at(&e, 15));
    assert!(cm93_shows_at(&e, 16));
    // The pack's own z16 tile still covers CM93.
    let f = home_fixture(false);
    add_patchy_pack(&f, buoy);
    let e = open(&f);
    assert!(!cm93_shows_at(&e, 16));
}

/// Whether the ENC test cell is the chart asked at its buoy at tile zoom
/// `z`.
fn enc_asked_at(e: &Engine, z: u8) -> bool {
    let at = LatLon {
        lat: BUOY.0,
        lon: BUOY.1,
    };
    let o = e
        .objects_at(at, f64::from(z), 16.0, LOGICAL_PX_PER_MM)
        .unwrap();
    // Under a CM93 cell the ENC's buoy is not drawn: the tap finds the
    // CM93 cell, or nothing of it.
    o.cell.is_some_and(|c| c.name == "DH5TEST1")
}

#[test]
fn a_too_rough_enc_goes_under_a_finer_cm93_cell_and_over_a_coarser_one() {
    for (scale, z, enc_on_top) in [
        // Not too rough: above CM93 whatever CM93 has.
        (1_000_000, 12, true),
        // Too rough, and CM93 is finer.
        (1_000_000, 15, false),
        // Too rough, and CM93 is coarser.
        (30_000, 18, true),
    ] {
        let f = home_fixture(false);
        write_cell(
            &f.charts.join("DH5TEST1.000"),
            CellSpec {
                compilation_scale: scale,
                ..CellSpec::default()
            },
        );
        let e = open(&f);
        assert_eq!(enc_asked_at(&e, z), enc_on_top, "1:{scale} at zoom {z}");
    }
}

/// A route's safety check reads its own data: a raster chart and the new
/// order change nothing in it.
#[test]
fn a_route_check_answers_the_same_with_a_rough_kap() {
    let check = |kap: bool| {
        let f = home_fixture(true);
        if kap {
            add_kap(&f, 100_000);
        }
        let e = open(&f);
        let q = e.chart_query_for_tests().expect("the chart-query service");
        let at = buoy_at(home_index());
        let leg = |from: (f64, f64), to: (f64, f64)| dhruva_plugin_protocol::ChartSegment {
            from: dhruva_plugin_protocol::LatLon {
                lat_deg: from.0,
                lon_deg: from.1,
            },
            to: dhruva_plugin_protocol::LatLon {
                lat_deg: to.0,
                lon_deg: to.1,
            },
        };
        let o = dhruva_plugin_protocol::ChartOptions {
            min_depth_m: 5.0,
            clearance_m: 0.0,
        };
        let legs = [
            // In CM93, in the ENC, and outside both.
            leg((at.lat - 0.002, at.lon), (at.lat + 0.002, at.lon)),
            leg((BUOY.0, BUOY.1 - 0.01), (BUOY.0, BUOY.1 + 0.01)),
            leg((at.lat, at.lon + 0.4), (at.lat, at.lon + 0.5)),
        ];
        format!("{:?}", q.check_segments(&legs, &o).expect("checked"))
    };
    assert_eq!(check(true), check(false));
}

/// A CM93 set added as a chart folder of its own is one row in the Charts
/// panel, under its own name, and its switch works.
#[test]
fn a_cm93_folder_added_itself_can_be_hidden() {
    let f = home_fixture(false);
    let e = Engine::open(config(&f)).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert!(e.set_chart_dirs(vec![f.set.clone()]).is_empty());
    let at = buoy_at(home_index());
    let view = dhruva_engine::ViewArea {
        centre: at,
        bounds: dhruva_core::Bounds {
            south: at.lat - 0.01,
            west: at.lon - 0.01,
            north: at.lat + 0.01,
            east: at.lon + 0.01,
        },
        z: Z,
    };
    let rows = e.charts_here(view);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].folder, f.set);
    assert_eq!(rows[0].folder_name, "cm93");
    assert_eq!(rows[0].folder_total, 1);
    e.set_folder_on(&rows[0].folder, false).unwrap();
    assert_eq!(
        e.charts_here(view)[0].state,
        dhruva_engine::ChartHereState::Off
    );
    e.set_folder_on(&rows[0].folder, true).unwrap();
    assert_eq!(
        e.charts_here(view)[0].state,
        dhruva_engine::ChartHereState::On
    );
}

/// A mask of the chart check over `(south, west, north, east)`.
fn mask(e: &Engine, a: (f64, f64, f64, f64)) -> dhruva_plugin_protocol::SafetyGrid {
    let q = e.chart_query_for_tests().expect("the chart-query service");
    let area = dhruva_plugin_protocol::MaskArea {
        south_deg: a.0,
        west_deg: a.1,
        north_deg: a.2,
        east_deg: a.3,
    };
    let o = dhruva_plugin_protocol::ChartOptions {
        min_depth_m: 3.0,
        clearance_m: 0.0,
    };
    q.safety_mask(&area, 0.001, &o).expect("a mask")
}

fn masks_held(e: &Engine) -> usize {
    e.chart_query_for_tests().unwrap().mask_answers_held()
}

/// A finished mask is kept, but not past a change of the chart folder.
#[test]
fn a_kept_mask_is_dropped_when_a_chart_comes_or_goes() {
    let f = home_fixture(false);
    let e = open(&f);
    let area = (BUOY.0 - 0.01, BUOY.1 - 0.01, BUOY.0 + 0.01, BUOY.1 + 0.01);
    let without = mask(&e, area);
    assert_eq!(mask(&e, area), without);
    assert_eq!(masks_held(&e), 1);
    let enc = f.charts.join("DH5TEST1.000");
    write_cell(&enc, CellSpec::default());
    assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
    let with = mask(&e, area);
    assert_ne!(with, without, "the new chart is read");
    assert_eq!(mask(&e, area), with);
    std::fs::remove_file(&enc).unwrap();
    assert!(e.set_chart_dirs(vec![f.charts.clone()]).is_empty());
    assert_eq!(mask(&e, area), without, "the removed chart is not");
}

/// Hiding a chart or the whole folder changes what is drawn, not what is
/// checked: a kept mask is still what a fresh start would answer.
#[test]
fn a_kept_mask_is_right_after_charts_are_hidden_and_shown() {
    let f = home_fixture(true);
    let e = open(&f);
    let area = (BUOY.0 - 0.01, BUOY.1 - 0.01, BUOY.0 + 0.01, BUOY.1 + 0.01);
    let shown = mask(&e, area);
    for path in [f.charts.join("DH5TEST1.000"), f.charts.clone()] {
        for hidden in [true, false] {
            e.set_chart_hidden(&path, hidden).unwrap();
            let kept = mask(&e, area);
            // The same charts and settings with nothing kept.
            let fresh = open(&f);
            fresh.set_chart_hidden(&path, hidden).unwrap();
            assert_eq!(masks_held(&fresh), 0);
            assert_eq!(kept, mask(&fresh, area), "{path:?} hidden: {hidden}");
            assert_eq!(kept, shown);
        }
    }
}

/// The same for a CM93 offset, which moves the land of a set.
#[test]
fn a_kept_mask_is_dropped_when_a_cm93_offset_moves_the_land() {
    let idx = home_index();
    let mut w = cell_writer(idx, true);
    // A block of land just north east of the buoy.
    let (lo, hi) = (33000u16, 36000u16);
    let a = w.edge(&[(lo, lo), (lo, hi), (hi, hi)]);
    let b = w.edge(&[(hi, hi), (hi, lo), (lo, lo)]);
    w.object(9, 4, &le(&[2, a, b]), &[]);
    let f = fixture(&[(rel(idx, '0'), w.bytes())], false);
    let e = open(&f);
    let at = buoy_at(idx);
    let area = (at.lat - 0.02, at.lon - 0.02, at.lat + 0.04, at.lon + 0.04);
    let before = mask(&e, area);
    let land = |g: &dhruva_plugin_protocol::SafetyGrid| {
        g.cells
            .iter()
            .any(|b| (0..4).any(|i| (b >> (i * 2)) & 3 == 1))
    };
    assert!(land(&before), "the block is seen");
    assert_eq!(mask(&e, area), before);
    let key = home_area_key(&e);
    e.set_cm93_offset(&key, 500.0, 0.0).unwrap();
    let after = mask(&e, area);
    assert_ne!(after, before, "the land has moved");
    e.set_cm93_offset(&key, 0.0, 0.0).unwrap();
    assert_eq!(mask(&e, area), before);
}

/// An ENC that cannot be read is left out of a mask, which is then not
/// kept.
#[test]
fn a_mask_without_an_unreadable_enc_is_not_kept() {
    let f = home_fixture(true);
    let e = open(&f);
    // Cut short after the scan, before anything has read the whole cell.
    std::fs::write(f.charts.join("DH5TEST1.000"), b"cut short").unwrap();
    let area = (BUOY.0 - 0.01, BUOY.1 - 0.01, BUOY.0 + 0.01, BUOY.1 + 0.01);
    let first = mask(&e, area);
    assert_eq!(masks_held(&e), 0);
    assert_eq!(mask(&e, area), first);
    assert_eq!(masks_held(&e), 0);
}
