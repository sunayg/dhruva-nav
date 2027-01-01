// SPDX-License-Identifier: GPL-3.0-or-later

//! A chart file in the list of chart folders (typed as a path) opens as
//! that one chart.

#[path = "support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use bsb_writer::{Ref, write_bsb};
use dhruva_charts::{Catalog, ChartError, ScanOptions, ScanReport};
use s57_writer::{BOYLAT_RCID, CellSpec, UpdateRecord, UpdateSpec, write_cell, write_update};
use std::fs;
use std::path::{Path, PathBuf};

fn kap(path: &Path) {
    let refs: Vec<Ref> = vec![
        (0.0, 0.0, 16.0, 73.0),
        (4.0, 0.0, 16.0, 74.0),
        (4.0, 4.0, 15.0, 74.0),
        (0.0, 4.0, 15.0, 73.0),
    ];
    write_bsb(
        path,
        4,
        4,
        1,
        &[[0, 0, 0], [0, 0, 255]],
        &[1u8; 16],
        &refs,
        50_000,
    );
}

fn pack(path: &Path) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);
         INSERT INTO metadata VALUES ('maxzoom', '0');
         INSERT INTO tiles VALUES (0, 0, 0, x'00');",
    )
    .unwrap();
}

fn paths(rep: &ScanReport) -> Vec<PathBuf> {
    rep.catalog
        .charts()
        .iter()
        .map(|c| c.path.clone())
        .collect()
}

#[test]
fn a_listed_chart_file_opens_and_its_neighbour_does_not() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a.mbtiles");
    pack(&a);
    pack(&tmp.path().join("b.mbtiles"));
    let rep = Catalog::scan(std::slice::from_ref(&a));
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(paths(&rep), [a]);
    assert!(rep.complete);
    assert!(rep.unreadable.is_empty());
}

#[test]
fn a_trailing_slash_does_not_matter() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a.mbtiles");
    pack(&a);
    let typed = PathBuf::from(format!("{}/", a.display()));
    let rep = Catalog::scan(&[typed]);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    let got: Vec<String> = paths(&rep)
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    assert_eq!(got, [a.display().to_string()]);
}

/// `charts/a.kap` and `charts/b.kap`, and scan options with a list.
fn listed_set() -> (tempfile::TempDir, PathBuf, PathBuf, ScanOptions) {
    let tmp = tempfile::tempdir().unwrap();
    let charts = tmp.path().join("charts");
    fs::create_dir_all(charts.join("sub")).unwrap();
    kap(&charts.join("a.kap"));
    kap(&charts.join("b.kap"));
    let opts = ScanOptions {
        list_file: Some(tmp.path().join("charts.list")),
        skip_unchanged_folders: true,
        ..ScanOptions::new(tmp.path().join("prepared"))
    };
    let a = charts.join("a.kap");
    (tmp, charts, a, opts)
}

#[test]
fn a_file_and_its_folder_give_the_chart_once() {
    let (_tmp, charts, a, opts) = listed_set();
    // Spelled another way too.
    let dotted = charts.join("sub/../a.kap");
    for dirs in [
        vec![a.clone(), charts.clone()],
        vec![charts.clone(), a.clone()],
        vec![dotted, charts.clone(), a.clone()],
    ] {
        let _ = fs::remove_file(opts.list_file.as_ref().unwrap());
        for scan in 0..3 {
            let rep = Catalog::scan_with_options(&dirs, &opts);
            assert!(rep.errors.is_empty(), "{dirs:?} {:?}", rep.errors);
            assert_eq!(
                paths(&rep),
                [a.clone(), charts.join("b.kap")],
                "{dirs:?} scan {scan}"
            );
            if scan > 0 {
                assert!(rep.folders_skipped > 0, "{dirs:?}");
                assert_eq!(rep.opened, 0);
                assert!(rep.same_as_list);
            }
        }
    }
}

#[test]
fn a_listed_file_alone_is_kept_by_the_next_scan() {
    let (_tmp, _charts, a, opts) = listed_set();
    let dirs = [a.clone()];
    Catalog::scan_with_options(&dirs, &opts);
    let rep = Catalog::scan_with_options(&dirs, &opts);
    assert_eq!(paths(&rep), [a]);
    assert_eq!(rep.opened, 0);
    assert!(rep.same_as_list);
}

#[test]
fn an_unlisted_file_the_walk_passes_by_leaves_the_list() {
    let (_tmp, charts, _, opts) = listed_set();
    let hidden = charts.join("._c.kap");
    kap(&hidden);
    let both = [charts.clone(), hidden.clone()];
    let first = Catalog::scan_with_options(&both, &opts);
    assert!(paths(&first).contains(&hidden));
    let again = Catalog::scan_with_options(&both, &opts);
    assert!(paths(&again).contains(&hidden));
    let folder = Catalog::scan_with_options(&[charts], &opts);
    assert!(!paths(&folder).contains(&hidden), "{:?}", paths(&folder));
}

#[test]
fn a_damaged_listed_file_is_reported_once_and_the_rest_load() {
    let (tmp, charts, _, opts) = listed_set();
    let bad = tmp.path().join("bad.mbtiles");
    fs::write(&bad, b"not a database at all, just words").unwrap();
    let inside = charts.join("worse.mbtiles");
    fs::write(&inside, b"not a database at all, just words").unwrap();
    let dirs = [bad.clone(), inside.clone(), charts.clone(), bad.clone()];
    for _ in 0..2 {
        let rep = Catalog::scan_with_options(&dirs, &opts);
        assert_eq!(paths(&rep).len(), 2, "{:?}", rep.errors);
        let mut named: Vec<&PathBuf> = rep.errors.iter().map(|(p, _)| p).collect();
        named.sort();
        assert_eq!(named, [&bad, &inside], "{:?}", rep.errors);
        for (_, e) in &rep.errors {
            let text = e.to_string();
            assert!(text.starts_with("corrupt chart"), "{text}");
        }
    }
}

#[test]
fn a_listed_file_that_is_not_a_chart_is_unsupported() {
    let tmp = tempfile::tempdir().unwrap();
    let txt = tmp.path().join("notes.txt");
    fs::write(&txt, b"hello").unwrap();
    // In the folder as well: the walk passes it by, the list names it.
    for dirs in [vec![txt.clone()], vec![tmp.path().into(), txt.clone()]] {
        let rep = Catalog::scan(&dirs);
        assert!(rep.catalog.charts().is_empty());
        assert!(
            matches!(&rep.errors[..], [(p, ChartError::Unsupported(_))] if *p == txt),
            "{:?}",
            rep.errors
        );
    }
}

#[test]
fn a_missing_file_and_a_path_below_a_file_are_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a.mbtiles");
    pack(&a);
    for gone in [tmp.path().join("gone.mbtiles"), a.join("below.mbtiles")] {
        let rep = Catalog::scan(std::slice::from_ref(&gone));
        assert!(rep.catalog.charts().is_empty());
        assert!(
            matches!(&rep.errors[..], [(p, ChartError::Missing(_))] if *p == gone),
            "{:?}",
            rep.errors
        );
        assert!(!rep.complete);
    }
}

#[test]
fn a_listed_cell_takes_its_update() {
    let tmp = tempfile::tempdir().unwrap();
    let cell = tmp.path().join("DH5TEST1.000");
    write_cell(&cell, CellSpec::default());
    write_cell(&tmp.path().join("DH5TEST2.000"), CellSpec::default());
    // An update of a newer edition is named, so it was read.
    write_update(
        &tmp.path().join("DH5TEST1.001"),
        &UpdateSpec {
            name: "DH5TEST1".into(),
            edition: 99,
            update: 1,
            records: vec![UpdateRecord::DeleteFeature {
                rcid: BOYLAT_RCID,
                rver: 2,
            }],
        },
    );
    let rep = Catalog::scan(std::slice::from_ref(&cell));
    assert_eq!(paths(&rep), std::slice::from_ref(&cell));
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert_eq!(rep.errors[0].0, tmp.path().join("DH5TEST1.001"));
}
