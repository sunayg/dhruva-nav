// SPDX-License-Identifier: GPL-3.0-or-later

//! The same ENC cell twice (two folders): only the newest copy is used.

#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use dhruva_charts::quilt::QuiltSettings;
use dhruva_charts::{Catalog, ScanOptions, TileRenderer};
use dhruva_core::{LatLon, TileId, lonlat_to_world_px};
use s57_writer::{CellSpec, UpdateSpec, write_cell, write_update};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const NAME: &str = "DH5TEST1";

fn spec(edition: u32) -> CellSpec {
    CellSpec {
        name: NAME.into(),
        edition,
        compilation_scale: 22_000,
        ..CellSpec::default()
    }
}

/// `<dir>/<folder>/DH5TEST1.000` made from `spec`.
fn cell(dir: &Path, folder: &str, spec: CellSpec) -> PathBuf {
    let f = dir.join(folder);
    fs::create_dir_all(&f).unwrap();
    let p = f.join(format!("{NAME}.000"));
    write_cell(&p, spec);
    p
}

/// Update file `n` of edition `edition` beside the cell at `base`.
fn update(base: &Path, edition: u32, n: u32) {
    write_update(
        &base.with_extension(format!("{n:03}")),
        &UpdateSpec {
            name: NAME.into(),
            edition,
            update: n,
            records: Vec::new(),
        },
    );
}

/// A tile inside the test cell.
fn tile() -> TileId {
    let at = LatLon {
        lat: 40.05,
        lon: -73.95,
    };
    let (x, y) = lonlat_to_world_px(at, 14);
    TileId {
        z: 14,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    }
}

/// The cells drawn in [`tile`], bottom first.
fn drawn_with(catalog: Arc<Catalog>, settings: QuiltSettings) -> Vec<PathBuf> {
    let r = TileRenderer::new(catalog, settings);
    let (cells, _) = r.vector_cells_for(tile());
    cells.iter().map(|c| c.info().path.clone()).collect()
}

fn drawn(dir: &Path) -> Vec<PathBuf> {
    let rep = Catalog::scan(&[dir.to_path_buf()]);
    drawn_with(Arc::new(rep.catalog), QuiltSettings::default())
}

#[test]
fn the_newer_edition_wins_whichever_folder_sorts_last() {
    for (old, new) in [("a", "z"), ("z", "a")] {
        let d = tempfile::tempdir().unwrap();
        cell(d.path(), old, spec(7));
        let new = cell(d.path(), new, spec(8));
        assert_eq!(drawn(d.path()), [new]);
    }
}

#[test]
fn the_same_edition_goes_by_the_updates() {
    let d = tempfile::tempdir().unwrap();
    let more = cell(d.path(), "a", spec(7));
    update(&more, 7, 1);
    update(&more, 7, 2);
    let less = cell(d.path(), "z", spec(7));
    update(&less, 7, 1);
    assert_eq!(drawn(d.path()), [more]);
}

#[test]
fn a_newer_copy_of_another_scale_or_box_still_wins() {
    // The old one is finer: by scale it would be on top.
    let d = tempfile::tempdir().unwrap();
    let new = cell(d.path(), "a", spec(8));
    cell(
        d.path(),
        "z",
        CellSpec {
            compilation_scale: 20_000,
            ..spec(7)
        },
    );
    assert_eq!(drawn(d.path()), [new]);

    // The new one is larger: by area it would be underneath.
    let d = tempfile::tempdir().unwrap();
    let new = cell(
        d.path(),
        "a",
        CellSpec {
            coverage_override: Some(vec![
                (39.8, -74.2),
                (40.3, -74.2),
                (40.3, -73.7),
                (39.8, -73.7),
                (39.8, -74.2),
            ]),
            ..spec(8)
        },
    );
    cell(d.path(), "z", spec(7));
    assert_eq!(drawn(d.path()), [new]);
}

#[test]
fn of_equal_copies_exactly_one_is_drawn() {
    let d = tempfile::tempdir().unwrap();
    cell(d.path(), "a", spec(7));
    let last = cell(d.path(), "z", spec(7));
    assert_eq!(drawn(d.path()), [last]);
}

#[test]
fn a_hidden_newer_copy_does_not_count() {
    let d = tempfile::tempdir().unwrap();
    let old = cell(d.path(), "a", spec(7));
    let new = cell(d.path(), "z", spec(8));
    let rep = Catalog::scan(&[d.path().to_path_buf()]);
    let settings = QuiltSettings {
        hidden: [new].into(),
        ..QuiltSettings::default()
    };
    assert_eq!(drawn_with(Arc::new(rep.catalog), settings), [old]);
}

#[test]
fn a_damaged_newer_copy_leaves_the_old_one() {
    let d = tempfile::tempdir().unwrap();
    let old = cell(d.path(), "a", spec(7));
    let new = cell(d.path(), "z", spec(8));
    fs::write(&new, b"not an ISO 8211 file").unwrap();
    assert_eq!(drawn(d.path()), [old]);
}

#[test]
fn a_broken_update_counts_only_what_was_applied() {
    let d = tempfile::tempdir().unwrap();
    let whole = cell(d.path(), "a", spec(7));
    update(&whole, 7, 1);
    update(&whole, 7, 2);
    let broken = cell(d.path(), "z", spec(7));
    update(&broken, 7, 1);
    fs::write(broken.with_extension("002"), b"not an update file").unwrap();
    assert_eq!(drawn(d.path()), [whole]);
}

#[test]
fn a_cancelled_copy_wins_over_its_edition() {
    let d = tempfile::tempdir().unwrap();
    let cancelled = cell(d.path(), "a", spec(7));
    // EDTN 0: the producer cancels the cell.
    update(&cancelled, 0, 1);
    let other = cell(d.path(), "z", spec(7));
    update(&other, 7, 1);
    assert_eq!(drawn(d.path()), [cancelled]);
}

#[test]
fn cells_of_one_name_far_apart_are_both_kept() {
    let d = tempfile::tempdir().unwrap();
    cell(d.path(), "a", spec(7));
    cell(
        d.path(),
        "z",
        CellSpec {
            shift_deg: (-30.0, 50.0),
            ..spec(8)
        },
    );
    let rep = Catalog::scan(&[d.path().to_path_buf()]);
    let quilt = rep.catalog.quilt(QuiltSettings::default());
    for c in rep.catalog.charts() {
        assert!(quilt.first_zoom(&c.path).is_some(), "{:?}", c.path);
    }
}

#[test]
fn the_saved_list_picks_the_same_copy_without_opening_charts() {
    let d = tempfile::tempdir().unwrap();
    let charts = d.path().join("charts");
    let new = cell(&charts, "a", spec(8));
    let old = cell(&charts, "z", spec(7));
    let dirs = vec![charts];
    let opts = ScanOptions {
        list_file: Some(d.path().join("charts.list")),
        ..ScanOptions::new(d.path().join("prepared"))
    };
    Catalog::scan_with_options(&dirs, &opts);
    // Gone: a chart that had to be opened now would not be one.
    fs::remove_file(&new).unwrap();
    fs::remove_file(&old).unwrap();
    let saved = Catalog::from_saved_list(&dirs, &opts).expect("a list");
    let quilt = saved.catalog.quilt(QuiltSettings::default());
    let picked: Vec<PathBuf> = saved
        .catalog
        .charts_for(tile(), &quilt)
        .iter()
        .map(|c| c.info().path.clone())
        .collect();
    assert_eq!(picked, [new]);
    assert!(saved.catalog.take_open_failures().is_empty());
}
