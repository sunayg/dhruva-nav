// SPDX-License-Identifier: GPL-3.0-or-later

//! The built-in base map draws wherever no other base map can (issue #108).

#[path = "../../dhruva-charts/tests/support/gshhs_writer.rs"]
mod gshhs_writer;

use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use dhruva_charts::ChartKind;
use dhruva_charts::palette::land;
use dhruva_core::{ColourMode, LatLon, lonlat_to_world_px};
use dhruva_engine::{Engine, EngineConfig, OpenHooks};
use image::{ImageFormat, Rgba, RgbaImage};
use rusqlite::{Connection, params};
use tempfile::TempDir;

fn config(data: &Path) -> EngineConfig {
    let c = Arc::new(Mutex::new(
        Utc.with_ymd_and_hms(2026, 12, 20, 2, 0, 0).unwrap(),
    ));
    EngineConfig {
        clock: Some(Arc::new(move || *c.lock().unwrap())),
        no_tick_thread: true,
        no_tides: true,
        ..EngineConfig::new(data.to_path_buf(), vec![])
    }
}

/// Tile and pixel of a point.
fn at(lat: f64, lon: f64, z: u8) -> (u32, u32, u32, u32) {
    let (x, y) = lonlat_to_world_px(LatLon { lat, lon }, z);
    let (tx, ty) = ((x / 256.0) as u32, (y / 256.0) as u32);
    (
        tx,
        ty,
        (x - f64::from(tx) * 256.0) as u32,
        (y - f64::from(ty) * 256.0) as u32,
    )
}

/// A pack of blue tiles at zooms 12 and 13 over a small box, so it draws
/// from zoom 8 in.
fn small_pack(path: &Path) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )
    .unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    RgbaImage::from_pixel(256, 256, Rgba([0, 0, 255, 255]))
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    for (k, v) in [
        ("minzoom", "12"),
        ("maxzoom", "13"),
        ("bounds", "74.6,19.4,74.8,19.6"),
    ] {
        db.execute("INSERT INTO metadata VALUES (?1, ?2)", params![k, v])
            .unwrap();
    }
    for z in 12u8..=13 {
        let (x0, y0, _, _) = at(19.6, 74.6, z);
        let (x1, y1, _, _) = at(19.4, 74.8, z);
        for x in x0..=x1 {
            for y in y0..=y1 {
                let row = (1u32 << z) - 1 - y;
                db.execute(
                    "INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)",
                    params![z, x, row, png],
                )
                .unwrap();
            }
        }
    }
}

/// A chart folder holding a tile pack and a GSHHG base map folder whose
/// finer file the app can see but not read (Android shared storage without
/// file access). The GSHHG folder is reported by name and left out, and the
/// built-in base map draws land at every zoom, below the pack's lowest zoom
/// included. Before the fix the unreadable GSHHG set replaced the built-in
/// map and drew nothing from zoom 6 in: plain sea.
#[cfg(unix)]
#[test]
fn unreadable_base_map_folder_leaves_the_built_in_one() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new().unwrap();
    let charts = dir.path().join("charts");
    let gshhg = charts.join("GSHHG");
    std::fs::create_dir_all(&gshhg).unwrap();
    small_pack(&charts.join("pack.mbtiles"));
    // Land far from the point checked, in both files.
    let far = gshhs_writer::land_square(10.0, 70.0, 11.0, 71.0);
    gshhs_writer::write_gshhs(&gshhg.join("poly-c-1.dat"), &far);
    let fine = gshhg.join("poly-i-1.dat");
    gshhs_writer::write_gshhs(&fine, &far);
    std::fs::set_permissions(&fine, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&fine).is_ok() {
        return; // Running as root: permissions have no effect.
    }

    let e = Engine::open(config(&dir.path().join("data"))).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    let errs = e.set_chart_dirs(vec![charts.clone()]);
    assert!(
        errs.iter().any(|err| err.0 == gshhg),
        "the GSHHG folder is reported by name: {errs:?}"
    );
    assert!(
        !e.charts().iter().any(|c| c.path == gshhg),
        "the GSHHG folder is left out"
    );
    assert!(
        e.charts()
            .iter()
            .any(|c| c.kind == ChartKind::MbTiles && c.path.ends_with("pack.mbtiles"))
    );

    // Inland, just west of the pack: land at every zoom.
    let (lat, lon) = (19.5, 74.5);
    for z in 4u8..=13 {
        let (tx, ty, px, py) = at(lat, lon, z);
        let png = e.render_tile(z, tx, ty, ColourMode::Day).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(
            img.get_pixel(px, py).0,
            land(ColourMode::Day),
            "zoom {z}: the built-in base map draws land"
        );
    }
    std::fs::set_permissions(&fine, std::fs::Permissions::from_mode(0o644)).unwrap();
}

/// Pixel colour of a point in its tile.
fn pixel(e: &Engine, lat: f64, lon: f64, z: u8) -> [u8; 4] {
    let (tx, ty, px, py) = at(lat, lon, z);
    let png = e.render_tile(z, tx, ty, ColourMode::Day).unwrap();
    image::load_from_memory(&png)
        .unwrap()
        .to_rgba8()
        .get_pixel(px, py)
        .0
}

/// A GSHHG set saved in the chart list while it was readable, then made
/// unreadable: on the next start, before the chart folders are checked,
/// the listed set fails when first drawn. It is reported, and from then on
/// the built-in base map draws again instead of plain sea.
#[cfg(unix)]
#[test]
fn listed_base_map_that_fails_to_open_gives_way_to_the_built_in_one() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new().unwrap();
    let charts = dir.path().join("charts");
    let gshhg = charts.join("GSHHG");
    std::fs::create_dir_all(&gshhg).unwrap();
    let far = gshhs_writer::land_square(10.0, 70.0, 11.0, 71.0);
    gshhs_writer::write_gshhs(&gshhg.join("poly-c-1.dat"), &far);
    let fine = gshhg.join("poly-i-1.dat");
    gshhs_writer::write_gshhs(&fine, &far);
    let data = dir.path().join("data");
    {
        let e = Engine::open(config(&data)).unwrap();
        assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
        assert!(e.set_chart_dirs(vec![charts.clone()]).is_empty());
    }
    std::fs::set_permissions(&fine, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&fine).is_ok() {
        return; // Running as root: permissions have no effect.
    }

    // Hold the first scan back: only the saved list is shown.
    let (go, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let (shown_tx, shown) = mpsc::channel::<()>();
    let shown_tx = Mutex::new(shown_tx);
    let hooks = OpenHooks {
        before_chart_scan: Some(Arc::new(move || {
            let _ = shown_tx.lock().unwrap().send(());
            let _ = wait.lock().unwrap().recv();
        })),
        ..OpenHooks::default()
    };
    let e = Engine::open_with_hooks(config(&data), hooks).unwrap();
    shown.recv_timeout(Duration::from_secs(10)).unwrap();

    // The first draw opens the listed set, which fails and is reported.
    let _ = pixel(&e, 19.5, 74.5, 9);
    assert!(
        e.chart_errors().iter().any(|err| err.0 == gshhg),
        "{:?}",
        e.chart_errors()
    );
    for z in [5u8, 9, 12] {
        assert_eq!(
            pixel(&e, 19.5, 74.5, z),
            land(ColourMode::Day),
            "zoom {z}: the built-in base map draws land"
        );
    }
    drop(go);
    std::fs::set_permissions(&fine, std::fs::Permissions::from_mode(0o644)).unwrap();
}
