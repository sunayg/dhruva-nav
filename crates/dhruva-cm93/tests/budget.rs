// SPDX-License-Identifier: GPL-3.0-or-later

//! A cell may only give out so many points and so many coverage areas. A
//! cell past either limit is bad (`Corrupt`), so it is skipped and named.

#[path = "support/cm93_writer.rs"]
mod cm93_writer;

use cm93_writer::CellWriter;
use dhruva_cm93::{
    Cm93Error, Dictionary, Level, MAX_AREA_POINTS_PER_CELL, MAX_AREA_TESTS_PER_CELL,
    MAX_AREAS_PER_CELL, MAX_POINTS_PER_CELL, ReadContext, read_cell,
};
use dhruva_s57::S57Cell;
use std::path::Path;

const M_COVR: u8 = 1;
const DEPARE: u8 = 3;
const SOUNDG: u8 = 10;

/// Level E cell at lat 50, lon 100.
const INDEX: u32 = 4_200_300;

fn le(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn refs(r: &[u16]) -> Vec<u8> {
    let mut v = vec![r.len() as u16];
    v.extend_from_slice(r);
    le(&v)
}

fn read(w: &CellWriter) -> Result<S57Cell, Cm93Error> {
    let d =
        Dictionary::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/dict")).unwrap();
    let none = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &d,
        level: Level::E,
        cell_index: INDEX,
        subcell: 'A',
        set_id: "set",
        offsets: &none,
    };
    read_cell(&w.raw(), &ctx).map(|c| c.cell)
}

fn is_corrupt(r: &Result<S57Cell, Cm93Error>) -> bool {
    matches!(r, Err(Cm93Error::Corrupt(_)))
}

/// One line whose only edge, 65,535 points long, is referenced `k` times.
fn long_line(k: usize) -> CellWriter {
    let mut w = CellWriter::new('E', INDEX as i32);
    let pts: Vec<(u16, u16)> = (0..65535u32).map(|i| (i as u16, (i / 2) as u16)).collect();
    let e = w.edge(&pts);
    w.object(DEPARE, 2, &refs(&vec![e; k]), &[]);
    w
}

#[test]
fn a_cell_just_under_the_point_budget_reads() {
    let k = MAX_POINTS_PER_CELL / 65535;
    let c = read(&long_line(k)).expect("a cell under the budget reads");
    assert_eq!(c.features.len(), 1);
    // One edge more is over the budget.
    assert!(is_corrupt(&read(&long_line(k + 1))));
}

/// `n` coverage areas, all the same closed square (one shared edge).
fn areas(n: usize) -> CellWriter {
    let mut w = CellWriter::new('E', INDEX as i32);
    let e = w.edge(&[
        (1000, 1000),
        (1000, 9000),
        (9000, 9000),
        (9000, 1000),
        (1000, 1000),
    ]);
    for _ in 0..n {
        w.object(M_COVR, 4, &refs(&[e]), &[]);
    }
    w
}

#[test]
fn too_many_coverage_areas_is_corrupt() {
    let c = read(&areas(MAX_AREAS_PER_CELL)).expect("the most areas read");
    assert_eq!(c.areas.len(), MAX_AREAS_PER_CELL);
    assert!(is_corrupt(&read(&areas(MAX_AREAS_PER_CELL + 1))));
}

/// `n` coverage areas side by side, each a closed ring of 25,000 points
/// (a zigzag bottom edge), stacked so they never overlap.
fn big_areas(w: &mut CellWriter, n: u16) {
    for k in 0..n {
        let y0 = k * 2000;
        let mut pts: Vec<(u16, u16)> = (0..24_997u16).map(|i| (i, y0 + (i % 2) * 5)).collect();
        pts.push((24_996, y0 + 1000));
        pts.push((0, y0 + 1000));
        pts.push(pts[0]);
        assert_eq!(pts.len(), 25_000);
        let e = w.edge(&pts);
        w.object(M_COVR, 4, &refs(&[e]), &[]);
    }
}

#[test]
fn too_many_coverage_points_is_corrupt() {
    let n = MAX_AREA_POINTS_PER_CELL / 25_000 + 1;
    let mut w = CellWriter::new('E', INDEX as i32);
    big_areas(&mut w, n as u16);
    assert!(is_corrupt(&read(&w)));
}

#[test]
fn too_many_area_tests_is_corrupt() {
    // The most coverage points, then soundings outside every area: each
    // sounding scans every ring in full.
    let n = MAX_AREA_POINTS_PER_CELL / 25_000;
    let mut w = CellWriter::new('E', INDEX as i32);
    big_areas(&mut w, n as u16);
    let soundings = MAX_AREA_TESTS_PER_CELL / (n * 25_000) + 1;
    let pts: Vec<(u16, u16, u16)> = vec![(60_000, 60_000, 5); soundings];
    let r = w.record3d(&pts);
    w.object(SOUNDG, 8, &le(&[r]), &[]);
    assert!(is_corrupt(&read(&w)));
}
