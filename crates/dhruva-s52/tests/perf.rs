// SPDX-License-Identifier: GPL-3.0-or-later

//! Timing on real charts: the densest tile of each cell builds fast enough
//! and a prepared cell opens fast enough. Run with `--release`:
//! `DHRUVA_TEST_ENC=<dir> cargo test --release -p dhruva-s52 --test perf -- --ignored`

use dhruva_core::{LatLon, TileId, lonlat_to_world_px};
use dhruva_s52::{
    DisplayCategory, LOGICAL_PX_PER_MM, Library, S52Settings, VectorRequest, build_draw_list,
};
use dhruva_s57::{Geometry, open_prepared};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Zoom of the dense tile.
const ZOOM: u8 = 15;
/// Most time one tile's draw list may take.
const BUILD_LIMIT: Duration = Duration::from_millis(50);
/// Most time opening an already prepared cell may take.
const OPEN_LIMIT: Duration = Duration::from_secs(2);
/// Builds timed per tile; the slowest counts.
const RUNS: usize = 5;
/// Candidate dense tiles timed per cell.
const CANDIDATES: usize = 5;

/// Every `.000` file under `dir`, at any depth, sorted.
fn base_cells(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("000")) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// The tile at zoom `z` that holds `p`.
fn tile_at(p: LatLon, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(p, z);
    TileId {
        z,
        x: (x / 256.0).floor() as u32,
        y: (y / 256.0).floor() as u32,
    }
}

/// The `n` tiles at `z` holding the most feature anchors, most first, each
/// with its count. A heuristic for the slowest tiles: each feature counts
/// once at the middle of its bounds and each sounding once, so a tile
/// crossed by large areas or long lines may build slower than its count
/// says. Timing several candidates makes up for that in part.
fn densest_tiles(features: &[dhruva_s57::Feature], z: u8, n: usize) -> Vec<(TileId, usize)> {
    let mut counts: HashMap<(u32, u32), usize> = HashMap::new();
    for f in features {
        let points: Vec<LatLon> = match &f.geometry {
            Geometry::Soundings(v) => v.iter().map(|(p, _)| *p).collect(),
            _ => vec![LatLon {
                lat: (f.bounds.south + f.bounds.north) / 2.0,
                lon: (f.bounds.west + f.bounds.east) / 2.0,
            }],
        };
        for p in points {
            let t = tile_at(p, z);
            *counts.entry((t.x, t.y)).or_default() += 1;
        }
    }
    let mut tiles: Vec<((u32, u32), usize)> = counts.into_iter().collect();
    tiles.sort_by_key(|&(k, v)| std::cmp::Reverse((v, k)));
    tiles
        .into_iter()
        .take(n)
        .map(|((x, y), count)| (TileId { z, x, y }, count))
        .collect()
}

/// The prepared copies (`.dpc`) in `dir`.
fn dpc_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "dpc"))
                .count()
        })
        .unwrap_or(0)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// For the densest z15 tiles of every cell under `DHRUVA_TEST_ENC` (the
/// top few by [`densest_tiles`]): `build_draw_list` takes < 50 ms (the
/// slowest of a few runs, in both display categories) and opening the
/// prepared cell takes < 2 s. The limits are checked in release builds
/// only.
#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn dense_harbour_tile_builds_fast() {
    let Ok(root) = std::env::var("DHRUVA_TEST_ENC") else {
        panic!("set DHRUVA_TEST_ENC to a folder of ENC cells");
    };
    // Debug builds are many times slower: they print the times only.
    let timed = !cfg!(debug_assertions);
    if !timed {
        eprintln!("debug build: times are printed, not checked; run with --release");
    }
    let lib = Library::builtin();
    let cells = base_cells(Path::new(&root));
    assert!(!cells.is_empty(), "no .000 file under {root}");
    let cache = tempfile::tempdir().unwrap();
    let mut failures = Vec::new();
    for path in &cells {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        // First open reads the S-57 file and writes the prepared copy.
        let before = dpc_files(cache.path());
        let start = Instant::now();
        open_prepared(path, cache.path()).unwrap();
        let first_open = start.elapsed();
        // Without it the next open would read the S-57 file again, and
        // not time what it claims to.
        assert_eq!(
            dpc_files(cache.path()),
            before + 1,
            "{name}: no prepared copy was written in {}",
            cache.path().display()
        );
        // Opening the prepared copy is what the app does on later starts.
        let start = Instant::now();
        let cell = open_prepared(path, cache.path()).unwrap();
        let open = start.elapsed();
        println!(
            "{name}: {} features, first open {:.0} ms, prepared open {:.1} ms",
            cell.cell.features.len(),
            ms(first_open),
            ms(open),
        );
        if open >= OPEN_LIMIT {
            failures.push(format!("{name}: prepared open took {:.0} ms", ms(open)));
        }
        for (tile, anchors) in densest_tiles(&cell.cell.features, ZOOM, CANDIDATES) {
            for category in [DisplayCategory::Standard, DisplayCategory::Other] {
                let req = VectorRequest {
                    tile,
                    settings: S52Settings {
                        category,
                        ..S52Settings::default()
                    },
                    px_per_mm: LOGICAL_PX_PER_MM,
                    clip_out: Vec::new(),
                    cell_scales: Vec::new(),
                };
                let mut times = Vec::with_capacity(RUNS);
                let mut items = 0;
                for _ in 0..RUNS {
                    let start = Instant::now();
                    let list = std::hint::black_box(build_draw_list(&[&cell], &req, lib));
                    times.push(start.elapsed());
                    items = list.items.len();
                }
                times.sort();
                let slowest = *times.last().unwrap();
                println!(
                    "  z{ZOOM} {}/{} ({anchors} anchors) {category:?}: {items} items, \
                     build median {:.1} ms, slowest {:.1} ms",
                    tile.x,
                    tile.y,
                    ms(times[RUNS / 2]),
                    ms(slowest),
                );
                if slowest >= BUILD_LIMIT {
                    failures.push(format!(
                        "{name} {}/{} {category:?}: build took {:.1} ms",
                        tile.x,
                        tile.y,
                        ms(slowest)
                    ));
                }
            }
        }
    }
    if timed {
        assert!(failures.is_empty(), "too slow: {failures:#?}");
    }
}
