// SPDX-License-Identifier: GPL-3.0-or-later
//! A file over the size cap is refused by name, before it is read.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use dhruva_tides::{IdxFile, MAX_TIDE_FILE_BYTES, TideError, open_data_file};

fn big(path: &Path, head: &[u8]) {
    let mut f = File::create(path).unwrap();
    f.write_all(head).unwrap();
    f.set_len(MAX_TIDE_FILE_BYTES + 1).unwrap();
}

fn refused(r: Result<impl std::fmt::Debug, TideError>, name: &str) {
    let e = r.expect_err("must be refused").to_string();
    assert!(e.contains(name), "{e}");
    assert!(e.contains("too large"), "{e}");
}

#[test]
fn big_tcd_is_refused_with_its_name() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("huge.tcd");
    big(&p, b"[VERSION] = 1\n");
    refused(open_data_file(&p), "huge.tcd");
}

#[test]
fn big_idx_is_refused_with_its_name() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("huge.IDX");
    big(&p, b"# index\n");
    std::fs::write(t.path().join("huge"), b"x").unwrap();
    refused(IdxFile::open(&p), "huge.IDX");
    refused(open_data_file(&p), "huge.IDX");
}

#[test]
fn big_harmonic_is_refused_with_its_name() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("small.IDX");
    std::fs::write(&p, b"# index\n").unwrap();
    big(&t.path().join("small"), b"x");
    refused(IdxFile::open(&p), "small");
}

#[test]
fn file_at_the_cap_is_not_refused_for_size() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("edge.tcd");
    let mut f = File::create(&p).unwrap();
    f.write_all(b"[VERSION] = 1\n").unwrap();
    f.set_len(MAX_TIDE_FILE_BYTES).unwrap();
    drop(f);
    if let Err(e) = open_data_file(&p) {
        assert!(!e.to_string().contains("too large"), "{e}");
    }
}
