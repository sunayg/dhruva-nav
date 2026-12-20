// SPDX-License-Identifier: GPL-3.0-or-later

//! Update files (`.001`, `.002`, …) merged into their base cell.

#[path = "support/s57_writer.rs"]
mod s57_writer;

use dhruva_s57::{Geometry, S57Cell, UpdateIssueKind, update_files};
use s57_writer::{
    BOYLAT_RCID, BUOY, BUOY_NODE_RCID, CellSpec, DEPARE_RCID, DEPCNT_RCID, LNDARE_RCID, RCNM_VE,
    RCNM_VI, SOUNDINGS_NODE_RCID, UpdateRecord, UpdateSpec, control, frid, fspt, update_bytes,
    update_issue_date, vrid, write_cell, write_update,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const BOYCAR: u16 = 14;
const COLOUR: u16 = 75;
const OBJNAM: u16 = 116;
const DEL: &str = "\x7f";

/// A base cell (default spec, or `base`) in a temp dir, with update files.
struct Fixture {
    dir: tempfile::TempDir,
    base: PathBuf,
}

impl Fixture {
    fn new(base: CellSpec) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("{}.000", base.name));
        write_cell(&path, base);
        Fixture { dir, base: path }
    }

    fn path(&self, update: u32) -> PathBuf {
        self.dir.path().join(format!("DH5TEST1.{update:03}"))
    }

    /// Write update `update` of edition 7 with `records`.
    fn update(&self, update: u32, records: Vec<UpdateRecord>) -> &Fixture {
        self.update_of(7, update, records)
    }

    fn update_of(&self, edition: u32, update: u32, records: Vec<UpdateRecord>) -> &Fixture {
        let spec = UpdateSpec {
            name: "DH5TEST1".into(),
            edition,
            update,
            records,
        };
        write_update(&self.path(update), &spec);
        self
    }

    fn open(&self) -> S57Cell {
        S57Cell::open_updated(&self.base).unwrap()
    }
}

fn fixture() -> Fixture {
    Fixture::new(CellSpec::default())
}

fn set_colour(rver: u16, colour: &str) -> UpdateRecord {
    UpdateRecord::ModifyAttrs {
        rcid: BOYLAT_RCID,
        rver,
        set: vec![(COLOUR, colour.into())],
    }
}

fn boylat(cell: &S57Cell) -> &dhruva_s57::Feature {
    let mut it = cell.features.iter().filter(|f| f.class == "BOYLAT");
    let f = it.next().expect("no BOYLAT");
    assert!(it.next().is_none(), "more than one BOYLAT");
    f
}

fn count(cell: &S57Cell, class: &str) -> usize {
    cell.features.iter().filter(|f| f.class == class).count()
}

#[test]
fn update_files_lists_numbered_files_in_order() {
    let f = fixture();
    for name in [
        "DH5TEST1.002",
        "DH5TEST1.001",
        "DH5TEST1.010",
        "DH5TEST1.0001",
        "DH5TEST1.abc",
        "DH5TEST2.001",
    ] {
        std::fs::write(f.dir.path().join(name), b"").unwrap();
    }
    std::fs::write(f.dir.path().join("DH5TEST1.00A"), b"").unwrap();
    let got: Vec<(u32, String)> = update_files(&f.base)
        .into_iter()
        .map(|(n, p)| (n, p.file_name().unwrap().to_string_lossy().into_owned()))
        .collect();
    assert_eq!(
        got,
        vec![
            (1, "DH5TEST1.001".into()),
            (2, "DH5TEST1.002".into()),
            (10, "DH5TEST1.010".into()),
        ]
    );
}

#[test]
fn update_files_match_stem_any_case() {
    let f = fixture();
    for name in ["dh5test1.001", "Dh5Test1.002", "dh5test2.003"] {
        std::fs::write(f.dir.path().join(name), b"").unwrap();
    }
    let got: Vec<(u32, String)> = update_files(&f.base)
        .into_iter()
        .map(|(n, p)| (n, p.file_name().unwrap().to_string_lossy().into_owned()))
        .collect();
    assert_eq!(
        got,
        vec![(1, "dh5test1.001".into()), (2, "Dh5Test1.002".into())]
    );
}

/// Make a FIFO at `path`; false if `mkfifo` cannot be run here.
fn mkfifo(path: &Path) -> bool {
    match std::process::Command::new("mkfifo").arg(path).status() {
        Ok(status) => {
            assert!(status.success(), "mkfifo {}", path.display());
            true
        }
        Err(_) => false,
    }
}

#[test]
fn update_files_skip_fifos_keep_dangling_links() {
    // Reading a FIFO blocks until something writes to it: it must never
    // be taken for an update file. A dangling link is still listed, so
    // it is reported (ruling R5a).
    let f = fixture();
    f.update(1, vec![set_colour(2, "4")]);
    if !mkfifo(&f.path(2)) {
        eprintln!("mkfifo not found: skipped");
        return;
    }
    std::os::unix::fs::symlink(f.dir.path().join("gone"), f.path(3)).unwrap();
    let got: Vec<u32> = update_files(&f.base).into_iter().map(|(n, _)| n).collect();
    assert_eq!(got, [1, 3]);
}

#[test]
fn base_only_has_no_issues() {
    let cell = fixture().open();
    assert_eq!(cell.update, 0);
    assert_eq!(cell.issue_date, "20261220");
    assert!(cell.update_issues.is_empty());
}

#[test]
fn insert_adds_feature() {
    let f = fixture();
    f.update(
        1,
        vec![UpdateRecord::InsertPoint {
            rcid: 20,
            objl: BOYCAR,
            attrs: vec![(OBJNAM, "North".into())],
            at: (40.02, -73.92),
        }],
    );
    let cell = f.open();
    assert_eq!(cell.update, 1);
    assert_eq!(cell.issue_date, update_issue_date(1));
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    let boycar: Vec<_> = cell
        .features
        .iter()
        .filter(|f| f.class == "BOYCAR")
        .collect();
    assert_eq!(boycar.len(), 1);
    assert_eq!(boycar[0].attrs["OBJNAM"], "North");
    let Geometry::Point(p) = boycar[0].geometry else {
        panic!("not a point");
    };
    assert!((p.lat - 40.02).abs() < 1e-7 && (p.lon + 73.92).abs() < 1e-7);
    // Appended after the base's features.
    assert_eq!(cell.features.last().unwrap().class, "BOYCAR");
    // The base alone is unchanged.
    assert_eq!(count(&S57Cell::open(&f.base).unwrap(), "BOYCAR"), 0);
}

#[test]
fn delete_removes_feature() {
    let f = fixture();
    f.update(
        1,
        vec![UpdateRecord::DeleteFeature {
            rcid: BOYLAT_RCID,
            rver: 2,
        }],
    );
    let cell = f.open();
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    assert_eq!(count(&cell, "BOYLAT"), 0);
    assert_eq!(count(&cell, "DEPARE"), 1);
}

#[test]
fn modify_sets_and_deletes_attributes() {
    let f = fixture();
    f.update(
        1,
        vec![UpdateRecord::ModifyAttrs {
            rcid: BOYLAT_RCID,
            rver: 2,
            set: vec![(COLOUR, "4".into()), (OBJNAM, "Red 2".into())],
        }],
    );
    let cell = f.open();
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "4");
    assert_eq!(boylat(&cell).attrs["OBJNAM"], "Red 2");
    assert_eq!(boylat(&cell).attrs["CATLAM"], "1");

    f.update(
        2,
        vec![UpdateRecord::ModifyAttrs {
            rcid: BOYLAT_RCID,
            rver: 3,
            // Deleting an attribute that is not there is no error.
            set: vec![(OBJNAM, DEL.into()), (OBJNAM + 1, DEL.into())],
        }],
    );
    let cell = f.open();
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    let attrs = &boylat(&cell).attrs;
    assert!(!attrs.contains_key("OBJNAM"), "{attrs:?}");
    assert_eq!(attrs["COLOUR"], "4");
    assert_eq!(cell.update, 2);
}

#[test]
fn modify_moves_node() {
    let f = fixture();
    f.update(
        1,
        vec![UpdateRecord::MoveNode {
            rcnm: RCNM_VI,
            rcid: BUOY_NODE_RCID,
            rver: 2,
            to: (40.075, -73.955),
        }],
    );
    let cell = f.open();
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    let Geometry::Point(p) = boylat(&cell).geometry else {
        panic!("not a point");
    };
    assert!((p.lat - 40.075).abs() < 1e-7 && (p.lon + 73.955).abs() < 1e-7);
    assert!((p.lat - BUOY.0).abs() > 1e-3);
}

#[test]
fn pointer_and_sounding_edits_apply() {
    let f = fixture();
    // SG3D row: lat, lon, depth (decimetres), at the default COMF.
    let mut sg3d = Vec::new();
    for v in [400_500_000i32, -739_200_000, 99] {
        sg3d.extend(v.to_le_bytes());
    }
    f.update(
        1,
        vec![
            // DEPCNT loses its only edge pointer: no geometry left.
            UpdateRecord::Raw(vec![
                frid(DEPCNT_RCID, 0, 0, 2, 3),
                control("FSPC", 2, 1, 1),
            ]),
            // The second sounding becomes 9.9 m.
            UpdateRecord::Raw(vec![
                vrid(RCNM_VI, SOUNDINGS_NODE_RCID, 2, 3),
                control("SGCC", 3, 2, 1),
                ("SG3D".into(), sg3d),
            ]),
            // LNDARE gets its edge again, as an interior ring: inserted
            // before its first pointer.
            UpdateRecord::Raw(vec![
                frid(LNDARE_RCID, 0, 0, 2, 3),
                control("FSPC", 1, 1, 1),
                fspt(&[(RCNM_VE, 5, 1, 2, 255)]),
            ]),
        ],
    );
    let cell = f.open();
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    assert_eq!(count(&cell, "DEPCNT"), 0);
    let soundg = cell.features.iter().find(|f| f.class == "SOUNDG").unwrap();
    let Geometry::Soundings(s) = &soundg.geometry else {
        panic!("not soundings");
    };
    let depths: Vec<f64> = s.iter().map(|(_, d)| *d).collect();
    assert_eq!(depths, vec![4.2, 9.9, 12.3]);
    let lndare = cell.features.iter().find(|f| f.class == "LNDARE").unwrap();
    let Geometry::Area(rings) = &lndare.geometry else {
        panic!("not an area");
    };
    assert_eq!(rings.len(), 2);
}

/// SG3D rows (lat, lon, depth in metres) at the default COMF and SOMF.
fn sg3d(rows: &[(f64, f64, f64)]) -> (String, Vec<u8>) {
    let mut v = Vec::new();
    for &(lat, lon, depth) in rows {
        for n in [lat * 1e7, lon * 1e7, depth * 10.0] {
            v.extend((n.round() as i32).to_le_bytes());
        }
    }
    ("SG3D".into(), v)
}

fn depths(cell: &S57Cell) -> Vec<f64> {
    let soundg = cell.features.iter().find(|f| f.class == "SOUNDG").unwrap();
    let Geometry::Soundings(s) = &soundg.geometry else {
        panic!("not soundings");
    };
    s.iter().map(|(_, d)| *d).collect()
}

#[test]
fn modify_soundings_without_sgcc_replaces_them() {
    let f = fixture();
    f.update(
        1,
        vec![UpdateRecord::Raw(vec![
            vrid(RCNM_VI, SOUNDINGS_NODE_RCID, 2, 3),
            sg3d(&[(40.03, -73.97, 3.1), (40.05, -73.92, 6.4)]),
        ])],
    );
    let cell = f.open();
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    assert_eq!(cell.update, 1);
    assert_eq!(depths(&cell), vec![3.1, 6.4]);
}

#[test]
fn sgcc_with_sg3d_rows_edits_soundings() {
    let f = fixture();
    f.update(
        1,
        vec![UpdateRecord::Raw(vec![
            vrid(RCNM_VI, SOUNDINGS_NODE_RCID, 2, 3),
            control("SGCC", 1, 4, 1),
            sg3d(&[(40.09, -73.93, 20.5)]),
        ])],
    );
    let cell = f.open();
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    assert_eq!(depths(&cell), vec![4.2, 7.5, 12.3, 20.5]);
}

#[test]
fn updates_apply_in_order() {
    let f = fixture();
    f.update(1, vec![set_colour(2, "4")])
        .update(2, vec![set_colour(3, "5")]);
    let cell = f.open();
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "5");
    assert_eq!(cell.update, 2);
    assert_eq!(cell.issue_date, update_issue_date(2));
}

#[test]
fn failing_update_is_not_half_applied() {
    let f = fixture();
    f.update(1, vec![set_colour(2, "4")]).update(
        2,
        vec![
            // Good on its own: BOYLAT is at version 2 after .001.
            set_colour(3, "5"),
            // DEPARE is at version 1: version 5 does not follow.
            UpdateRecord::ModifyAttrs {
                rcid: DEPARE_RCID,
                rver: 5,
                set: vec![(87, "1".into())],
            },
        ],
    );
    let cell = f.open();
    assert_eq!(cell.update, 1);
    assert_eq!(cell.issue_date, update_issue_date(1));
    assert_eq!(boylat(&cell).attrs["COLOUR"], "4");
    assert_eq!(cell.update_issues.len(), 1, "{:?}", cell.update_issues);
    let issue = &cell.update_issues[0];
    assert_eq!(issue.file, "DH5TEST1.002");
    assert!(issue.message.contains("may be out of date"), "{issue:?}");
    assert!(issue.message.contains("up to update 1"), "{issue:?}");

    // The good record alone does apply.
    f.update(2, vec![set_colour(3, "5")]);
    assert_eq!(boylat(&f.open()).attrs["COLOUR"], "5");
}

#[test]
fn missing_target_fails_the_update() {
    let f = fixture();
    f.update(
        1,
        vec![
            set_colour(2, "4"),
            UpdateRecord::DeleteFeature { rcid: 99, rver: 2 },
        ],
    );
    let cell = f.open();
    assert_eq!(cell.update, 0);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "3");
    assert_eq!(cell.update_issues.len(), 1);
    assert_eq!(cell.update_issues[0].file, "DH5TEST1.001");
}

#[test]
fn insert_of_existing_record_fails_the_update() {
    let f = fixture();
    f.update(
        1,
        vec![UpdateRecord::InsertPoint {
            rcid: BOYLAT_RCID,
            objl: BOYCAR,
            attrs: vec![],
            at: (40.02, -73.92),
        }],
    );
    let cell = f.open();
    assert_eq!(cell.update, 0);
    assert_eq!(count(&cell, "BOYCAR"), 0);
    assert_eq!(cell.update_issues.len(), 1);
}

#[test]
fn truncated_update_is_reported() {
    let f = fixture();
    let bytes = update_bytes(&UpdateSpec {
        name: "DH5TEST1".into(),
        edition: 7,
        update: 1,
        records: vec![set_colour(2, "4")],
    });
    std::fs::write(f.path(1), &bytes[..bytes.len() / 2]).unwrap();
    let cell = f.open();
    assert_eq!(cell.update, 0);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "3");
    assert_eq!(cell.update_issues.len(), 1);
    assert_eq!(cell.update_issues[0].file, "DH5TEST1.001");
    assert_eq!(cell.update_issues[0].kind, UpdateIssueKind::Stale);
    assert!(cell.update_issues[0].message.contains("may be out of date"));
}

/// `bytes` (an ISO 8211 file) without its last record: each record
/// (the DDR first) starts with its length in 5 ASCII digits.
fn drop_last_record(bytes: &[u8]) -> Vec<u8> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        starts.push(at);
        let len: usize = std::str::from_utf8(&bytes[at..at + 5])
            .unwrap()
            .parse()
            .unwrap();
        at += len;
    }
    assert_eq!(at, bytes.len());
    bytes[..*starts.last().unwrap()].to_vec()
}

#[test]
fn update_cut_at_a_record_boundary_is_refused() {
    // Cut between records, the file still parses: only its DSSI counts
    // show that records are missing. Each kind of record is cut in turn.
    let insert = UpdateRecord::InsertPoint {
        rcid: 900,
        objl: BOYCAR,
        attrs: vec![],
        at: (40.02, -73.92),
    };
    let move_node = UpdateRecord::MoveNode {
        rcnm: RCNM_VI,
        rcid: BUOY_NODE_RCID,
        rver: 2,
        to: (40.03, -73.93),
    };
    // Last record: a feature (the inserted point's), then a node.
    for records in [
        vec![set_colour(2, "4"), insert],
        vec![set_colour(2, "4"), move_node],
    ] {
        let f = fixture();
        let bytes = update_bytes(&UpdateSpec {
            name: "DH5TEST1".into(),
            edition: 7,
            update: 1,
            records: records.clone(),
        });
        // Whole, it applies.
        std::fs::write(f.path(1), &bytes).unwrap();
        let cell = f.open();
        assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
        assert_eq!(cell.update, 1);

        std::fs::write(f.path(1), drop_last_record(&bytes)).unwrap();
        let cell = f.open();
        assert_eq!(cell.update, 0, "{records:?}");
        assert_eq!(boylat(&cell).attrs["COLOUR"], "3");
        assert_eq!(count(&cell, "BOYCAR"), 0);
        assert_eq!(cell.update_issues.len(), 1, "{:?}", cell.update_issues);
        let issue = &cell.update_issues[0];
        assert_eq!(issue.file, "DH5TEST1.001");
        assert_eq!(issue.kind, UpdateIssueKind::Stale);
        assert!(issue.message.contains("DSSI"), "{issue:?}");
    }
}

/// Update `update` of the cell named `name`, written as DH5TEST1's.
fn write_update_named(f: &Fixture, name: &str, edition: u32, update: u32) {
    let spec = UpdateSpec {
        name: name.into(),
        edition,
        update,
        records: vec![set_colour(2, "4")],
    };
    write_update(&f.path(update), &spec);
}

#[test]
fn update_of_another_cell_is_refused() {
    // Of the same edition, or of another (then it is not "ignored": the
    // file is not this cell's at all).
    for edition in [7, 6] {
        let f = fixture();
        write_update_named(&f, "DH5TEST2", edition, 1);
        let cell = f.open();
        assert_eq!(cell.update, 0);
        assert_eq!(boylat(&cell).attrs["COLOUR"], "3");
        assert_eq!(cell.update_issues.len(), 1, "{:?}", cell.update_issues);
        let issue = &cell.update_issues[0];
        assert_eq!(issue.file, "DH5TEST1.001");
        assert_eq!(issue.kind, UpdateIssueKind::Stale);
        assert!(issue.message.contains("DH5TEST2"), "{issue:?}");
        assert!(issue.message.contains("may be out of date"), "{issue:?}");
    }
}

#[test]
fn update_dsnm_matched_ignoring_case() {
    let f = fixture();
    write_update_named(&f, "dh5test1", 7, 1);
    let cell = f.open();
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    assert_eq!(cell.update, 1);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "4");
}

#[test]
fn mislabelled_update_is_refused() {
    let f = fixture();
    f.update(1, vec![set_colour(2, "4")]);
    // .002 says in its DSID that it is update 3.
    let bytes = update_bytes(&UpdateSpec {
        name: "DH5TEST1".into(),
        edition: 7,
        update: 3,
        records: vec![set_colour(3, "5")],
    });
    std::fs::write(f.path(2), bytes).unwrap();
    let cell = f.open();
    assert_eq!(cell.update, 1);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "4");
    assert_eq!(cell.update_issues.len(), 1, "{:?}", cell.update_issues);
    let issue = &cell.update_issues[0];
    assert_eq!(issue.file, "DH5TEST1.002");
    assert!(
        issue
            .message
            .ends_with("; chart shown up to update 1 and may be out of date"),
        "{issue:?}"
    );
}

#[test]
fn gap_stops() {
    let f = fixture();
    f.update(1, vec![set_colour(2, "4")])
        .update(3, vec![set_colour(3, "5")]);
    let cell = f.open();
    assert_eq!(cell.update, 1);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "4");
    assert_eq!(cell.update_issues.len(), 1, "{:?}", cell.update_issues);
    let issue = &cell.update_issues[0];
    assert_eq!(issue.file, "DH5TEST1.002");
    assert_eq!(issue.kind, UpdateIssueKind::Stale);
    assert!(issue.message.contains("update 2 is missing"), "{issue:?}");
    assert!(issue.message.contains("may be out of date"), "{issue:?}");
}

#[test]
fn other_edition_update_ignored() {
    let f = fixture();
    f.update_of(6, 1, vec![set_colour(2, "4")]);
    let cell = f.open();
    assert_eq!(cell.update, 0);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "3");
    assert_eq!(cell.update_issues.len(), 1);
    let issue = &cell.update_issues[0];
    assert_eq!(issue.file, "DH5TEST1.001");
    assert_eq!(issue.kind, UpdateIssueKind::Ignored);
    assert_eq!(
        issue.message,
        "belongs to edition 6, not edition 7; ignored"
    );
}

#[test]
fn cancellation_update_marks_cell_cancelled() {
    // S-57 Part 3, §8: an update with EDTN 0 cancels the cell.
    let f = fixture();
    f.update(1, vec![set_colour(2, "4")])
        .update_of(0, 2, vec![])
        .update(3, vec![set_colour(3, "5")]);
    let cell = f.open();
    assert_eq!(cell.update, 1);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "4");
    // Nothing after the cancellation is read.
    assert_eq!(cell.update_issues.len(), 1, "{:?}", cell.update_issues);
    let issue = &cell.update_issues[0];
    assert_eq!(issue.file, "DH5TEST1.002");
    assert_eq!(issue.kind, UpdateIssueKind::Cancelled);
    assert!(issue.message.contains("cancelled"), "{issue:?}");
}

#[test]
fn other_edition_update_does_not_count() {
    // An old edition's .001 is ignored; the next number is still 1, so a
    // .002 is a gap.
    let f = fixture();
    f.update_of(6, 1, vec![set_colour(2, "4")])
        .update(2, vec![set_colour(2, "5")]);
    let cell = f.open();
    assert_eq!(cell.update, 0);
    assert_eq!(cell.update_issues.len(), 2, "{:?}", cell.update_issues);
    assert!(
        cell.update_issues[1]
            .message
            .contains("update 1 is missing")
    );
}

#[test]
fn old_edition_updates_are_all_ignored_without_a_gap() {
    // A new edition (8) dropped in beside the old edition's updates.
    let f = Fixture::new(CellSpec {
        edition: 8,
        ..CellSpec::default()
    });
    for n in 1..=3 {
        f.update_of(7, n, vec![set_colour(n as u16 + 1, "4")]);
    }
    let cell = f.open();
    assert_eq!(cell.update, 0);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "3");
    let files: Vec<&str> = cell.update_issues.iter().map(|i| i.file.as_str()).collect();
    assert_eq!(files, ["DH5TEST1.001", "DH5TEST1.002", "DH5TEST1.003"]);
    for issue in &cell.update_issues {
        assert_eq!(
            issue.message,
            "belongs to edition 7, not edition 8; ignored"
        );
    }
}

#[test]
fn reissued_base_skips_old_updates() {
    let f = Fixture::new(CellSpec {
        update: 2,
        ..CellSpec::default()
    });
    // .001 and .002 are already in the re-issued base; they would fail
    // (wrong versions) if applied.
    f.update(1, vec![set_colour(5, "1")])
        .update(2, vec![set_colour(5, "2")])
        .update(3, vec![set_colour(2, "6")]);
    let cell = f.open();
    assert!(cell.update_issues.is_empty(), "{:?}", cell.update_issues);
    assert_eq!(cell.update, 3);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "6");
}

#[test]
fn open_stays_base_only() {
    let f = fixture();
    f.update(1, vec![set_colour(2, "4")]);
    let cell = S57Cell::open(&f.base).unwrap();
    assert_eq!(cell.update, 0);
    assert_eq!(boylat(&cell).attrs["COLOUR"], "3");
    assert!(cell.update_issues.is_empty());
}

/// Feature count per class from `ogrinfo -so -al`.
fn gdal_counts(base: &Path, updates: &str) -> BTreeMap<String, usize> {
    let out = std::process::Command::new("ogrinfo")
        .args(["-ro", "-so", "-al", "-oo"])
        .arg(format!("UPDATES={updates}"))
        .arg(base)
        .output()
        .unwrap();
    assert!(out.status.success(), "ogrinfo failed on {}", base.display());
    let text = String::from_utf8_lossy(&out.stdout);
    let mut counts = BTreeMap::new();
    let mut layer = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("Layer name: ") {
            layer = Some(name.trim().to_owned());
        } else if let Some(n) = line.strip_prefix("Feature Count: ")
            && let Some(l) = layer.take()
        {
            counts.insert(l, n.trim().parse().unwrap());
        }
    }
    counts
}

fn find_bases(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            find_bases(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("000")) {
            out.push(p);
        }
    }
}

#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn real_updates_match_gdal() {
    let Some(root) = std::env::var_os("DHRUVA_TEST_ENC") else {
        panic!("set DHRUVA_TEST_ENC to a folder of ENC cells");
    };
    if std::process::Command::new("ogrinfo")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("ogrinfo is not on the PATH: skipped");
        return;
    }
    let mut bases = Vec::new();
    find_bases(Path::new(&root), &mut bases);
    bases.sort();
    let classes = [
        "DEPARE", "DEPCNT", "SOUNDG", "LNDARE", "COALNE", "LIGHTS", "BOYLAT", "BOYCAR", "BCNLAT",
        "WRECKS", "OBSTRN",
    ];
    let mut checked = 0;
    for base in bases {
        let files = update_files(&base);
        let Some(&(last, _)) = files.last() else {
            continue;
        };
        let cell = S57Cell::open_updated(&base).unwrap();
        assert!(
            cell.update_issues.is_empty(),
            "{}: {:?}",
            base.display(),
            cell.update_issues
        );
        assert_eq!(cell.update, last, "{}", base.display());
        let gdal = gdal_counts(&base, "APPLY");
        for class in classes {
            let want = gdal.get(class).copied().unwrap_or(0);
            assert_eq!(
                count(&cell, class),
                want,
                "{}: {class} count differs from GDAL",
                base.display()
            );
        }
        eprintln!("{}: update {last} matches GDAL", base.display());
        checked += 1;
    }
    assert!(checked > 0, "no cell with update files found");
}
