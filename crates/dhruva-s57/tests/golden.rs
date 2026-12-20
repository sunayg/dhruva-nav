// SPDX-License-Identifier: GPL-3.0-or-later

//! Pins the serialised form of `S57Cell`. A change to it must bump
//! `PREPARED_VERSION` and add a new golden file; the superseded golden is
//! deleted in the same commit.

#[path = "support/s57_writer.rs"]
mod s57_writer;

use dhruva_s57::{PREPARED_VERSION, S57Cell};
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

    let golden = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("s57cell_v{PREPARED_VERSION}.bin"));
    if !golden.exists() {
        assert!(
            std::env::var_os("UPDATE_GOLDEN").is_some(),
            "{} is missing: run with UPDATE_GOLDEN=1 to create it",
            golden.display()
        );
        std::fs::write(&golden, &bytes).unwrap();
        return;
    }
    let want = std::fs::read(&golden).unwrap();
    assert!(
        bytes == want,
        "S57Cell's serialised form changed: bump PREPARED_VERSION and run with UPDATE_GOLDEN=1"
    );
}
