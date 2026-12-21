// SPDX-License-Identifier: GPL-3.0-or-later

use dhruva_charts::quilt::QuiltSettings;
use dhruva_charts::{Catalog, ChartError, ChartKind, ChartSource, MbTilesChart, TileRenderer};
use dhruva_core::{ColourMode, TileId};
use image::{ImageFormat, Rgba, RgbaImage};
use rusqlite::{Connection, params};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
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
    // One level below the pack, z=1 (0,0) is drawn from its four z=2
    // children: only (0,0) exists, so only the top-left quadrant is drawn.
    chart
        .render_into(TileId { z: 1, x: 0, y: 0 }, ColourMode::Day, &mut c)
        .unwrap();
    assert_eq!(px(&c, 10, 10), [255, 0, 0, 255]);
    assert_eq!(px(&c, 200, 200), [1, 2, 3, 255]);
    assert_eq!(px(&c, 200, 10), [1, 2, 3, 255]);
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
    assert!(damaged(&r), "{r:?}");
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
        [160, 80, 32, 255]
    );
    assert_eq!(
        px(&render(&chart, 1, 0, 0, ColourMode::Night), 9, 9),
        [60, 30, 12, 255]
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

fn sentinel_canvas() -> tiny_skia::Pixmap {
    let mut c = canvas();
    c.fill(tiny_skia::Color::from_rgba8(1, 2, 3, 255));
    c
}

fn render_on(chart: &MbTilesChart, z: u8, x: u32, y: u32, mode: ColourMode) -> tiny_skia::Pixmap {
    let mut c = sentinel_canvas();
    chart.render_into(TileId { z, x, y }, mode, &mut c).unwrap();
    c
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const SENTINEL: [u8; 4] = [1, 2, 3, 255];

/// A pack holding only zoom 4: the 64 tiles of the top-left quadrant are red,
/// the 64 of the bottom-right quadrant blue, the rest missing.
fn quadrant_pack(dir: &TempDir) -> PathBuf {
    let red = encode(&solid(RED), ImageFormat::Png);
    let blue = encode(&solid(BLUE), ImageFormat::Png);
    let mut tiles = Vec::new();
    for x in 0..16u32 {
        for y in 0..16u32 {
            if x < 8 && y < 8 {
                tiles.push((4, x, y, red.clone()));
            } else if x >= 8 && y >= 8 {
                tiles.push((4, x, y, blue.clone()));
            }
        }
    }
    make(dir, &[("minzoom", "4"), ("maxzoom", "4")], &tiles)
}

#[test]
fn single_level_pack_underzooms_one_to_four_levels() {
    let dir = TempDir::new().unwrap();
    let chart = MbTilesChart::open(&quadrant_pack(&dir)).unwrap();
    // d = 1..3: a tile wholly inside a quadrant is that colour.
    assert_eq!(
        px(&render_on(&chart, 3, 0, 0, ColourMode::Day), 128, 128),
        RED
    );
    assert_eq!(
        px(&render_on(&chart, 2, 1, 1, ColourMode::Day), 5, 250),
        RED
    );
    assert_eq!(
        px(&render_on(&chart, 2, 2, 2, ColourMode::Day), 128, 128),
        BLUE
    );
    assert_eq!(px(&render_on(&chart, 1, 1, 1, ColourMode::Day), 0, 0), BLUE);
    // A tile with no children in the pack is left untouched.
    assert_eq!(
        px(&render_on(&chart, 2, 3, 0, ColourMode::Day), 128, 128),
        SENTINEL
    );
    // d = 4: the whole world from 256 children, red top-left (TMS flip kept),
    // blue bottom-right, the other quadrants untouched.
    let c = render_on(&chart, 0, 0, 0, ColourMode::Day);
    assert_eq!(px(&c, 10, 10), RED);
    assert_eq!(px(&c, 127, 127), RED);
    assert_eq!(px(&c, 200, 200), BLUE);
    assert_eq!(px(&c, 128, 128), BLUE);
    assert_eq!(px(&c, 200, 10), SENTINEL);
    assert_eq!(px(&c, 10, 200), SENTINEL);
    // Dusk and Night dim underzoomed tiles like any other.
    assert_eq!(
        px(&render_on(&chart, 2, 0, 0, ColourMode::Night), 9, 9),
        [77, 0, 0, 255]
    );
    assert_eq!(
        px(&render_on(&chart, 2, 0, 0, ColourMode::Dusk), 9, 9),
        [204, 0, 0, 255]
    );
}

#[test]
fn underzoom_averages_child_pixels() {
    let dir = TempDir::new().unwrap();
    // A 1-px checkerboard of black and white: a box filter gives grey where
    // nearest-neighbour sampling would give pure black or white.
    let mut img = RgbaImage::new(256, 256);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let v = if (x + y) % 2 == 0 { 0 } else { 254 };
        *p = Rgba([v, v, v, 255]);
    }
    let p = make(&dir, &[], &[(1, 0, 0, encode(&img, ImageFormat::Png))]);
    let chart = MbTilesChart::open(&p).unwrap();
    let c = render_on(&chart, 0, 0, 0, ColourMode::Day);
    for (x, y) in [(0, 0), (50, 77), (127, 127)] {
        assert_eq!(px(&c, x, y), [127, 127, 127, 255], "at {x},{y}");
    }
    // Outside the one child: untouched.
    assert_eq!(px(&c, 200, 200), SENTINEL);
}

#[test]
fn underzoom_handles_tiles_that_are_not_256_px() {
    let dir = TempDir::new().unwrap();
    let big = RgbaImage::from_pixel(512, 512, Rgba(RED));
    let p = make(&dir, &[], &[(2, 1, 1, encode(&big, ImageFormat::Png))]);
    let chart = MbTilesChart::open(&p).unwrap();
    let c = render_on(&chart, 0, 0, 0, ColourMode::Day);
    // z=2 (1,1) is pixels 64..128 of the z=0 tile.
    assert_eq!(px(&c, 64, 64), RED);
    assert_eq!(px(&c, 127, 127), RED);
    assert_eq!(px(&c, 63, 63), SENTINEL);
    assert_eq!(px(&c, 128, 128), SENTINEL);
}

const GREEN: [u8; 4] = [0, 255, 0, 255];
const ORANGE: [u8; 4] = [255, 128, 0, 255];

/// Levels 10 and 16 with a gap between: z=10 tile (500, 300) green, and the
/// 16 z=16 tiles under z=14 tile (8000, 4800) orange.
fn gap_pack(dir: &TempDir) -> PathBuf {
    let mut tiles = vec![(10, 500, 300, encode(&solid(GREEN), ImageFormat::Png))];
    let orange = encode(&solid(ORANGE), ImageFormat::Png);
    for x in 32000..32004u32 {
        for y in 19200..19204u32 {
            tiles.push((16, x, y, orange.clone()));
        }
    }
    make(dir, &[("minzoom", "10"), ("maxzoom", "16")], &tiles)
}

#[test]
fn pack_with_gap_draws_from_nearest_level() {
    let dir = TempDir::new().unwrap();
    let chart = MbTilesChart::open(&gap_pack(&dir)).unwrap();
    // z=12: level 10 is 2 away, level 16 is 4 away: overzoom level 10.
    assert_eq!(
        px(
            &render_on(&chart, 12, 2000, 1200, ColourMode::Day),
            128,
            128
        ),
        GREEN
    );
    // z=13: equally far; the coarser level costs one decode, so it is used.
    assert_eq!(
        px(
            &render_on(&chart, 13, 4000, 2400, ColourMode::Day),
            128,
            128
        ),
        GREEN
    );
    // z=14: level 16 is nearer (2 away) and holds this tile.
    assert_eq!(
        px(
            &render_on(&chart, 14, 8000, 4800, ColourMode::Day),
            128,
            128
        ),
        ORANGE
    );
    // z=14 elsewhere under the z=10 tile: level 16 has nothing there, so
    // level 10 fills in.
    assert_eq!(
        px(
            &render_on(&chart, 14, 8001, 4800, ColourMode::Day),
            128,
            128
        ),
        GREEN
    );
    // z=15 / z=16 inside the level-16 tiles.
    assert_eq!(
        px(&render_on(&chart, 15, 16000, 9600, ColourMode::Day), 5, 5),
        ORANGE
    );
    assert_eq!(
        px(&render_on(&chart, 16, 32003, 19203, ColourMode::Day), 5, 5),
        ORANGE
    );
    // z=6 (4 below level 10) is drawn from level 10; z=5 is too far.
    let c = render_on(&chart, 6, 31, 18, ColourMode::Day);
    // z=10 (500,300) is pixels 64..80 x 192..208 of z=6 (31,18).
    assert_eq!(px(&c, 70, 200), GREEN);
    assert_eq!(px(&c, 10, 10), SENTINEL);
    assert_eq!(
        px(&render_on(&chart, 5, 15, 9, ColourMode::Day), 166, 100),
        SENTINEL
    );
}

/// The catalog offers a pack only at zooms it can draw, and there only
/// within its quilt range: a lone pack reaches out to 4 x 24 its (finest
/// level's) scale, so the z10..16 pack starts at z10, not at z6 where its
/// z10 level could still be shrunk; the z4 pack draws at every zoom.
#[test]
fn catalog_selects_pack_only_where_it_draws() {
    let dir = TempDir::new().unwrap();
    let gap = gap_pack(&dir);
    let quad_dir = TempDir::new().unwrap();
    let quad = quadrant_pack(&quad_dir);
    // A point inside both packs' content: the z=16 tile (32000, 19200) for the
    // gap pack, and lon/lat in the red quadrant for the quadrant pack.
    for (path, tile16, levels_min, first) in [
        (gap, (32000u32, 19200u32), 10u8, 10u8),
        (quad, (0, 0), 4, 0),
    ] {
        let chart: Arc<dyn ChartSource> = Arc::new(MbTilesChart::open(&path).unwrap());
        let mut cat = Catalog::default();
        cat.add(chart.clone());
        let top = if levels_min == 4 { 4 } else { 16 };
        for z in 0..=20u8 {
            let (x, y) = if z <= top {
                (tile16.0 >> (top - z), tile16.1 >> (top - z))
            } else {
                (tile16.0 << (z - top), tile16.1 << (z - top))
            };
            let tile = TileId { z, x, y };
            let selected = !cat
                .charts_for(tile, &cat.quilt(QuiltSettings::default()))
                .is_empty();
            assert_eq!(
                selected,
                z >= first && z + 4 >= levels_min,
                "{} z={z}",
                path.display()
            );
            if selected {
                let mut c = sentinel_canvas();
                chart.render_into(tile, ColourMode::Day, &mut c).unwrap();
                let drawn = c.pixels().iter().any(|p| p.red() != 1 || p.green() != 2);
                assert!(drawn, "{} z={z} selected but blank", path.display());
            }
        }
    }
}

#[test]
fn corrupt_child_is_skipped_others_drawn_and_error_reported() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[],
        &[
            (1, 0, 0, encode(&solid(RED), ImageFormat::Png)),
            (1, 1, 1, b"not an image".to_vec()),
        ],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let mut c = sentinel_canvas();
    let r = chart.render_into(TileId { z: 0, x: 0, y: 0 }, ColourMode::Day, &mut c);
    assert!(damaged(&r), "{r:?}");
    assert_eq!(px(&c, 10, 10), RED);
    assert_eq!(px(&c, 200, 200), SENTINEL);
}

#[test]
fn partly_covered_finer_level_is_underlaid_with_coarser_one() {
    let dir = TempDir::new().unwrap();
    // The gap pack without z=16 (32003, 19203): the bottom-right block of
    // z=14 tile (8000, 4800) must come from level 10, not be left as sea.
    let mut tiles = vec![(10, 500, 300, encode(&solid(GREEN), ImageFormat::Png))];
    let orange = encode(&solid(ORANGE), ImageFormat::Png);
    for x in 32000..32004u32 {
        for y in 19200..19204u32 {
            if (x, y) != (32003, 19203) {
                tiles.push((16, x, y, orange.clone()));
            }
        }
    }
    let p = make(&dir, &[("minzoom", "10"), ("maxzoom", "16")], &tiles);
    let chart = MbTilesChart::open(&p).unwrap();
    let c = render_on(&chart, 14, 8000, 4800, ColourMode::Day);
    assert_eq!(px(&c, 10, 10), ORANGE);
    assert_eq!(px(&c, 250, 10), ORANGE);
    assert_eq!(px(&c, 250, 250), GREEN);
}

/// Damaged tile data: reported, but drawing again would give the same.
fn damaged(r: &Result<(), ChartError>) -> bool {
    matches!(r, Err(ChartError::PartlyDamaged(e)) if matches!(**e, ChartError::Corrupt(_)))
}

#[test]
fn corrupt_nearest_level_falls_back_to_coarser_level() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[],
        &[
            (2, 0, 0, encode(&solid(RED), ImageFormat::Png)),
            (4, 0, 0, b"not an image".to_vec()),
        ],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let mut c = sentinel_canvas();
    let r = chart.render_into(TileId { z: 4, x: 0, y: 0 }, ColourMode::Day, &mut c);
    assert!(damaged(&r), "{r:?}");
    assert_eq!(px(&c, 128, 128), RED);
}

#[test]
fn corrupt_underlay_keeps_finer_partial_layer() {
    // Level 3 holds 3 of the 4 children of z2 tile (0, 0); the level-0
    // tile that would fill the gap is damaged.
    let dir = TempDir::new().unwrap();
    let orange = encode(&solid(ORANGE), ImageFormat::Png);
    let p = make(
        &dir,
        &[],
        &[
            (0, 0, 0, b"not an image".to_vec()),
            (3, 0, 0, orange.clone()),
            (3, 1, 0, orange.clone()),
            (3, 0, 1, orange),
        ],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    let mut c = sentinel_canvas();
    let r = chart.render_into(TileId { z: 2, x: 0, y: 0 }, ColourMode::Day, &mut c);
    assert!(damaged(&r), "{r:?}");
    assert_eq!(px(&c, 10, 10), ORANGE);
    assert_eq!(px(&c, 200, 10), ORANGE);
    assert_eq!(px(&c, 10, 200), ORANGE);
    assert_eq!(px(&c, 200, 200), SENTINEL);
}

#[test]
fn tile_with_a_damaged_child_is_cached() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[],
        &[
            (1, 0, 0, encode(&solid(RED), ImageFormat::Png)),
            (1, 1, 1, b"not an image".to_vec()),
        ],
    );
    let mut cat = Catalog::default();
    cat.add(Arc::new(MbTilesChart::open(&p).unwrap()));
    let r = TileRenderer::new(Arc::new(cat), QuiltSettings::default());
    let tile = TileId { z: 0, x: 0, y: 0 };
    let a = r.render_pack_png(tile, ColourMode::Day).unwrap().unwrap();
    let b = r.render_pack_png(tile, ColourMode::Day).unwrap().unwrap();
    assert!(Arc::ptr_eq(&a, &b), "second request redrew the tile");
    assert_eq!(r.chart_failures(), 1);
}

#[test]
fn overlay_type_read_from_metadata() {
    let tile = encode(&solid([1, 2, 3, 255]), ImageFormat::Png);
    for (v, want) in [
        ("overlay", true),
        ("OverLay", true),
        ("baselayer", false),
        ("", false),
    ] {
        let dir = TempDir::new().unwrap();
        let p = make(&dir, &[("type", v)], &[(2, 0, 0, tile.clone())]);
        assert_eq!(
            MbTilesChart::open(&p).unwrap().is_overlay_pack(),
            want,
            "{v:?}"
        );
    }
    // No `type` key: not an overlay.
    let dir = TempDir::new().unwrap();
    let p = make(&dir, &[], &[(2, 0, 0, tile)]);
    assert!(!MbTilesChart::open(&p).unwrap().is_overlay_pack());
}

#[test]
fn file_bytes_is_file_length() {
    let dir = TempDir::new().unwrap();
    let p = make(
        &dir,
        &[],
        &[(2, 0, 0, encode(&solid([1, 2, 3, 255]), ImageFormat::Png))],
    );
    let chart = MbTilesChart::open(&p).unwrap();
    assert_eq!(
        chart.file_bytes(),
        Some(std::fs::metadata(&p).unwrap().len())
    );
}
