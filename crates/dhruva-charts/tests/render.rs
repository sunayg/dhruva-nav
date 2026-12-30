// SPDX-License-Identifier: GPL-3.0-or-later

//! Tile packs draw in the chart tile: over the base map, under every KAP.
//! Overlay packs draw in a tile of their own, above the charts.

#[path = "support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use bsb_writer::{Ref, write_bsb};
use dhruva_charts::palette::sea;
use dhruva_charts::quilt::QuiltSettings;
use dhruva_charts::{
    Band, Catalog, ChartError, ChartInfo, ChartKind, ChartSource, MbTilesChart, TileRenderer,
};
use dhruva_core::{Bounds, ColourMode, LatLon, TileId, lonlat_to_world_px, tile_bounds};
use image::{ImageFormat, Rgba, RgbaImage};
use rusqlite::{Connection, params};
use s57_writer::{CellSpec, write_cell};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use tempfile::TempDir;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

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

// ---- Bands (#106) ----

/// A world-covering stand-in at `path`, of `kind`, filling its tile with
/// one colour (`west_half` limits it to x < 128, as `west_kap`).
fn fake_at(path: &str, kind: ChartKind, colour: [u8; 4], west_half: bool) -> Arc<dyn ChartSource> {
    Arc::new(Kap {
        info: ChartInfo {
            path: PathBuf::from(path),
            name: path.into(),
            kind,
            bounds: Bounds {
                south: -80.0,
                west: -180.0,
                north: 80.0,
                east: 180.0,
            },
            scale: 70_000_000,
        },
        colour,
        west_half,
    })
}

fn kap_at(path: &str, colour: [u8; 4]) -> Arc<dyn ChartSource> {
    fake_at(path, ChartKind::Bsb, colour, false)
}

fn band(paths: &[&str], with_base: bool) -> Band {
    Band {
        charts: paths.iter().map(PathBuf::from).collect::<HashSet<_>>(),
        with_base,
    }
}

fn ranked(charts: Vec<Arc<dyn ChartSource>>, ranks: &[(&str, u32)]) -> TileRenderer {
    let mut cat = Catalog::default();
    for c in charts {
        cat.add(c);
    }
    let rank: HashMap<PathBuf, u32> = ranks.iter().map(|(p, r)| (PathBuf::from(p), *r)).collect();
    TileRenderer::new(
        Arc::new(cat),
        QuiltSettings {
            rank,
            ..QuiltSettings::default()
        },
    )
}

#[test]
fn band_draws_only_its_charts() {
    let r = ranked(
        vec![
            fake_at("a.kap", ChartKind::Bsb, RED, true),
            // A fills the west half of the tile, B all of it.
            kap_at("b.kap", BLUE),
        ],
        &[("a.kap", 0), ("b.kap", 1)],
    );
    let a = decode(
        &r.render_band_png(T3, ColourMode::Day, 0, &band(&["a.kap"], false))
            .unwrap()
            .unwrap(),
    );
    assert_eq!(at(&a, 10, 10), RED);
    assert_eq!(at(&a, 250, 10)[3], 0, "transparent where A has no data");
    assert!(a.pixels().all(|p| p.0 != BLUE), "B showed in A's band");
    let b = decode(
        &r.render_band_png(T3, ColourMode::Day, 1, &band(&["b.kap"], false))
            .unwrap()
            .unwrap(),
    );
    assert_eq!(at(&b, 10, 10), BLUE);
    assert!(b.pixels().all(|p| p.0 != RED), "A showed in B's band");
}

#[test]
fn band_with_base_fills_sea_and_base_map() {
    // The base map covers the west half; the band's KAP is over it.
    let base = fake_at("base.shp", ChartKind::Basemap, BLUE, true);
    let r = ranked(
        vec![base, fake_at("a.kap", ChartKind::Bsb, RED, true)],
        &[("a.kap", 0)],
    );
    let img = decode(
        &r.render_band_png(T3, ColourMode::Day, 0, &band(&["a.kap"], true))
            .unwrap()
            .unwrap(),
    );
    assert_eq!(at(&img, 10, 10), RED, "the band's chart is over the base");
    assert_eq!(at(&img, 250, 10), sea(ColourMode::Day), "sea fill");
    assert!(img.pixels().all(|p| p.0[3] == 255), "opaque");
    // Without the band's KAP the base map shows under nothing.
    let only_base = decode(
        &r.render_band_png(T3, ColourMode::Day, 1, &band(&[], true))
            .unwrap()
            .unwrap(),
    );
    assert_eq!(at(&only_base, 10, 10), BLUE, "base map drawn");
    // And a band without the base has no base map.
    let none = r
        .render_band_png(T3, ColourMode::Day, 2, &band(&[], false))
        .unwrap();
    assert!(none.is_none());
}

#[test]
fn cm93_band_draws_without_base() {
    let r = ranked(
        vec![
            fake_at("cm93", ChartKind::Cm93, RED, true),
            kap_at("other.kap", BLUE),
        ],
        &[("cm93", 0), ("other.kap", 1)],
    );
    let img = decode(
        &r.render_band_png(T3, ColourMode::Day, 0, &band(&["cm93"], false))
            .unwrap()
            .unwrap(),
    );
    assert_eq!(at(&img, 10, 10), RED);
    assert_eq!(at(&img, 250, 10)[3], 0, "transparent around the data");
    assert!(img.pixels().all(|p| p.0 != BLUE));
}

#[test]
fn band_none_when_nothing_selected() {
    let r = ranked(vec![kap_at("a.kap", RED)], &[("a.kap", 0)]);
    // A band of a chart that is not in the catalog, and an empty band.
    assert!(
        r.render_band_png(T3, ColourMode::Day, 0, &band(&["gone.kap"], false))
            .unwrap()
            .is_none()
    );
    assert!(
        r.render_band_png(T3, ColourMode::Day, 1, &band(&[], false))
            .unwrap()
            .is_none()
    );
}

#[test]
fn band_is_cached_by_index() {
    let r = ranked(vec![kap_at("a.kap", RED)], &[("a.kap", 0)]);
    let b = band(&["a.kap"], false);
    let one = r
        .render_band_png(T3, ColourMode::Day, 0, &b)
        .unwrap()
        .unwrap();
    let two = r
        .render_band_png(T3, ColourMode::Day, 0, &b)
        .unwrap()
        .unwrap();
    assert!(Arc::ptr_eq(&one, &two));
}

#[test]
fn band_takes_overlay_packs_in_rank_order() {
    let d = TempDir::new().unwrap();
    let base = pack(&d, "base", None, &[(3, 0, 0, RED)]);
    let over = pack(&d, "over", Some("overlay"), &[(3, 0, 0, BLUE)]);
    let (bp, op) = (
        base.info().path.to_string_lossy().into_owned(),
        over.info().path.to_string_lossy().into_owned(),
    );
    // The overlay pack is in the lower folder: the base pack draws over it.
    let r = ranked(vec![base, over], &[(&bp, 0), (&op, 1)]);
    let img = decode(
        &r.render_band_png(T3, ColourMode::Day, 0, &band(&[&bp, &op], false))
            .unwrap()
            .unwrap(),
    );
    assert_eq!(at(&img, 100, 100), RED);
    // With the folders the other way round the overlay pack is on top.
    let d2 = TempDir::new().unwrap();
    let base = pack(&d2, "base", None, &[(3, 0, 0, RED)]);
    let over = pack(&d2, "over", Some("overlay"), &[(3, 0, 0, BLUE)]);
    let (bp, op) = (
        base.info().path.to_string_lossy().into_owned(),
        over.info().path.to_string_lossy().into_owned(),
    );
    let r = ranked(vec![base, over], &[(&bp, 1), (&op, 0)]);
    let img = decode(
        &r.render_band_png(T3, ColourMode::Day, 0, &band(&[&bp, &op], false))
            .unwrap()
            .unwrap(),
    );
    assert_eq!(at(&img, 100, 100), BLUE);
}

/// A stand-in that draws red, then fails (or panics).
struct Failing {
    info: ChartInfo,
    panic: bool,
}

impl ChartSource for Failing {
    fn info(&self) -> &ChartInfo {
        &self.info
    }
    fn render_into(
        &self,
        _: TileId,
        _: ColourMode,
        _: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        if self.panic {
            panic!("bad chart data");
        }
        Err(ChartError::Unsupported("broken".into()))
    }
}

#[test]
fn failing_chart_skipped_in_band() {
    for panic in [false, true] {
        let bad: Arc<dyn ChartSource> = Arc::new(Failing {
            info: ChartInfo {
                path: PathBuf::from("bad.kap"),
                name: "bad".into(),
                kind: ChartKind::Bsb,
                bounds: Bounds {
                    south: -80.0,
                    west: -180.0,
                    north: 80.0,
                    east: 180.0,
                },
                scale: 70_000_000,
            },
            panic,
        });
        let r = ranked(
            vec![bad, kap_at("good.kap", RED)],
            &[("bad.kap", 0), ("good.kap", 0)],
        );
        let img = decode(
            &r.render_band_png(
                T3,
                ColourMode::Day,
                0,
                &band(&["bad.kap", "good.kap"], false),
            )
            .unwrap()
            .unwrap(),
        );
        assert_eq!(at(&img, 100, 100), RED, "panic={panic}");
        assert_eq!(r.chart_failures(), 1, "panic={panic}");
        // Never kept: it is drawn again each time, and says so.
        let again = r
            .render_band_png_full(
                T3,
                ColourMode::Day,
                0,
                &band(&["bad.kap", "good.kap"], false),
            )
            .unwrap();
        assert!(!again.complete, "panic={panic}");
        assert_eq!(at(&decode(&again.png.unwrap()), 100, 100), RED);
    }
}

/// A stand-in that fails its first draw (a file busy for a moment, say),
/// then fills its tile red.
struct FailsOnce {
    info: ChartInfo,
    tries: std::sync::atomic::AtomicUsize,
}

impl ChartSource for FailsOnce {
    fn info(&self) -> &ChartInfo {
        &self.info
    }
    fn render_into(
        &self,
        _: TileId,
        _: ColourMode,
        canvas: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        if self.tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            return Err(ChartError::Unsupported("busy".into()));
        }
        canvas.fill(tiny_skia::Color::from_rgba8(RED[0], RED[1], RED[2], RED[3]));
        Ok(())
    }
}

fn fails_once(path: &str) -> Arc<dyn ChartSource> {
    Arc::new(FailsOnce {
        info: ChartInfo {
            path: PathBuf::from(path),
            name: path.into(),
            kind: ChartKind::Bsb,
            bounds: Bounds {
                south: -80.0,
                west: -180.0,
                north: 80.0,
                east: 180.0,
            },
            scale: 70_000_000,
        },
        tries: std::sync::atomic::AtomicUsize::new(0),
    })
}

/// #110: a tile drawn while a chart failed says so (it is not complete),
/// is not kept, and the next draw shows the chart.
#[test]
fn tile_drawn_while_a_chart_failed_is_drawn_again() {
    let r = ranked(vec![fails_once("flaky.kap")], &[("flaky.kap", 0)]);
    let first = r.render_png_full(T3, ColourMode::Day).unwrap();
    assert!(!first.complete);
    assert_ne!(at(&decode(&first.png), 100, 100), RED);
    let second = r.render_png_full(T3, ColourMode::Day).unwrap();
    assert!(second.complete);
    assert_eq!(at(&decode(&second.png), 100, 100), RED);
    // Kept now: the same bytes, still complete.
    let third = r.render_png_full(T3, ColourMode::Day).unwrap();
    assert!(third.complete && Arc::ptr_eq(&second.png, &third.png));
    assert_eq!(r.render_png(T3, ColourMode::Day).unwrap(), second.png);

    // The same for a band tile.
    let r = ranked(vec![fails_once("flaky.kap")], &[("flaky.kap", 0)]);
    let b = band(&["flaky.kap"], false);
    let first = r.render_band_png_full(T3, ColourMode::Day, 0, &b).unwrap();
    assert!(!first.complete);
    let second = r.render_band_png_full(T3, ColourMode::Day, 0, &b).unwrap();
    assert!(second.complete);
    assert_eq!(at(&decode(&second.png.unwrap()), 100, 100), RED);
}

fn corner_refs(w: u32, h: u32, b: Bounds) -> Vec<Ref> {
    let (w, h) = (f64::from(w), f64::from(h));
    vec![
        (0.0, 0.0, b.north, b.west),
        (w, 0.0, b.north, b.east),
        (w, h, b.south, b.east),
        (0.0, h, b.south, b.west),
    ]
}

/// A z16 tile the ENC square's east edge (-73.9, lat 40..40.1) crosses, with
/// the pixel column of that edge. Under `kap_vs_enc`: a coarse KAP (1:80 000)
/// covering the tile, a finer ENC (1:20 000) covering its west part.
fn kap_vs_enc(kap_rank: u32, enc_rank: u32) -> (image::RgbaImage, u32) {
    let d = tempfile::tempdir().unwrap();
    let (wx, wy) = lonlat_to_world_px(
        LatLon {
            lat: 40.05,
            lon: -73.9,
        },
        16,
    );
    let tile = TileId {
        z: 16,
        x: (wx / 256.0) as u32,
        y: (wy / 256.0) as u32,
    };
    let col = (wx - f64::from(tile.x) * 256.0) as u32;
    let tb = tile_bounds(tile);
    let b = Bounds {
        south: tb.south - 0.01,
        west: tb.west - 0.01,
        north: tb.north + 0.01,
        east: tb.east + 0.01,
    };
    let kap_path = d.path().join("coarse.kap");
    write_bsb(
        &kap_path,
        4,
        4,
        1,
        &[[0, 0, 0], [0, 0, 255]],
        &[1u8; 16],
        &corner_refs(4, 4, b),
        80_000,
    );
    let enc_path = d.path().join("cell.000");
    write_cell(
        &enc_path,
        CellSpec {
            name: "CELL".into(),
            compilation_scale: 20_000,
            ..CellSpec::default()
        },
    );
    let rep = Catalog::scan(&[d.path().to_path_buf()]);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let mut rank = HashMap::new();
    let mut paths = Vec::new();
    for c in rep.catalog.charts() {
        let r = if c.kind == ChartKind::Bsb {
            kap_rank
        } else {
            enc_rank
        };
        rank.insert(c.path.clone(), r);
        if c.kind == ChartKind::Bsb {
            paths.push(c.path.clone());
        }
    }
    let r = TileRenderer::new(
        Arc::new(rep.catalog),
        QuiltSettings {
            rank,
            ..QuiltSettings::default()
        },
    );
    let band = Band {
        charts: paths.into_iter().collect(),
        with_base: false,
    };
    let img = decode(
        &r.render_band_png(tile, ColourMode::Day, 0, &band)
            .unwrap()
            .expect("the KAP is selected"),
    );
    (img, col)
}

#[test]
fn kap_above_enc_is_not_clipped() {
    // KAP in the top folder (0), ENC below (1): no hole under the ENC.
    let (img, col) = kap_vs_enc(0, 1);
    assert_eq!(at(&img, col - 4, 128), BLUE);
    assert_eq!(at(&img, col + 4, 128), BLUE);
}

#[test]
fn kap_below_finer_enc_is_clipped() {
    // KAP below (1), ENC above (0): the KAP is cut under the ENC's cover.
    let (img, col) = kap_vs_enc(1, 0);
    assert_eq!(at(&img, col - 4, 128)[3], 0, "hole under the ENC");
    assert_eq!(at(&img, col + 4, 128), BLUE);
}

#[test]
fn kap_in_same_folder_as_enc_is_clipped() {
    let (img, col) = kap_vs_enc(0, 0);
    assert_eq!(at(&img, col - 4, 128)[3], 0);
    assert_eq!(at(&img, col + 4, 128), BLUE);
}

#[test]
fn a_too_rough_kap_goes_under_a_base_pack_and_shows_in_its_hole() {
    let d = TempDir::new().unwrap();
    let clear = [0, 0, 0, 0];
    // Zoom 13 tiles: one full, the one east of it empty.
    let base = pack(&d, "base", None, &[(13, 0, 0, GREEN), (13, 1, 0, clear)]);
    // 1:1 000 000 is more than 4 times stretched from zoom 12.
    let mut rough = Kap {
        info: kap(BLUE).info().clone(),
        colour: BLUE,
        west_half: false,
    };
    rough.info.scale = 1_000_000;
    rough.info.bounds.north = 89.0;
    let r = renderer(vec![base, Arc::new(rough)]);
    let shown = |z: u8, x: u32| {
        let tile = TileId { z, x, y: 0 };
        at(
            &decode(&r.render_png(tile, ColourMode::Day).unwrap()),
            128,
            128,
        )
    };
    assert_eq!(shown(13, 0), GREEN, "the pack is finer");
    assert_eq!(shown(13, 1), BLUE, "the KAP in the pack's hole");
}

/// A real 1:100,000 KAP (red) round the middle of zoom-16 tile
/// (32768, 32768), and a pack over the same ground with z16 tiles (blue) in
/// one "harbour" (under that tile's east neighbour) and only a z8 tile
/// (green) elsewhere.
fn kap_and_patchy_pack(d: &TempDir) -> TileRenderer {
    let path = d.path().join("coast.kap");
    let refs = [
        (0.0, 0.0, 0.05, -0.05),
        (4.0, 0.0, 0.05, 0.05),
        (4.0, 4.0, -0.05, 0.05),
        (0.0, 4.0, -0.05, -0.05),
    ];
    let pal = [[0, 0, 0], [255, 0, 0]];
    bsb_writer::write_bsb(&path, 4, 4, 1, &pal, &[1; 16], &refs, 100_000);
    let kap = Arc::new(dhruva_charts::BsbChart::open(&path).unwrap());
    let mut tiles = vec![(8, 128, 128, GREEN)];
    tiles.push((16, HARBOUR.x, HARBOUR.y, BLUE));
    renderer(vec![kap, pack(d, "patchy", None, &tiles)])
}

const HARBOUR: TileId = TileId {
    z: 16,
    x: 32769,
    y: 32768,
};

#[test]
fn a_pack_magnified_far_goes_under_the_kap() {
    let d = TempDir::new().unwrap();
    let r = kap_and_patchy_pack(&d);
    for t in [
        TileId {
            z: 15,
            x: 16385,
            y: 16384,
        },
        TileId {
            z: 16,
            x: 32771,
            y: 32768,
        },
    ] {
        let img = decode(&r.render_png(t, ColourMode::Day).unwrap());
        assert_eq!(at(&img, 128, 128), RED, "zoom {}", t.z);
        // The folder bands draw in the same order.
        let both = [d.path().join("coast.kap"), d.path().join("patchy.mbtiles")];
        let banded = r
            .render_band_png(
                t,
                ColourMode::Day,
                t.z.into(),
                &band(
                    &[both[0].to_str().unwrap(), both[1].to_str().unwrap()],
                    false,
                ),
            )
            .unwrap();
        assert_eq!(at(&decode(&banded.unwrap()), 128, 128), RED, "band");
    }
    // Where the pack has its own z16 tile it is on top.
    let img = decode(&r.render_png(HARBOUR, ColourMode::Day).unwrap());
    assert_eq!(at(&img, 128, 128), BLUE);
}
