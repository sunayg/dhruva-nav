// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-cm93/tests/support/cm93_writer.rs"]
mod cm93_writer;
#[path = "support/gshhs_writer.rs"]
mod gshhs_writer;

use bsb_writer::{Ref, write_bsb};
use dhruva_charts::palette::{land, sea};
use dhruva_charts::quilt::QuiltSettings;
use dhruva_charts::{
    Catalog, ChartError, ChartInfo, ChartKind, ChartSource, PreparedCache, TileRenderer,
};
use dhruva_core::{Bounds, ColourMode, LatLon, TileId, lonlat_to_world_px, tile_bounds};
use shapefile::{Point, Polygon, PolygonRing, ShapeWriter};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn corner_refs(w: u32, h: u32, b: Bounds) -> Vec<Ref> {
    let (w, h) = (f64::from(w), f64::from(h));
    vec![
        (0.0, 0.0, b.north, b.west),
        (w, 0.0, b.north, b.east),
        (w, h, b.south, b.east),
        (0.0, h, b.south, b.west),
    ]
}

/// One-colour KAP covering `b`.
fn solid_kap(path: &Path, b: Bounds, rgb: [u8; 3], scale: u32) {
    let pal = [[0, 0, 0], rgb];
    let px = vec![1u8; 16];
    write_bsb(path, 4, 4, 1, &pal, &px, &corner_refs(4, 4, b), scale);
}

fn grow(b: Bounds, d: f64) -> Bounds {
    Bounds {
        south: b.south - d,
        west: b.west - d,
        north: b.north + d,
        east: b.east + d,
    }
}

fn decode(png: &[u8]) -> image::RgbaImage {
    image::load_from_memory(png).unwrap().to_rgba8()
}

fn scan(dir: &Path) -> dhruva_charts::ScanReport {
    Catalog::scan(&[dir.to_path_buf()])
}

fn pt(lat: f64, lon: f64) -> Point {
    Point::new(lon, lat)
}

fn write_shp_basemap(dir: &Path) {
    let ring = vec![
        pt(10.0, 70.0),
        pt(11.0, 70.0),
        pt(11.0, 71.0),
        pt(10.0, 71.0),
        pt(10.0, 70.0),
    ];
    let mut w = ShapeWriter::from_path(dir.join("basemap_low.shp")).unwrap();
    w.write_shape(&Polygon::new(PolygonRing::Outer(ring)))
        .unwrap();
    w.finalize().unwrap();
}

/// z6 tile holding the test island (10-11 N, 70-71 E).
fn island_tile() -> TileId {
    let (x, y) = lonlat_to_world_px(
        LatLon {
            lat: 10.5,
            lon: 70.5,
        },
        6,
    );
    TileId {
        z: 6,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    }
}

fn write_gshhs_dir(dir: &Path) {
    gshhs_writer::write_gshhs(
        &dir.join("poly-l-1.dat"),
        &gshhs_writer::land_square(10.0, 70.0, 11.0, 71.0),
    );
}

#[test]
fn scan_skips_corrupt_file_and_reports_it() {
    let d = tempfile::tempdir().unwrap();
    let tile = TileId {
        z: 8,
        x: 140,
        y: 100,
    };
    solid_kap(
        &d.path().join("good.kap"),
        tile_bounds(tile),
        [255, 0, 0],
        500_000,
    );
    let bytes = fs::read(d.path().join("good.kap")).unwrap();
    fs::write(d.path().join("bad.kap"), &bytes[..bytes.len() / 3]).unwrap();
    fs::write(d.path().join("notes.txt"), "hello").unwrap();
    let rep = scan(d.path());
    assert_eq!(rep.catalog.charts().len(), 1);
    assert_eq!(rep.errors.len(), 1);
    assert!(rep.errors[0].0.ends_with("bad.kap"));
    assert_eq!(rep.catalog.charts()[0].kind, ChartKind::Bsb);
}

#[test]
fn scan_is_recursive_case_insensitive_and_reports_corrupt_mbtiles() {
    let d = tempfile::tempdir().unwrap();
    let sub = d.path().join("a").join("b");
    fs::create_dir_all(&sub).unwrap();
    let tile = TileId {
        z: 8,
        x: 140,
        y: 100,
    };
    solid_kap(&sub.join("UP.KAP"), tile_bounds(tile), [1, 2, 3], 500_000);
    fs::write(d.path().join("junk.mbtiles"), "not sqlite").unwrap();
    let rep = scan(d.path());
    assert_eq!(rep.catalog.charts().len(), 1);
    assert_eq!(rep.errors.len(), 1);
    assert!(rep.errors[0].0.ends_with("junk.mbtiles"));
    // Overlapping folders do not list a chart twice.
    let rep2 = Catalog::scan(&[d.path().to_path_buf(), sub.clone()]);
    assert_eq!(rep2.catalog.charts().len(), 1);
}

#[test]
fn missing_scan_dir_is_an_error_not_a_panic() {
    let rep = Catalog::scan(&[PathBuf::from("/nonexistent/dhruva/charts")]);
    assert_eq!(rep.catalog.charts().len(), 0);
    assert_eq!(rep.errors.len(), 1);
}

#[test]
fn scan_finds_both_basemap_kinds_and_prefers_shapefile() {
    let d = tempfile::tempdir().unwrap();
    let shp = d.path().join("osm");
    let gs = d.path().join("gshhg");
    fs::create_dir_all(&shp).unwrap();
    fs::create_dir_all(&gs).unwrap();
    write_shp_basemap(&shp);
    write_gshhs_dir(&gs);
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    // The shapefile's own .shp/.shx files are not charts of their own.
    assert_eq!(rep.catalog.charts().len(), 2);
    assert!(
        rep.catalog
            .charts()
            .iter()
            .all(|c| c.kind == ChartKind::Basemap)
    );
    let tile = island_tile();
    let used = rep
        .catalog
        .charts_for(tile, &rep.catalog.quilt(QuiltSettings::default()));
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].info().path, shp);
    // With only GSHHG present it is used.
    let only = scan(&gs);
    assert_eq!(
        only.catalog
            .charts_for(tile, &only.catalog.quilt(QuiltSettings::default()))
            .len(),
        1
    );
}

#[test]
fn catalog_skips_importing_folders() {
    let d = tempfile::tempdir().unwrap();
    let tile = TileId {
        z: 8,
        x: 140,
        y: 100,
    };
    solid_kap(
        &d.path().join("good.kap"),
        tile_bounds(tile),
        [9, 9, 9],
        500_000,
    );
    // A half-copied import: a valid chart and a cut-off one.
    let staging = d.path().join(".importing-abc");
    fs::create_dir_all(&staging).unwrap();
    solid_kap(
        &staging.join("other.kap"),
        tile_bounds(tile),
        [1, 2, 3],
        500_000,
    );
    fs::write(staging.join("cut.kap"), [0u8, 5, 22, 7]).unwrap();
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 1);
}

#[test]
fn catalog_skips_import_record() {
    let d = tempfile::tempdir().unwrap();
    let tile = TileId {
        z: 8,
        x: 140,
        y: 100,
    };
    let set = d.path().join("set");
    fs::create_dir_all(&set).unwrap();
    solid_kap(&set.join("good.kap"), tile_bounds(tile), [9, 9, 9], 500_000);
    fs::write(
        set.join(".dhruva-import"),
        br#"{"source":"x","imported_ms":1}"#,
    )
    .unwrap();
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 1);
}

#[test]
fn scan_ignores_macos_resource_forks() {
    let d = tempfile::tempdir().unwrap();
    let tile = TileId {
        z: 8,
        x: 140,
        y: 100,
    };
    solid_kap(
        &d.path().join("good.kap"),
        tile_bounds(tile),
        [9, 9, 9],
        500_000,
    );
    fs::write(d.path().join("._good.kap"), [0u8, 5, 22, 7]).unwrap();
    fs::write(d.path().join("._x.mbtiles"), [0u8, 5, 22, 7]).unwrap();
    let bm = d.path().join("bm");
    fs::create_dir_all(&bm).unwrap();
    write_shp_basemap(&bm);
    fs::write(bm.join("._basemap_high.shp"), [0u8, 5, 22, 7]).unwrap();
    fs::write(bm.join("._poly-l-1.dat"), [0u8, 5, 22, 7]).unwrap();
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 2);
}

#[test]
fn finer_chart_drawn_on_top() {
    let d = tempfile::tempdir().unwrap();
    // z15: inside the 1:20k chart's range, so both charts are drawn.
    let tile = TileId {
        z: 15,
        x: 2900 << 3,
        y: 1800 << 3,
    };
    let b = grow(tile_bounds(tile), 0.01);
    // Path order is the opposite of drawing order on purpose.
    solid_kap(&d.path().join("a_fine.kap"), b, [0, 0, 255], 20_000);
    solid_kap(&d.path().join("b_coarse.kap"), b, [255, 0, 0], 200_000);
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let order: Vec<u32> = rep
        .catalog
        .charts_for(tile, &rep.catalog.quilt(QuiltSettings::default()))
        .iter()
        .map(|c| c.info().scale)
        .collect();
    assert_eq!(order, vec![200_000, 20_000]);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let img = decode(&r.render_png(tile, ColourMode::Day).unwrap());
    assert_eq!(img.dimensions(), (256, 256));
    assert_eq!(img.get_pixel(128, 128).0, [0, 0, 255, 255]);
}

#[test]
fn too_detailed_chart_skipped_at_low_zoom() {
    let d = tempfile::tempdir().unwrap();
    // Small enough for a picture of this scale to be made of it.
    let world = Bounds {
        south: -2.0,
        west: -2.0,
        north: 2.0,
        east: 2.0,
    };
    solid_kap(&d.path().join("harbour.kap"), world, [0, 0, 0], 5_000);
    let cat = scan(d.path()).catalog;
    assert_eq!(cat.charts().len(), 1);
    assert!(
        cat.charts_for(
            TileId { z: 4, x: 8, y: 7 },
            &cat.quilt(QuiltSettings::default())
        )
        .is_empty()
    );
    assert!(
        cat.charts_for(
            TileId {
                z: 12,
                x: 2048,
                y: 2048
            },
            &cat.quilt(QuiltSettings::default())
        )
        .is_empty()
    );
    assert_eq!(
        cat.charts_for(
            TileId {
                z: 14,
                x: 8192,
                y: 8192
            },
            &cat.quilt(QuiltSettings::default())
        )
        .len(),
        1
    );
}

#[test]
fn far_chart_not_selected() {
    let d = tempfile::tempdir().unwrap();
    let tile = TileId {
        z: 8,
        x: 140,
        y: 100,
    };
    solid_kap(
        &d.path().join("a.kap"),
        tile_bounds(tile),
        [1, 1, 1],
        500_000,
    );
    let cat = scan(d.path()).catalog;
    assert_eq!(
        cat.charts_for(tile, &cat.quilt(QuiltSettings::default()))
            .len(),
        1
    );
    assert!(
        cat.charts_for(
            TileId {
                z: 8,
                x: 10,
                y: 100
            },
            &cat.quilt(QuiltSettings::default())
        )
        .is_empty()
    );
}

#[test]
fn uncovered_tile_is_sea() {
    let r = TileRenderer::new(Arc::new(Catalog::default()), QuiltSettings::default());
    for mode in [ColourMode::Day, ColourMode::Dusk, ColourMode::Night] {
        let img = decode(&r.render_png(TileId { z: 5, x: 3, y: 4 }, mode).unwrap());
        assert!(img.pixels().all(|p| p.0 == sea(mode)));
    }
}

#[test]
fn render_is_cached() {
    let r = TileRenderer::new(Arc::new(Catalog::default()), QuiltSettings::default());
    let t = TileId { z: 3, x: 1, y: 2 };
    let a = r.render_png(t, ColourMode::Day).unwrap();
    let b = r.render_png(t, ColourMode::Day).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    // Colour mode is part of the key.
    let n = r.render_png(t, ColourMode::Night).unwrap();
    assert!(!Arc::ptr_eq(&a, &n));
}

#[test]
fn basemap_land_over_sea() {
    let d = tempfile::tempdir().unwrap();
    write_shp_basemap(d.path());
    let cat = scan(d.path()).catalog;
    let r = TileRenderer::new(Arc::new(cat), QuiltSettings::default());
    let tile = island_tile();
    let img = decode(&r.render_png(tile, ColourMode::Day).unwrap());
    let colours: std::collections::HashSet<[u8; 4]> = img.pixels().map(|p| p.0).collect();
    assert!(colours.contains(&land(ColourMode::Day)));
    assert!(colours.contains(&sea(ColourMode::Day)));
}

struct Failing(ChartInfo);

impl ChartSource for Failing {
    fn info(&self) -> &ChartInfo {
        &self.0
    }
    fn render_into(
        &self,
        _: TileId,
        _: ColourMode,
        _: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        Err(ChartError::Corrupt("always fails".into()))
    }
}

#[test]
fn failing_chart_does_not_blank_tile() {
    let d = tempfile::tempdir().unwrap();
    // z13: the 1:100k chart is the quilt reference, so all three are drawn.
    let tile = TileId {
        z: 13,
        x: 140 << 5,
        y: 100 << 5,
    };
    let b = grow(tile_bounds(tile), 0.01);
    solid_kap(&d.path().join("good.kap"), b, [0, 200, 0], 500_000);
    let mut cat = scan(d.path()).catalog;
    // Coarser than the good chart, so it is tried first; and finer, tried last.
    for scale in [2_000_000, 100_000] {
        cat.add(Arc::new(Failing(ChartInfo {
            path: PathBuf::from("bad"),
            name: "bad".into(),
            kind: ChartKind::Bsb,
            bounds: b,
            scale,
        })));
    }
    let r = TileRenderer::new(Arc::new(cat), QuiltSettings::default());
    let img = decode(&r.render_png(tile, ColourMode::Day).unwrap());
    assert_eq!(img.get_pixel(128, 128).0, [0, 200, 0, 255]);
    assert_eq!(r.chart_failures(), 2);
}

#[test]
fn out_of_range_tiles_are_errors_not_panics() {
    let r = TileRenderer::new(Arc::new(Catalog::default()), QuiltSettings::default());
    let bad = [
        TileId { z: 23, x: 0, y: 0 },
        TileId { z: 255, x: 0, y: 0 },
        TileId { z: 3, x: 8, y: 0 },
        TileId { z: 3, x: 0, y: 8 },
        TileId { z: 0, x: 1, y: 0 },
        TileId {
            z: 22,
            x: u32::MAX,
            y: 0,
        },
    ];
    for t in bad {
        assert!(
            matches!(
                r.render_png(t, ColourMode::Day),
                Err(ChartError::Unsupported(_))
            ),
            "{t:?}"
        );
    }
    assert!(
        r.render_png(
            TileId {
                z: 22,
                x: 4_194_303,
                y: 4_194_303
            },
            ColourMode::Day
        )
        .is_ok()
    );
    assert!(
        Catalog::default()
            .charts_for(
                TileId { z: 200, x: 0, y: 0 },
                &Catalog::default().quilt(QuiltSettings::default())
            )
            .is_empty()
    );
}

#[test]
fn renderer_is_send_sync_and_works_across_threads() {
    fn assert_ss<T: Send + Sync>() {}
    assert_ss::<TileRenderer>();
    assert_ss::<Catalog>();
    let d = tempfile::tempdir().unwrap();
    let tile = TileId {
        z: 8,
        x: 140,
        y: 100,
    };
    solid_kap(
        &d.path().join("a.kap"),
        grow(tile_bounds(tile), 0.01),
        [5, 6, 7],
        500_000,
    );
    let r = Arc::new(TileRenderer::new(
        Arc::new(scan(d.path()).catalog),
        QuiltSettings::default(),
    ));
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let r = r.clone();
            std::thread::spawn(move || r.render_png(tile, ColourMode::Day).unwrap())
        })
        .collect();
    let first = r.render_png(tile, ColourMode::Day).unwrap();
    for h in handles {
        let png = h.join().unwrap();
        assert_eq!(*png, *first);
    }
    assert_eq!(decode(&first).get_pixel(10, 10).0, [5, 6, 7, 255]);
}

#[test]
fn cache_holds_at_most_512_tiles() {
    let r = TileRenderer::new(Arc::new(Catalog::default()), QuiltSettings::default());
    let first = r
        .render_png(TileId { z: 10, x: 0, y: 0 }, ColourMode::Day)
        .unwrap();
    for x in 1..=512u32 {
        r.render_png(TileId { z: 10, x, y: 0 }, ColourMode::Day)
            .unwrap();
    }
    let again = r
        .render_png(TileId { z: 10, x: 0, y: 0 }, ColourMode::Day)
        .unwrap();
    assert!(
        !Arc::ptr_eq(&first, &again),
        "oldest entry should be evicted"
    );
}

#[test]
fn a_chart_that_panics_while_opening_is_reported_and_scanning_goes_on() {
    let dir = tempfile::TempDir::new().unwrap();
    let b = Bounds {
        south: 10.0,
        west: 70.0,
        north: 11.0,
        east: 71.0,
    };
    solid_kap(&dir.path().join("a.kap"), b, [200, 0, 0], 50_000);
    solid_kap(&dir.path().join("boom.kap"), b, [0, 200, 0], 50_000);
    solid_kap(&dir.path().join("c.kap"), b, [0, 0, 200], 50_000);
    let cells = PreparedCache::new(dir.path().to_path_buf(), 1 << 20);
    let open = move |p: &Path| {
        if p.ends_with("boom.kap") {
            panic!("reader bug");
        }
        Catalog::open_file(p, &cells)
    };
    let report = Catalog::scan_with(&[dir.path().to_path_buf()], &open);
    assert_eq!(report.catalog.charts().len(), 2);
    assert_eq!(report.errors.len(), 1);
    let (p, e) = &report.errors[0];
    assert!(p.ends_with("boom.kap"), "{p:?}");
    assert!(e.to_string().contains("reader bug"), "{e}");
}

/// Draws nothing; panics instead.
struct Panicky(ChartInfo);

impl ChartSource for Panicky {
    fn info(&self) -> &ChartInfo {
        &self.0
    }
    fn render_into(
        &self,
        _: TileId,
        _: ColourMode,
        _: &mut tiny_skia::Pixmap,
    ) -> Result<(), ChartError> {
        panic!("render bug")
    }
}

#[test]
fn a_chart_that_panics_while_drawing_is_skipped() {
    let dir = tempfile::TempDir::new().unwrap();
    let b = Bounds {
        south: 10.0,
        west: 70.0,
        north: 11.0,
        east: 71.0,
    };
    solid_kap(&dir.path().join("a.kap"), b, [200, 0, 0], 50_000);
    let mut cat = scan(dir.path()).catalog;
    cat.add(Arc::new(Panicky(ChartInfo {
        path: dir.path().join("panicky"),
        name: "panicky".into(),
        kind: ChartKind::Bsb,
        bounds: b,
        scale: 50_000,
    })));
    let r = TileRenderer::new(Arc::new(cat), QuiltSettings::default());
    let (x, y) = lonlat_to_world_px(
        LatLon {
            lat: 10.5,
            lon: 70.5,
        },
        9,
    );
    let t = TileId {
        z: 9,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    };
    let png = r.render_png(t, ColourMode::Day).unwrap();
    let img = decode(&png);
    let (px, py) = ((x % 256.0) as u32, (y % 256.0) as u32);
    assert_eq!(img.get_pixel(px, py).0, [200, 0, 0, 255]);
    assert_eq!(r.chart_failures(), 1);
}

#[test]
fn unreadable_lists_missing_and_unreadable_folders_only() {
    let tmp = tempfile::tempdir().unwrap();
    let ok = tmp.path().join("ok");
    let missing = tmp.path().join("missing");
    fs::create_dir(&ok).unwrap();
    // A shapefile base map name with junk contents: it fails to open.
    fs::write(ok.join("basemap_low.shp"), b"junk").unwrap();
    let r = Catalog::scan(&[ok.clone(), missing.clone()]);
    assert_eq!(r.unreadable, vec![missing]);
    assert!(r.errors.iter().any(|(p, _)| p == &ok)); // base map error still reported
    assert!(!r.complete);
}

#[cfg(unix)]
#[test]
fn unreadable_lists_a_subfolder_without_read_permission() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let top = tmp.path().join("top");
    let locked = top.join("locked");
    fs::create_dir_all(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    // Root ignores permissions: nothing to test then.
    let can_read = fs::read_dir(&locked).is_ok();
    let r = Catalog::scan(std::slice::from_ref(&top));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if can_read {
        return;
    }
    assert_eq!(r.unreadable, vec![locked]);
}

// ---- CM93 sets ----

fn cm93_cell(level: char, index: i32) -> Vec<u8> {
    cm93_writer::CellWriter::new(level, index).bytes()
}

/// A set at `root` with one E cell. No dictionary.
fn write_cm93_root(root: &Path) {
    let cells = [("20261221/E/00000000.E", cm93_cell('E', 4_200_300))];
    let cells: Vec<(&str, Vec<u8>)> = cells.iter().map(|(p, b)| (*p, b.clone())).collect();
    cm93_writer::write_set(root, false, &cells);
}

/// The made-up dictionary files, copied into `dir`.
fn copy_dict(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict");
    for e in fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        fs::copy(e.path(), dir.join(e.file_name())).unwrap();
    }
}

#[test]
fn cm93_set_is_one_entry() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("cm93");
    write_cm93_root(&root);
    copy_dict(&root);
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let charts = rep.catalog.charts();
    assert_eq!(charts.len(), 1);
    assert_eq!(charts[0].kind, ChartKind::Cm93);
    assert_eq!(charts[0].name, "CM93: cm93");
}

#[test]
fn nested_root_not_added_twice() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("cm93");
    write_cm93_root(&root);
    write_cm93_root(&root.join("copy"));
    copy_dict(&root);
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 1);
}

#[test]
fn cm93_sets_lists_the_set() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("cm93");
    write_cm93_root(&root);
    copy_dict(&root);
    solid_kap(
        &d.path().join("a.kap"),
        tile_bounds(TileId {
            z: 8,
            x: 140,
            y: 100,
        }),
        [1, 2, 3],
        500_000,
    );
    let rep = scan(d.path());
    assert_eq!(rep.catalog.charts().len(), 2);
    let sets = rep.catalog.cm93_sets();
    assert_eq!(sets.len(), 1);
    assert!(sets[0].as_cm93().is_some());
    assert_eq!(sets[0].info().kind, ChartKind::Cm93);
}

#[test]
fn dictionary_in_parent_folder_opens() {
    let d = tempfile::tempdir().unwrap();
    copy_dict(d.path());
    let root = d.path().join("cm93");
    write_cm93_root(&root);
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.cm93_sets().len(), 1);
}

#[test]
fn dictionary_above_the_scanned_folder_is_not_used() {
    let d = tempfile::tempdir().unwrap();
    copy_dict(d.path());
    let top = d.path().join("charts");
    write_cm93_root(&top.join("cm93"));
    let rep = scan(&top);
    assert!(rep.catalog.cm93_sets().is_empty());
    assert_eq!(rep.errors.len(), 1);
}

#[test]
fn rootlike_folder_without_dictionary_loads_kaps() {
    let d = tempfile::tempdir().unwrap();
    let sub = d.path().join("20261221/A");
    fs::create_dir_all(&sub).unwrap();
    solid_kap(
        &sub.join("chart.kap"),
        tile_bounds(TileId {
            z: 8,
            x: 140,
            y: 100,
        }),
        [1, 2, 3],
        500_000,
    );
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 1);
    assert_eq!(rep.catalog.charts()[0].kind, ChartKind::Bsb);
}

#[test]
fn rootlike_folder_with_cell_files_and_no_dictionary_errors_once() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("cm93");
    write_cm93_root(&root);
    let rep = scan(d.path());
    assert!(rep.catalog.charts().is_empty());
    assert_eq!(rep.errors.len(), 1);
    assert_eq!(rep.errors[0].0, root);
    assert!(matches!(
        &rep.errors[0].1,
        ChartError::Unsupported(m) if m == "CM93 set without its dictionary files"
    ));
}

#[test]
fn cm93_set_that_fails_to_open_is_one_named_error() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("cm93");
    write_cm93_root(&root);
    copy_dict(&root);
    // An opener that refuses the folder, as `Cm93Set::open` can.
    let want = root.clone();
    let open = move |p: &Path| -> Option<Result<Arc<dyn ChartSource>, ChartError>> {
        if p == want {
            Some(Err(ChartError::Corrupt("no".into())))
        } else {
            None
        }
    };
    let rep = Catalog::scan_with(&[d.path().to_path_buf()], &open);
    assert_eq!(rep.errors.len(), 1);
    assert_eq!(rep.errors[0].0, root);
    assert!(rep.catalog.charts().is_empty());
}

#[test]
fn kaps_in_a_lookalike_folder_survive_a_dictionary_above() {
    let d = tempfile::tempdir().unwrap();
    copy_dict(d.path());
    write_cm93_root(&d.path().join("x"));
    let y = d.path().join("y/20261221/A");
    fs::create_dir_all(&y).unwrap();
    solid_kap(
        &y.join("chart.kap"),
        tile_bounds(TileId {
            z: 8,
            x: 140,
            y: 100,
        }),
        [1, 2, 3],
        500_000,
    );
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 2);
    assert_eq!(rep.catalog.cm93_sets().len(), 1);
    assert!(
        rep.catalog
            .charts()
            .iter()
            .any(|c| c.kind == ChartKind::Bsb)
    );
}

#[test]
fn set_opens_when_the_chart_folder_has_dotdot() {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir(d.path().join("sub")).unwrap();
    copy_dict(d.path());
    write_cm93_root(&d.path().join("cm93"));
    let rep = scan(&d.path().join("sub").join(".."));
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.cm93_sets().len(), 1);
}

#[test]
fn cell_search_reaches_block_level_cell() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("cm93");
    let cells = [("00300420/A/A0300420.A", cm93_cell('A', 4_200_300))];
    let cells: Vec<(&str, Vec<u8>)> = cells.iter().map(|(p, b)| (*p, b.clone())).collect();
    cm93_writer::write_set(&root, false, &cells);
    copy_dict(&root);
    let rep = scan(d.path());
    assert_eq!(rep.catalog.cm93_sets().len(), 1);
}

/// `top/cm93` is a link to a set that lies outside `top`.
#[cfg(unix)]
fn linked_set(dict_in_top: bool) -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let top = d.path().join("top");
    fs::create_dir_all(&top).unwrap();
    let outside = d.path().join("outside/cm93");
    write_cm93_root(&outside);
    if dict_in_top {
        copy_dict(&top);
    } else {
        copy_dict(&outside);
    }
    std::os::unix::fs::symlink(&outside, top.join("cm93")).unwrap();
    (d, top)
}

#[cfg(unix)]
#[test]
fn symlinked_set_with_dictionary_in_top_opens() {
    let (_d, top) = linked_set(true);
    let rep = scan(&top);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 1);
    assert_eq!(rep.catalog.cm93_sets().len(), 1);
}

#[cfg(unix)]
#[test]
fn symlinked_set_with_dictionary_inside_opens() {
    let (_d, top) = linked_set(false);
    let rep = scan(&top);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 1);
    assert_eq!(rep.catalog.cm93_sets().len(), 1);
}

#[test]
fn catalog_skips_download_and_replaced() {
    let d = tempfile::tempdir().unwrap();
    let tile = TileId {
        z: 8,
        x: 140,
        y: 100,
    };
    solid_kap(
        &d.path().join("good.kap"),
        tile_bounds(tile),
        [9, 9, 9],
        500_000,
    );
    for work in [".download-1", ".replaced-1"] {
        let dir = d.path().join(work);
        fs::create_dir_all(&dir).unwrap();
        solid_kap(
            &dir.join("other.kap"),
            tile_bounds(tile),
            [1, 2, 3],
            500_000,
        );
    }
    let rep = scan(d.path());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 1);
}

fn one_kap_folder() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let charts = tmp.path().join("charts");
    fs::create_dir_all(charts.join("kap")).unwrap();
    solid_kap(
        &charts.join("kap/a.kap"),
        Bounds {
            south: 1.0,
            west: 1.0,
            north: 2.0,
            east: 2.0,
        },
        [0, 0, 255],
        50_000,
    );
    (tmp, charts)
}

#[test]
fn a_link_back_up_the_tree_is_walked_once() {
    let (_tmp, charts) = one_kap_folder();
    std::os::unix::fs::symlink(&charts, charts.join("kap/loop")).unwrap();
    let rep = scan(&charts);
    assert_eq!(rep.catalog.charts().len(), 1);
    assert!(rep.complete);
}

#[test]
fn a_folder_linked_twice_is_walked_once() {
    let (_tmp, charts) = one_kap_folder();
    std::os::unix::fs::symlink(charts.join("kap"), charts.join("again")).unwrap();
    let rep = scan(&charts);
    let paths: Vec<PathBuf> = rep
        .catalog
        .charts()
        .iter()
        .map(|c| c.path.clone())
        .collect();
    assert_eq!(paths, vec![charts.join("again/a.kap")], "the first by name");
}

#[test]
fn overlapping_chart_folders_list_each_chart_once() {
    let (_tmp, charts) = one_kap_folder();
    let rep = Catalog::scan(&[charts.clone(), charts.join("kap")]);
    assert_eq!(rep.catalog.charts().len(), 1);
}
