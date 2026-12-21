// SPDX-License-Identifier: GPL-3.0-or-later

//! Tile packs draw in the chart tile: over the base map, under every KAP.
//! Overlay packs draw in a tile of their own, above the charts.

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
    /// Fill only the left half of the tile (x < 128). That is the west half
    /// of the world only at z0: a stand-in for tests at z0 (see `west_kap`).
    west_half: bool,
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
        let colour = tiny_skia::Color::from_rgba8(c[0], c[1], c[2], c[3]);
        if self.west_half {
            let mut paint = tiny_skia::Paint::default();
            paint.set_color(colour);
            let rect = tiny_skia::Rect::from_xywh(0.0, 0.0, 128.0, 256.0).expect("rect");
            canvas.fill_rect(rect, &paint, tiny_skia::Transform::identity(), None);
        } else {
            canvas.fill(colour);
        }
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
        west_half: false,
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

/// A KAP stand-in covering only the west half of the world.
fn west_kap(colour: [u8; 4]) -> Arc<dyn ChartSource> {
    Arc::new(Kap {
        info: ChartInfo {
            path: PathBuf::from("half.kap"),
            name: "half".into(),
            kind: ChartKind::Bsb,
            bounds: Bounds {
                south: -80.0,
                west: -180.0,
                north: 80.0,
                east: 0.0,
            },
            scale: 70_000_000,
        },
        colour,
        west_half: true,
    })
}

#[test]
fn kap_hides_coarser_pack() {
    let d = TempDir::new().unwrap();
    // The pack is zoom 2 (coarser than the zoom-3 tile).
    let r = renderer(vec![kap(RED), pack(&d, "blue", None, &[(2, 0, 0, BLUE)])]);
    let img = decode(&r.render_png(T3, ColourMode::Day).unwrap());
    assert_eq!(at(&img, 100, 100), RED);
    assert!(img.pixels().all(|p| p.0 != BLUE), "pack showed over a KAP");
}

#[test]
fn kap_hides_finer_pack() {
    let d = TempDir::new().unwrap();
    // The pack is zoom 4 (finer than the zoom-3 tile): it used to draw over
    // a coarser KAP.
    let r = renderer(vec![
        kap(RED),
        pack(
            &d,
            "blue",
            None,
            &[
                (4, 0, 0, BLUE),
                (4, 1, 0, BLUE),
                (4, 0, 1, BLUE),
                (4, 1, 1, BLUE),
            ],
        ),
    ]);
    let img = decode(&r.render_png(T3, ColourMode::Day).unwrap());
    assert_eq!(at(&img, 100, 100), RED);
    assert!(img.pixels().all(|p| p.0 != BLUE), "pack showed over a KAP");
}

#[test]
fn pack_shows_where_no_kap_has_data() {
    let d = TempDir::new().unwrap();
    // Zoom 1, tile x=0 is the west half, x=1 the east half. The KAP covers
    // the west half only; the pack covers both.
    let t = TileId { z: 0, x: 0, y: 0 };
    let r = renderer(vec![
        west_kap(RED),
        pack(&d, "blue", None, &[(1, 0, 0, BLUE), (1, 1, 0, BLUE)]),
    ]);
    let img = decode(&r.render_png(t, ColourMode::Day).unwrap());
    // Tile 0/0/0: west half is left of x = 128.
    assert_eq!(at(&img, 10, 10), RED);
    assert_eq!(at(&img, 250, 10), BLUE);
}

#[test]
fn pack_draws_over_the_base_map() {
    let d = TempDir::new().unwrap();
    let r = renderer(vec![pack(&d, "blue", None, &[(3, 0, 0, BLUE)])]);
    let img = decode(&r.render_png(T3, ColourMode::Day).unwrap());
    assert_eq!(at(&img, 100, 100), BLUE);
}

#[test]
fn overlay_pack_not_in_chart_tile() {
    let d = TempDir::new().unwrap();
    let r = renderer(vec![
        kap(RED),
        pack(&d, "over", Some("overlay"), &[(3, 0, 0, BLUE)]),
    ]);
    let img = decode(&r.render_png(T3, ColourMode::Day).unwrap());
    assert_eq!(at(&img, 100, 100), RED);
    assert!(img.pixels().all(|p| p.0 != BLUE), "overlay in chart tile");
}

#[test]
fn overlay_pack_never_in_chart_tile_over_base_pack() {
    // Was `overlay_pack_drawn_after_finer_base_pack` (Task 4b): the overlay
    // pass is gone from `render_png`; the overlay tile has the overlay pack.
    let d = TempDir::new().unwrap();
    let r = renderer(vec![
        pack(&d, "base", None, &[(3, 0, 0, RED)]),
        pack(&d, "over", Some("overlay"), &[(2, 0, 0, BLUE)]),
    ]);
    let img = decode(&r.render_png(T3, ColourMode::Day).unwrap());
    assert_eq!(at(&img, 100, 100), RED);
    let ov = decode(&r.render_overlay_png(T3, ColourMode::Day).unwrap().unwrap());
    assert_eq!(at(&ov, 100, 100), BLUE);
}

#[test]
fn overlay_tile_has_overlay_pack() {
    let d = TempDir::new().unwrap();
    let r = renderer(vec![
        kap(RED),
        pack(&d, "over", Some("overlay"), &[(3, 0, 0, BLUE)]),
    ]);
    assert!(r.has_overlay_packs());
    let ov = r.render_overlay_png(T3, ColourMode::Day).unwrap();
    let ov = decode(&ov.expect("an overlay tile"));
    assert_eq!(at(&ov, 100, 100), BLUE);
}

#[test]
fn overlay_tile_transparent_where_no_data() {
    let d = TempDir::new().unwrap();
    // Zoom 1: the overlay pack has the west tile only.
    let t = TileId { z: 1, x: 1, y: 0 };
    let r = renderer(vec![
        kap(RED),
        pack(
            &d,
            "over",
            Some("overlay"),
            &[(1, 0, 0, BLUE), (1, 0, 1, BLUE)],
        ),
    ]);
    let west = TileId { z: 1, x: 0, y: 0 };
    let ov = decode(
        &r.render_overlay_png(west, ColourMode::Day)
            .unwrap()
            .unwrap(),
    );
    assert_eq!(at(&ov, 100, 100), BLUE);
    // East tile: no data, so transparent (or no tile at all).
    if let Some(png) = r.render_overlay_png(t, ColourMode::Day).unwrap() {
        let ov = decode(&png);
        assert!(ov.pixels().all(|p| p.0[3] == 0), "not transparent");
    }
}

#[test]
fn overlay_tile_none_without_overlay_packs() {
    let d = TempDir::new().unwrap();
    let r = renderer(vec![kap(RED), pack(&d, "p", None, &[(3, 0, 0, BLUE)])]);
    assert!(!r.has_overlay_packs());
    assert!(r.render_overlay_png(T3, ColourMode::Day).unwrap().is_none());
}

#[test]
fn overlay_pack_does_not_change_chart_pick() {
    let d = TempDir::new().unwrap();
    // Zoom 8 is far past the KAP's own scale (overzoom).
    let t = TileId {
        z: 8,
        x: 60,
        y: 100,
    };
    let alone = renderer(vec![kap(RED)]);
    let with = renderer(vec![
        kap(RED),
        pack(&d, "over", Some("overlay"), &[(8, 60, 100, BLUE)]),
    ]);
    let a = alone.render_png(t, ColourMode::Day).unwrap();
    let b = with.render_png(t, ColourMode::Day).unwrap();
    assert!(a == b, "the chart tile changed");
    assert_eq!(at(&decode(&b), 100, 100), RED);
}

#[test]
fn overlay_tile_night_never_white() {
    let d = TempDir::new().unwrap();
    let r = renderer(vec![
        kap(RED),
        pack(&d, "w", Some("overlay"), &[(3, 0, 0, WHITE)]),
    ]);
    let ov = decode(
        &r.render_overlay_png(T3, ColourMode::Night)
            .unwrap()
            .unwrap(),
    );
    let max = ov.pixels().flat_map(|p| p.0[..3].to_vec()).max().unwrap();
    assert!(max <= 77, "max channel {max}");
    assert!(max > 0);
}

#[test]
fn finer_pack_on_top_within_a_pass() {
    let d = TempDir::new().unwrap();
    let r = renderer(vec![
        pack(&d, "fine", None, &[(3, 0, 0, RED)]),
        pack(&d, "coarse", None, &[(2, 0, 0, BLUE)]),
    ]);
    let img = decode(&r.render_png(T3, ColourMode::Day).unwrap());
    assert_eq!(at(&img, 100, 100), RED);
    // The same with the packs added the other way round.
    let d2 = TempDir::new().unwrap();
    let r = renderer(vec![
        pack(&d2, "coarse", None, &[(2, 0, 0, BLUE)]),
        pack(&d2, "fine", None, &[(3, 0, 0, RED)]),
    ]);
    let img = decode(&r.render_png(T3, ColourMode::Day).unwrap());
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
        let img = decode(&r.render_png(T3, mode).unwrap());
        let max = img.pixels().flat_map(|p| p.0[..3].to_vec()).max().unwrap();
        assert_eq!(max, want, "{mode:?}");
        assert_eq!(at(&img, 5, 5)[3], 255);
    }
}

/// A tile pack stand-in that cannot draw.
struct BrokenPack {
    info: ChartInfo,
}

impl ChartSource for BrokenPack {
    fn info(&self) -> &ChartInfo {
        &self.info
    }
    fn render_into(
        &self,
        _: TileId,
        _: ColourMode,
        _: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        Err(ChartError::Unsupported("broken pack".into()))
    }
}

#[test]
fn pack_that_fails_to_draw_leaves_the_kap() {
    // Zoom 8 is inside both the KAP's and the pack's range.
    let t = TileId {
        z: 8,
        x: 60,
        y: 100,
    };
    let broken: Arc<dyn ChartSource> = Arc::new(BrokenPack {
        info: ChartInfo {
            path: PathBuf::from("broken.mbtiles"),
            name: "broken".into(),
            kind: ChartKind::MbTiles,
            bounds: Bounds {
                south: -80.0,
                west: -180.0,
                north: 80.0,
                east: 180.0,
            },
            scale: 1_000_000,
        },
    });
    let r = renderer(vec![kap(RED), broken]);
    let img = decode(&r.render_png(t, ColourMode::Day).unwrap());
    assert_eq!(at(&img, 100, 100), RED);
    assert!(img.pixels().all(|p| p.0 == RED), "the KAP did not fill");
    assert_eq!(r.chart_failures(), 1, "the pack was not tried");
}

#[test]
fn overlay_packs_are_picked_on_their_own() {
    // A fine pack (zoom 6, 1:8.7 M) under a coarse overlay pack (zoom 3),
    // no KAP. At zoom 3 (1:70 M) the fine pack only shows through the x24
    // zoom-out a pack gets when no coarser chart of its kind overlaps it.
    // Were the overlay pack in the chart quilt it would count as that coarser
    // chart: the fine pack would stop at about 1:35 M, and drop out here
    // (the coarse pack, not the fine one, would show).
    let d = TempDir::new().unwrap();
    let fine: Vec<_> = (0..8)
        .flat_map(|x| (0..8).map(move |y| (6, x, y, RED)))
        .collect();
    let r = renderer(vec![
        pack(&d, "fine", None, &fine),
        pack(&d, "over", Some("overlay"), &[(3, 0, 0, BLUE)]),
    ]);
    let img = decode(&r.render_png(T3, ColourMode::Day).unwrap());
    assert_eq!(at(&img, 100, 100), RED);
    assert!(img.pixels().all(|p| p.0 != BLUE), "overlay in chart tile");
    // The overlay pack still has its own tile.
    let ov = decode(&r.render_overlay_png(T3, ColourMode::Day).unwrap().unwrap());
    assert_eq!(at(&ov, 100, 100), BLUE);
}

#[test]
fn renderer_reports_its_detail() {
    let mut cat = Catalog::default();
    cat.add(kap(RED));
    let r = TileRenderer::new(
        Arc::new(cat),
        QuiltSettings {
            detail: 3,
            ..QuiltSettings::default()
        },
    );
    assert_eq!(r.detail(), 3);
}
