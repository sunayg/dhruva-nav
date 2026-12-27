// SPDX-License-Identifier: GPL-3.0-or-later
//! Chart import: plan, copy into a staging folder, move into place.

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;

use dhruva_charts::Catalog;
use dhruva_core::{Bounds, TileId, tile_bounds};
use dhruva_engine::import::{
    FILES_FOLDER, ImportError, ImportPlan, SourceEntry, abort, clean_stale, commit,
    commit_update_partial, copy_file, copy_stream, free_bytes, list_stale, margin_bytes, plan,
    plan_files, plan_update, remove_stale,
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
        doc: String::new(),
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
    // A full disk is "no room", not a file error.
    assert!(matches!(r, Err(ImportError::NoRoom { .. })), "{r:?}");
    // Same through the file path: a half file in staging, then abort.
    let _ = copy_file(&p, 0, FailingReader { left: 100 }, &cancel, &mut |_| {});
    assert!(p.staging.exists());
    abort(&p);
    assert!(!p.staging.exists());
    assert!(names(d.path()).is_empty());
}

/// Fails with the given kind on the first write.
struct KindWriter(io::ErrorKind);
impl Write for KindWriter {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(self.0))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn storage_full_and_quota_are_no_room() {
    let cancel = AtomicBool::new(false);
    for kind in [io::ErrorKind::StorageFull, io::ErrorKind::QuotaExceeded] {
        let r = copy_stream(
            "a.kap",
            Cursor::new(vec![1u8; 10]),
            KindWriter(kind),
            &cancel,
            &mut |_| {},
        );
        assert!(
            matches!(r, Err(ImportError::NoRoom { .. })),
            "{kind:?}: {r:?}"
        );
    }
    // Any other write error still names the file.
    let r = copy_stream(
        "a.kap",
        Cursor::new(vec![1u8; 10]),
        KindWriter(io::ErrorKind::PermissionDenied),
        &cancel,
        &mut |_| {},
    );
    assert!(
        matches!(&r, Err(ImportError::Io { file, .. }) if file == "a.kap"),
        "{r:?}"
    );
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
fn long_parts_are_refused_and_own_names_are_skipped() {
    let d = tempfile::tempdir().unwrap();
    let long = "x".repeat(256);
    let ok255 = "x".repeat(255);
    for bad in [long.clone(), format!("a/{long}"), format!("a/{long}/../b")] {
        let r = plan(d.path(), "ok", SRC, vec![entry(&bad, 1, 1)], plenty);
        assert!(matches!(r, Err(ImportError::BadName(_))), "{bad}: {r:?}");
    }
    assert!(matches!(
        plan(d.path(), &long, SRC, vec![], plenty),
        Err(ImportError::BadName(_))
    ));
    assert!(plan(d.path(), "ok", SRC, vec![entry(&ok255, 1, 1)], plenty).is_ok());
    // A folder copied out of another Charts folder: our own names are
    // skipped and counted, the rest is planned.
    let p = plan(
        d.path(),
        "ok",
        SRC,
        vec![
            entry("a/.dhruva-import", 1, 1),
            entry("a/.importing-1/b", 1, 1),
            entry(".importing-x", 1, 1),
            entry(".dhruva-import", 1, 1),
            entry("keep.kap", 7, 1),
        ],
        plenty,
    )
    .unwrap();
    assert_eq!(p.skipped, 4);
    assert_eq!(p.copy.len(), 1);
    assert_eq!(p.bytes, 7);
    // An own name does not hide an unsafe one.
    let r = plan(
        d.path(),
        "ok",
        SRC,
        vec![entry(".dhruva-import/../x", 1, 1)],
        plenty,
    );
    assert!(matches!(r, Err(ImportError::BadName(_))));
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

/// Copy every file of a plan from memory.
fn copy_all(p: &ImportPlan, files: &[(&str, Vec<u8>)]) {
    let cancel = AtomicBool::new(false);
    for (i, e) in p.copy.iter().enumerate() {
        let bytes = &files.iter().find(|(r, _)| *r == e.rel_path).unwrap().1;
        copy_file(p, i, Cursor::new(bytes.clone()), &cancel, &mut |_| {}).unwrap();
    }
}

fn entries_of(files: &[(&str, Vec<u8>)], ms: i64) -> Vec<SourceEntry> {
    files
        .iter()
        .map(|(r, b)| entry(r, b.len() as u64, ms))
        .collect()
}

const T0: i64 = 1_700_000_000_000;

#[test]
fn update_copies_only_changed() {
    let d = tempfile::tempdir().unwrap();
    let (_, dest) = import_all(
        d.path(),
        "Set",
        &[("a.kap", vec![1u8; 10]), ("sub/b.kap", vec![2u8; 20])],
    );
    let rec_before = fs::read(dest.join(".dhruva-import")).unwrap();
    let new = [
        ("a.kap", vec![1u8; 10]),
        ("sub/b.kap", vec![7u8; 25]),
        ("sub/deeper/c.kap", vec![3u8; 5]),
    ];
    let p = plan_update(d.path(), "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    assert_eq!(p.dest, dest);
    assert_eq!(p.skipped, 1);
    assert_eq!(p.copy.len(), 2);
    assert_eq!(p.bytes, 30);
    // Planning changed nothing.
    assert_eq!(fs::read(dest.join("sub/b.kap")).unwrap(), vec![2u8; 20]);
    copy_all(&p, &new);
    // Still the old files until the commit.
    assert_eq!(fs::read(dest.join("sub/b.kap")).unwrap(), vec![2u8; 20]);
    assert!(!dest.join("sub/deeper").exists());
    assert_eq!(commit(&p).unwrap(), dest);
    for (rel, bytes) in &new {
        assert_eq!(&fs::read(dest.join(rel)).unwrap(), bytes, "{rel}");
    }
    assert_eq!(fs::read(dest.join(".dhruva-import")).unwrap(), rec_before);
    assert!(!p.staging.exists());
    assert_eq!(names(d.path()), ["Set"]);
    // Updating again with nothing changed copies nothing.
    let p = plan_update(d.path(), "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    assert_eq!((p.copy.len(), p.skipped), (0, 3));
    commit(&p).unwrap();
    assert_eq!(names(d.path()), ["Set"]);
}

#[test]
fn update_killed_mid_move_is_all_old_or_all_new() {
    let d = tempfile::tempdir().unwrap();
    let old = [
        ("a.kap", vec![1u8; 10]),
        ("b.kap", vec![1u8; 10]),
        ("c.kap", vec![1u8; 10]),
    ];
    let (_, dest) = import_all(d.path(), "Set", &old);
    let new = [
        ("a.kap", vec![2u8; 11]),
        ("b.kap", vec![2u8; 11]),
        ("c.kap", vec![2u8; 11]),
        ("d.kap", vec![2u8; 11]),
    ];
    let p = plan_update(d.path(), "Set", SRC, entries_of(&new, T0 + 5), plenty).unwrap();
    assert_eq!(p.copy.len(), 4);
    copy_all(&p, &new);
    // Killed after half the renames: mixed now...
    commit_update_partial(&p, 2).unwrap();
    let on_disk = |f: &str| fs::read(dest.join(f)).ok();
    let n_new = new
        .iter()
        .filter(|(r, b)| on_disk(r).as_ref() == Some(b))
        .count();
    assert_eq!(n_new, 2);
    assert!(p.staging.exists());
    // ...and the next start finishes the move: all new.
    let done = clean_stale(d.path());
    assert_eq!(done, std::slice::from_ref(&p.staging));
    for (rel, bytes) in &new {
        assert_eq!(&fs::read(dest.join(rel)).unwrap(), bytes, "{rel}");
    }
    assert!(!p.staging.exists());
    assert_eq!(names(d.path()), ["Set"]);
    // Running it again changes nothing.
    assert!(clean_stale(d.path()).is_empty());
}

#[test]
fn list_stale_rolls_forward_but_only_lists_the_rest() {
    let d = tempfile::tempdir().unwrap();
    let (_, dest) = import_all(d.path(), "Set", &[("a.kap", vec![1u8; 10])]);
    let new = [("a.kap", vec![9u8; 12])];
    let p = plan_update(d.path(), "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    copy_all(&p, &new);
    commit_update_partial(&p, 0).unwrap();
    // A second staging folder with no move list, and a big half copy.
    let dead = d.path().join(".importing-dead");
    fs::create_dir_all(dead.join("sub")).unwrap();
    fs::write(dead.join("sub/x.kap"), b"half").unwrap();
    let mut listed = list_stale(d.path());
    listed.sort();
    // The finished list is rolled forward (renames only); syncing and
    // removing its staging folder is left to the scan thread, with the
    // other folder, which is only named.
    let mut want = vec![dead.clone(), p.staging.clone()];
    want.sort();
    assert_eq!(listed, want);
    assert!(dead.join("sub/x.kap").exists());
    assert!(p.staging.join("MOVES").exists());
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![9u8; 12]);
    // A folder that appears after the listing is not in it, so it is safe.
    let live = d.path().join(".importing-live");
    fs::create_dir(&live).unwrap();
    remove_stale(&listed);
    assert!(!dead.exists());
    assert!(!p.staging.exists());
    assert!(live.exists());
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![9u8; 12]);
    assert_eq!(names(&dest), [".dhruva-import", "a.kap"]);
    // Only staging names are ever removed.
    remove_stale(&[d.path().join("Set")]);
    assert!(dest.exists());
    assert!(list_stale(&d.path().join("nope")).is_empty());
}

#[test]
fn killed_before_any_move_is_all_new_after_recovery() {
    let d = tempfile::tempdir().unwrap();
    let (_, dest) = import_all(d.path(), "Set", &[("a.kap", vec![1u8; 10])]);
    let new = [("a.kap", vec![9u8; 12])];
    let p = plan_update(d.path(), "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    copy_all(&p, &new);
    commit_update_partial(&p, 0).unwrap();
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![1u8; 10]);
    clean_stale(d.path());
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![9u8; 12]);
}

#[test]
fn staging_without_moves_is_deleted() {
    let d = tempfile::tempdir().unwrap();
    let (_, dest) = import_all(d.path(), "Set", &[("a.kap", vec![1u8; 10])]);
    let new = [("a.kap", vec![9u8; 12])];
    let p = plan_update(d.path(), "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    copy_all(&p, &new);
    // Killed while copying: no list yet. A half-written list (MOVES.tmp)
    // does not count either.
    fs::write(p.staging.join("MOVES.tmp"), b"{\"dest\":\"Set\"}\n\"a.k").unwrap();
    assert_eq!(clean_stale(d.path()), std::slice::from_ref(&p.staging));
    assert!(!p.staging.exists());
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![1u8; 10]);
    assert_eq!(names(d.path()), ["Set"]);
}

#[test]
fn bad_moves_list_is_not_followed() {
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join("Charts");
    let st = root.join(".importing-evil");
    for header in [r#"{"dest":".."}"#, r#"{"dest":"a/b"}"#, "not json"] {
        fs::create_dir_all(&st).unwrap();
        fs::write(st.join("x"), b"x").unwrap();
        fs::write(st.join("MOVES"), format!("{header}\n\"x\"\n")).unwrap();
        clean_stale(&root);
        assert!(!outer.path().join("x").exists(), "{header}");
        assert!(!root.join("x").exists(), "{header}");
    }
    // An entry that climbs out is not followed either.
    fs::create_dir_all(root.join("Set")).unwrap();
    fs::create_dir_all(&st).unwrap();
    fs::write(st.join("x"), b"x").unwrap();
    fs::write(st.join("MOVES"), "{\"dest\":\"Set\"}\n\"../x\"\n").unwrap();
    clean_stale(&root);
    assert!(!root.join("x").exists());
    assert_eq!(names(&root), ["Set"]);
}

#[test]
fn commit_sends_update_plans_to_the_update_path() {
    let d = tempfile::tempdir().unwrap();
    import_all(d.path(), "Set", &[("a.kap", vec![1u8; 10])]);
    let new = [("a.kap", vec![5u8; 11])];
    let p = plan(d.path(), "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    assert!(p.update);
    copy_all(&p, &new);
    commit(&p).unwrap();
    assert_eq!(fs::read(d.path().join("Set/a.kap")).unwrap(), vec![5u8; 11]);
}

#[test]
fn files_import_lands_in_imported_files() {
    let d = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let t1 = tile();
    let t2 = TileId { x: 141, ..t1 };
    solid_kap(&src.path().join("one.kap"), tile_bounds(t1));
    solid_kap(&src.path().join("two.kap"), tile_bounds(t2));
    let one = fs::read(src.path().join("one.kap")).unwrap();
    let two = fs::read(src.path().join("two.kap")).unwrap();
    // The folder does not exist yet.
    let files = [("one.kap", one), ("two.kap", two.clone())];
    let p = plan_update(
        d.path(),
        FILES_FOLDER,
        "files",
        entries_of(&files, T0),
        plenty,
    )
    .unwrap();
    assert_eq!(p.dest, d.path().join("Imported files"));
    copy_all(&p, &files);
    let dest = commit(&p).unwrap();
    assert_eq!(dest, d.path().join("Imported files"));
    let rep = Catalog::scan(&[d.path().to_path_buf()]);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.catalog.charts().len(), 2);
    // A later pick adds to the folder and keeps what is there.
    let more = [("three.mbtiles", b"junk".to_vec())];
    let p = plan_update(
        d.path(),
        FILES_FOLDER,
        "files",
        entries_of(&more, T0),
        plenty,
    )
    .unwrap();
    assert_eq!(p.skipped, 0);
    copy_all(&p, &more);
    commit(&p).unwrap();
    assert_eq!(
        names(&dest),
        [".dhruva-import", "one.kap", "three.mbtiles", "two.kap"]
    );
    assert_eq!(fs::read(dest.join("two.kap")).unwrap(), two);
    assert_eq!(names(d.path()), ["Imported files"]);
}

#[test]
fn update_refuses_bad_folder_names() {
    let d = tempfile::tempdir().unwrap();
    for bad in ["..", "a/b", "", ".importing-x"] {
        let r = plan_update(d.path(), bad, SRC, vec![], plenty);
        assert!(matches!(r, Err(ImportError::BadName(_))), "{bad:?}: {r:?}");
    }
}

#[cfg(unix)]
#[test]
fn failed_move_then_abort_still_ends_all_new() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let (_, dest) = import_all(d.path(), "Set", &[("a.kap", vec![1u8; 10])]);
    // The second rename fails: its folder cannot be written for now.
    fs::create_dir(dest.join("sub")).unwrap();
    fs::set_permissions(dest.join("sub"), fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(dest.join("sub/probe"), b"x").is_ok() {
        return; // running as root: nothing can be made read-only
    }
    let new = [
        ("a.kap", vec![2u8; 11]),
        ("sub/b.kap", vec![2u8; 11]),
        ("c.kap", vec![2u8; 11]),
    ];
    let p = plan_update(d.path(), "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    copy_all(&p, &new);
    let r = commit(&p);
    assert!(matches!(r, Err(ImportError::Folder { .. })), "{r:?}");
    // Half done now. Abort must not throw the rest away.
    abort(&p);
    assert!(p.staging.exists());
    assert!(p.staging.join("c.kap").exists());
    // The cause goes away; the next start finishes the update.
    fs::set_permissions(dest.join("sub"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(clean_stale(d.path()), std::slice::from_ref(&p.staging));
    for (rel, bytes) in &new {
        assert_eq!(&fs::read(dest.join(rel)).unwrap(), bytes, "{rel}");
    }
    assert_eq!(names(d.path()), ["Set"]);
}

#[test]
fn abort_after_complete_list_rolls_forward() {
    let d = tempfile::tempdir().unwrap();
    let (_, dest) = import_all(d.path(), "Set", &[("a.kap", vec![1u8; 10])]);
    let new = [("a.kap", vec![2u8; 11]), ("b.kap", vec![2u8; 11])];
    let p = plan_update(d.path(), "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    copy_all(&p, &new);
    commit_update_partial(&p, 1).unwrap();
    abort(&p);
    assert!(!p.staging.exists());
    for (rel, bytes) in &new {
        assert_eq!(&fs::read(dest.join(rel)).unwrap(), bytes, "{rel}");
    }
}

#[test]
fn commit_update_with_a_file_never_copied_changes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let (_, dest) = import_all(d.path(), "Set", &[("a.kap", vec![1u8; 10])]);
    let new = [("a.kap", vec![2u8; 11]), ("sub/b.kap", vec![2u8; 11])];
    let p = plan_update(d.path(), "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    let cancel = AtomicBool::new(false);
    // Only the first file is copied.
    copy_file(&p, 0, Cursor::new(new[0].1.clone()), &cancel, &mut |_| {}).unwrap();
    let r = commit(&p);
    match r {
        Err(ImportError::Io { file, .. }) => assert_eq!(file, "sub/b.kap"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![1u8; 10]);
    assert!(!p.staging.join("MOVES").exists());
    abort(&p);
    assert!(!p.staging.exists());
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![1u8; 10]);
    assert_eq!(names(&dest), [".dhruva-import", "a.kap"]);
}

#[cfg(unix)]
#[test]
fn update_refuses_to_move_through_a_symlink() {
    use std::os::unix::fs::symlink;
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join("Charts");
    fs::create_dir(&root).unwrap();
    let elsewhere = outer.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let (_, dest) = import_all(&root, "Set", &[("a.kap", vec![1u8; 10])]);
    // A subfolder that is a link out of the library.
    symlink(&elsewhere, dest.join("sub")).unwrap();
    let new = [("sub/b.kap", vec![2u8; 5])];
    let p = plan_update(&root, "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    copy_all(&p, &new);
    assert!(commit(&p).is_err());
    assert!(names(&elsewhere).is_empty());
    abort(&p);
    assert!(names(&elsewhere).is_empty());
    // The destination folder itself being a link is refused up front.
    let linked = root.join("Linked");
    symlink(&elsewhere, &linked).unwrap();
    assert!(plan_update(&root, "Linked", SRC, vec![], plenty).is_err());
    assert!(names(&elsewhere).is_empty());
}

// ---- Follow-ups from #81 (issue #90) ----

#[test]
fn commit_of_a_new_import_with_a_file_never_copied_writes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let files = [("a.kap", vec![1u8; 10]), ("sub/b.kap", vec![2u8; 11])];
    let p = plan(d.path(), "Set", SRC, entries_of(&files, T0), plenty).unwrap();
    let cancel = AtomicBool::new(false);
    // Only the first file is copied.
    copy_file(&p, 0, Cursor::new(files[0].1.clone()), &cancel, &mut |_| {}).unwrap();
    match commit(&p) {
        Err(ImportError::Io { file, .. }) => assert_eq!(file, "sub/b.kap"),
        other => panic!("{other:?}"),
    }
    assert!(!p.dest.exists());
    abort(&p);
    assert!(names(d.path()).is_empty());
}

#[test]
fn unknown_time_is_never_the_same_file() {
    let d = tempfile::tempdir().unwrap();
    // A provider that gives no time sends 0.
    let old = [("a.kap", vec![1u8; 10])];
    let p = plan(d.path(), "Set", SRC, entries_of(&old, 0), plenty).unwrap();
    copy_all(&p, &old);
    let dest = commit(&p).unwrap();
    // Same size, new content, still no time: it is copied again.
    let new = [("a.kap", vec![2u8; 10])];
    let p = plan(d.path(), "Set", SRC, entries_of(&new, 0), plenty).unwrap();
    assert!(p.update);
    assert_eq!(p.skipped, 0);
    assert_eq!(p.copy.len(), 1);
    copy_all(&p, &new);
    commit(&p).unwrap();
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![2u8; 10]);
    // A negative time is unknown too.
    let p = plan(d.path(), "Set", SRC, entries_of(&new, -1), plenty).unwrap();
    assert_eq!(p.skipped, 0);
    abort(&p);
}

#[test]
fn backslash_is_refused_in_names() {
    let d = tempfile::tempdir().unwrap();
    for bad in ["a\\b.kap", "sub\\..\\x/a.kap", "\\"] {
        let r = plan(d.path(), "ok", SRC, vec![entry(bad, 1, 1)], plenty);
        assert!(matches!(r, Err(ImportError::BadName(_))), "{bad:?}: {r:?}");
    }
    let r = plan(d.path(), "a\\b", SRC, vec![], plenty);
    assert!(matches!(r, Err(ImportError::BadName(_))), "{r:?}");
    let r = plan_update(d.path(), "a\\b", SRC, vec![], plenty);
    assert!(matches!(r, Err(ImportError::BadName(_))), "{r:?}");
}

#[test]
fn update_from_another_folder_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let (_, dest) = import_all(d.path(), "Set", &[("a.kap", vec![1u8; 10])]);
    let other = [("b.kap", vec![2u8; 5])];
    let r = plan_update(
        d.path(),
        "Set",
        "content://tree/other",
        entries_of(&other, T0),
        plenty,
    );
    match r {
        Err(e @ ImportError::OtherSource(_)) => {
            assert!(e.to_string().contains("Set"), "{e}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(names(&dest), [".dhruva-import", "a.kap"]);
    // The set's own folder still updates.
    let p = plan_update(d.path(), "Set", SRC, entries_of(&other, T0), plenty).unwrap();
    abort(&p);
    // A folder with no record (a USB copy) and the files folder, whose
    // source is empty, take any pick.
    fs::create_dir(d.path().join("Usb")).unwrap();
    let p = plan_update(d.path(), "Usb", SRC, entries_of(&other, T0), plenty).unwrap();
    abort(&p);
    let p = plan_update(d.path(), FILES_FOLDER, "", entries_of(&other, T0), plenty).unwrap();
    copy_all(&p, &other);
    commit(&p).unwrap();
    let p = plan_update(d.path(), FILES_FOLDER, "", entries_of(&other, T0), plenty).unwrap();
    abort(&p);
}

#[test]
fn files_with_the_same_name_get_a_number() {
    let d = tempfile::tempdir().unwrap();
    let entries = vec![
        entry("a.kap", 3, T0),
        entry("a.kap", 4, T0),
        entry("b.mbtiles", 5, T0),
        entry("a.kap", 6, T0),
        entry("a (2).kap", 7, T0),
        entry("README", 1, T0),
        entry("README", 2, T0),
    ];
    let p = plan_files(d.path(), entries, plenty).unwrap();
    let got: Vec<(&str, u64)> = p
        .copy
        .iter()
        .map(|e| (e.rel_path.as_str(), e.size))
        .collect();
    assert_eq!(
        got,
        [
            ("a.kap", 3),
            ("a (3).kap", 4),
            ("b.mbtiles", 5),
            ("a (4).kap", 6),
            ("a (2).kap", 7),
            ("README", 1),
            ("README (2)", 2),
        ]
    );
    // Each file of the plan says which picked file it is.
    assert_eq!(p.sources, [0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(p.dest, d.path().join(FILES_FOLDER));
    // Names that differ only in case are one file on Android's storage.
    let p = plan_files(
        d.path(),
        vec![
            entry("A.KAP", 1, T0),
            entry("a.kap", 2, T0),
            entry("a (2).KAP", 3, T0),
        ],
        plenty,
    )
    .unwrap();
    let got: Vec<&str> = p.copy.iter().map(|e| e.rel_path.as_str()).collect();
    assert_eq!(got, ["A.KAP", "a (3).kap", "a (2).KAP"]);
    let r = plan(
        d.path(),
        "Set",
        SRC,
        vec![entry("sub/A.kap", 1, T0), entry("SUB/a.KAP", 2, T0)],
        plenty,
    );
    assert!(matches!(r, Err(ImportError::BadName(_))), "{r:?}");
    // A folder import still refuses two files at one path.
    let r = plan(
        d.path(),
        "Set",
        SRC,
        vec![entry("a.kap", 1, T0), entry("a.kap", 2, T0)],
        plenty,
    );
    assert!(matches!(r, Err(ImportError::BadName(_))), "{r:?}");
}

#[test]
fn plan_sources_skip_unchanged_files() {
    let d = tempfile::tempdir().unwrap();
    let files = [("a.kap", vec![1u8; 10]), ("b.kap", vec![2u8; 20])];
    import_all(d.path(), "Set", &files);
    let p = plan(
        d.path(),
        "Set",
        SRC,
        vec![entry("a.kap", 10, T0), entry("b.kap", 21, T0)],
        plenty,
    )
    .unwrap();
    assert_eq!(p.copy.len(), 1);
    assert_eq!(p.sources, [1]);
}

#[cfg(unix)]
#[test]
fn a_blocked_subfolder_skips_that_file_only() {
    use std::os::unix::fs::symlink;
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join("Charts");
    fs::create_dir(&root).unwrap();
    let elsewhere = outer.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let (_, dest) = import_all(&root, "Set", &[("a.kap", vec![1u8; 10])]);
    let new = [
        ("a.kap", vec![3u8; 12]),
        ("sub/b.kap", vec![2u8; 5]),
        ("file/c.kap", vec![4u8; 5]),
        ("d.kap", vec![5u8; 5]),
    ];
    let p = plan_update(&root, "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    copy_all(&p, &new);
    // Killed after the move list is written, before any move...
    commit_update_partial(&p, 0).unwrap();
    // ...and a link and a file appear where the subfolders belong.
    symlink(&elsewhere, dest.join("sub")).unwrap();
    fs::write(dest.join("file"), b"x").unwrap();
    // A folder where a file goes.
    fs::create_dir(dest.join("d.kap")).unwrap();
    // The next start finishes the rest and does not try again forever.
    clean_stale(&root);
    assert!(!p.staging.exists());
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![3u8; 12]);
    assert!(names(&elsewhere).is_empty());
    assert_eq!(fs::read(dest.join("file")).unwrap(), b"x");
    assert!(dest.join("d.kap").is_dir());
    assert_eq!(names(&root), ["Set"]);
}

#[cfg(unix)]
#[test]
fn a_blocked_subfolder_in_commit_names_the_file() {
    use std::os::unix::fs::symlink;
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join("Charts");
    fs::create_dir(&root).unwrap();
    let elsewhere = outer.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let (_, dest) = import_all(&root, "Set", &[("a.kap", vec![1u8; 10])]);
    symlink(&elsewhere, dest.join("sub")).unwrap();
    let new = [("a.kap", vec![3u8; 12]), ("sub/b.kap", vec![2u8; 5])];
    let p = plan_update(&root, "Set", SRC, entries_of(&new, T0), plenty).unwrap();
    copy_all(&p, &new);
    match commit(&p) {
        Err(ImportError::Io { file, .. }) => assert_eq!(file, "sub/b.kap"),
        other => panic!("{other:?}"),
    }
    // Refused before the move list: nothing changed, nothing to retry.
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![1u8; 10]);
    assert!(!p.staging.join("MOVES").exists());
    assert!(names(&elsewhere).is_empty());
    abort(&p);
    assert!(!p.staging.exists());
    assert_eq!(fs::read(dest.join("a.kap")).unwrap(), vec![1u8; 10]);
    assert!(names(&elsewhere).is_empty());
}
