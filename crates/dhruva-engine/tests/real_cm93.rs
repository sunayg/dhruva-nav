// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine on a real CM93 set. Not run by default.
//!
//! `DHRUVA_TEST_CM93=<root> cargo test --release -p dhruva-engine \
//!  --test real_cm93 -- --ignored --nocapture`
//! `<root>` is the folder holding the eight-digit block folders and the
//! dictionaries. The set is only linked into a temporary chart folder,
//! never copied or written. `corner_image` writes `target/cm93_corner.png`
//! (git-ignored) for a person to look at.

use std::path::{Path, PathBuf};
use std::time::Duration;

use dhruva_charts::{Cm93Set, PREPARED_CACHE_BYTES, PreparedCache};
use dhruva_cm93::{Level, cell_origin, level_for_zoom};
use dhruva_core::{ColourMode, LatLon, TileId, lonlat_to_world_px};
use dhruva_engine::{Engine, EngineConfig};
use dhruva_s52::{DrawList, LOGICAL_PX_PER_MM, Library, paint};
use tempfile::TempDir;

fn root() -> Option<PathBuf> {
    match std::env::var("DHRUVA_TEST_CM93") {
        Ok(v) if !v.is_empty() => Some(PathBuf::from(v)),
        _ => {
            eprintln!("DHRUVA_TEST_CM93 is not set: skipped");
            None
        }
    }
}

/// An engine whose only chart folder holds a symlink to the set.
fn open(root: &Path) -> (TempDir, Engine) {
    let dir = TempDir::new().unwrap();
    let charts = dir.path().join("charts");
    std::fs::create_dir_all(&charts).unwrap();
    let name = root.file_name().expect("a folder name");
    std::os::unix::fs::symlink(root, charts.join(name)).unwrap();
    let e = Engine::open(EngineConfig {
        data_dir: dir.path().join("data"),
        chart_dirs: vec![],
        clock: None,
        no_tick_thread: true,
        prepared_cache_bytes: None,
        no_tides: true,
    })
    .unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(600)));
    let errs = e.set_chart_dirs(vec![charts]);
    assert!(errs.is_empty(), "{errs:?}");
    for (p, m) in e.chart_errors() {
        eprintln!("chart error {}: {m}", p.display());
    }
    (dir, e)
}

fn sorted_dirs(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    v
}

fn blocks(root: &Path) -> Vec<PathBuf> {
    sorted_dirs(root)
        .into_iter()
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            n.len() == 8 && n.bytes().all(|b| b.is_ascii_digit())
        })
        .collect()
}

/// Cell indices of `block/<level>` (any case of the folder), sorted by name.
fn cell_indices(block: &Path, level: Level) -> Vec<u32> {
    let mut out = Vec::new();
    for l in sorted_dirs(block) {
        let n = l.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if n.len() != 1 || !n.eq_ignore_ascii_case(&level.letter().to_string()) {
            continue;
        }
        let mut names: Vec<_> = std::fs::read_dir(&l)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for f in names {
            let b = f.as_bytes();
            if b.len() >= 10 && b[1..8].iter().all(u8::is_ascii_digit) && b[8] == b'.' {
                let lat: u32 = format!("0{}", &f[1..4]).parse().unwrap_or(0);
                let lon: u32 = f[4..8].parse().unwrap_or(0);
                out.push(lat * 10_000 + lon);
            }
        }
    }
    out
}

/// The tile at `z` holding `p`.
fn tile_at(p: LatLon, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(p, z);
    TileId {
        z,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    }
}

/// The lowest zoom the level is drawn at, at the default detail.
fn zoom_of(level: Level) -> Option<u8> {
    (0..=20u8).find(|&z| level_for_zoom(z, 0) == level)
}

fn centre(index: u32, level: Level) -> LatLon {
    let (lat, lon) = cell_origin(index, level);
    let half = f64::from(level.dval()) / 6.0;
    let lon = lon + half;
    LatLon {
        lat: (lat + half).clamp(-80.0, 79.99),
        // Keep the longitude on the map: a wide cell can reach past 180.
        lon: if lon >= 180.0 { lon - 360.0 } else { lon },
    }
}

/// A small fixed-seed generator, so runs repeat.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
    fn unit(&mut self) -> f64 {
        (self.next() % 1_000_000) as f64 / 1_000_000.0
    }
}

#[test]
#[ignore = "needs DHRUVA_TEST_CM93"]
fn tile_per_level() {
    let Some(root) = root() else { return };
    let (_dir, e) = open(&root);
    let blocks = blocks(&root);
    assert!(!blocks.is_empty());
    let mut checked = 0;
    for level in Level::ALL {
        // The first block that has the level (the first block, when it does).
        let Some((block, indices)) = blocks
            .iter()
            .map(|b| (b, cell_indices(b, level)))
            .find(|(_, v)| !v.is_empty())
        else {
            eprintln!("level {}: no cells in the set", level.letter());
            continue;
        };
        let Some(z) = zoom_of(level) else {
            eprintln!("level {}: no zoom draws it", level.letter());
            continue;
        };
        let t = tile_at(centre(indices[0], level), z);
        let bytes = e
            .vector_tile(t.z, t.x, t.y, LOGICAL_PX_PER_MM)
            .unwrap()
            .unwrap_or_else(|| panic!("level {} tile {t:?} draws nothing", level.letter()));
        let list = DrawList::decode(&bytes).unwrap();
        eprintln!(
            "level {} block {} z{z} tile {}/{}/{}: {} items, {} bytes",
            level.letter(),
            block.file_name().unwrap().to_string_lossy(),
            t.z,
            t.x,
            t.y,
            list.items.len(),
            bytes.len()
        );
        assert!(!list.items.is_empty(), "level {} is empty", level.letter());
        checked += 1;
    }
    assert!(checked > 0);
}

#[test]
#[ignore = "needs DHRUVA_TEST_CM93"]
fn most_cells_and_bytes_per_zoom() {
    let Some(root) = root() else { return };
    // The set itself: counts need the cells, which the engine does not show.
    let tmp = TempDir::new().unwrap();
    let cache = PreparedCache::new(tmp.path().join("dpc"), PREPARED_CACHE_BYTES);
    let set = Cm93Set::open(&root, &root, &cache).expect("the set opens");
    // Ocean edge: points in random E cells. E cells exist where there is
    // coast and shallow water, so their centres sit near the sea's edge.
    let mut pool = Vec::new();
    for b in blocks(&root) {
        pool.extend(cell_indices(&b, Level::E));
    }
    assert!(!pool.is_empty(), "no E cells to pick from");
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let points: Vec<LatLon> = (0..50)
        .map(|_| {
            let idx = pool[(rng.next() as usize) % pool.len()];
            let (lat, lon) = cell_origin(idx, Level::E);
            LatLon {
                lat: lat + rng.unit() / 3.0,
                lon: lon + rng.unit() / 3.0,
            }
        })
        .collect();
    eprintln!("zoom  max_cells  max_estimated_bytes  capped  bad");
    for z in 3..=18u8 {
        let (mut max_cells, mut max_bytes, mut capped, mut bad) = (0, 0, 0, 0);
        for p in &points {
            let got = set.cells_for(tile_at(*p, z), 0);
            max_cells = max_cells.max(got.cells.len());
            max_bytes = max_bytes.max(
                got.cells
                    .iter()
                    .map(|(_, c)| c.estimated_bytes())
                    .sum::<usize>(),
            );
            capped += usize::from(got.capped);
            bad += got.newly_bad.len();
        }
        eprintln!("{z:>4}  {max_cells:>9}  {max_bytes:>19}  {capped:>6}  {bad:>3}");
    }
}

#[test]
#[ignore = "needs DHRUVA_TEST_CM93"]
fn corner_image() {
    let Some(root) = root() else { return };
    let (_dir, e) = open(&root);
    let z = zoom_of(Level::E).expect("a zoom draws E");
    let mut pool = Vec::new();
    for b in blocks(&root) {
        pool.extend(cell_indices(&b, Level::E));
    }
    // A tile at a cell's south-west corner has cell borders in it. Take the
    // first corner that draws.
    for idx in pool.iter().take(40) {
        let (lat, lon) = cell_origin(*idx, Level::E);
        let t = tile_at(LatLon { lat, lon }, z);
        let Some(bytes) = e.vector_tile(t.z, t.x, t.y, LOGICAL_PX_PER_MM).unwrap() else {
            continue;
        };
        let list = DrawList::decode(&bytes).unwrap();
        let mut canvas = tiny_skia::Pixmap::new(256, 256).unwrap();
        canvas.fill(tiny_skia::Color::WHITE);
        paint(
            &list,
            Library::builtin(),
            ColourMode::Day,
            LOGICAL_PX_PER_MM,
            &mut canvas,
        );
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/cm93_corner.png");
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        let img = image::RgbaImage::from_raw(256, 256, canvas.data().to_vec()).unwrap();
        img.save(&out).unwrap();
        eprintln!(
            "corner at {lat:.4}, {lon:.4}: tile {}/{}/{}, {} items -> {}",
            t.z,
            t.x,
            t.y,
            list.items.len(),
            out.canonicalize().unwrap().display()
        );
        return;
    }
    panic!("none of the first E-cell corners drew a tile");
}
