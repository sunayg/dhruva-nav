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
        storage_limited: false,
        plugin_launcher: None,
        plugins_disabled: false,
        plugin_copies: false,
        plugin_hooks: Default::default(),
        own_gps_portable: false,
        library_dirs: vec![],
        may_be_empty_dirs: vec![],
        free_bytes_for_tests: None,
        download_http_for_tests: false,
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

/// Paint the `n` x `n` tiles around the tile `centre` into one Day image.
fn grid_image(e: &Engine, centre: TileId, n: u32, out: &Path) -> usize {
    let mut canvas = tiny_skia::Pixmap::new(256 * n, 256 * n).unwrap();
    canvas.fill(tiny_skia::Color::WHITE);
    let mut items = 0;
    for dy in 0..n {
        for dx in 0..n {
            let (x, y) = (
                (centre.x + dx).saturating_sub(n / 2),
                (centre.y + dy).saturating_sub(n / 2),
            );
            let Some(bytes) = e.vector_tile(centre.z, x, y, LOGICAL_PX_PER_MM).unwrap() else {
                continue;
            };
            let list = DrawList::decode(&bytes).unwrap();
            items += list.items.len();
            let mut t = tiny_skia::Pixmap::new(256, 256).unwrap();
            t.fill(tiny_skia::Color::WHITE);
            paint(
                &list,
                Library::builtin(),
                ColourMode::Day,
                LOGICAL_PX_PER_MM,
                &mut t,
            );
            canvas.draw_pixmap(
                (dx * 256) as i32,
                (dy * 256) as i32,
                t.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                tiny_skia::Transform::identity(),
                None,
            );
        }
    }
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    image::RgbaImage::from_raw(256 * n, 256 * n, canvas.data().to_vec())
        .unwrap()
        .save(out)
        .unwrap();
    items
}

/// Land, depth areas and coast lines around `at`, by tapping it.
fn coast_score(e: &Engine, at: LatLon, z: u8) -> usize {
    let Ok(o) = e.objects_at(at, f64::from(z), 200.0, LOGICAL_PX_PER_MM) else {
        return 0;
    };
    ["LNDARE", "DEPARE", "COALNE", "SOUNDG"]
        .iter()
        .filter(|c| o.objects.iter().any(|ob| ob.class == **c))
        .count()
}

#[test]
#[ignore = "needs DHRUVA_TEST_CM93"]
fn corner_image() {
    use dhruva_core::Bounds;
    let Some(root) = root() else { return };
    let (_dir, e) = open(&root);
    let z_e = zoom_of(Level::E).expect("a zoom draws E");
    let z_d = zoom_of(Level::D).expect("a zoom draws D");
    let mut pool = Vec::new();
    for b in blocks(&root) {
        pool.extend(cell_indices(&b, Level::E));
    }
    let have: std::collections::HashSet<u32> = pool.iter().copied().collect();
    // Corners where four E cells meet, away from the poles' ice.
    let mut corners: Vec<(u32, LatLon)> = pool
        .iter()
        .filter_map(|&idx| {
            let (lat, lon) = cell_origin(idx, Level::E);
            let eps = 0.0005;
            let around = dhruva_cm93::cells_meeting(
                &Bounds {
                    south: lat - eps,
                    west: lon - eps,
                    north: lat + eps,
                    east: lon + eps,
                },
                Level::E,
            );
            (lat.abs() < 60.0 && around.len() == 4 && around.iter().all(|i| have.contains(i)))
                .then_some((idx, LatLon { lat, lon }))
        })
        .collect();
    assert!(!corners.is_empty(), "no corner with four E cells");
    // Fixed-seed sample, so the pick repeats.
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut best: Option<(usize, LatLon)> = None;
    for _ in 0..150 {
        let i = (rng.next() as usize) % corners.len();
        let (_, p) = corners.swap_remove(i);
        let t = tile_at(p, z_e);
        let score = coast_score(&e, p, z_e);
        eprintln!(
            "candidate {:.4}, {:.4} tile {}/{}/{} score {score}",
            p.lat, p.lon, t.z, t.x, t.y
        );
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, p));
        }
        if score == 4 || corners.is_empty() {
            break;
        }
    }
    let (score, p) = best.unwrap();
    let t = tile_at(p, z_e);
    let out_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let e_png = out_dir.join("cm93_corner_e.png");
    let items = grid_image(&e, t, 3, &e_png);
    eprintln!(
        "E corner at {:.4}, {:.4} (score {score}/4): tiles around {}/{}/{}, {items} items -> {}",
        p.lat,
        p.lon,
        t.z,
        t.x,
        t.y,
        e_png.canonicalize().unwrap().display()
    );
    let td = tile_at(p, z_d);
    let d_png = out_dir.join("cm93_coast_d.png");
    let items = grid_image(&e, td, 3, &d_png);
    eprintln!(
        "D view: tiles around {}/{}/{}, {items} items -> {}",
        td.z,
        td.x,
        td.y,
        d_png.canonicalize().unwrap().display()
    );
}
