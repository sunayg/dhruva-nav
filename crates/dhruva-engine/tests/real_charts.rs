// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless look at real ENC cells: PNG tiles before and after updates, and
//! at a cell edge. Not run by default.
//!
//! `DHRUVA_TEST_ENC=<dir> cargo test -p dhruva-engine --test real_charts \
//!  -- --ignored`
//! The PNGs are for a person to look at: they go to `DHRUVA_TEST_OUT`
//! (outside the repository) when it is set, else to a temp folder that is
//! deleted afterwards.

use std::path::{Path, PathBuf};
use std::time::Duration;

use dhruva_core::{ColourMode, LatLon, lonlat_to_world_px};
use dhruva_engine::{Engine, EngineConfig};

fn copy_dir(from: &Path, to: &Path, only_base: bool) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
        if only_base && ext != "000" {
            continue;
        }
        std::fs::copy(&p, to.join(p.file_name().unwrap())).unwrap();
    }
}

fn open(data: &Path, charts: &Path) -> Engine {
    let e = Engine::open(EngineConfig::new(
        data.to_path_buf(),
        vec![charts.to_path_buf()],
    ))
    .unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(60)));
    for (p, m) in e.chart_errors() {
        eprintln!("chart error {}: {m}", p.display());
    }
    e
}

/// `DHRUVA_TEST_OUT`, or a temp folder kept alive by the returned guard.
fn out_dir() -> (PathBuf, Option<tempfile::TempDir>) {
    match std::env::var_os("DHRUVA_TEST_OUT") {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            (dir, None)
        }
        None => {
            let tmp = tempfile::tempdir().unwrap();
            (tmp.path().to_path_buf(), Some(tmp))
        }
    }
}

/// A whole PNG file, not an empty or broken answer.
fn assert_png(bytes: &[u8], what: &str) {
    assert!(
        bytes.len() > 8 && bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "{what}: not a PNG ({} bytes)",
        bytes.len()
    );
}

fn tile_of(lat: f64, lon: f64, z: u8) -> (u32, u32) {
    let (x, y) = lonlat_to_world_px(LatLon { lat, lon }, z);
    ((x / 256.0) as u32, (y / 256.0) as u32)
}

#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn render_cell_before_and_after_updates() {
    let enc = PathBuf::from(std::env::var("DHRUVA_TEST_ENC").expect("DHRUVA_TEST_ENC"));
    let (out, _keep) = out_dir();
    let cell = enc.join("US5NY1BE/ENC_ROOT/US5NY1BE");
    let tmp = tempfile::tempdir().unwrap();
    copy_dir(&cell, &tmp.path().join("base"), true);
    copy_dir(&cell, &tmp.path().join("full"), false);
    let base = open(&tmp.path().join("d1"), &tmp.path().join("base"));
    let full = open(&tmp.path().join("d2"), &tmp.path().join("full"));
    // Every update of the cell applied: nothing listed as out of date.
    assert!(full.chart_errors().is_empty(), "{:?}", full.chart_errors());
    let info = full
        .charts()
        .into_iter()
        .find(|c| c.name.contains("US5NY1BE"))
        .expect("cell listed");
    let b = info.bounds;
    eprintln!("bounds {b:?} scale {}", info.scale);
    let z = 14;
    let mid = (b.south + b.north) / 2.0;
    let tiles = [
        ("centre", tile_of(mid, (b.west + b.east) / 2.0, z)),
        ("west_edge", tile_of(mid, b.west, z)),
        ("east_edge", tile_of(mid, b.east, z)),
        ("south_edge", tile_of(b.south, (b.west + b.east) / 2.0, z)),
    ];
    for (name, (x, y)) in tiles {
        let a = base
            .render_tile_with_vectors(z, x, y, ColourMode::Day, 4.0)
            .unwrap();
        let c = full
            .render_tile_with_vectors(z, x, y, ColourMode::Day, 4.0)
            .unwrap();
        assert_png(&a, &format!("{name} base"));
        assert_png(&c, &format!("{name} updated"));
        std::fs::write(out.join(format!("{name}_{z}_{x}_{y}_base.png")), &a).unwrap();
        std::fs::write(out.join(format!("{name}_{z}_{x}_{y}_updated.png")), &c).unwrap();
        eprintln!("{name} {z}/{x}/{y}: base == updated: {}", a == c);
    }
}

#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn find_tiles_the_updates_change() {
    let enc = PathBuf::from(std::env::var("DHRUVA_TEST_ENC").expect("DHRUVA_TEST_ENC"));
    let (out, _keep) = out_dir();
    let cell = enc.join("US5NY1BE/ENC_ROOT/US5NY1BE");
    let tmp = tempfile::tempdir().unwrap();
    copy_dir(&cell, &tmp.path().join("base"), true);
    copy_dir(&cell, &tmp.path().join("full"), false);
    let base = open(&tmp.path().join("d1"), &tmp.path().join("base"));
    let full = open(&tmp.path().join("d2"), &tmp.path().join("full"));
    let b = full
        .charts()
        .into_iter()
        .find(|c| c.name.contains("US5NY1BE"))
        .expect("cell listed")
        .bounds;
    let mut changed_total = 0;
    for z in [14u8, 15] {
        let (x0, y1) = tile_of(b.south, b.west, z);
        let (x1, y0) = tile_of(b.north, b.east, z);
        let mut shown = 0;
        let mut changed = 0;
        for x in x0..=x1 {
            for y in y0..=y1 {
                let a = base
                    .render_tile_with_vectors(z, x, y, ColourMode::Day, 4.0)
                    .unwrap();
                let c = full
                    .render_tile_with_vectors(z, x, y, ColourMode::Day, 4.0)
                    .unwrap();
                if a != c {
                    changed += 1;
                    if shown < 2 {
                        shown += 1;
                        std::fs::write(out.join(format!("diff_{z}_{x}_{y}_base.png")), &a).unwrap();
                        std::fs::write(out.join(format!("diff_{z}_{x}_{y}_updated.png")), &c)
                            .unwrap();
                    }
                    eprintln!("z{z} tile {x}/{y} differs");
                }
            }
        }
        eprintln!("z{z}: {changed} tiles differ");
        changed_total += changed;
    }
    assert!(
        changed_total > 0,
        "the updates changed no tile at z14 or z15"
    );
}
