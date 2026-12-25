// SPDX-License-Identifier: GPL-3.0-or-later

//! Start-up time on a large real chart set (issue #89). Not run by default.
//!
//! `DHRUVA_TEST_CHARTS=<KAP folder> DHRUVA_TEST_ENC=<ENC folder>
//!  DHRUVA_TEST_CM93=<CM93 root> cargo test --release -p dhruva-engine
//!  --test fast_start -- --ignored --nocapture`
//!
//! Any of the three may be left out. The KAP and ENC sets are linked
//! (never copied or written) `DHRUVA_TEST_COPIES` times (default 5) into a
//! chart folder under the temp folder, each copy its own charts, so a
//! realistic set becomes five times as large; the CM93 set is linked once.
//! Prints where the start-up time goes and asserts the first chart is
//! drawn within 1 s of a warm start.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dhruva_charts::{Catalog, ChartKind, PREPARED_CACHE_BYTES, PreparedCache, ScanOptions};
use dhruva_core::{ColourMode, LatLon, lonlat_to_world_px};
use dhruva_engine::{Engine, EngineConfig, EngineEvent};
use tempfile::TempDir;

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Link every file below `from` into `to`, keeping the folder layout.
fn link_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let dest = to.join(e.file_name());
        if p.is_dir() {
            link_tree(&p, &dest);
        } else {
            std::os::unix::fs::symlink(&p, &dest).unwrap();
        }
    }
}

/// Files below `dir` with extension `ext` (any case).
fn walkdir_count(dir: &Path, ext: &str) -> usize {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let p = e.path();
            if p.is_dir() {
                walkdir_count(&p, ext)
            } else {
                usize::from(p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)))
            }
        })
        .sum()
}

/// Read calls and bytes read by this process so far (`/proc/self/io`).
fn io_counts() -> (u64, u64) {
    let text = std::fs::read_to_string("/proc/self/io").unwrap_or_default();
    let get = |k: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(k))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    };
    (get("syscr:"), get("rchar:"))
}

/// The chart folders of the test set, inside `root`.
fn build_set(root: &Path) -> Vec<PathBuf> {
    let copies: usize = std::env::var("DHRUVA_TEST_COPIES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    // A real ENC test set may hold only a few cells: copied up to about
    // 300 cells for each of the `copies`.
    let enc_copies = var("DHRUVA_TEST_ENC").map_or(0, |d| {
        let cells = walkdir_count(&d, "000").max(1);
        copies * 300usize.div_ceil(cells)
    });
    let mut dirs = Vec::new();
    for (name, var_name, n) in [
        ("kap", "DHRUVA_TEST_CHARTS", copies),
        ("enc", "DHRUVA_TEST_ENC", enc_copies),
    ] {
        if let Some(src) = var(var_name) {
            let dir = root.join(name);
            for i in 0..n {
                link_tree(&src, &dir.join(format!("copy{i}")));
            }
            dirs.push(dir);
        }
    }
    if let Some(cm93) = var("DHRUVA_TEST_CM93") {
        let dir = root.join("cm93");
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(&cm93, dir.join("cm93")).unwrap();
        dirs.push(dir);
    }
    dirs
}

fn ms(d: Duration) -> String {
    format!("{:.0} ms", d.as_secs_f64() * 1000.0)
}

/// Folder walk alone, then each chart kind's open time, through the
/// catalog's own walk.
fn breakdown(dirs: &[PathBuf], prepared: &Path) {
    let t = Instant::now();
    let walk_only = Catalog::scan_with(dirs, &|_p: &Path| None);
    let walk = t.elapsed();
    drop(walk_only);
    let cache = PreparedCache::new(prepared.to_path_buf(), PREPARED_CACHE_BYTES);
    type Times = std::collections::BTreeMap<String, (u32, Duration)>;
    let times = Arc::new(std::sync::Mutex::new(Times::new()));
    let t = Instant::now();
    let inner = times.clone();
    let report = Catalog::scan_with(dirs, &move |p: &Path| {
        let t = Instant::now();
        let r = Catalog::open_file(p, &cache);
        if let Some(Ok(c)) = &r {
            let mut m = inner.lock().unwrap();
            let e = m.entry(format!("{:?}", c.info().kind)).or_default();
            e.0 += 1;
            e.1 += t.elapsed();
        }
        r
    });
    let all = t.elapsed();
    eprintln!("  folder walk alone (no chart opened): {}", ms(walk));
    let list = prepared.with_file_name("charts.list");
    if list.is_file() {
        let opts = ScanOptions {
            list_file: Some(list.clone()),
            ..ScanOptions::new(prepared.to_path_buf())
        };
        let t = Instant::now();
        let saved = Catalog::from_saved_list(dirs, &opts).expect("a saved list");
        let read = t.elapsed();
        let t = Instant::now();
        let r = dhruva_charts::TileRenderer::new(Arc::new(saved.catalog), Default::default());
        eprintln!(
            "  saved list: {} KB, read in {}, quilt built in {}",
            std::fs::metadata(&list).unwrap().len() / 1024,
            ms(read),
            ms(t.elapsed())
        );
        drop(r);
    }
    eprintln!(
        "  walk and open: {} ({} charts, {} errors)",
        ms(all),
        report.catalog.charts().len(),
        report.errors.len()
    );
    for (k, (n, d)) in times.lock().unwrap().iter() {
        eprintln!("    open {k}: {n} charts, {}", ms(*d));
    }
}

/// A view on a KAP and on the CM93 set: (z, x, y) tiles. Not on an ENC:
/// the linked copies of a cell all lie on top of each other, so a tile
/// there would load hundreds of cells, as no real set does.
fn views(e: &Engine) -> Vec<(ChartKind, u8, u32, u32)> {
    let mut out = Vec::new();
    for kind in [ChartKind::Bsb, ChartKind::Cm93] {
        let Some(c) = e.charts().into_iter().find(|c| c.kind == kind) else {
            continue;
        };
        let b = c.bounds;
        let centre = if kind == ChartKind::Cm93 {
            // Somewhere with data in most sets: the English Channel.
            LatLon {
                lat: 50.5,
                lon: -1.0,
            }
        } else {
            LatLon {
                lat: (b.south + b.north) / 2.0,
                lon: (b.west + b.east) / 2.0,
            }
        };
        // Zoom at which the chart is about at its own scale.
        let z =
            ((559_082_264.0 / f64::from(c.scale.max(1))).log2().round() as i32).clamp(2, 16) as u8;
        let z = if kind == ChartKind::Cm93 { 8 } else { z };
        let (px, py) = lonlat_to_world_px(centre, z);
        out.push((kind, z, (px / 256.0) as u32, (py / 256.0) as u32));
    }
    out
}

/// Open an engine on `dirs` with data in `data`; time to open, to the
/// first `ChartsChanged`, to the first scan's end, and to draw each view.
fn start(data: &Path, dirs: &[PathBuf], views: &[(ChartKind, u8, u32, u32)]) -> (Engine, Duration) {
    let io0 = io_counts();
    let t0 = Instant::now();
    let e = Engine::open(EngineConfig {
        no_tides: true,
        ..EngineConfig::new(data.to_path_buf(), dirs.to_vec())
    })
    .unwrap();
    let opened = t0.elapsed();
    let rx = e.subscribe();
    let mut first_change = None;
    let mut first_chart = None;
    let mut listed = None;
    let deadline = Instant::now() + Duration::from_secs(600);
    // Draw the views as soon as charts are there, as the app does.
    while first_chart.is_none() && Instant::now() < deadline {
        if let Ok(EngineEvent::ChartsChanged) = rx.recv_timeout(Duration::from_millis(5)) {
            first_change.get_or_insert(t0.elapsed());
        }
        if e.charts().iter().any(|c| c.kind != ChartKind::Basemap) {
            listed = Some(t0.elapsed());
            for (kind, z, x, y) in views {
                match kind {
                    ChartKind::Bsb => {
                        e.render_tile(*z, *x, *y, ColourMode::Day).unwrap();
                    }
                    _ => {
                        e.vector_tile(*z, *x, *y, 4.0).unwrap();
                    }
                }
            }
            first_chart = Some(t0.elapsed());
        }
    }
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(600)));
    let scanned = t0.elapsed();
    let first_chart = first_chart.expect("charts appear");
    let io1 = io_counts();
    eprintln!("  Engine::open returned: {}", ms(opened));
    if let Some(c) = first_change {
        eprintln!("  first ChartsChanged: {}", ms(c));
    }
    if let Some(l) = listed {
        eprintln!("  charts listed: {}", ms(l));
    }
    eprintln!("  first chart drawn: {}", ms(first_chart));
    eprintln!("  first scan done: {}", ms(scanned));
    eprintln!(
        "  read calls: {}, bytes read: {} MB",
        io1.0 - io0.0,
        (io1.1 - io0.1) / 1_000_000
    );
    (e, first_chart)
}

#[test]
#[ignore = "needs DHRUVA_TEST_CHARTS, DHRUVA_TEST_ENC or DHRUVA_TEST_CM93"]
fn first_chart_within_a_second() {
    let tmp = TempDir::new().unwrap();
    let dirs = build_set(&tmp.path().join("charts"));
    assert!(!dirs.is_empty(), "set at least one DHRUVA_TEST_* folder");
    let data = tmp.path().join("data");

    eprintln!("cold start (nothing prepared, no saved list):");
    let (e, _) = start(&data, &dirs, &[]);
    let views = views(&e);
    eprintln!(
        "  {} charts, {} errors",
        e.charts().len(),
        e.chart_errors().len()
    );
    drop(e);

    let t = Instant::now();
    dhruva_charts::builtin_basemap::open(&data.join("builtin-basemap")).unwrap();
    eprintln!("built-in base map open: {}", ms(t.elapsed()));

    eprintln!("breakdown (prepared cells warm):");
    breakdown(&dirs, &data.join("prepared"));

    let mut worst = Duration::ZERO;
    for run in 1..=2 {
        eprintln!("warm start {run}:");
        let (e, first) = start(&data, &dirs, &views);
        worst = worst.max(first);
        drop(e);
    }
    let _keep = Arc::new(tmp);
    assert!(
        worst < Duration::from_secs(1),
        "first chart took {} on a warm start",
        ms(worst)
    );
}

/// The scan that follows a start when nothing changed (issue #107): the
/// set is scanned once to save the chart list, then
/// `DHRUVA_TEST_WARM_RUNS` (default 3) more times as the start does
/// (unchanged folders skipped), each timed, and once as "Rescan charts"
/// does (every folder read). Set `DHRUVA_TEST_RESCAN=0` to leave the
/// rescan out (for counting system calls of the start scan alone).
#[test]
#[ignore = "needs DHRUVA_TEST_CHARTS, DHRUVA_TEST_ENC or DHRUVA_TEST_CM93"]
fn warm_scan_of_an_unchanged_set() {
    let tmp = TempDir::new().unwrap();
    let dirs = build_set(&tmp.path().join("charts"));
    assert!(!dirs.is_empty(), "set at least one DHRUVA_TEST_* folder");
    let data = tmp.path().join("data");
    let rescan = ScanOptions {
        list_file: Some(data.join("charts.list")),
        ..ScanOptions::new(data.join("prepared"))
    };
    let start = ScanOptions {
        skip_unchanged_folders: true,
        ..rescan.clone()
    };
    let t = Instant::now();
    let first = Catalog::scan_with_options(&dirs, &rescan);
    eprintln!(
        "first scan: {} ({} charts, {} errors, {} folders)",
        ms(t.elapsed()),
        first.catalog.charts().len(),
        first.errors.len(),
        first.folders_read
    );
    drop(first);
    let runs: usize = std::env::var("DHRUVA_TEST_WARM_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let mut worst = Duration::ZERO;
    for run in 1..=runs {
        let t = Instant::now();
        let rep = Catalog::scan_with_options(&dirs, &start);
        worst = worst.max(t.elapsed());
        eprintln!(
            "start scan {run}: {} (opened {}, folders read {}, skipped {}, same as list: {})",
            ms(t.elapsed()),
            rep.opened,
            rep.folders_read,
            rep.folders_skipped,
            rep.same_as_list
        );
        assert_eq!(rep.folders_read, 0, "nothing changed");
        assert!(rep.same_as_list);
    }
    if std::env::var("DHRUVA_TEST_RESCAN").as_deref() != Ok("0") {
        let t = Instant::now();
        let rep = Catalog::scan_with_options(&dirs, &rescan);
        eprintln!(
            "rescan (every folder read): {} (opened {}, folders read {})",
            ms(t.elapsed()),
            rep.opened,
            rep.folders_read
        );
    }
    eprintln!("slowest start scan: {}", ms(worst));
}
