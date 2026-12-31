// SPDX-License-Identifier: GPL-3.0-or-later

//! The saved chart list (issue #89): a catalog made from it without
//! opening any chart, and scans that open only new or changed files.

#[path = "support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use bsb_writer::{Ref, write_bsb};
use dhruva_charts::quilt::QuiltSettings;
use dhruva_charts::save_list_as_older;
use dhruva_charts::{Catalog, ChartInfo, ChartKind, ScanOptions, TileRenderer};
use dhruva_core::{Bounds, ColourMode, LatLon, TileId, lonlat_to_world_px};
use s57_writer::{BOYLAT_RCID, CellSpec, UpdateRecord, UpdateSpec, write_cell, write_update};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

fn corner_refs(w: u32, h: u32, b: Bounds) -> Vec<Ref> {
    let (w, h) = (f64::from(w), f64::from(h));
    vec![
        (0.0, 0.0, b.north, b.west),
        (w, 0.0, b.north, b.east),
        (w, h, b.south, b.east),
        (0.0, h, b.south, b.west),
    ]
}

fn solid_kap(path: &Path, b: Bounds, rgb: [u8; 3], scale: u32) {
    let pal = [[0, 0, 0], rgb];
    let px = vec![1u8; 16];
    write_bsb(path, 4, 4, 1, &pal, &px, &corner_refs(4, 4, b), scale);
}

fn bounds(s: f64, w: f64, n: f64, e: f64) -> Bounds {
    Bounds {
        south: s,
        west: w,
        north: n,
        east: e,
    }
}

fn enc(path: &Path) {
    write_cell(path, CellSpec::default());
}

/// A one-tile MBTiles pack with bounds over `b`.
fn pack(path: &Path, b: Bounds, overlay: bool) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )
    .unwrap();
    let meta = [
        ("name", "Pack".to_string()),
        ("minzoom", "8".into()),
        ("maxzoom", "10".into()),
        (
            "bounds",
            format!("{},{},{},{}", b.west, b.south, b.east, b.north),
        ),
        ("type", if overlay { "overlay" } else { "baselayer" }.into()),
    ];
    for (k, v) in meta {
        db.execute(
            "INSERT INTO metadata VALUES (?1, ?2)",
            rusqlite::params![k, v],
        )
        .unwrap();
    }
    let img = image::RgbaImage::from_pixel(256, 256, image::Rgba([0, 255, 0, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    for z in 8..=10u32 {
        db.execute(
            "INSERT INTO tiles VALUES (?1, 0, 0, ?2)",
            rusqlite::params![z, png.get_ref().clone()],
        )
        .unwrap();
    }
}

/// A chart folder with three KAPs, an ENC cell with an update, and a pack.
struct Set {
    _tmp: tempfile::TempDir,
    charts: PathBuf,
    opts: ScanOptions,
}

fn set() -> Set {
    let tmp = tempfile::tempdir().unwrap();
    let charts = tmp.path().join("charts");
    fs::create_dir_all(charts.join("kap")).unwrap();
    fs::create_dir_all(charts.join("enc")).unwrap();
    solid_kap(
        &charts.join("kap/coarse.kap"),
        bounds(10.0, 60.0, 20.0, 70.0),
        [255, 0, 0],
        500_000,
    );
    solid_kap(
        &charts.join("kap/fine.kap"),
        bounds(12.0, 62.0, 13.0, 63.0),
        [0, 0, 255],
        20_000,
    );
    solid_kap(
        &charts.join("kap/far.kap"),
        bounds(-40.0, -60.0, -30.0, -50.0),
        [0, 255, 0],
        200_000,
    );
    enc(&charts.join("enc/DH5TEST1.000"));
    pack(
        &charts.join("pack.mbtiles"),
        bounds(11.0, 61.0, 19.0, 69.0),
        false,
    );
    let opts = ScanOptions {
        list_file: Some(tmp.path().join("charts.list")),
        ..ScanOptions::new(tmp.path().join("prepared"))
    };
    Set {
        _tmp: tmp,
        charts,
        opts,
    }
}

impl Set {
    fn dirs(&self) -> Vec<PathBuf> {
        vec![self.charts.clone()]
    }
    fn list_file(&self) -> &Path {
        self.opts.list_file.as_deref().unwrap()
    }
}

fn key(i: &ChartInfo) -> (PathBuf, String, ChartKind, [i64; 4], u32) {
    let r = |v: f64| (v * 1e6).round() as i64;
    (
        i.path.clone(),
        i.name.clone(),
        i.kind,
        [
            r(i.bounds.south),
            r(i.bounds.west),
            r(i.bounds.north),
            r(i.bounds.east),
        ],
        i.scale,
    )
}

fn keys(c: &Catalog) -> Vec<(PathBuf, String, ChartKind, [i64; 4], u32)> {
    let mut v: Vec<_> = c.charts().into_iter().map(key).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn tile_at(lat: f64, lon: f64, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(LatLon { lat, lon }, z);
    TileId {
        z,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    }
}

/// Paths `tile` draws, in order, under the default quilt settings.
fn picks(c: &Arc<Catalog>, tile: TileId) -> Vec<PathBuf> {
    let r = TileRenderer::new(c.clone(), QuiltSettings::default());
    c.charts_for(tile, &r.chart_quilt())
        .iter()
        .map(|s| s.info().path.clone())
        .collect()
}

/// Move a file's modified time on by a few seconds.
fn touch_later(path: &Path) {
    let f = fs::OpenOptions::new().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() + Duration::from_secs(5))
        .unwrap();
}

#[test]
fn catalog_from_the_list_matches_a_full_scan() {
    let s = set();
    let full = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert!(full.errors.is_empty(), "{:?}", full.errors);
    assert!(s.list_file().is_file(), "a scan saves the list");

    let saved = Catalog::from_saved_list(&s.dirs(), &s.opts).expect("a saved list");
    assert_eq!(keys(&saved.catalog), keys(&full.catalog));

    let full = Arc::new(full.catalog);
    let saved = Arc::new(saved.catalog);
    for tile in [
        tile_at(12.5, 62.5, 8),
        tile_at(12.5, 62.5, 12),
        tile_at(15.0, 65.0, 6),
        tile_at(40.05, -73.95, 14),
        tile_at(-35.0, -55.0, 7),
    ] {
        assert_eq!(picks(&saved, tile), picks(&full, tile), "{tile:?}");
    }
}

#[test]
fn catalog_from_the_list_opens_no_chart() {
    let s = set();
    Catalog::scan_with_options(&s.dirs(), &s.opts);
    // Every chart file gone: a catalog that opened any would miss it.
    fs::remove_dir_all(&s.charts).unwrap();
    let saved = Catalog::from_saved_list(&s.dirs(), &s.opts).expect("a saved list");
    assert_eq!(saved.catalog.charts().len(), 5);
    assert!(!saved.catalog.has_open_failures());
}

#[test]
fn a_listed_chart_that_is_gone_is_named_and_skipped_when_drawn() {
    let s = set();
    Catalog::scan_with_options(&s.dirs(), &s.opts);
    fs::remove_file(s.charts.join("kap/fine.kap")).unwrap();
    let saved = Catalog::from_saved_list(&s.dirs(), &s.opts).unwrap();
    let cat = Arc::new(saved.catalog);
    let r = TileRenderer::new(cat.clone(), QuiltSettings::default());
    // The tile still draws: the coarse chart, without the missing one.
    let t = tile_at(12.5, 62.5, 14);
    let png = r.render_png(t, ColourMode::Day).unwrap();
    assert!(!png.is_empty());
    let failed = cat.take_open_failures();
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0].0, s.charts.join("kap/fine.kap"));
    assert!(failed[0].1.contains("fine.kap"), "{}", failed[0].1);
    // Reported once.
    assert!(cat.take_open_failures().is_empty());
}

#[test]
fn a_listed_enc_that_is_damaged_is_named() {
    let s = set();
    Catalog::scan_with_options(&s.dirs(), &s.opts);
    let cell = s.charts.join("enc/DH5TEST1.000");
    fs::write(&cell, b"junk").unwrap();
    fs::remove_dir_all(&s.opts.prepared_dir).unwrap();
    let saved = Catalog::from_saved_list(&s.dirs(), &s.opts).unwrap();
    let enc = saved
        .catalog
        .charts_for(
            tile_at(40.05, -73.95, 14),
            &saved.catalog.quilt(QuiltSettings::default()),
        )
        .into_iter()
        .find(|c| c.info().kind == ChartKind::Enc)
        .expect("the ENC from the list");
    assert!(enc.as_vector().is_none());
    let err = enc.open_error().expect("why it failed");
    assert!(err.contains("DH5TEST1.000"), "{err}");
}

#[test]
fn a_rescan_opens_only_new_and_changed_files() {
    let s = set();
    let first = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert_eq!(first.opened, 5);

    let again = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert_eq!(again.opened, 0, "nothing changed");
    assert_eq!(keys(&again.catalog), keys(&first.catalog));

    // One changed, one new, one deleted.
    solid_kap(
        &s.charts.join("kap/fine.kap"),
        bounds(12.0, 62.0, 13.5, 63.5),
        [0, 0, 255],
        25_000,
    );
    touch_later(&s.charts.join("kap/fine.kap"));
    solid_kap(
        &s.charts.join("kap/new.kap"),
        bounds(14.0, 64.0, 15.0, 65.0),
        [0, 0, 255],
        30_000,
    );
    fs::remove_file(s.charts.join("kap/far.kap")).unwrap();
    let third = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert_eq!(third.opened, 2);
    let charts = third.catalog.charts();
    let fine = charts
        .iter()
        .find(|c| c.path.ends_with("fine.kap"))
        .unwrap();
    assert_eq!(fine.scale, 25_000);
    assert!(charts.iter().any(|c| c.path.ends_with("new.kap")));
    assert!(!charts.iter().any(|c| c.path.ends_with("far.kap")));

    // And the list now says so.
    let saved = Catalog::from_saved_list(&s.dirs(), &s.opts).unwrap();
    assert_eq!(keys(&saved.catalog), keys(&third.catalog));
}

#[test]
fn an_update_file_added_later_reopens_its_cell() {
    let s = set();
    Catalog::scan_with_options(&s.dirs(), &s.opts);
    // The base cell is unchanged; only an update file arrives.
    write_update(
        &s.charts.join("enc/DH5TEST1.001"),
        &UpdateSpec {
            name: "DH5TEST1".into(),
            edition: 7,
            update: 1,
            records: vec![UpdateRecord::DeleteFeature {
                rcid: BOYLAT_RCID,
                rver: 2,
            }],
        },
    );
    let rep = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert_eq!(rep.opened, 1);
    let cat = Arc::new(rep.catalog);
    let r = TileRenderer::new(cat, QuiltSettings::default());
    let (cells, _) = r.vector_cells_for(tile_at(40.05, -73.95, 14));
    let v = cells[0].as_vector().expect("the cell opens");
    assert_eq!(v.meta().update, 1);
}

#[test]
fn update_problems_are_kept_for_cells_not_reopened() {
    let s = set();
    fs::write(s.charts.join("enc/DH5TEST1.001"), b"not an update file").unwrap();
    let first = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert_eq!(first.errors.len(), 1, "{:?}", first.errors);
    let again = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert_eq!(again.opened, 0);
    assert_eq!(again.errors.len(), 1, "{:?}", again.errors);
    assert_eq!(again.errors[0].0, s.charts.join("enc/DH5TEST1.001"));
    let saved = Catalog::from_saved_list(&s.dirs(), &s.opts).unwrap();
    assert_eq!(saved.errors.len(), 1, "{:?}", saved.errors);
}

#[test]
fn a_damaged_list_is_not_used_and_the_scan_rewrites_it() {
    let s = set();
    Catalog::scan_with_options(&s.dirs(), &s.opts);
    let good = fs::read(s.list_file()).unwrap();
    for bad in [
        Vec::new(),
        b"junk".to_vec(),
        good[..good.len() / 2].to_vec(),
        {
            let mut v = good.clone();
            let mid = v.len() / 2;
            v[mid] ^= 0xff;
            v
        },
    ] {
        fs::write(s.list_file(), &bad).unwrap();
        assert!(Catalog::from_saved_list(&s.dirs(), &s.opts).is_none());
        // A full scan, as with no list, which saves a good list again.
        let rep = Catalog::scan_with_options(&s.dirs(), &s.opts);
        assert_eq!(rep.opened, 5);
        assert!(Catalog::from_saved_list(&s.dirs(), &s.opts).is_some());
    }
}

#[test]
fn a_missing_list_is_not_an_error() {
    let s = set();
    assert!(Catalog::from_saved_list(&s.dirs(), &s.opts).is_none());
    let rep = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
}

#[test]
fn a_list_made_for_other_folders_is_not_used_at_start() {
    let s = set();
    Catalog::scan_with_options(&[s.charts.join("kap")], &s.opts);
    assert!(Catalog::from_saved_list(&s.dirs(), &s.opts).is_none());
    assert!(Catalog::from_saved_list(&[s.charts.join("kap")], &s.opts).is_some());
    // A scan of other folders still reuses what it can.
    let rep = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert_eq!(rep.opened, 2, "the ENC and the pack only");
}

#[test]
fn a_list_that_cannot_be_written_does_not_stop_the_scan() {
    let s = set();
    let opts = ScanOptions {
        list_file: Some(PathBuf::from("/dev/null/charts.list")),
        ..s.opts.clone()
    };
    let rep = Catalog::scan_with_options(&s.dirs(), &opts);
    assert_eq!(rep.catalog.charts().len(), 5);
}

#[test]
fn the_list_is_bounded() {
    let tmp = tempfile::tempdir().unwrap();
    let charts = tmp.path().join("charts");
    fs::create_dir_all(&charts).unwrap();
    for i in 0..30 {
        let lat = f64::from(i);
        solid_kap(
            &charts.join(format!("c{i:02}.kap")),
            bounds(lat, 0.0, lat + 0.5, 0.5),
            [0, 0, 255],
            50_000,
        );
    }
    let opts = ScanOptions {
        list_file: Some(tmp.path().join("charts.list")),
        list_max_entries: 20,
        ..ScanOptions::new(tmp.path().join("prepared"))
    };
    let dirs = vec![charts];
    let rep = Catalog::scan_with_options(&dirs, &opts);
    assert_eq!(rep.catalog.charts().len(), 30);
    // Too many to list: none is saved, so the start scans as before.
    assert!(Catalog::from_saved_list(&dirs, &opts).is_none());
    assert_eq!(Catalog::scan_with_options(&dirs, &opts).opened, 30);
}

#[test]
fn overlay_packs_and_scales_come_from_the_list() {
    let tmp = tempfile::tempdir().unwrap();
    let charts = tmp.path().join("charts");
    fs::create_dir_all(&charts).unwrap();
    pack(
        &charts.join("over.mbtiles"),
        bounds(11.0, 61.0, 19.0, 69.0),
        true,
    );
    let opts = ScanOptions {
        list_file: Some(tmp.path().join("charts.list")),
        ..ScanOptions::new(tmp.path().join("prepared"))
    };
    let dirs = vec![charts.clone()];
    let full = Catalog::scan_with_options(&dirs, &opts);
    fs::remove_dir_all(&charts).unwrap();
    let saved = Catalog::from_saved_list(&dirs, &opts).unwrap();
    assert_eq!(
        saved.catalog.split_overlay_paths(),
        full.catalog.split_overlay_paths()
    );
}

#[test]
fn a_rebuild_ignores_the_list_and_opens_every_chart() {
    let s = set();
    Catalog::scan_with_options(&s.dirs(), &s.opts);
    // A chart rewritten with its old size and time looks unchanged to the
    // list; only a rebuild sees the new scale.
    let fine = s.charts.join("kap/fine.kap");
    let old = fs::metadata(&fine).unwrap();
    let mut bytes = fs::read(&fine).unwrap();
    let at = bytes
        .windows(8)
        .position(|w| w == b"SC=20000")
        .expect("the scale is in the header");
    bytes[at..at + 8].copy_from_slice(b"SC=40000");
    fs::write(&fine, &bytes).unwrap();
    let f = fs::OpenOptions::new().write(true).open(&fine).unwrap();
    f.set_modified(old.modified().unwrap()).unwrap();
    drop(f);

    let kept = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert_eq!(kept.opened, 0);

    let rebuild = ScanOptions {
        rebuild_list: true,
        ..s.opts.clone()
    };
    let rep = Catalog::scan_with_options(&s.dirs(), &rebuild);
    assert_eq!(rep.opened, 5, "every chart opened again");
    assert!(!rep.same_as_list);
    let charts = rep.catalog.charts();
    let c = charts
        .iter()
        .find(|c| c.path.ends_with("fine.kap"))
        .unwrap();
    assert_eq!(c.scale, 40_000);

    // The rebuilt list is used next time.
    let next = Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert_eq!(next.opened, 0);
    let charts = next.catalog.charts();
    let c = charts
        .iter()
        .find(|c| c.path.ends_with("fine.kap"))
        .unwrap();
    assert_eq!(c.scale, 40_000);
}

/// A list from before KAPs took their scale from the picture still shows its
/// KAPs at once, and the scan opens them again.
#[test]
fn kaps_of_an_older_list_show_at_start_and_are_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let charts = dir.path().join("charts");
    fs::create_dir(&charts).unwrap();
    solid_kap(
        &charts.join("a.kap"),
        bounds(10.0, 10.0, 11.0, 11.0),
        [255, 0, 0],
        3_000_000,
    );
    let list = dir.path().join("charts.list");
    let opts = ScanOptions {
        list_file: Some(list.clone()),
        ..ScanOptions::new(dir.path().join("prepared"))
    };
    let dirs = vec![charts];
    Catalog::scan_with_options(&dirs, &opts);
    assert!(save_list_as_older(&list, 2));

    let saved = Catalog::from_saved_list(&dirs, &opts).expect("a list");
    assert_eq!(saved.catalog.charts().len(), 1);
    assert_eq!(Catalog::scan_with_options(&dirs, &opts).opened, 1);
    // And once only.
    assert_eq!(Catalog::scan_with_options(&dirs, &opts).opened, 0);
}

/// A version 3 list says no edition: its ENCs are opened again, once, and
/// its KAPs are not.
#[test]
fn encs_of_a_version_3_list_are_opened_again() {
    let s = set();
    Catalog::scan_with_options(&s.dirs(), &s.opts);
    assert!(save_list_as_older(s.list_file(), 3));
    let saved = Catalog::from_saved_list(&s.dirs(), &s.opts).expect("a list");
    assert_eq!(saved.catalog.charts().len(), 5);
    assert_eq!(Catalog::scan_with_options(&s.dirs(), &s.opts).opened, 1);
    assert_eq!(Catalog::scan_with_options(&s.dirs(), &s.opts).opened, 0);
}
