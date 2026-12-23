// SPDX-License-Identifier: GPL-3.0-or-later
//! Chart import: plan, copy into a staging folder, move into place.

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;

use dhruva_charts::Catalog;
use dhruva_core::{Bounds, TileId, tile_bounds};
use dhruva_engine::import::{
    ImportError, ImportPlan, SourceEntry, abort, clean_stale, commit, copy_file, copy_stream,
    free_bytes, margin_bytes, plan,
};
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const MB: u64 = 1_000_000;
const SRC: &str = "content://tree/charts";

fn entry(rel: &str, size: u64, modified_ms: i64) -> SourceEntry {
    SourceEntry {
        rel_path: rel.to_owned(),
        size,
        modified_ms,
    }
}

fn plenty(_: &Path) -> io::Result<u64> {
    Ok(1 << 40)
}

fn solid_kap(path: &Path, b: Bounds) {
    let (w, h) = (4.0, 4.0);
    let refs = vec![
        (0.0, 0.0, b.north, b.west),
        (w, 0.0, b.north, b.east),
        (w, h, b.south, b.east),
        (0.0, h, b.south, b.west),
    ];
    bsb_writer::write_bsb(
        path,
        4,
        4,
        1,
        &[[0, 0, 0], [9, 9, 9]],
        &[1u8; 16],
        &refs,
        500_000,
    );
}

fn tile() -> TileId {
    TileId {
        z: 8,
        x: 140,
        y: 100,
    }
}

/// Run a whole import of in-memory files.
fn import_all(root: &Path, name: &str, files: &[(&str, Vec<u8>)]) -> (ImportPlan, PathBuf) {
    let entries = files
        .iter()
        .map(|(r, b)| entry(r, b.len() as u64, 1_700_000_000_000))
        .collect();
    let p = plan(root, name, SRC, entries, plenty).unwrap();
    let cancel = AtomicBool::new(false);
    for (i, e) in p.copy.iter().enumerate() {
        let bytes = &files.iter().find(|(r, _)| *r == e.rel_path).unwrap().1;
        copy_file(&p, i, Cursor::new(bytes.clone()), &cancel, &mut |_| {}).unwrap();
    }
    let dest = commit(&p).unwrap();
    (p, dest)
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    v.sort();
    v
}

#[test]
fn plan_totals_bytes() {
    let d = tempfile::tempdir().unwrap();
    let p = plan(
        d.path(),
        "NOAA",
        SRC,
        vec![entry("a.kap", 10, 1), entry("sub/b.kap", 32, 2)],
        plenty,
    )
    .unwrap();
    assert_eq!(p.bytes, 42);
    assert_eq!(p.copy.len(), 2);
    assert_eq!(p.skipped, 0);
    assert_eq!(p.dest, d.path().join("NOAA"));
    assert!(p.staging.starts_with(d.path()));
    assert!(
        p.staging
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with(".importing-")
    );
    assert!(p.fits);
    // Planning writes nothing.
    assert!(names(d.path()).is_empty());
}

#[test]
fn plan_skips_same_size_and_time() {
    let d = tempfile::tempdir().unwrap();
    let files = [("a.kap", vec![1u8; 10]), ("b.kap", vec![2u8; 20])];
    let (_, dest) = import_all(d.path(), "Set", &files);
    // Same source again: a.kap unchanged, b.kap grew, c.kap is new.
    let p = plan(
        d.path(),
        "Set",
        SRC,
        vec![
            entry("a.kap", 10, 1_700_000_000_000),
            entry("b.kap", 25, 1_700_000_000_000),
            entry("c.kap", 5, 1_700_000_000_000),
        ],
        plenty,
    )
    .unwrap();
    assert_eq!(p.skipped, 1);
    assert_eq!(p.bytes, 30);
    assert_eq!(p.dest, dest);
    // Same size but another time is a change.
    let p = plan(
        d.path(),
        "Set",
        SRC,
        vec![entry("a.kap", 10, 1_700_000_000_001)],
        plenty,
    )
    .unwrap();
    assert_eq!(p.skipped, 0);
}

#[test]
fn plan_refuses_when_short_of_space() {
    let d = tempfile::tempdir().unwrap();
    let p = plan(d.path(), "S", SRC, vec![entry("a", 1000 * MB, 1)], |_| {
        Ok(1000 * MB)
    })
    .unwrap();
    assert!(!p.fits);
    assert_eq!(p.free_bytes, 1000 * MB);
    // The copy is refused before it starts, and nothing is written.
    let cancel = AtomicBool::new(false);
    let r = copy_file(&p, 0, Cursor::new(vec![0u8; 4]), &cancel, &mut |_| {});
    assert!(matches!(r, Err(ImportError::NoRoom { .. })), "{r:?}");
    assert!(names(d.path()).is_empty());
}

#[test]
fn margin_is_max_of_5pc_and_200mb() {
    assert_eq!(margin_bytes(0), 200 * MB);
    assert_eq!(margin_bytes(1000 * MB), 200 * MB);
    assert_eq!(margin_bytes(4000 * MB), 200 * MB);
    assert_eq!(margin_bytes(10_000 * MB), 500 * MB);
    let d = tempfile::tempdir().unwrap();
    let edge = |free| {
        plan(
            d.path(),
            "S",
            SRC,
            vec![entry("a", 1000 * MB, 1)],
            move |_| Ok(free),
        )
        .unwrap()
        .fits
    };
    assert!(edge(1200 * MB));
    assert!(!edge(1200 * MB - 1));
    let big = |free| {
        plan(
            d.path(),
            "S",
            SRC,
            vec![entry("a", 10_000 * MB, 1)],
            move |_| Ok(free),
        )
        .unwrap()
        .fits
    };
    assert!(big(10_500 * MB));
    assert!(!big(10_500 * MB - 1));
}

#[test]
fn free_space_reads_the_real_disk() {
    let d = tempfile::tempdir().unwrap();
    assert!(free_bytes(d.path()).unwrap() > 0);
    assert!(free_bytes(&d.path().join("missing")).is_err());
}

#[test]
fn refuses_escaping_names() {
    let d = tempfile::tempdir().unwrap();
    for bad in [
        "..",
        "/abs",
        "a/../../b",
        "a\0b",
        "",
        ".",
        "a//b",
        "a/",
        "./a",
    ] {
        let r = plan(d.path(), "ok", SRC, vec![entry(bad, 1, 1)], plenty);
        match r {
            Err(ImportError::BadName(n)) => assert_eq!(n, bad),
            other => panic!("{bad:?}: {other:?}"),
        }
    }
    for bad in ["..", ".", "", "a/b", "/abs", "a\0b", ".dhruva-import"] {
        let r = plan(d.path(), bad, SRC, vec![], plenty);
        assert!(matches!(r, Err(ImportError::BadName(_))), "{bad:?}: {r:?}");
    }
    let r = plan(
        d.path(),
        "ok",
        SRC,
        vec![entry(".dhruva-import", 1, 1)],
        plenty,
    );
    assert!(matches!(r, Err(ImportError::BadName(_))));
    let r = plan(
        d.path(),
        "ok",
        SRC,
        vec![entry("a.kap", 1, 1), entry("a.kap", 2, 1)],
        plenty,
    );
    assert!(matches!(r, Err(ImportError::BadName(_))));
    assert!(names(d.path()).is_empty());
}

#[test]
fn name_clash_gets_suffix() {
    let d = tempfile::tempdir().unwrap();
    // A folder that is not ours (no record), e.g. a USB copy.
    fs::create_dir(d.path().join("NOAA")).unwrap();
    let p = plan(d.path(), "NOAA", SRC, vec![entry("a", 1, 1)], plenty).unwrap();
    assert_eq!(p.dest, d.path().join("NOAA (2)"));
    // One imported from another source.
    fs::create_dir(d.path().join("NOAA (2)")).unwrap();
    fs::write(
        d.path().join("NOAA (2)/.dhruva-import"),
        br#"{"source":"content://other","imported_ms":1}"#,
    )
    .unwrap();
    let p = plan(d.path(), "NOAA", SRC, vec![entry("a", 1, 1)], plenty).unwrap();
    assert_eq!(p.dest, d.path().join("NOAA (3)"));
    // A plain file in the way counts too.
    fs::write(d.path().join("NOAA (3)"), b"x").unwrap();
    let p = plan(d.path(), "NOAA", SRC, vec![entry("a", 1, 1)], plenty).unwrap();
    assert_eq!(p.dest, d.path().join("NOAA (4)"));
}

#[test]
fn copy_then_commit_matches_source() {
    let d = tempfile::tempdir().unwrap();
    let big: Vec<u8> = (0..2_500_000u32).map(|i| (i % 251) as u8).collect();
    let files = [
        ("top.kap", b"top".to_vec()),
        ("deep/er/x.mbtiles", big),
        ("empty.txt", vec![]),
    ];
    let (p, dest) = import_all(d.path(), "Set", &files);
    assert_eq!(dest, d.path().join("Set"));
    for (rel, bytes) in &files {
        assert_eq!(&fs::read(dest.join(rel)).unwrap(), bytes, "{rel}");
    }
    // Modification time kept, so a second plan can skip the file.
    let m = fs::metadata(dest.join("top.kap"))
        .unwrap()
        .modified()
        .unwrap();
    let ms = m.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    assert_eq!(ms, 1_700_000_000_000);
    // The record, and nothing left in staging.
    let rec: serde_json::Value =
        serde_json::from_slice(&fs::read(dest.join(".dhruva-import")).unwrap()).unwrap();
    assert_eq!(rec["source"], SRC);
    assert!(rec["imported_ms"].as_i64().unwrap() > 1_700_000_000_000);
    assert!(!p.staging.exists());
    assert_eq!(names(d.path()), ["Set"]);
}

#[test]
fn progress_is_reported_and_throttled() {
    let d = tempfile::tempdir().unwrap();
    let data = vec![7u8; 3_000_000];
    let p = plan(
        d.path(),
        "S",
        SRC,
        vec![entry("a", data.len() as u64, 1)],
        plenty,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    let mut seen = Vec::new();
    copy_file(&p, 0, Cursor::new(data), &cancel, &mut |n| seen.push(n)).unwrap();
    // Three 1 MB chunks well inside 250 ms: first call at most, never more
    // than one per 250 ms, and the numbers only grow.
    // (A slow machine may report more often than that; it never reports
    // more than once per chunk.)
    assert!(seen.len() <= 3, "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0] < w[1]));
    abort(&p);
}

/// Fails with an I/O error after `ok` bytes.
struct FailingReader {
    left: usize,
}
impl Read for FailingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Err(io::Error::other("card removed"));
        }
        let n = buf.len().min(self.left);
        buf[..n].fill(1);
        self.left -= n;
        Ok(n)
    }
}

/// Fails with "no space" after `ok` bytes.
struct FullDisk {
    left: usize,
}
impl Write for FullDisk {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Err(io::Error::from_raw_os_error(28));
        }
        let n = buf.len().min(self.left);
        self.left -= n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn read_error_mid_file_names_file_and_abort_cleans() {
    let d = tempfile::tempdir().unwrap();
    let p = plan(
        d.path(),
        "S",
        SRC,
        vec![
            entry("a.kap", 10, 1),
            entry("sub/big.mbtiles", 5_000_000, 1),
        ],
        plenty,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    copy_file(&p, 0, Cursor::new(vec![0u8; 10]), &cancel, &mut |_| {}).unwrap();
    let r = copy_file(
        &p,
        1,
        FailingReader { left: 1_500_000 },
        &cancel,
        &mut |_| {},
    );
    let msg = match r {
        Err(e @ ImportError::Io { .. }) => {
            let ImportError::Io { file, .. } = &e else {
                unreachable!()
            };
            assert_eq!(file, "sub/big.mbtiles");
            e.to_string()
        }
        other => panic!("{other:?}"),
    };
    assert!(msg.contains("sub/big.mbtiles"), "{msg}");
    abort(&p);
    assert!(!p.staging.exists());
    assert!(names(d.path()).is_empty());
}

#[test]
fn write_error_mid_file_names_file_and_abort_cleans() {
    let d = tempfile::tempdir().unwrap();
    let p = plan(
        d.path(),
        "S",
        SRC,
        vec![entry("x/y.kap", 3_000_000, 1)],
        plenty,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    let r = copy_stream(
        "x/y.kap",
        Cursor::new(vec![3u8; 3_000_000]),
        FullDisk { left: 1_000_000 },
        &cancel,
        &mut |_| {},
    );
    match &r {
        Err(ImportError::Io { file, .. }) => assert_eq!(file, "x/y.kap"),
        other => panic!("{other:?}"),
    }
    // Same through the file path: a half file in staging, then abort.
    let _ = copy_file(&p, 0, FailingReader { left: 100 }, &cancel, &mut |_| {});
    assert!(p.staging.exists());
    abort(&p);
    assert!(!p.staging.exists());
    assert!(names(d.path()).is_empty());
}

/// Raises the cancel flag once it has served a read.
struct CancelAfterFirstRead<'a> {
    cancel: &'a AtomicBool,
    inner: Cursor<Vec<u8>>,
}
impl Read for CancelAfterFirstRead<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.cancel.store(true, Ordering::SeqCst);
        Ok(n)
    }
}

#[test]
fn cancel_leaves_library_unchanged() {
    let d = tempfile::tempdir().unwrap();
    // An existing, untouched library entry.
    let (_, old) = import_all(d.path(), "Old", &[("o.kap", vec![9u8; 100])]);
    let before = fs::read(old.join("o.kap")).unwrap();
    let p = plan(
        d.path(),
        "New",
        SRC,
        vec![entry("a.kap", 4_000_000, 1), entry("b.kap", 10, 1)],
        plenty,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    copy_file(&p, 1, Cursor::new(vec![0u8; 10]), &cancel, &mut |_| {}).unwrap();
    // Cancel during the big file, after its first chunk is read.
    let r = copy_file(
        &p,
        0,
        CancelAfterFirstRead {
            cancel: &cancel,
            inner: Cursor::new(vec![0u8; 4_000_000]),
        },
        &cancel,
        &mut |_| {},
    );
    assert!(matches!(r, Err(ImportError::Cancelled)), "{r:?}");
    abort(&p);
    assert_eq!(names(d.path()), ["Old"]);
    assert_eq!(fs::read(old.join("o.kap")).unwrap(), before);
    assert_eq!(names(&old), [".dhruva-import", "o.kap"]);
}

#[test]
fn cancel_before_first_byte_copies_nothing() {
    let d = tempfile::tempdir().unwrap();
    let p = plan(d.path(), "S", SRC, vec![entry("a", 5, 1)], plenty).unwrap();
    let cancel = AtomicBool::new(true);
    let r = copy_file(&p, 0, Cursor::new(vec![0u8; 5]), &cancel, &mut |_| {});
    assert!(matches!(r, Err(ImportError::Cancelled)));
    abort(&p);
    assert!(names(d.path()).is_empty());
}

#[test]
fn bad_index_is_an_error_not_a_panic() {
    let d = tempfile::tempdir().unwrap();
    let p = plan(d.path(), "S", SRC, vec![entry("a", 5, 1)], plenty).unwrap();
    let cancel = AtomicBool::new(false);
    let r = copy_file(&p, 7, Cursor::new(vec![0u8; 5]), &cancel, &mut |_| {});
    assert!(matches!(r, Err(ImportError::BadIndex(7))));
}

#[test]
fn enc_cancelled_between_000_and_001_shows_no_cell() {
    let d = tempfile::tempdir().unwrap();
    let files = [
        ("US5/US5.000", vec![0u8; 100]),
        ("US5/US5.001", vec![0u8; 50]),
    ];
    let p = plan(
        d.path(),
        "NOAA",
        SRC,
        files
            .iter()
            .map(|(r, b)| entry(r, b.len() as u64, 1))
            .collect(),
        plenty,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    copy_file(&p, 0, Cursor::new(vec![0u8; 100]), &cancel, &mut |_| {}).unwrap();
    // Cancelled now. The half-done import is not in the catalog...
    let rep = Catalog::scan(&[d.path().to_path_buf()]);
    assert!(rep.catalog.charts().is_empty());
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    // ...and after abort nothing is left.
    abort(&p);
    let rep = Catalog::scan(&[d.path().to_path_buf()]);
    assert!(rep.catalog.charts().is_empty());
    assert!(names(d.path()).is_empty());
}

#[test]
fn clean_stale_removes_importing_folders() {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir_all(d.path().join(".importing-1/sub")).unwrap();
    fs::write(d.path().join(".importing-1/sub/x"), b"x").unwrap();
    fs::create_dir(d.path().join(".importing-2")).unwrap();
    fs::create_dir(d.path().join("Keep")).unwrap();
    fs::write(d.path().join("Keep/a.kap"), b"k").unwrap();
    fs::write(d.path().join("loose.kap"), b"k").unwrap();
    let mut gone = clean_stale(d.path());
    gone.sort();
    assert_eq!(
        gone,
        [d.path().join(".importing-1"), d.path().join(".importing-2")]
    );
    assert_eq!(names(d.path()), ["Keep", "loose.kap"]);
    assert!(d.path().join("Keep/a.kap").exists());
    // A missing root is not an error.
    assert!(clean_stale(&d.path().join("nope")).is_empty());
}

fn snapshot(dir: &Path, out: &mut Vec<(PathBuf, u64)>) {
    for e in fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        let m = e.metadata().unwrap();
        out.push((e.path(), if m.is_dir() { 0 } else { m.len() }));
        if m.is_dir() {
            snapshot(&e.path(), out);
        }
    }
}

#[test]
fn writes_only_under_library_root() {
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join("Charts");
    fs::create_dir(&root).unwrap();
    let sibling = outer.path().join("user-files");
    fs::create_dir(&sibling).unwrap();
    fs::write(sibling.join("mine.kap"), b"mine").unwrap();
    let mut before = Vec::new();
    snapshot(&sibling, &mut before);
    let (_, dest) = import_all(&root, "Set", &[("a.kap", vec![1; 20])]);
    assert!(dest.starts_with(&root));
    // A hostile name never gets as far as writing anything.
    assert!(
        plan(
            &root,
            "Set",
            SRC,
            vec![entry("../../user-files/mine.kap", 1, 1)],
            plenty
        )
        .is_err()
    );
    let mut after = Vec::new();
    snapshot(&sibling, &mut after);
    assert_eq!(before, after);
    assert_eq!(names(outer.path()), ["Charts", "user-files"]);
    assert_eq!(names(&root), ["Set"]);
}

#[test]
fn bad_chart_in_import_is_copied_and_reported() {
    let d = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    solid_kap(&src.path().join("good.kap"), tile_bounds(tile()));
    let good = fs::read(src.path().join("good.kap")).unwrap();
    let corrupt = good[..good.len() / 3].to_vec();
    let files = [
        ("good.kap", good),
        ("cut.kap", corrupt),
        ("sub/junk.mbtiles", b"not sqlite".to_vec()),
    ];
    let (_, dest) = import_all(d.path(), "Mixed", &files);
    for (rel, bytes) in &files {
        assert_eq!(&fs::read(dest.join(rel)).unwrap(), bytes, "{rel}");
    }
    let rep = Catalog::scan(&[d.path().to_path_buf()]);
    assert_eq!(rep.catalog.charts().len(), 1);
    let mut bad: Vec<String> = rep
        .errors
        .iter()
        .map(|(p, _)| p.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    bad.sort();
    assert_eq!(bad, ["cut.kap", "junk.mbtiles"]);
}

#[test]
fn short_source_is_an_error_naming_the_file() {
    let d = tempfile::tempdir().unwrap();
    let p = plan(
        d.path(),
        "S",
        SRC,
        vec![entry("a.kap", 10, 1), entry("b.kap", 4, 1)],
        plenty,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    // Ends early.
    let r = copy_file(&p, 0, Cursor::new(vec![0u8; 6]), &cancel, &mut |_| {});
    match r {
        Err(ImportError::Io { file, source }) => {
            assert_eq!(file, "a.kap");
            assert_eq!(source.kind(), io::ErrorKind::UnexpectedEof);
        }
        other => panic!("{other:?}"),
    }
    // Longer than listed.
    let r = copy_file(&p, 1, Cursor::new(vec![0u8; 9]), &cancel, &mut |_| {});
    assert!(matches!(r, Err(ImportError::Io { .. })), "{r:?}");
    abort(&p);
    assert!(names(d.path()).is_empty());
}

#[test]
fn own_names_and_long_parts_are_refused_at_any_depth() {
    let d = tempfile::tempdir().unwrap();
    let long = "x".repeat(256);
    let ok255 = "x".repeat(255);
    for bad in [
        "a/.dhruva-import".to_owned(),
        "a/.importing-1/b".to_owned(),
        ".importing-x".to_owned(),
        long.clone(),
        format!("a/{long}"),
    ] {
        let r = plan(d.path(), "ok", SRC, vec![entry(&bad, 1, 1)], plenty);
        assert!(matches!(r, Err(ImportError::BadName(_))), "{bad}: {r:?}");
    }
    assert!(matches!(
        plan(d.path(), &long, SRC, vec![], plenty),
        Err(ImportError::BadName(_))
    ));
    assert!(plan(d.path(), "ok", SRC, vec![entry(&ok255, 1, 1)], plenty).is_ok());
}

#[test]
fn commit_with_existing_dest_fails_and_abort_cleans() {
    let d = tempfile::tempdir().unwrap();
    let p = plan(d.path(), "S", SRC, vec![entry("a.kap", 3, 1)], plenty).unwrap();
    let cancel = AtomicBool::new(false);
    copy_file(&p, 0, Cursor::new(vec![1u8; 3]), &cancel, &mut |_| {}).unwrap();
    // Someone (a USB copy) made the folder after the plan.
    fs::create_dir(&p.dest).unwrap();
    fs::write(p.dest.join("theirs.kap"), b"t").unwrap();
    let r = commit(&p);
    assert!(matches!(r, Err(ImportError::Folder { .. })), "{r:?}");
    assert_eq!(fs::read(p.dest.join("theirs.kap")).unwrap(), b"t");
    assert!(p.staging.exists());
    abort(&p);
    assert_eq!(names(d.path()), ["S"]);
    assert_eq!(names(&p.dest), ["theirs.kap"]);
}

#[test]
fn abort_ignores_a_path_that_is_not_staging() {
    let d = tempfile::tempdir().unwrap();
    let mut p = plan(d.path(), "S", SRC, vec![], plenty).unwrap();
    let keep = d.path().join("Keep");
    fs::create_dir(&keep).unwrap();
    fs::write(keep.join("a.kap"), b"k").unwrap();
    p.staging = keep.clone();
    abort(&p);
    assert!(keep.join("a.kap").exists());
}
