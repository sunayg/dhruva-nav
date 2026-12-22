// SPDX-License-Identifier: GPL-3.0-or-later

//! Pins the serialised forms of `S57Cell` and `CellMeta`. A change to it must bump
//! `PREPARED_VERSION` and add a new golden file; the superseded golden is
//! deleted in the same commit.

#[path = "support/s57_writer.rs"]
mod s57_writer;

use dhruva_core::{Bounds, LatLon};
use dhruva_s57::{
    CellMeta, CellSource, PREPARED_VERSION, S57Cell, SourceStamp, UpdateIssue, UpdateIssueKind,
};
use s57_writer::{CellSpec, write_cell};
use std::path::PathBuf;

#[test]
fn s57cell_postcard_is_pinned() {
    let dir = tempfile::tempdir().unwrap();
    let spec = CellSpec::default();
    let path = dir.path().join(format!("{}.000", spec.name));
    write_cell(&path, spec);
    let cell = S57Cell::open(&path).unwrap();
    let bytes = postcard::to_stdvec(&cell).unwrap();

    check_golden(
        &format!("s57cell_v{PREPARED_VERSION}.bin"),
        &bytes,
        "S57Cell",
    );
}

/// `CellMeta` is the first part of every `.dpc`: pinned the same way. Made
/// by hand, as the sources of a real file carry its mtime.
#[test]
fn meta_postcard_is_pinned() {
    let p = |lat, lon| LatLon { lat, lon };
    let meta = CellMeta {
        sources: vec![
            SourceStamp {
                file: "DH5TEST1.000".into(),
                size: 12_345,
                mtime_ns: 1_800_000_000_123_456_789,
            },
            SourceStamp {
                file: "DH5TEST1.001".into(),
                size: 678,
                mtime_ns: 1_800_000_100_000_000_000,
            },
        ],
        name: "DH5TEST1".into(),
        edition: 7,
        update: 1,
        issue_date: "20270101".into(),
        compilation_scale: 22_000,
        bounds: Bounds {
            south: 40.0,
            west: -74.0,
            north: 40.1,
            east: -73.9,
        },
        coverage: vec![
            vec![
                p(40.0, -74.0),
                p(40.1, -74.0),
                p(40.1, -73.9),
                p(40.0, -74.0),
            ],
            vec![p(40.04, -73.96), p(40.06, -73.96), p(40.06, -73.94)],
        ],
        covers_nothing: false,
        update_issues: vec![UpdateIssue {
            file: "DH5TEST1.002".into(),
            kind: UpdateIssueKind::Stale,
            message: "not applied; the cell may be out of date".into(),
        }],
        source: CellSource::S57,
    };
    let bytes = postcard::to_stdvec(&meta).unwrap();
    check_golden(&format!("meta_v{PREPARED_VERSION}.bin"), &bytes, "CellMeta");
}

/// Compare `bytes` with the golden file `name`, creating it only when
/// UPDATE_GOLDEN is set; an existing golden is never overwritten.
fn check_golden(name: &str, bytes: &[u8], what: &str) {
    let golden = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    if !golden.exists() {
        assert!(
            std::env::var_os("UPDATE_GOLDEN").is_some(),
            "{} is missing: run with UPDATE_GOLDEN=1 to create it",
            golden.display()
        );
        std::fs::write(&golden, bytes).unwrap();
        return;
    }
    let want = std::fs::read(&golden).unwrap();
    assert!(
        bytes == want,
        "{what}'s serialised form changed: bump PREPARED_VERSION and run with UPDATE_GOLDEN=1"
    );
}
