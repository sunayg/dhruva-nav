// SPDX-License-Identifier: GPL-3.0-or-later

//! Charts must not each hold a file open for life: a folder of a thousand
//! KAPs would pass Linux's default limit of 1024 open files. Its own test
//! binary, so the count of open descriptors is this process's alone.

#[path = "support/bsb_writer.rs"]
mod bsb_writer;

use bsb_writer::{Spec, write_bsb_spec};
use dhruva_charts::{BsbChart, ChartSource, MbTilesChart};
use dhruva_core::{ColourMode, LatLon, TileId, lonlat_to_world_px};
use image::{ImageFormat, Rgba, RgbaImage};
use rusqlite::{Connection, params};
use std::io::Cursor;
use std::path::{Path, PathBuf};

const CHARTS: usize = 100;
/// Descriptors the test itself and the test harness may open meanwhile.
const SLACK: usize = 16;

fn open_fds() -> usize {
    std::fs::read_dir("/proc/self/fd").unwrap().count()
}

fn kap(dir: &Path, i: usize) -> PathBuf {
    let pal = [[0, 0, 0], [200, 10, 20]];
    let refs = [
        (0.0, 0.0, 11.0, 20.0),
        (8.0, 0.0, 11.0, 21.0),
        (8.0, 8.0, 10.0, 21.0),
        (0.0, 8.0, 10.0, 20.0),
    ];
    let mut s = Spec::new(8, 8, 1, &pal, &[], &refs);
    s.uniform = Some(1);
    let p = dir.join(format!("c{i}.kap"));
    write_bsb_spec(&p, &s);
    p
}

fn mbtiles(dir: &Path, i: usize) -> PathBuf {
    let p = dir.join(format!("t{i}.mbtiles"));
    let db = Connection::open(&p).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);
         INSERT INTO metadata VALUES ('maxzoom', '0');",
    )
    .unwrap();
    let mut png = Cursor::new(Vec::new());
    RgbaImage::from_pixel(256, 256, Rgba([0, 90, 200, 255]))
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
    db.execute(
        "INSERT INTO tiles VALUES (0, 0, 0, ?1)",
        params![png.into_inner()],
    )
    .unwrap();
    p
}

fn pixel(c: &tiny_skia::Pixmap, x: u32, y: u32) -> [u8; 4] {
    let p = c.pixel(x, y).unwrap();
    [p.red(), p.green(), p.blue(), p.alpha()]
}

#[test]
fn charts_share_a_bounded_set_of_open_files() {
    let dir = tempfile::TempDir::new().unwrap();
    let kaps: Vec<PathBuf> = (0..CHARTS).map(|i| kap(dir.path(), i)).collect();
    let packs: Vec<PathBuf> = (0..CHARTS).map(|i| mbtiles(dir.path(), i)).collect();
    let before = open_fds();

    let bsb: Vec<BsbChart> = kaps.iter().map(|p| BsbChart::open(p).unwrap()).collect();
    let mbt: Vec<MbTilesChart> = packs
        .iter()
        .map(|p| MbTilesChart::open(p).unwrap())
        .collect();
    // Use every chart, so each one has needed its file at least once.
    for c in &bsb {
        assert_eq!(
            c.pixel_rgba(3, 3, ColourMode::Day),
            Some([200, 10, 20, 255])
        );
    }
    let mut canvas = tiny_skia::Pixmap::new(256, 256).unwrap();
    for c in &mbt {
        c.render_into(TileId { z: 0, x: 0, y: 0 }, ColourMode::Day, &mut canvas)
            .unwrap();
    }
    let grown = open_fds().saturating_sub(before);
    let limit = dhruva_charts::MAX_OPEN_CHART_FILES + SLACK;
    assert!(
        grown <= limit,
        "{grown} files open for {} charts",
        2 * CHARTS
    );

    // A chart whose file was closed reopens it on its next read.
    assert_eq!(
        bsb[0].pixel_rgba(5, 5, ColourMode::Day),
        Some([200, 10, 20, 255])
    );
    let (x, y) = lonlat_to_world_px(
        LatLon {
            lat: 10.5,
            lon: 20.5,
        },
        8,
    );
    let t = TileId {
        z: 8,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    };
    let mut c = tiny_skia::Pixmap::new(256, 256).unwrap();
    bsb[0].render_into(t, ColourMode::Day, &mut c).unwrap();
    let mut canvas = tiny_skia::Pixmap::new(256, 256).unwrap();
    mbt[0]
        .render_into(TileId { z: 0, x: 0, y: 0 }, ColourMode::Day, &mut canvas)
        .unwrap();
    assert_eq!(pixel(&canvas, 10, 10), [0, 90, 200, 255]);
}
