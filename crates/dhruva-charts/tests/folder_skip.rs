// SPDX-License-Identifier: GPL-3.0-or-later

//! The scan at start skips chart folders that have not changed since the
//! chart list was saved (issue #107), as OpenCPN does with its folder
//! fingerprints. A changed, added or removed file is always found; a
//! folder that cannot be read is reported, never filled from the list.

#[path = "support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-cm93/tests/support/cm93_writer.rs"]
mod cm93_writer;
#[path = "support/gshhs_writer.rs"]
mod gshhs_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use bsb_writer::{Ref, write_bsb};
use dhruva_charts::{Catalog, ChartInfo, ChartKind, ScanOptions, ScanReport};
use dhruva_core::Bounds;
use s57_writer::{BOYLAT_RCID, CellSpec, UpdateRecord, UpdateSpec, write_cell, write_update};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

fn bounds(s: f64, w: f64, n: f64, e: f64) -> Bounds {
    Bounds {
        south: s,
        west: w,
        north: n,
        east: e,
    }
}

fn solid_kap(path: &Path, b: Bounds, scale: u32) {
    let (w, h) = (4.0, 4.0);
    let refs: Vec<Ref> = vec![
        (0.0, 0.0, b.north, b.west),
        (w, 0.0, b.north, b.east),
        (w, h, b.south, b.east),
        (0.0, h, b.south, b.west),
    ];
    write_bsb(
        path,
        4,
        4,
        1,
        &[[0, 0, 0], [0, 0, 255]],
        &[1u8; 16],
        &refs,
        scale,
    );
}

/// Move a file's modified time on by a few seconds.
fn touch_later(path: &Path) {
    let f = fs::OpenOptions::new().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() + Duration::from_secs(5))
        .unwrap();
}

/// `charts/` with `kap/` (two KAPs) and `enc/` (one cell): three folders.
struct Set {
    _tmp: tempfile::TempDir,
    charts: PathBuf,
    /// Options of a scan at start (unchanged folders skipped).
    start: ScanOptions,
    /// Options of "Rescan charts" (every folder read).
    rescan: ScanOptions,
}

fn set() -> Set {
    let tmp = tempfile::tempdir().unwrap();
    let charts = tmp.path().join("charts");
    fs::create_dir_all(charts.join("kap")).unwrap();
    fs::create_dir_all(charts.join("enc")).unwrap();
    solid_kap(
        &charts.join("kap/coarse.kap"),
        bounds(10.0, 60.0, 20.0, 70.0),
        500_000,
    );
    solid_kap(
        &charts.join("kap/fine.kap"),
        bounds(12.0, 62.0, 13.0, 63.0),
        20_000,
    );
    write_cell(&charts.join("enc/DH5TEST1.000"), CellSpec::default());
    let rescan = ScanOptions {
        list_file: Some(tmp.path().join("charts.list")),
        ..ScanOptions::new(tmp.path().join("prepared"))
    };
    let start = ScanOptions {
        skip_unchanged_folders: true,
        ..rescan.clone()
    };
    Set {
        _tmp: tmp,
        charts,
        start,
        rescan,
    }
}

impl Set {
    fn dirs(&self) -> Vec<PathBuf> {
        vec![self.charts.clone()]
    }
    /// The scan at start.
    fn start(&self) -> ScanReport {
        Catalog::scan_with_options(&self.dirs(), &self.start)
    }
    fn list_file(&self) -> &Path {
        self.start.list_file.as_deref().unwrap()
    }
}

fn key(i: &ChartInfo) -> (PathBuf, String, ChartKind, u32) {
    (i.path.clone(), i.name.clone(), i.kind, i.scale)
}

fn keys(c: &Catalog) -> Vec<(PathBuf, String, ChartKind, u32)> {
    let mut v: Vec<_> = c.charts().into_iter().map(key).collect();
    v.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    v
}

fn has(rep: &ScanReport, name: &str) -> bool {
    rep.catalog.charts().iter().any(|c| c.path.ends_with(name))
}

#[test]
fn an_unchanged_set_reads_no_folder_at_start() {
    let s = set();
    let first = s.start();
    assert_eq!(first.folders_read, 3, "no list yet: every folder is read");
    assert_eq!(first.folders_skipped, 0);

    let again = s.start();
    assert_eq!(again.folders_read, 0);
    assert_eq!(again.folders_skipped, 3);
    assert_eq!(again.opened, 0);
    assert!(again.errors.is_empty(), "{:?}", again.errors);
    assert!(again.complete);
    assert!(again.same_as_list);
    assert_eq!(keys(&again.catalog), keys(&first.catalog));
}

#[test]
fn a_rescan_reads_every_folder() {
    let s = set();
    s.start();
    let rep = Catalog::scan_with_options(&s.dirs(), &s.rescan);
    assert_eq!(rep.folders_read, 3);
    assert_eq!(rep.folders_skipped, 0);
}

#[test]
fn a_rebuild_reads_every_folder() {
    let s = set();
    s.start();
    let rebuild = ScanOptions {
        rebuild_list: true,
        ..s.start.clone()
    };
    let rep = Catalog::scan_with_options(&s.dirs(), &rebuild);
    assert_eq!(rep.folders_read, 3);
    assert_eq!(rep.opened, 3);
}

#[test]
fn a_changed_file_reads_only_its_folder() {
    let s = set();
    s.start();
    let fine = s.charts.join("kap/fine.kap");
    solid_kap(&fine, bounds(12.0, 62.0, 13.5, 63.5), 25_000);
    touch_later(&fine);
    let rep = s.start();
    assert_eq!(rep.folders_read, 1, "kap/ only");
    assert_eq!(rep.folders_skipped, 2);
    assert_eq!(rep.opened, 1);
    let charts = rep.catalog.charts();
    let fine = charts
        .iter()
        .find(|c| c.path.ends_with("fine.kap"))
        .unwrap();
    assert_eq!(fine.scale, 25_000);
}

#[test]
fn a_touched_file_of_the_same_size_reads_its_folder() {
    let s = set();
    s.start();
    touch_later(&s.charts.join("kap/coarse.kap"));
    let rep = s.start();
    assert_eq!(rep.folders_read, 1);
}

#[test]
fn an_added_file_is_found() {
    let s = set();
    s.start();
    solid_kap(
        &s.charts.join("kap/new.kap"),
        bounds(14.0, 64.0, 15.0, 65.0),
        30_000,
    );
    let rep = s.start();
    assert_eq!(rep.folders_read, 1);
    assert!(has(&rep, "new.kap"));
    assert!(!rep.same_as_list);
}

#[test]
fn a_removed_file_leaves_the_list() {
    let s = set();
    s.start();
    fs::remove_file(s.charts.join("kap/fine.kap")).unwrap();
    let rep = s.start();
    assert_eq!(rep.folders_read, 1);
    assert!(!has(&rep, "fine.kap"));
    assert!(has(&rep, "coarse.kap"));
    // And the next start agrees.
    let next = s.start();
    assert_eq!(next.folders_read, 0);
    assert!(!has(&next, "fine.kap"));
}

#[test]
fn a_non_chart_file_counts_too() {
    // A shapefile's .dbf, a cell's catalogue, a README: any file in the
    // folder is part of its fingerprint.
    let s = set();
    s.start();
    fs::write(s.charts.join("kap/README.txt"), b"hello").unwrap();
    assert_eq!(s.start().folders_read, 1);
}

#[test]
fn an_update_file_added_later_reads_the_cell_again() {
    let s = set();
    s.start();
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
    let rep = s.start();
    assert_eq!(rep.folders_read, 1, "enc/ only");
    assert_eq!(rep.opened, 1);
}

#[test]
fn a_removed_folder_leaves_the_list() {
    let s = set();
    s.start();
    fs::remove_dir_all(s.charts.join("enc")).unwrap();
    let rep = s.start();
    assert!(!has(&rep, "DH5TEST1.000"));
    assert!(has(&rep, "fine.kap"));
    assert_eq!(rep.folders_read, 1, "charts/ itself changed");
    assert_eq!(rep.folders_skipped, 1, "kap/");
}

#[test]
fn a_new_sub_folder_is_found() {
    let s = set();
    s.start();
    fs::create_dir_all(s.charts.join("kap/more")).unwrap();
    solid_kap(
        &s.charts.join("kap/more/extra.kap"),
        bounds(14.0, 64.0, 15.0, 65.0),
        30_000,
    );
    let rep = s.start();
    assert!(has(&rep, "extra.kap"));
}

#[test]
fn a_chart_folder_that_is_gone_is_reported_not_kept() {
    // The SD card is out.
    let s = set();
    s.start();
    fs::remove_dir_all(&s.charts).unwrap();
    let rep = s.start();
    assert!(rep.catalog.charts().is_empty());
    assert!(!rep.complete);
    assert_eq!(rep.unreadable, vec![s.charts.clone()]);
    assert_eq!(rep.folders_skipped, 0);
}

/// Restores a folder's permissions when dropped, so the temp folder can be
/// removed even if the test fails.
struct Locked(PathBuf);

impl Locked {
    fn new(dir: &Path) -> Locked {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o000)).unwrap();
        Locked(dir.to_path_buf())
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

#[test]
fn a_folder_that_cannot_be_read_is_reported_not_kept() {
    // Android has taken the permission back.
    let s = set();
    s.start();
    let kap = s.charts.join("kap");
    let _locked = Locked::new(&kap);
    if fs::read_dir(&kap).is_ok() {
        // Running as root: permissions are not enforced.
        return;
    }
    let rep = s.start();
    assert!(!has(&rep, "fine.kap"));
    assert!(!has(&rep, "coarse.kap"));
    assert!(has(&rep, "DH5TEST1.000"));
    assert!(!rep.complete);
    assert_eq!(rep.unreadable, vec![kap.clone()]);
    assert!(
        rep.errors.iter().any(|(p, _)| *p == kap),
        "{:?}",
        rep.errors
    );
}

#[test]
fn a_bad_chart_in_an_unchanged_folder_is_still_named() {
    let s = set();
    fs::write(s.charts.join("kap/bad.kap"), b"not a chart").unwrap();
    let first = s.start();
    assert_eq!(first.errors.len(), 1, "{:?}", first.errors);
    let rep = s.start();
    assert_eq!(rep.folders_read, 0);
    assert_eq!(rep.opened, 0, "not opened again");
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert_eq!(rep.errors[0].0, s.charts.join("kap/bad.kap"));
    assert_eq!(rep.errors[0].1.to_string(), first.errors[0].1.to_string());
    assert!(rep.same_as_list);
}

#[test]
fn update_problems_in_an_unchanged_folder_are_still_named() {
    let s = set();
    fs::write(s.charts.join("enc/DH5TEST1.001"), b"not an update file").unwrap();
    let first = s.start();
    assert_eq!(first.errors.len(), 1, "{:?}", first.errors);
    let rep = s.start();
    assert_eq!(rep.folders_read, 0);
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert_eq!(rep.errors[0].0, s.charts.join("enc/DH5TEST1.001"));
}

#[test]
fn a_damaged_list_reads_every_folder() {
    let s = set();
    s.start();
    let mut bytes = fs::read(s.list_file()).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    fs::write(s.list_file(), &bytes).unwrap();
    let rep = s.start();
    assert_eq!(rep.folders_read, 3);
    assert_eq!(rep.catalog.charts().len(), 3);
}

#[test]
fn base_maps_in_an_unchanged_folder_come_from_the_list() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base");
    fs::create_dir_all(&base).unwrap();
    gshhs_writer::write_gshhs(
        &base.join("poly-c-1.dat"),
        &gshhs_writer::land_square(10.0, 10.0, 11.0, 11.0),
    );
    let opts = ScanOptions {
        list_file: Some(tmp.path().join("charts.list")),
        skip_unchanged_folders: true,
        ..ScanOptions::new(tmp.path().join("prepared"))
    };
    let dirs = vec![base.clone()];
    let first = Catalog::scan_with_options(&dirs, &opts);
    assert_eq!(first.catalog.charts().len(), 1);
    let rep = Catalog::scan_with_options(&dirs, &opts);
    assert_eq!(rep.folders_skipped, 1);
    assert_eq!(keys(&rep.catalog), keys(&first.catalog));
    assert!(rep.same_as_list);
    // A base map file removed: the folder is read, the base map is gone.
    fs::remove_file(base.join("poly-c-1.dat")).unwrap();
    let rep = Catalog::scan_with_options(&dirs, &opts);
    assert_eq!(rep.folders_read, 1);
    assert!(rep.catalog.charts().is_empty());
}

#[test]
fn too_many_errors_to_keep_reads_the_folder() {
    // The list keeps at most 2,000 errors: a folder whose errors were cut
    // off is read again, so every bad file is still named.
    let s = set();
    for i in 0..2_001 {
        fs::write(s.charts.join(format!("kap/bad{i:04}.kap")), b"x").unwrap();
    }
    let first = s.start();
    assert_eq!(first.errors.len(), 2_001);
    let rep = s.start();
    assert_eq!(rep.errors.len(), 2_001);
    assert_eq!(rep.folders_read, 1, "kap/");
}

#[test]
fn the_folder_list_is_bounded() {
    // More folders than the list may hold: none is skipped.
    let tmp = tempfile::tempdir().unwrap();
    let charts = tmp.path().join("charts");
    for i in 0..5 {
        fs::create_dir_all(charts.join(format!("d{i}"))).unwrap();
    }
    solid_kap(&charts.join("one.kap"), bounds(1.0, 1.0, 2.0, 2.0), 50_000);
    let opts = ScanOptions {
        list_file: Some(tmp.path().join("charts.list")),
        list_max_entries: 3,
        skip_unchanged_folders: true,
        ..ScanOptions::new(tmp.path().join("prepared"))
    };
    let dirs = vec![charts];
    Catalog::scan_with_options(&dirs, &opts);
    let rep = Catalog::scan_with_options(&dirs, &opts);
    assert_eq!(rep.folders_skipped, 0);
    assert_eq!(rep.folders_read, 6);
    assert_eq!(rep.opened, 0, "the charts still come from the list");
}

#[test]
fn a_cm93_set_is_always_opened_again() {
    // As in OpenCPN: a CM93 set's dictionaries may lie above it, outside
    // any folder's fingerprint, so the set is opened at every scan (only
    // its dictionaries and block folders are read).
    let s = set();
    let root = s.charts.join("cm93");
    let cell = cm93_writer::CellWriter::new('E', 4_200_300).bytes();
    cm93_writer::write_set(&root, false, &[("20261221/E/00000000.E", cell)]);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict");
    for e in fs::read_dir(src).unwrap().flatten() {
        fs::copy(e.path(), root.join(e.file_name())).unwrap();
    }
    let first = s.start();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let rep = s.start();
    assert_eq!(rep.opened, 1, "the set");
    assert_eq!(rep.folders_read, 0);
    assert_eq!(rep.folders_skipped, 3);
    let kinds: Vec<ChartKind> = rep.catalog.charts().iter().map(|c| c.kind).collect();
    assert_eq!(kinds.iter().filter(|k| **k == ChartKind::Cm93).count(), 1);
    assert!(rep.same_as_list);
}

/// A one-tile MBTiles pack (zoom 8 to 10) over `b`.
fn pack(path: &Path, b: Bounds) {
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
        let rows = (1u32 << z) - 1;
        db.execute(
            "INSERT INTO tiles VALUES (?1, 0, ?2, ?3)",
            rusqlite::params![z, rows, png.get_ref().clone()],
        )
        .unwrap();
    }
}

#[test]
fn drawing_charts_does_not_change_their_folders() {
    // A pack is opened read-only and an ENC cell is prepared elsewhere:
    // drawing them leaves no file behind that would make the folder look
    // changed at the next start.
    use dhruva_charts::TileRenderer;
    use dhruva_charts::quilt::QuiltSettings;
    use dhruva_core::{ColourMode, LatLon, TileId, lonlat_to_world_px};
    let s = set();
    pack(
        &s.charts.join("kap/pack.mbtiles"),
        bounds(-80.0, -179.0, 80.0, 179.0),
    );
    s.start();
    let rep = s.start();
    assert_eq!(rep.folders_read, 0);
    let r = TileRenderer::new(Arc::new(rep.catalog), QuiltSettings::default());
    let tile = |lat: f64, lon: f64, z: u8| {
        let (x, y) = lonlat_to_world_px(LatLon { lat, lon }, z);
        TileId {
            z,
            x: (x / 256.0) as u32,
            y: (y / 256.0) as u32,
        }
    };
    for t in [
        tile(12.5, 62.5, 9),
        tile(40.05, -73.95, 14),
        tile(0.0, -179.0, 8),
    ] {
        let _ = r.render_png(t, ColourMode::Day);
        let _ = r.vector_cells_for(t);
    }
    let (cells, _) = r.vector_cells_for(tile(40.05, -73.95, 14));
    assert!(
        cells.iter().any(|c| c.as_vector().is_some()),
        "the cell opened"
    );
    drop(r);
    let next = s.start();
    assert_eq!(next.folders_read, 0, "nothing in the folders changed");
}

#[test]
fn a_chart_that_could_not_be_read_is_tried_again_at_the_next_start() {
    // An I/O error (here: no read permission; or an SD card that fails a
    // read, too many open files) may pass. The file's size and time stay
    // as they were, so its folder must not be skipped on the strength of
    // that error.
    use std::os::unix::fs::PermissionsExt;
    let s = set();
    let fine = s.charts.join("kap/fine.kap");
    fs::set_permissions(&fine, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&fine).is_ok() {
        // Running as root: permissions are not enforced.
        return;
    }
    let first = s.start();
    assert!(!has(&first, "fine.kap"));
    assert!(
        first.errors.iter().any(|(p, _)| *p == fine),
        "{:?}",
        first.errors
    );
    fs::set_permissions(&fine, fs::Permissions::from_mode(0o644)).unwrap();
    let rep = s.start();
    assert!(has(&rep, "fine.kap"), "{:?}", rep.errors);
    assert_eq!(rep.folders_read, 1, "kap/ only");
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    // Now all is well, the folder is skipped again.
    assert_eq!(s.start().folders_read, 0);
}

#[test]
fn after_an_app_update_every_folder_is_read_once() {
    // A reader fixed in a new version may open a file the old one could
    // not, or read it differently.
    let s = set();
    let old = ScanOptions {
        reader_version: "0.1.0".into(),
        ..s.start.clone()
    };
    let new = ScanOptions {
        reader_version: "0.2.0".into(),
        ..s.start.clone()
    };
    Catalog::scan_with_options(&s.dirs(), &old);
    assert_eq!(Catalog::scan_with_options(&s.dirs(), &old).folders_read, 0);
    let rep = Catalog::scan_with_options(&s.dirs(), &new);
    assert_eq!(rep.folders_read, 3);
    assert_eq!(rep.opened, 0, "unchanged files still come from the list");
    assert_eq!(Catalog::scan_with_options(&s.dirs(), &new).folders_read, 0);
}
