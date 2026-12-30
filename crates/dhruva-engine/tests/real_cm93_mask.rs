// SPDX-License-Identifier: GPL-3.0-or-later

//! How long `chart-query` takes over a real CM93 set for a long coastal
//! passage. Not run by default; it prints, and asserts little.
//!
//! `DHRUVA_TEST_CM93=<root> cargo test --release -p dhruva-engine \
//!  --test real_cm93_mask -- --ignored --nocapture --test-threads 1`

use dhruva_charts::{BuiltinBasemap, ChartSource, Cm93Set, PREPARED_CACHE_BYTES, PreparedCache};
use dhruva_core::{Bounds, LatLon, TileId, tile_bounds};
use dhruva_engine::plugins::chart_query::{CellRef, ChartData, ChartQuery, Limits, cm93_rank};
use dhruva_plugin_protocol::{
    ChartOptions, ChartSegment, HostError, LatLon as PLatLon, MaskArea, SafetyGrid,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const FROM: (f64, f64) = (18.9075, 72.848_83);
const TO: (f64, f64) = (16.568, 73.32);
const OPTS: ChartOptions = ChartOptions {
    min_depth_m: 5.0,
    clearance_m: 185.2,
};
const CELL: f64 = 0.05;

struct Real {
    set: Cm93Set,
    base: BuiltinBasemap,
    _tmp: tempfile::TempDir,
}

impl ChartData for Real {
    fn generation(&self) -> u64 {
        1
    }
    fn cells_in(&self, _b: &Bounds) -> Vec<CellRef> {
        Vec::new()
    }
    fn cells_for_tile(&self, id: TileId) -> Vec<CellRef> {
        self.set
            .finest_cells_for(id)
            .cells
            .into_iter()
            .map(|(level, path, cell)| CellRef {
                name: path.display().to_string(),
                rank: cm93_rank(level),
                cell,
            })
            .collect()
    }
    fn base_land(&self, b: &Bounds) -> Vec<Vec<Vec<LatLon>>> {
        self.base.land_in(b)
    }
    fn safety_depth_m(&self) -> f64 {
        5.0
    }
}

fn service() -> Option<ChartQuery> {
    let Some(root) = std::env::var("DHRUVA_TEST_CM93")
        .ok()
        .filter(|v| !v.is_empty())
    else {
        eprintln!("DHRUVA_TEST_CM93 is not set: skipped");
        return None;
    };
    let root = PathBuf::from(root);
    let tmp = tempfile::tempdir().expect("a folder");
    let stop = root.parent().unwrap_or(&root).to_path_buf();
    let dict = dhruva_cm93::Dictionary::find(&root, &stop).expect("a dictionary");
    let cache = PreparedCache::new(tmp.path().join("cells"), PREPARED_CACHE_BYTES);
    let set = Cm93Set::open(&root, &dict, &cache).expect("the set opens");
    let real = Real {
        set,
        base: dhruva_charts::builtin_basemap::open(tmp.path()).expect("the base map"),
        _tmp: tmp,
    };
    // The time limit of a call is the real one; the CPU budget is not
    // under test.
    let limits = Limits {
        budget_burst_ms: 1e12,
        ..Limits::default()
    };
    Some(ChartQuery::with_limits(Arc::new(real), limits))
}

/// `(south, west, rows, columns)` of the mask the routing plugin 0.2.4
/// asks for: the passage with a margin as wide as it is long.
fn asked() -> (f64, f64, u32, u32) {
    let ext = FROM.0 - TO.0;
    let cos = ((FROM.0 + TO.0) / 2.0).to_radians().cos();
    let (s, n) = (TO.0 - ext, FROM.0 + ext);
    let (w, e) = (FROM.1 - ext / cos, TO.1 + ext / cos);
    let count = |x: f64| (x / CELL).ceil() as u32;
    (s, w, count(n - s), count(e - w))
}

fn area(s: f64, w: f64, rows: u32, cols: u32) -> MaskArea {
    MaskArea {
        south_deg: s,
        west_deg: w,
        north_deg: s + (f64::from(rows) - 0.25) * CELL,
        east_deg: w + (f64::from(cols) - 0.25) * CELL,
    }
}

fn counts(g: &SafetyGrid) -> [u32; 4] {
    let mut n = [0; 4];
    for i in 0..(g.rows * g.columns) as usize {
        n[usize::from((g.cells[i / 4] >> ((i % 4) * 2)) & 3)] += 1;
    }
    n
}

#[test]
#[ignore = "needs DHRUVA_TEST_CM93"]
fn whole_mask_in_one_call() {
    let Some(q) = service() else { return };
    let (s, w, rows, cols) = asked();
    println!("{rows} rows x {cols} columns");
    for i in 0..5 {
        let (t, b) = (Instant::now(), q.tiles_built());
        let r = q.safety_mask(&area(s, w, rows, cols), CELL, &OPTS);
        println!(
            "try {i}: {:?} in {:.1?}, {} tiles built, {} held, {} MB",
            r.as_ref().map(counts),
            t.elapsed(),
            q.tiles_built() - b,
            q.tiles_held(),
            q.tile_bytes() >> 20,
        );
        if r.is_ok() {
            break;
        }
    }
}

#[test]
#[ignore = "needs DHRUVA_TEST_CM93"]
fn mask_in_blocks_of_a_degree() {
    let Some(q) = service() else { return };
    let (s, w, rows, cols) = asked();
    let mid = |v: f64| FROM.1 + (FROM.0 - v) / (FROM.0 - TO.0) * (TO.1 - FROM.1);
    let mut blocks = Vec::new();
    for r in (0..rows).step_by(20) {
        for c in (0..cols).step_by(20) {
            let (bs, bw) = (s + f64::from(r) * CELL, w + f64::from(c) * CELL);
            // how far its middle is from the straight passage, degrees
            let lat = (bs + 0.5).clamp(TO.0, FROM.0);
            let off = (bs + 0.5 - lat).hypot(bw + 0.5 - mid(lat));
            blocks.push((off, bs, bw, 20.min(rows - r), 20.min(cols - c)));
        }
    }
    blocks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let start = Instant::now();
    for (off, bs, bw, r, c) in blocks {
        let (t, b) = (Instant::now(), q.tiles_built());
        let mut busy = 0;
        let n = loop {
            match q.safety_mask(&area(bs, bw, r, c), CELL, &OPTS) {
                Ok(g) => break counts(&g),
                Err(HostError::Busy) if busy < 5 => busy += 1,
                Err(e) => {
                    println!("  gave up: {e:?}");
                    break [0; 4];
                }
            }
        };
        println!(
            "{off:.1} deg off, {bs:.2} {bw:.2}: {n:?} busy {busy} in {:.1?}, {} tiles; {:.0?} so far",
            t.elapsed(),
            q.tiles_built() - b,
            start.elapsed(),
        );
    }
    println!("all: {:.1?}, {} tiles", start.elapsed(), q.tiles_built());
}

#[test]
#[ignore = "needs DHRUVA_TEST_CM93"]
fn legs_along_the_coast() {
    let Some(q) = service() else { return };
    let p = |lat_deg, lon_deg| PLatLon { lat_deg, lon_deg };
    let leg = |a: PLatLon, b: PLatLon| ChartSegment { from: a, to: b };
    let here = p(FROM.0, FROM.1);
    let there = p(TO.0, TO.1);
    for (what, at) in [("from", here), ("to", there)] {
        for (min_depth_m, clearance_m) in [(0.0, 0.0), (5.0, 0.0), (5.0, 185.2)] {
            let o = ChartOptions {
                min_depth_m,
                clearance_m,
            };
            println!(
                "{what}, {min_depth_m} m deep, {clearance_m} m off: {:?}",
                q.check_segments(&[leg(at, at)], &o).map(|r| r[0].class)
            );
        }
    }
    // Fans of 70 short legs, every 0.02 degrees down the coast, 0.1 to 0.5
    // degrees off the straight line: what a search asks.
    let mut slowest = Duration::ZERO;
    for off in [0.1, 0.25, 0.5] {
        let (t, b, mut legs, mut busy) = (Instant::now(), q.tiles_built(), 0, 0);
        for i in 0..117 {
            let lat = FROM.0 - f64::from(i) * 0.02;
            let at = p(lat, FROM.1 + f64::from(i) * 0.004 - off);
            let fan: Vec<_> = (0..70)
                .map(|k| {
                    let a = f64::from(k) * 5.0_f64.to_radians();
                    leg(at, p(lat + 0.02 * a.cos(), at.lon_deg + 0.02 * a.sin()))
                })
                .collect();
            let t = Instant::now();
            match q.check_segments(&fan, &OPTS) {
                Ok(r) => legs += r.len(),
                Err(_) => busy += 1,
            }
            slowest = slowest.max(t.elapsed());
        }
        println!(
            "{off} deg off: {legs} legs, {busy} busy, {:.1?}, {} tiles; slowest call {slowest:.1?}",
            t.elapsed(),
            q.tiles_built() - b,
        );
    }
}

#[test]
#[ignore = "needs DHRUVA_TEST_CM93"]
fn time_of_one_tile() {
    let Some(q) = service() else { return };
    let id = TileId {
        z: 12,
        x: 2876,
        y: 1830,
    };
    println!("tile {:?}", tile_bounds(id));
    let b = tile_bounds(id);
    let at = PLatLon {
        lat_deg: (b.south + b.north) / 2.0,
        lon_deg: (b.west + b.east) / 2.0,
    };
    for _ in 0..3 {
        let (t, n) = (Instant::now(), q.tiles_built());
        let r = q.check_segments(&[ChartSegment { from: at, to: at }], &OPTS);
        println!("{r:?} {:.1?} {} tiles", t.elapsed(), q.tiles_built() - n);
    }
}
