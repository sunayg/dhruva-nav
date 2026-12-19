// SPDX-License-Identifier: GPL-3.0-or-later

use dhruva_charts::{ChartError, ChartKind, ChartSource, MbTilesChart};
use dhruva_core::{ColourMode, TileId};
use image::{ImageFormat, Rgba, RgbaImage};
use rusqlite::{Connection, params};
use std::io::Cursor;
use std::path::PathBuf;
use tempfile::TempDir;

fn encode(img: &RgbaImage, fmt: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    if fmt == ImageFormat::Jpeg {
        image::DynamicImage::ImageRgba8(img.clone())
            .to_rgb8()
            .write_to(&mut out, fmt)
            .unwrap();
    } else {
        img.write_to(&mut out, fmt).unwrap();
    }
    out.into_inner()
}

fn solid(c: [u8; 4]) -> RgbaImage {
    RgbaImage::from_pixel(256, 256, Rgba(c))
}

/// Create an MBTiles file. `tiles` are (z, x, y_xyz, bytes); rows are stored TMS.
fn make(dir: &TempDir, meta: &[(&str, &str)], tiles: &[(u32, u32, u32, Vec<u8>)]) -> PathBuf {
    let path = dir.path().join("t.mbtiles");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )
    .unwrap();
    for (k, v) in meta {
        db.execute("INSERT INTO metadata VALUES (?1, ?2)", params![k, v])
            .unwrap();
    }
    for (z, x, y, data) in tiles {
        let row = (1u32 << z) - 1 - y;
        db.execute(
            "INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)",
            params![z, x, row, data],
        )
        .unwrap();
    }
    path
}

fn canvas() -> tiny_skia::Pixmap {
    tiny_skia::Pixmap::new(256, 256).unwrap()
}

fn px(c: &tiny_skia::Pixmap, x: u32, y: u32) -> [u8; 4] {
    let p = c.pixel(x, y).unwrap();
    [p.red(), p.green(), p.blue(), p.alpha()]
}

fn render(chart: &MbTilesChart, z: u8, x: u32, y: u32, mode: ColourMode) -> tiny_skia::Pixmap {
    let mut c = canvas();
    chart.render_into(TileId { z, x, y }, mode, &mut c).unwrap();
    c
}

#[test]
fn reads_tile_with_tms_flip() {
    let dir = TempDir::new().unwrap();
    // Row 1 in the file at z=1 is XYZ y=0.
    let p = make(
        &dir,
        &[("maxzoom", "1")],
        &[(1, 0, 0, encode(&solid([255, 0, 0, 255]), ImageFormat::Png))],
    );
    let raw: i64 = Connection::open(&p)
        .unwrap()
        .query_row("SELECT tile_row FROM tiles", [], |r| r.get(0))
        .unwrap();
    assert_eq!(raw, 1);
    let chart = MbTilesChart::open(&p).unwrap();
    assert_eq!(chart.info().kind, ChartKind::MbTiles);
    let c = render(&chart, 1, 0, 0, ColourMode::Day);
    assert_eq!(px(&c, 128, 128), [255, 0, 0, 255]);
    // The XYZ tile below it (y=1) is not in the file.
    let c = render(&chart, 1, 0, 1, ColourMode::Day);
    assert_eq!(px(&c, 128, 128), [0, 0, 0, 0]);
}

#[test]
fn overzooms_parent_tile() {
    let dir = TempDir::new().unwrap();
    // red = x, green = y, so every source pixel is identifiable.
    let mut img = RgbaImage::new(256, 256);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = Rgba([x as u8, y as u8, 7, 255]);
    }
    let p = make(&dir, &[], &[(1, 0, 0, encode(&img, ImageFormat::Png))]);
    let chart = MbTilesChart::open(&p).unwrap();
    // z=3 tile (1,2) is parent pixels x 64..128, y 128..192; 4x magnified.
    let c = render(&chart, 3, 1, 2, ColourMode::Day);
    assert_eq!(px(&c, 0, 0), [64, 128, 7, 255]);
    assert_eq!(px(&c, 3, 3), [64, 128, 7, 255]);
    assert_eq!(px(&c, 4, 0), [65, 128, 7, 255]);
    assert_eq!(px(&c, 255, 255), [127, 191, 7, 255]);
    // Outside the parent (x >= 2 at z=2... here z=3 x=4 is in parent (1,1,0)) is empty.
    let c = render(&chart, 3, 4, 0, ColourMode::Day);
    assert_eq!(px(&c, 128, 128), [0, 0, 0, 0]);
}

#[test]
fn missing_tile_leaves_canvas_untouched() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[("maxzoom", "2")],
        &[(2, 0, 0, encode(&solid([255, 0, 0, 255]), ImageFormat::Png))],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let mut c = canvas();
    c.fill(tiny_skia::Color::from_rgba8(1, 2, 3, 255));
    chart
        .render_into(TileId { z: 2, x: 3, y: 3 }, ColourMode::Day, &mut c)
        .unwrap();
    assert_eq!(px(&c, 10, 10), [1, 2, 3, 255]);
    chart
        .render_into(TileId { z: 1, x: 0, y: 0 }, ColourMode::Day, &mut c)
        .unwrap();
    assert_eq!(px(&c, 10, 10), [1, 2, 3, 255]);
}

#[test]
fn not_an_mbtiles_file_is_corrupt() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("junk.mbtiles");
    let junk: Vec<u8> = (0..5000u32)
        .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
        .collect();
    std::fs::write(&p, junk).unwrap();
    assert!(matches!(
        MbTilesChart::open(&p),
        Err(ChartError::Corrupt(_))
    ));
    // A valid SQLite database that has no tiles table.
    let p2 = dir.path().join("other.mbtiles");
    Connection::open(&p2)
        .unwrap()
        .execute_batch("CREATE TABLE x (a);")
        .unwrap();
    assert!(matches!(
        MbTilesChart::open(&p2),
        Err(ChartError::Corrupt(_))
    ));
    // Empty file, and a missing file.
    let p3 = dir.path().join("empty.mbtiles");
    std::fs::write(&p3, b"").unwrap();
    assert!(matches!(
        MbTilesChart::open(&p3),
        Err(ChartError::Corrupt(_))
    ));
    assert!(matches!(
        MbTilesChart::open(&dir.path().join("nope")),
        Err(ChartError::Io(_))
    ));
}

#[test]
fn truncated_database_is_an_error_not_a_panic() {
    let dir = TempDir::new().unwrap();
    let tiles: Vec<_> = (0..4)
        .map(|i| {
            (
                2u32,
                i % 4,
                0u32,
                encode(&solid([i as u8 * 50, 9, 9, 255]), ImageFormat::Png),
            )
        })
        .collect();
    let p = make(&dir, &[("maxzoom", "2")], &tiles);
    let bytes = std::fs::read(&p).unwrap();
    std::fs::write(&p, &bytes[..bytes.len() / 2]).unwrap();
    if let Ok(chart) = MbTilesChart::open(&p) {
        let mut c = canvas();
        for x in 0..4 {
            let _ = chart.render_into(TileId { z: 2, x, y: 0 }, ColourMode::Day, &mut c);
        }
    }
}

#[test]
fn corrupt_tile_data_is_corrupt_error() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[("maxzoom", "1")],
        &[(1, 0, 0, b"not an image at all".to_vec())],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let mut c = canvas();
    let r = chart.render_into(TileId { z: 1, x: 0, y: 0 }, ColourMode::Day, &mut c);
    assert!(matches!(r, Err(ChartError::Corrupt(_))));
}

#[test]
fn metadata_bounds_name_and_scale() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[
            ("bounds", "72.5,15.0,74.0,16.5"),
            ("name", "Goa"),
            ("minzoom", "0"),
            ("maxzoom", "5"),
        ],
        &[(5, 0, 0, encode(&solid([1, 2, 3, 255]), ImageFormat::Png))],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let i = chart.info();
    assert_eq!(i.name, "Goa");
    assert_eq!(
        (i.bounds.west, i.bounds.south, i.bounds.east, i.bounds.north),
        (72.5, 15.0, 74.0, 16.5)
    );
    assert_eq!(i.scale, 559_082_264 >> 5);
    assert_eq!(i.path, p);
}

#[test]
fn missing_metadata_means_whole_world() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[],
        &[(3, 0, 0, encode(&solid([1, 2, 3, 255]), ImageFormat::Png))],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let i = chart.info();
    assert_eq!((i.bounds.west, i.bounds.east), (-180.0, 180.0));
    assert!(i.bounds.south < -85.0 && i.bounds.north > 85.0);
    assert_eq!(i.name, "t");
    // maxzoom taken from the tiles when metadata lacks it.
    assert_eq!(i.scale, 559_082_264 >> 3);
}

#[test]
fn metadata_maxzoom_beyond_data_is_not_trusted() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[("maxzoom", "14")],
        &[(2, 0, 0, encode(&solid([9, 9, 9, 255]), ImageFormat::Png))],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    assert_eq!(chart.info().scale, 559_082_264 >> 2);
    // so a z=4 tile is still drawn by overzooming z=2
    let c = render(&chart, 4, 0, 0, ColourMode::Day);
    assert_eq!(px(&c, 5, 5), [9, 9, 9, 255]);
}

#[test]
fn tile_outside_bounds_is_skipped() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[("bounds", "72.5,15.0,74.0,16.5"), ("maxzoom", "1")],
        &[
            (1, 1, 0, encode(&solid([255, 0, 0, 255]), ImageFormat::Png)),
            (1, 0, 0, encode(&solid([0, 255, 0, 255]), ImageFormat::Png)),
        ],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    // z=1 (0,0) is lon -180..0: outside the bounds, so not drawn even though present.
    assert_eq!(
        px(&render(&chart, 1, 0, 0, ColourMode::Day), 5, 5),
        [0, 0, 0, 0]
    );
    // z=1 (1,0) covers lon 0..180, lat 0..85: intersects the bounds.
    assert_eq!(
        px(&render(&chart, 1, 1, 0, ColourMode::Day), 5, 5),
        [255, 0, 0, 255]
    );
}

#[test]
fn jpeg_and_webp_decode() {
    let dir = TempDir::new().unwrap();
    let jpg = encode(&solid([200, 100, 50, 255]), ImageFormat::Jpeg);
    let webp = encode(&solid([10, 200, 30, 255]), ImageFormat::WebP);
    let p = make(
        &dir,
        &[("maxzoom", "1")],
        &[(1, 0, 0, jpg), (1, 1, 0, webp)],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let a = px(&render(&chart, 1, 0, 0, ColourMode::Day), 100, 100);
    assert!((i32::from(a[0]) - 200).abs() < 8 && (i32::from(a[2]) - 50).abs() < 8 && a[3] == 255);
    assert_eq!(
        px(&render(&chart, 1, 1, 0, ColourMode::Day), 100, 100),
        [10, 200, 30, 255]
    );
}

#[test]
fn dusk_unchanged_night_dimmed() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[("maxzoom", "1")],
        &[(
            1,
            0,
            0,
            encode(&solid([200, 100, 40, 255]), ImageFormat::Png),
        )],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    assert_eq!(
        px(&render(&chart, 1, 0, 0, ColourMode::Dusk), 9, 9),
        [200, 100, 40, 255]
    );
    assert_eq!(
        px(&render(&chart, 1, 0, 0, ColourMode::Night), 9, 9),
        [50, 25, 10, 255]
    );
}

#[test]
fn translucent_tile_blends_over_canvas() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[("maxzoom", "1")],
        &[(1, 0, 0, encode(&solid([255, 0, 0, 128]), ImageFormat::Png))],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let mut c = canvas();
    c.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
    chart
        .render_into(TileId { z: 1, x: 0, y: 0 }, ColourMode::Day, &mut c)
        .unwrap();
    let r = px(&c, 5, 5);
    assert_eq!(r[3], 255);
    assert!((i32::from(r[0]) - 128).abs() <= 2 && (i32::from(r[2]) - 127).abs() <= 2);
}

#[test]
fn wrong_canvas_size_is_unsupported() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[],
        &[(0, 0, 0, encode(&solid([1, 1, 1, 255]), ImageFormat::Png))],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let mut c = tiny_skia::Pixmap::new(64, 64).unwrap();
    let r = chart.render_into(TileId { z: 0, x: 0, y: 0 }, ColourMode::Day, &mut c);
    assert!(matches!(r, Err(ChartError::Unsupported(_))));
}

#[test]
fn huge_zoom_does_not_panic_and_chart_is_send_sync() {
    fn is_ss<T: Send + Sync>() {}
    is_ss::<MbTilesChart>();
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[],
        &[(0, 0, 0, encode(&solid([1, 1, 1, 255]), ImageFormat::Png))],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let mut c = canvas();
    for z in [29u8, 30, 31, 63, 64, 200, 255] {
        chart
            .render_into(TileId { z, x: 0, y: 0 }, ColourMode::Day, &mut c)
            .unwrap();
    }
    // out-of-range x/y for the zoom
    chart
        .render_into(TileId { z: 1, x: 9, y: 9 }, ColourMode::Day, &mut c)
        .unwrap();
}
