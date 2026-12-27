// SPDX-License-Identifier: GPL-3.0-or-later

//! Chart folder order (issue #106): the saved order, ranks, draw bands and
//! the tiles of one band.

mod common;

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-cm93/tests/support/cm93_writer.rs"]
mod cm93_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::path::{Path, PathBuf};

use common::{FakeClock, config, drain, open};
use dhruva_charts::ChartKind;
use dhruva_cm93::{Level, cell_index, cell_rel_path};
use dhruva_core::{Bounds, ColourMode, LatLon, TileId, lonlat_to_world_px, tile_bounds};
use dhruva_engine::{ChartBand, Engine, EngineError, EngineEvent, ViewArea};
use dhruva_s52::LOGICAL_PX_PER_MM;
use s57_writer::{BUOY, CellSpec, write_cell};
use tempfile::TempDir;

const RASTER: ChartBand = ChartBand { vector: false };
const VECTOR: ChartBand = ChartBand { vector: true };

const HERE: LatLon = LatLon {
    lat: 40.03,
    lon: -73.98,
};

fn tile_at(p: LatLon, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(p, z);
    TileId {
        z,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    }
}

fn view() -> ViewArea {
    ViewArea {
        centre: HERE,
        bounds: tile_bounds(tile_at(HERE, 15)),
        z: 15,
    }
}

fn solid_kap(path: &Path, scale: u32) {
    let tb = tile_bounds(tile_at(HERE, 15));
    let b = Bounds {
        south: tb.south - 0.2,
        west: tb.west - 0.2,
        north: tb.north + 0.2,
        east: tb.east + 0.2,
    };
    let refs = [
        (0.0, 0.0, b.north, b.west),
        (4.0, 0.0, b.north, b.east),
        (4.0, 4.0, b.south, b.east),
        (0.0, 4.0, b.south, b.west),
    ];
    bsb_writer::write_bsb(
        path,
        4,
        4,
        1,
        &[[0, 0, 0], [200, 20, 20]],
        &[1u8; 16],
        &refs,
        scale,
    );
}

fn write_pack(path: &Path, overlay: bool) {
    let t = tile_at(HERE, 15);
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )
    .unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(256, 256, image::Rgba([255, 0, 255, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    db.execute(
        "INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![t.z, t.x, (1u32 << t.z) - 1 - t.y, png.into_inner()],
    )
    .unwrap();
    if overlay {
        db.execute("INSERT INTO metadata VALUES ('type', 'overlay')", [])
            .unwrap();
    }
}

fn le(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn cm93_cell(index: u32) -> cm93_writer::CellWriter {
    let mut w = cm93_writer::CellWriter::new('E', index as i32);
    let (lo, hi) = (2000u16, 63000u16);
    let a = w.edge(&[(lo, lo), (lo, hi), (hi, hi)]);
    let b = w.edge(&[(hi, hi), (hi, lo), (lo, lo)]);
    let mut attrs = vec![12u8, 1, 6];
    attrs.extend(b"20150312\0");
    w.object_n(1, 4 | 0x80, &le(&[2, a, b]), 2, &attrs);
    let p = w.point2d(32000, 32000);
    w.object(6, 1, &le(&[p]), &[]);
    w
}

/// A CM93 set holding the cell around the ENC test cell's buoy.
fn write_cm93(set: &Path) {
    let index = cell_index(BUOY.0, BUOY.1, Level::E);
    let w = cm93_cell(index);
    let rel = cell_rel_path(index, Level::E, '0')
        .to_string_lossy()
        .into_owned();
    cm93_writer::write_set(set, false, &[(rel.as_str(), w.bytes())]);
    let dict = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict");
    for d in std::fs::read_dir(dict).unwrap() {
        let d = d.unwrap();
        std::fs::copy(d.path(), set.join(d.file_name())).unwrap();
    }
}

/// Where the buoy of the CM93 test cell is.
fn buoy_at() -> LatLon {
    use dhruva_cm93::{Dictionary, ReadContext};
    let dict_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict");
    let dict = Dictionary::load(&dict_dir).unwrap();
    let index = cell_index(BUOY.0, BUOY.1, Level::E);
    let off = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &dict,
        level: Level::E,
        cell_index: index,
        subcell: '0',
        set_id: "x",
        offsets: &off,
    };
    let cell = dhruva_cm93::read_cell(&cm93_cell(index).raw(), &ctx).unwrap();
    let f = cell
        .cell
        .features
        .iter()
        .find(|f| f.class == "BOYLAT")
        .expect("buoy");
    match &f.geometry {
        dhruva_s57::Geometry::Point(p) => *p,
        other => panic!("buoy is {other:?}"),
    }
}

/// A data folder and chart folders `charts/<name>`, one chart dir each.
struct World {
    dir: TempDir,
    clock: FakeClock,
}

impl World {
    fn new() -> World {
        World {
            dir: TempDir::new().unwrap(),
            clock: FakeClock::new(),
        }
    }
    fn root(&self) -> &Path {
        self.dir.path()
    }
    fn folder(&self, name: &str) -> PathBuf {
        let p = self.root().join("charts").join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn kap(&self, name: &str, scale: u32) -> PathBuf {
        let f = self.folder(name);
        solid_kap(&f.join("a.kap"), scale);
        f
    }
    fn enc(&self, name: &str) -> PathBuf {
        let f = self.folder(name);
        write_cell(&f.join("DH5TEST1.000"), CellSpec::default());
        f
    }
    fn pack(&self, name: &str, overlay: bool) -> PathBuf {
        let f = self.folder(name);
        write_pack(&f.join("pack.mbtiles"), overlay);
        f
    }
    fn cm93(&self, name: &str) -> PathBuf {
        let f = self.folder(name);
        write_cm93(&f.join("set"));
        f
    }
    /// Every folder made so far, in name order.
    fn dirs(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(self.root().join("charts"))
            .map(|rd| rd.map(|e| e.unwrap().path()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }
    fn open(&self) -> Engine {
        let e = open(config(self.root(), &self.clock));
        if e.chart_dirs() != self.dirs() {
            let errs = e.set_chart_dirs(self.dirs());
            assert!(errs.is_empty(), "{errs:?}");
        }
        e
    }
    fn rescan(&self, e: &Engine) {
        let errs = e.set_chart_dirs(self.dirs());
        assert!(errs.is_empty(), "{errs:?}");
    }
}

/// The last part of each path.
fn leaves(v: &[PathBuf]) -> Vec<String> {
    v.iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn order(e: &Engine) -> Vec<String> {
    leaves(&e.chart_folder_order())
}

fn stored_order(w: &World) -> Option<String> {
    use rusqlite::OptionalExtension;
    rusqlite::Connection::open(w.root().join("data/dhruva.sqlite"))
        .unwrap()
        .query_row(
            "SELECT value FROM settings WHERE key = 'chart_folder_order'",
            [],
            |r| r.get(0),
        )
        .optional()
        .unwrap()
}

fn set(e: &Engine, w: &World, names: &[&str]) {
    let v: Vec<PathBuf> = names.iter().map(|n| w.folder(n)).collect();
    e.set_chart_folder_order(&v).unwrap();
}

/// The colour at the middle of a band's PNG tile.
fn centre_px(png: &[u8]) -> [u8; 4] {
    let img = image::load_from_memory(png).unwrap().to_rgba8();
    img.get_pixel(128, 128).0
}

const KAP_RED: [u8; 4] = [200, 20, 20, 255];
const PACK_MAGENTA: [u8; 4] = [255, 0, 255, 255];

#[test]
fn default_bands_match_today() {
    let w = World::new();
    w.pack("over", true);
    w.enc("enc");
    w.kap("kap", 50_000);
    w.cm93("cm");
    let e = w.open();
    assert_eq!(order(&e), ["over", "enc", "kap", "cm"]);
    // Never dragged: today's three layers. Overlay packs, then the ENC and
    // CM93 draw lists together, then the other rasters with the base map.
    assert_eq!(e.chart_bands(), [RASTER, VECTOR, RASTER]);
    let t = tile_at(HERE, 15);
    let png = |b| e.render_band_tile(b, t.z, t.x, t.y, ColourMode::Day);
    assert!(png(0).unwrap().is_some());
    assert!(png(2).unwrap().is_some());
    // The ENC's and the CM93 set's lists are in the one vector band.
    let vt = |b, t: TileId| e.vector_band_tile(b, t.z, t.x, t.y, LOGICAL_PX_PER_MM);
    assert!(vt(1, t).unwrap().is_some());
    let at_buoy = tile_at(buoy_at(), 15);
    assert!(vt(1, at_buoy).unwrap().is_some());
    // The whole-map tile is as before.
    assert!(
        e.vector_tile(t.z, t.x, t.y, LOGICAL_PX_PER_MM)
            .unwrap()
            .is_some()
    );
}

#[test]
fn default_bands_skip_empty_overlay_and_vector() {
    let w = World::new();
    w.kap("kap", 50_000);
    assert_eq!(w.open().chart_bands(), [RASTER]);
    let w = World::new();
    w.pack("over", true);
    assert_eq!(w.open().chart_bands(), [RASTER, RASTER]);
}

#[test]
fn overlay_over_kap_without_enc_never_dragged() {
    let w = World::new();
    w.pack("over", true);
    w.kap("kap", 50_000);
    let e = w.open();
    assert_eq!(order(&e), ["over", "kap"]);
    assert_eq!(e.chart_bands(), [RASTER, RASTER]);
    let t = tile_at(HERE, 15);
    let png = |b| {
        e.render_band_tile(b, t.z, t.x, t.y, ColourMode::Day)
            .unwrap()
            .expect("a tile")
    };
    // The overlay band is on top and opaque here; the KAP is below it.
    assert_eq!(centre_px(&png(0)), PACK_MAGENTA);
    assert_eq!(centre_px(&png(1)), KAP_RED);
}

#[test]
fn mixed_enc_kap_folder_keeps_one_vector_band_by_default() {
    let w = World::new();
    // Folder `a` (ENC and a finer KAP) sorts before ENC-only folder `b`.
    let a = w.enc("a");
    solid_kap(&a.join("a.kap"), 10_000);
    let b = w.folder("b");
    write_cell(&b.join("DH5TEST2.000"), CellSpec::default());
    let e = w.open();
    assert_eq!(order(&e), ["a", "b"]);
    assert_eq!(e.chart_bands(), [VECTOR, RASTER]);
}

#[test]
fn overlay_and_kap_in_one_folder_overlay_on_top_after_drag() {
    let w = World::new();
    let f = w.pack("mix", true);
    solid_kap(&f.join("a.kap"), 50_000);
    let e = w.open();
    set(&e, &w, &["mix"]);
    assert_eq!(e.chart_bands(), [RASTER]);
    let t = tile_at(HERE, 15);
    let png = e
        .render_band_tile(0, t.z, t.x, t.y, ColourMode::Day)
        .unwrap()
        .expect("a tile");
    assert_eq!(centre_px(&png), PACK_MAGENTA);
}

#[test]
fn overlay_folder_raster_never_merges_with_kap_folder_after_drag() {
    let w = World::new();
    w.pack("over", true);
    w.kap("kap", 50_000);
    let e = w.open();
    set(&e, &w, &["kap", "over"]);
    assert_eq!(e.chart_bands(), [RASTER, RASTER]);
    set(&e, &w, &["over", "kap"]);
    assert_eq!(e.chart_bands(), [RASTER, RASTER]);
    // Two overlay-only folders may share a band.
    let w = World::new();
    w.pack("o1", true);
    w.pack("o2", true);
    assert_eq!(w.open().chart_bands(), [RASTER, RASTER]);
}

#[test]
fn cm93_folder_can_move_over_kap() {
    let w = World::new();
    w.kap("kap", 50_000);
    w.cm93("cm");
    let e = w.open();
    assert_eq!(order(&e), ["kap", "cm"]);
    // Never dragged: the CM93 set's list is one vector band over the KAP.
    assert_eq!(e.chart_bands(), [VECTOR, RASTER]);
    set(&e, &w, &["cm", "kap"]);
    assert_eq!(order(&e), ["cm", "kap"]);
    let here = e.charts_here(view());
    let pos = |k: ChartKind| here.iter().position(|c| c.info.kind == k).unwrap();
    assert!(pos(ChartKind::Cm93) < pos(ChartKind::Bsb), "{here:?}");
}

#[test]
fn cm93_folder_dragged_above_kap_draws_over_it() {
    let t = tile_at(buoy_at(), 15);
    let list = |with_kap: bool, drag: bool| {
        let w = World::new();
        w.cm93("cm");
        if with_kap {
            w.kap("kap", 50_000);
        }
        let e = w.open();
        if drag && with_kap {
            set(&e, &w, &["cm", "kap"]);
        }
        let bands = e.chart_bands();
        let at = bands.iter().position(|b| b.vector).expect("a vector band");
        let l = e
            .vector_band_tile(at as u32, t.z, t.x, t.y, LOGICAL_PX_PER_MM)
            .unwrap()
            .expect("the CM93 list");
        (bands, at, l)
    };
    let (alone_bands, _, alone) = list(false, false);
    assert_eq!(alone_bands, [VECTOR, RASTER]);
    // Above the KAP: the CM93 band is the top one and its list is the one
    // it has alone, not cut by the KAP below it.
    let (bands, at, over) = list(true, true);
    assert_eq!(bands, [VECTOR, RASTER]);
    assert_eq!(at, 0);
    assert_eq!(over, alone);
    // Never dragged (the KAP folder is first), the KAP cuts it as today.
    let (bands, at, under) = list(true, false);
    assert_eq!(bands, [VECTOR, RASTER]);
    assert_eq!(at, 0);
    assert_ne!(under, alone);
}

#[test]
fn enc_folder_above_kap_not_cut_by_kap_below() {
    let t = tile_at(HERE, 16);
    let list = |with_kap: bool, drag: bool| {
        let w = World::new();
        w.enc("enc");
        if with_kap {
            // Finer than the ENC cell, so only the order keeps it from cutting.
            w.kap("kap", 10_000);
        }
        let e = w.open();
        if drag && with_kap {
            set(&e, &w, &["kap", "enc"]);
        }
        let at = e.chart_bands().iter().position(|b| b.vector).unwrap();
        e.vector_band_tile(at as u32, t.z, t.x, t.y, LOGICAL_PX_PER_MM)
            .unwrap()
            .expect("the ENC list")
    };
    let alone = list(false, false);
    // ENC folder on top (a drag that keeps it there): no cut.
    let w = World::new();
    w.enc("enc");
    w.kap("kap", 10_000);
    let e = w.open();
    set(&e, &w, &["enc", "kap"]);
    let above = e
        .vector_band_tile(0, t.z, t.x, t.y, LOGICAL_PX_PER_MM)
        .unwrap()
        .expect("the ENC list");
    assert_eq!(above, alone);
    // KAP folder dragged above the ENC: the KAP may cut it again.
    let cut = list(true, true);
    assert_ne!(cut, alone);
}

#[test]
fn kap_cuts_cm93_of_its_folder_but_not_the_enc_folder_above() {
    // `elsewhere`: the ENC is moved off the CM93 cell's tile, so the CM93
    // set shows there; else the tile is the ENC's.
    let list = |with_kap: bool, elsewhere: bool| {
        let w = World::new();
        let enc = w.folder("enc");
        write_cell(
            &enc.join("DH5TEST1.000"),
            CellSpec {
                shift_deg: if elsewhere { (0.0, 0.5) } else { (0.0, 0.0) },
                ..CellSpec::default()
            },
        );
        w.cm93("mix");
        if with_kap {
            // Finer than every cell: only the order decides who it cuts.
            solid_kap(&w.folder("mix").join("a.kap"), 10_000);
        }
        let e = w.open();
        // A saved order, so ranks are in force: the ENC folder on top.
        set(&e, &w, &["enc", "mix"]);
        // The ENC and the CM93 set share the top vector band.
        assert_eq!(e.chart_bands()[0], VECTOR);
        let t = if elsewhere {
            tile_at(buoy_at(), 15)
        } else {
            tile_at(HERE, 16)
        };
        e.vector_band_tile(0, t.z, t.x, t.y, LOGICAL_PX_PER_MM)
            .unwrap()
            .expect("a list")
    };
    // The KAP is in the CM93 set's folder, so it cuts the set ...
    assert_ne!(list(true, true), list(false, true));
    // ... but never the ENC, whose folder is above it.
    assert_eq!(list(true, false), list(false, false));
}

#[test]
fn no_saved_order_clips_as_today() {
    let t = tile_at(HERE, 16);
    let w = World::new();
    w.enc("enc");
    w.kap("kap", 10_000);
    let e = w.open();
    let band = e.chart_bands().iter().position(|b| b.vector).unwrap() as u32;
    let by_band = e
        .vector_band_tile(band, t.z, t.x, t.y, LOGICAL_PX_PER_MM)
        .unwrap();
    let whole = e.vector_tile(t.z, t.x, t.y, LOGICAL_PX_PER_MM).unwrap();
    assert_eq!(by_band, whole);
}

#[test]
fn saved_order_interleaves_bands() {
    let w = World::new();
    w.kap("kap", 50_000);
    w.enc("enc");
    let e = w.open();
    assert_eq!(order(&e), ["enc", "kap"]);
    assert_eq!(e.chart_bands(), [VECTOR, RASTER]);
    set(&e, &w, &["kap", "enc"]);
    assert_eq!(e.chart_bands(), [RASTER, VECTOR, RASTER]);
}

#[test]
fn mixed_folder_vector_above_raster() {
    let w = World::new();
    let f = w.enc("mixed");
    solid_kap(&f.join("a.kap"), 50_000);
    let e = w.open();
    assert_eq!(e.chart_bands(), [VECTOR, RASTER]);
}

#[test]
fn hidden_middle_folder_merges_bands() {
    let w = World::new();
    w.kap("k1", 50_000);
    let enc = w.enc("enc");
    w.kap("k2", 60_000);
    let e = w.open();
    set(&e, &w, &["k1", "enc", "k2"]);
    assert_eq!(e.chart_bands(), [RASTER, VECTOR, RASTER]);
    e.set_chart_hidden(&enc.join("DH5TEST1.000"), true).unwrap();
    assert_eq!(e.chart_bands(), [RASTER]);
    // The folder keeps its place in the order.
    assert_eq!(order(&e), ["k1", "enc", "k2"]);
}

#[test]
fn no_charts_is_one_base_band() {
    let w = World::new();
    let e = w.open();
    assert_eq!(e.chart_bands(), [RASTER]);
    let t = tile_at(HERE, 3);
    assert!(
        e.render_band_tile(0, t.z, t.x, t.y, ColourMode::Day)
            .unwrap()
            .is_some()
    );
}

#[test]
fn order_survives_restart() {
    let w = World::new();
    w.kap("a", 10_000);
    w.kap("b", 20_000);
    w.kap("c", 30_000);
    {
        let e = w.open();
        assert_eq!(order(&e), ["a", "b", "c"]);
        set(&e, &w, &["c", "a", "b"]);
    }
    let e = w.open();
    assert_eq!(order(&e), ["c", "a", "b"]);
}

#[test]
fn missing_folder_skipped_and_returns_in_place() {
    let w = World::new();
    w.kap("a", 10_000);
    w.kap("b", 20_000);
    w.kap("c", 30_000);
    let e = w.open();
    set(&e, &w, &["b", "a", "c"]);
    std::fs::remove_dir_all(w.folder("a")).unwrap();
    w.rescan(&e);
    assert_eq!(order(&e), ["b", "c"]);
    let stored = stored_order(&w).expect("saved");
    assert!(stored.contains("/charts/a"), "{stored}");
    w.kap("a", 10_000);
    w.rescan(&e);
    assert_eq!(order(&e), ["b", "a", "c"]);
}

#[test]
fn new_folder_takes_default_place() {
    let w = World::new();
    w.kap("a", 50_000);
    w.kap("b", 20_000);
    let e = w.open();
    set(&e, &w, &["a", "b"]);
    w.kap("n", 30_000);
    w.rescan(&e);
    // By default b, n, a: n goes before a, the first placed folder after it.
    assert_eq!(order(&e), ["n", "a", "b"]);
}

#[test]
fn unreadable_order_gives_default() {
    let w = World::new();
    w.kap("a", 50_000);
    w.kap("b", 20_000);
    drop(w.open());
    rusqlite::Connection::open(w.root().join("data/dhruva.sqlite"))
        .unwrap()
        .execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('chart_folder_order', 'not json')",
            [],
        )
        .unwrap();
    let e = w.open();
    assert_eq!(order(&e), ["b", "a"]);
}

#[test]
fn set_order_unknown_path_is_invalid_and_unchanged() {
    let w = World::new();
    let a = w.kap("a", 50_000);
    w.kap("b", 20_000);
    let e = w.open();
    let before = e.chart_generation();
    let r = e.set_chart_folder_order(&[a, w.root().join("charts/nope")]);
    assert!(matches!(r, Err(EngineError::InvalidInput(_))), "{r:?}");
    assert_eq!(order(&e), ["b", "a"]);
    assert_eq!(e.chart_generation(), before);
    assert_eq!(stored_order(&w), None);
}

#[test]
fn set_order_emits_charts_changed_and_bumps_generation() {
    let w = World::new();
    w.kap("a", 50_000);
    w.kap("b", 20_000);
    let e = w.open();
    let rx = e.subscribe();
    drain(&rx);
    let before = e.chart_generation();
    set(&e, &w, &["a", "b"]);
    assert!(e.chart_generation() > before);
    assert!(
        drain(&rx)
            .iter()
            .any(|ev| matches!(ev, EngineEvent::ChartsChanged))
    );
}

#[test]
fn charts_here_in_folder_order() {
    let w = World::new();
    w.kap("fine", 10_000);
    w.kap("coarse", 50_000);
    let e = w.open();
    let folders = |e: &Engine| -> Vec<String> {
        e.charts_here(view())
            .iter()
            .filter(|c| c.info.kind == ChartKind::Bsb)
            .map(|c| c.folder.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(folders(&e), ["fine", "coarse"]);
    set(&e, &w, &["coarse", "fine"]);
    assert_eq!(folders(&e), ["coarse", "fine"]);
}

#[test]
fn band_tile_out_of_range_is_invalid() {
    let w = World::new();
    w.kap("a", 50_000);
    let e = w.open();
    let t = tile_at(HERE, 15);
    let n = e.chart_bands().len() as u32;
    assert!(matches!(
        e.render_band_tile(n, t.z, t.x, t.y, ColourMode::Day),
        Err(EngineError::InvalidInput(_))
    ));
    assert!(matches!(
        e.vector_band_tile(n, t.z, t.x, t.y, LOGICAL_PX_PER_MM),
        Err(EngineError::InvalidInput(_))
    ));
}
