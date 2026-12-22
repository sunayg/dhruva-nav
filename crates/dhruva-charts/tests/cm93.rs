// SPDX-License-Identifier: GPL-3.0-or-later

//! The CM93 set source: which cells a tile gets, and how they fill.

#[path = "../../dhruva-cm93/tests/support/cm93_writer.rs"]
mod cm93_writer;

use cm93_writer::{CellWriter, write_set};
use dhruva_charts::{Cm93Set, PreparedCache};
use dhruva_cm93::{Level, cell_index, cell_rel_path, cells_meeting, level_for_zoom};
use dhruva_core::{Bounds, TileId, tile_bounds};
use dhruva_s57::Geometry;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const M_COVR: u8 = 1;
const BOYLAT: u8 = 6;

/// The E cell at lat 50, lon 100 (one third of a degree each way).
const INDEX: u32 = 4_200_300;

fn dict_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict")
}

fn le(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// A cell of `level` at `index`; with `covr` it has one data area and a buoy.
fn cell(level: char, index: u32, covr: bool) -> Vec<u8> {
    let mut w = CellWriter::new(level, index as i32);
    if covr {
        let a = w.edge(&[(10000, 10000), (10000, 55000), (55000, 55000)]);
        let b = w.edge(&[(55000, 55000), (55000, 10000), (10000, 10000)]);
        w.object(M_COVR, 4, &le(&[2, a, b]), &[]);
        let p = w.point2d(32000, 32000);
        w.object(BOYLAT, 1, &le(&[p]), &[]);
    }
    w.bytes()
}

fn rel(level: Level, index: u32, sub: char, lower: bool) -> String {
    let s = cell_rel_path(index, level, sub)
        .to_string_lossy()
        .into_owned();
    if lower { s.to_lowercase() } else { s }
}

struct Fixture {
    dir: tempfile::TempDir,
    cache: Arc<PreparedCache>,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let cache = PreparedCache::new(dir.path().join("prep"), 64 << 20);
        Fixture { dir, cache }
    }
    fn root(&self) -> PathBuf {
        self.dir.path().join("cm93")
    }
    fn write(&self, cells: &[(String, Vec<u8>)]) {
        let v: Vec<(&str, Vec<u8>)> = cells.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
        write_set(&self.root(), false, &v);
    }
    fn open(&self) -> Cm93Set {
        Cm93Set::open(&self.root(), &dict_dir(), &self.cache).unwrap()
    }
}

fn tile_at(z: u8, lat: f64, lon: f64) -> TileId {
    let n = f64::from(1u32 << z);
    let x = ((lon + 180.0) / 360.0 * n).floor();
    let l = lat.to_radians();
    let y = ((1.0 - (l.tan() + 1.0 / l.cos()).ln() / std::f64::consts::PI) / 2.0 * n).floor();
    TileId {
        z,
        x: x as u32,
        y: y as u32,
    }
}

/// A tile near the E cell (and the zoom detail) for which the level is
/// `level` and the tile's bounds satisfy `want`.
fn find_tile(level: Level, want: impl Fn(&Bounds) -> bool) -> (TileId, i8) {
    for z in 5..=17u8 {
        for detail in -5..=5i8 {
            if level_for_zoom(z, detail) != level {
                continue;
            }
            for i in 0..12 {
                for j in 0..120 {
                    let t = tile_at(z, 49.9 + f64::from(i) * 0.05, 99.9 + f64::from(j) * 0.01);
                    if want(&tile_bounds(t)) {
                        return (t, detail);
                    }
                }
            }
        }
    }
    panic!("no tile for {level:?}");
}

fn inside(b: &Bounds, s: f64, w: f64, n: f64, e: f64) -> bool {
    b.south >= s && b.west >= w && b.north <= n && b.east <= e
}

fn meets(b: &Bounds, s: f64, w: f64, n: f64, e: f64) -> bool {
    b.south < n && b.north > s && b.west < e && b.east > w
}

fn in_e_cell(b: &Bounds) -> bool {
    inside(b, 50.0, 100.0, 50.0 + 1.0 / 3.0, 100.0 + 1.0 / 3.0)
}

fn ext(p: &Path) -> String {
    p.extension().unwrap().to_string_lossy().to_uppercase()
}

#[test]
fn open_reads_no_cell() {
    let f = Fixture::new();
    let junk = b"not a cell".to_vec();
    f.write(&[
        (rel(Level::E, INDEX, '0', false), junk.clone()),
        (rel(Level::D, INDEX, '0', false), junk),
    ]);
    let set = f.open();
    assert_eq!(set.loads(), 0);
    assert_eq!(set.bad_cells(), 0);
    let i = dhruva_charts::ChartSource::info(&set);
    assert_eq!(i.name, "CM93: cm93");
    assert_eq!(i.scale, dhruva_s57::CM93_RANK);
}

#[test]
fn open_fails_without_dictionary() {
    let f = Fixture::new();
    f.write(&[]);
    let e = Cm93Set::open(&f.root(), &f.dir.path().join("nowhere"), &f.cache).err();
    assert!(e.unwrap().to_string().contains("dictionary"));
}

#[test]
fn fills_from_coarser_level() {
    let (tile, detail) = find_tile(Level::E, |b| {
        !in_e_cell(b) && meets(b, 50.0, 100.0, 50.3, 100.3) && inside(b, 50.0, 100.0, 51.0, 101.0)
    });
    let f = Fixture::new();
    f.write(&[
        (rel(Level::E, INDEX, '0', false), cell('E', INDEX, false)),
        (
            rel(Level::D, cell_index(50.1, 100.1, Level::D), '0', false),
            cell('D', cell_index(50.1, 100.1, Level::D), false),
        ),
    ]);
    let set = f.open();
    let t = set.cells_for(tile, detail);
    assert!(t.newly_bad.is_empty() && !t.capped);
    let exts: Vec<String> = t.cells.iter().map(|(p, _)| ext(p)).collect();
    assert_eq!(exts, ["D", "E"]);
}

#[test]
fn covered_tile_loads_no_coarser() {
    let (tile, detail) = find_tile(Level::E, in_e_cell);
    let f = Fixture::new();
    let d = cell_index(50.1, 100.1, Level::D);
    f.write(&[
        (rel(Level::E, INDEX, '0', false), cell('E', INDEX, false)),
        (rel(Level::D, d, '0', false), cell('D', d, false)),
    ]);
    let set = f.open();
    let t = set.cells_for(tile, detail);
    assert_eq!(t.cells.len(), 1);
    assert_eq!(ext(&t.cells[0].0), "E");
    assert_eq!(set.loads(), 1);
}

#[test]
fn subcells_without_base_load() {
    let (tile, detail) = find_tile(Level::E, in_e_cell);
    let f = Fixture::new();
    f.write(&[
        (rel(Level::E, INDEX, 'A', false), cell('E', INDEX, false)),
        (rel(Level::E, INDEX, 'B', false), cell('E', INDEX, false)),
    ]);
    let t = f.open().cells_for(tile, detail);
    let names: Vec<char> = t
        .cells
        .iter()
        .map(|(p, _)| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .chars()
                .next()
                .unwrap()
        })
        .collect();
    assert_eq!(names, ['A', 'B']);
}

#[test]
fn letter_gap_stops_later_letters() {
    let (tile, detail) = find_tile(Level::E, in_e_cell);
    let f = Fixture::new();
    f.write(&[
        (rel(Level::E, INDEX, 'A', false), cell('E', INDEX, false)),
        (rel(Level::E, INDEX, 'C', false), cell('E', INDEX, false)),
    ]);
    let t = f.open().cells_for(tile, detail);
    assert_eq!(t.cells.len(), 1);
}

#[test]
fn cap_64() {
    // A tile over the corner where four level A cells meet (20 N, 20 E).
    let mut found = None;
    'search: for z in 5..=9u8 {
        for detail in -5..=5i8 {
            if level_for_zoom(z, detail) != Level::A {
                continue;
            }
            let t = tile_at(z, 20.02, 20.02);
            if cells_meeting(&tile_bounds(t), Level::A).len() >= 3 {
                found = Some((t, detail));
                break 'search;
            }
        }
    }
    let (tile, detail) = found.expect("a tile over a corner at level A");
    let indices = cells_meeting(&tile_bounds(tile), Level::A);
    let mut files = Vec::new();
    let subs: Vec<char> = std::iter::once('0').chain('A'..='Z').collect();
    'outer: for &i in &indices {
        for &s in &subs {
            if files.len() == 70 {
                break 'outer;
            }
            files.push((rel(Level::A, i, s, false), cell('A', i, false)));
        }
    }
    assert_eq!(files.len(), 70);
    let f = Fixture::new();
    f.write(&files);
    let t = f.open().cells_for(tile, detail);
    assert_eq!(t.cells.len(), 64);
    assert!(t.capped);
}

#[test]
fn bad_cell_once_and_skipped() {
    let (tile, detail) = find_tile(Level::E, in_e_cell);
    let f = Fixture::new();
    f.write(&[
        (rel(Level::E, INDEX, '0', false), cell('E', INDEX, false)),
        (rel(Level::E, INDEX, 'A', false), b"garbage".to_vec()),
        (rel(Level::E, INDEX, 'B', false), cell('E', INDEX, false)),
    ]);
    let set = f.open();
    let t1 = set.cells_for(tile, detail);
    assert_eq!(t1.newly_bad.len(), 1);
    assert!(t1.newly_bad[0].0.to_string_lossy().contains('A'));
    assert_eq!(t1.cells.len(), 2);
    let loads = set.loads();
    let t2 = set.cells_for(tile, detail);
    assert!(t2.newly_bad.is_empty());
    assert_eq!(t2.cells.len(), 2);
    assert_eq!(set.loads(), loads);
    assert_eq!(set.bad_cells(), 1);
}

#[test]
fn vanished_cell_is_bad_once() {
    let (tile, detail) = find_tile(Level::E, in_e_cell);
    let f = Fixture::new();
    f.write(&[(rel(Level::E, INDEX, '0', false), cell('E', INDEX, false))]);
    let set = f.open();
    assert_eq!(set.cells_for(tile, detail).cells.len(), 1);
    let block = cell_rel_path(INDEX, Level::E, '0')
        .components()
        .next()
        .unwrap()
        .as_os_str()
        .to_owned();
    std::fs::remove_dir_all(f.root().join(block)).unwrap();
    // A new offset version forces a reload of the vanished file.
    set.set_offsets(HashMap::new());
    let t1 = set.cells_for(tile, detail);
    assert!(t1.cells.is_empty());
    assert_eq!(t1.newly_bad.len(), 1);
    let loads = set.loads();
    let t2 = set.cells_for(tile, detail);
    assert!(t2.newly_bad.is_empty());
    assert_eq!(set.loads(), loads);
}

#[test]
fn lower_case_folders_and_files_found() {
    let (tile, detail) = find_tile(Level::E, in_e_cell);
    let f = Fixture::new();
    f.write(&[(rel(Level::E, INDEX, '0', true), cell('E', INDEX, false))]);
    let t = f.open().cells_for(tile, detail);
    assert_eq!(t.cells.len(), 1);
}

fn first_buoy(t: &dhruva_charts::Cm93Tile) -> dhruva_core::LatLon {
    let c = &t.cells[0].1.cell;
    let ft = c.features.iter().find(|f| f.class == "BOYLAT").unwrap();
    let Geometry::Point(p) = ft.geometry else {
        panic!("not a point")
    };
    p
}

#[test]
fn offset_version_reloads() {
    let (tile, detail) = find_tile(Level::E, in_e_cell);
    let f = Fixture::new();
    f.write(&[(rel(Level::E, INDEX, '0', false), cell('E', INDEX, true))]);
    let set = f.open();
    let t0 = set.cells_for(tile, detail);
    let p0 = first_buoy(&t0);
    let v0 = set.offset_version();
    assert_eq!(set.loads(), 1);
    let key = t0.cells[0].1.cell.areas[0].key.clone();
    set.set_offsets(HashMap::from([(key, (100.0, 0.0))]));
    assert!(set.offset_version() > v0);
    let t1 = set.cells_for(tile, detail);
    assert_eq!(set.loads(), 2);
    let dlon = first_buoy(&t1).lon - p0.lon;
    // 100 m at latitude 50 is about 0.0014 degrees.
    assert!((0.0010..0.0018).contains(&dlon), "{dlon}");
}

#[test]
fn area_outline_from_loaded_area() {
    let (tile, detail) = find_tile(Level::E, in_e_cell);
    let f = Fixture::new();
    f.write(&[(rel(Level::E, INDEX, '0', false), cell('E', INDEX, true))]);
    let set = f.open();
    assert!(set.area_outline("nope", 0.0, 0.0).is_none());
    let t = set.cells_for(tile, detail);
    let area = t.cells[0].1.cell.areas[0].clone();
    assert!(set.area_outline("nope", 0.0, 0.0).is_none());
    assert_eq!(
        set.area_outline(&area.key, 0.0, 0.0),
        Some(area.ring_raw.clone())
    );
    let moved = set.area_outline(&area.key, 100.0, 0.0).unwrap();
    assert_ne!(moved, area.ring_raw);
    assert_eq!(moved.len(), area.ring_raw.len());
}

#[test]
fn covered_across_a_cell_seam_loads_no_coarser() {
    // Two E cells one above the other; the tile crosses their shared edge
    // (lat 50.3333), which falls inside a pixel row of the tile.
    let seam = 50.0 + 1.0 / 3.0;
    let (tile, detail) = find_tile(Level::E, |b| {
        let merc = |lat: f64| {
            let l = lat.to_radians();
            (1.0 - (l.tan() + 1.0 / l.cos()).ln() / std::f64::consts::PI) / 2.0
        };
        let (top, bottom) = (merc(b.north), merc(b.south));
        let px = (merc(seam) - top) / (bottom - top) * 256.0;
        inside(b, 50.0, 100.0, 50.0 + 2.0 / 3.0, 100.0 + 1.0 / 3.0)
            && b.south < seam
            && b.north > seam
            && (0.15..0.85).contains(&px.fract())
    });
    let upper = INDEX + 10_000;
    let f = Fixture::new();
    let d = cell_index(50.1, 100.1, Level::D);
    f.write(&[
        (rel(Level::E, INDEX, '0', false), cell('E', INDEX, false)),
        (rel(Level::E, upper, '0', false), cell('E', upper, false)),
        (rel(Level::D, d, '0', false), cell('D', d, false)),
    ]);
    let set = f.open();
    let t = set.cells_for(tile, detail);
    assert_eq!(t.cells.len(), 2);
    assert_eq!(set.loads(), 2, "the coarser D cell was opened");
}
