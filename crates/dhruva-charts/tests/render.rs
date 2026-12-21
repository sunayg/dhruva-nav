// SPDX-License-Identifier: GPL-3.0-or-later

//! Tile packs draw in a layer of their own, over the charts.

use dhruva_charts::quilt::QuiltSettings;
use dhruva_charts::{
    Catalog, ChartError, ChartInfo, ChartKind, ChartSource, MbTilesChart, TileRenderer,
};
use dhruva_core::{Bounds, ColourMode, TileId};
use image::{ImageFormat, Rgba, RgbaImage};
use rusqlite::{Connection, params};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use tempfile::TempDir;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

fn png(c: [u8; 4]) -> Vec<u8> {
    let img = RgbaImage::from_pixel(256, 256, Rgba(c));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A pack of solid tiles `(z, x, y, colour)` in `dir/name.mbtiles`.
fn pack(
    dir: &TempDir,
    name: &str,
    kind: Option<&str>,
    tiles: &[(u32, u32, u32, [u8; 4])],
) -> Arc<dyn ChartSource> {
    let path = dir.path().join(format!("{name}.mbtiles"));
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )
    .unwrap();
    if let Some(k) = kind {
        db.execute("INSERT INTO metadata VALUES ('type', ?1)", params![k])
            .unwrap();
    }
    for &(z, x, y, c) in tiles {
        let row = (1u32 << z) - 1 - y;
        db.execute(
            "INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)",
            params![z, x, row, png(c)],
        )
        .unwrap();
    }
    Arc::new(MbTilesChart::open(&path).unwrap())
}

/// A KAP stand-in covering the world, filling its tile with one colour.
struct Kap {
    info: ChartInfo,
    colour: [u8; 4],
}

impl ChartSource for Kap {
    fn info(&self) -> &ChartInfo {
        &self.info
    }
    fn render_into(
        &self,
        _: TileId,
        _: ColourMode,
        canvas: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        let c = self.colour;
        canvas.fill(tiny_skia::Color::from_rgba8(c[0], c[1], c[2], c[3]));
        Ok(())
    }
}

fn kap(colour: [u8; 4]) -> Arc<dyn ChartSource> {
    Arc::new(Kap {
        info: ChartInfo {
            path: PathBuf::from("kap.kap"),
            name: "kap".into(),
            kind: ChartKind::Bsb,
            bounds: Bounds {
                south: -80.0,
                west: -180.0,
                north: 80.0,
                east: 180.0,
            },
            scale: 70_000_000,
        },
        colour,
    })
}

fn renderer(charts: Vec<Arc<dyn ChartSource>>) -> TileRenderer {
    let mut cat = Catalog::default();
    for c in charts {
        cat.add(c);
    }
    TileRenderer::new(Arc::new(cat), QuiltSettings::default())
}

fn decode(bytes: &[u8]) -> RgbaImage {
    image::load_from_memory(bytes).unwrap().to_rgba8()
}

fn at(img: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
    img.get_pixel(x, y).0
}

const T3: TileId = TileId { z: 3, x: 0, y: 0 };

#[test]
fn packs_not_in_chart_layer() {
    let d = TempDir::new().unwrap();
    let r = renderer(vec![kap(GREEN), pack(&d, "red", None, &[(3, 0, 0, RED)])]);
    let img = decode(&r.render_png(T3, ColourMode::Day).unwrap());
    assert!(
        img.pixels().all(|p| p.0 != RED),
        "a pack pixel in the chart layer"
    );
    assert_eq!(at(&img, 10, 10), GREEN);
}

#[test]
fn pack_layer_transparent_where_pack_has_no_data() {
    let d = TempDir::new().unwrap();
    // Only the top-left quarter of the world has tiles (zoom 1).
    let r = renderer(vec![pack(&d, "q", None, &[(1, 0, 0, RED)])]);
    let layer = r
        .render_pack_png(TileId { z: 0, x: 0, y: 0 }, ColourMode::Day)
        .unwrap()
        .expect("the pack is selected");
    let img = decode(&layer);
    assert_eq!(at(&img, 10, 10), RED);
    assert_eq!(at(&img, 250, 250)[3], 0);
}

#[test]
fn pack_layer_none_without_packs() {
    let r = renderer(vec![kap(GREEN)]);
    assert!(r.render_pack_png(T3, ColourMode::Day).unwrap().is_none());
}

#[test]
fn overlay_pack_drawn_after_finer_base_pack() {
    let d = TempDir::new().unwrap();
    // Base red at zoom 3 (finer), overlay blue at zoom 2 (coarser).
    let r = renderer(vec![
        pack(&d, "base", None, &[(3, 0, 0, RED)]),
        pack(&d, "over", Some("overlay"), &[(2, 0, 0, BLUE)]),
    ]);
    let img = decode(&r.render_pack_png(T3, ColourMode::Day).unwrap().unwrap());
    assert_eq!(at(&img, 100, 100), BLUE);
}

#[test]
fn finer_pack_on_top_within_a_pass() {
    let d = TempDir::new().unwrap();
    let r = renderer(vec![
        pack(&d, "fine", None, &[(3, 0, 0, RED)]),
        pack(&d, "coarse", None, &[(2, 0, 0, BLUE)]),
    ]);
    let img = decode(&r.render_pack_png(T3, ColourMode::Day).unwrap().unwrap());
    assert_eq!(at(&img, 100, 100), RED);
    // The same with the packs added the other way round.
    let d2 = TempDir::new().unwrap();
    let r = renderer(vec![
        pack(&d2, "coarse", None, &[(2, 0, 0, BLUE)]),
        pack(&d2, "fine", None, &[(3, 0, 0, RED)]),
    ]);
    let img = decode(&r.render_pack_png(T3, ColourMode::Day).unwrap().unwrap());
    assert_eq!(at(&img, 100, 100), RED);
}

#[test]
fn night_pack_never_white() {
    let d = TempDir::new().unwrap();
    let r = renderer(vec![pack(&d, "w", None, &[(3, 0, 0, WHITE)])]);
    for (mode, want) in [
        (ColourMode::Day, 255),
        (ColourMode::Dusk, 204),
        (ColourMode::Night, 77),
    ] {
        let img = decode(&r.render_pack_png(T3, mode).unwrap().unwrap());
        let max = img.pixels().flat_map(|p| p.0[..3].to_vec()).max().unwrap();
        assert_eq!(max, want, "{mode:?}");
        assert_eq!(at(&img, 5, 5)[3], 255);
    }
}

#[test]
fn pack_layer_is_cached() {
    let d = TempDir::new().unwrap();
    let r = renderer(vec![pack(&d, "w", None, &[(3, 0, 0, RED)])]);
    let a = r.render_pack_png(T3, ColourMode::Day).unwrap().unwrap();
    let b = r.render_pack_png(T3, ColourMode::Day).unwrap().unwrap();
    assert!(Arc::ptr_eq(&a, &b), "second request redrew the layer");
}

#[test]
fn pack_tile_out_of_range_is_an_error() {
    let r = renderer(vec![]);
    assert!(
        r.render_pack_png(TileId { z: 2, x: 4, y: 0 }, ColourMode::Day)
            .is_err()
    );
}
