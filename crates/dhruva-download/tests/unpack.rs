// SPDX-License-Identifier: GPL-3.0-or-later
use dhruva_download::archive::{ArchiveError, DirSink, FileSink, Limits, Unpacked, unpack};
use dhruva_download::mbtiles_check::check_mbtiles;
use dhruva_download::sources::ArchiveKind;
use dhruva_download::test_support::archives::*;
use std::collections::BTreeMap;
use std::io::{self, Cursor, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

fn limits() -> Limits {
    Limits {
        max_entries: 100_000,
        max_ratio: 10,
        max_dict_bytes: 64 << 20,
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// Collects every file in memory.
#[derive(Default)]
struct MemSink {
    files: Files,
}

struct MemWriter {
    files: Files,
    name: String,
}

impl Write for MemWriter {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.files
            .lock()
            .unwrap()
            .get_mut(&self.name)
            .unwrap()
            .extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl FileSink for MemSink {
    fn create(&mut self, rel: &str) -> io::Result<Box<dyn Write>> {
        let mut f = self.files.lock().unwrap();
        if f.contains_key(rel) {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        f.insert(rel.to_string(), Vec::new());
        Ok(Box::new(MemWriter {
            files: self.files.clone(),
            name: rel.to_string(),
        }))
    }
}

fn names(sink: &MemSink) -> Vec<String> {
    sink.files.lock().unwrap().keys().cloned().collect()
}

fn run(
    kind: ArchiveKind,
    bytes: &[u8],
    keep: &[String],
    rename: &[(String, String)],
    sink: &mut dyn FileSink,
) -> Result<Unpacked, ArchiveError> {
    let stop = AtomicBool::new(false);
    unpack(
        kind,
        Cursor::new(bytes.to_vec()),
        bytes.len() as u64,
        keep,
        rename,
        &limits(),
        sink,
        &stop,
        &mut |_, _| {},
    )
}

fn osm() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("OSM-seamark-20260525-0000/", b""),
        ("OSM-seamark-20260525-0000/L10-aaa.kap", b"aaaa"),
        ("OSM-seamark-20260525-0000/L11-bbb.kap", b"bbbbbb"),
        ("OSM-seamark-20260525-0000/info.txt", b"hi"),
        ("OSM-seamark-20260525-0000/readme.exe", b"skip me"),
    ]
}

fn keep_kap() -> Vec<String> {
    s(&["*.kap", "info.txt"])
}

#[test]
fn unpacks_kept_files_only() {
    let a = osm();
    for (kind, bytes) in [
        (ArchiveKind::SevenZ, seven_z(&a)),
        (ArchiveKind::Zip, zip(&a)),
    ] {
        let mut sink = MemSink::default();
        let u = run(kind, &bytes, &keep_kap(), &[], &mut sink).unwrap();
        assert_eq!(names(&sink), ["L10-aaa.kap", "L11-bbb.kap", "info.txt"]);
        assert_eq!(sink.files.lock().unwrap()["L11-bbb.kap"], b"bbbbbb");
        assert_eq!(
            u,
            Unpacked {
                files: 3,
                bytes: 12,
                skipped: 1
            }
        );
    }
}

#[test]
fn bytes_equal_inspected_kept_bytes() {
    use dhruva_download::archive::inspect;
    let a = osm();
    let bytes = zip(&a);
    let i = inspect(
        ArchiveKind::Zip,
        Cursor::new(bytes.clone()),
        bytes.len() as u64,
        &keep_kap(),
        &limits(),
    )
    .unwrap();
    let mut sink = MemSink::default();
    let u = run(ArchiveKind::Zip, &bytes, &keep_kap(), &[], &mut sink).unwrap();
    assert_eq!(u.bytes, i.kept_bytes);
    assert_eq!(u.files, i.kept_entries);
}

#[test]
fn solid_7z_skips_unkept_entries_in_order() {
    // One solid block: the skipped file sits between kept ones.
    let skipped = random_bytes(2, 5000);
    let a: Vec<(&str, &[u8])> = vec![
        ("a.kap", b"first"),
        ("skip.bin", &skipped),
        ("b.kap", b"second"),
    ];
    let bytes = seven_z(&a);
    let mut sink = MemSink::default();
    let u = run(ArchiveKind::SevenZ, &bytes, &s(&["*.kap"]), &[], &mut sink).unwrap();
    assert_eq!(u.files, 2);
    assert_eq!(sink.files.lock().unwrap()["b.kap"], b"second");
}

#[test]
fn crc_mismatch_is_damaged() {
    let data = random_bytes(7, 2000);
    let a: Vec<(&str, &[u8])> = vec![("a.kap", &data)];
    for kind in [ArchiveKind::Zip, ArchiveKind::SevenZ] {
        let mut bytes = if kind == ArchiveKind::Zip {
            zip(&a)
        } else {
            seven_z(&a)
        };
        let at = bytes
            .windows(64)
            .position(|w| w == &data[500..564])
            .expect("payload is stored as is");
        bytes[at + 10] ^= 0x55;
        let mut sink = MemSink::default();
        let r = run(kind, &bytes, &s(&["*.kap"]), &[], &mut sink);
        assert!(
            matches!(r, Err(ArchiveError::Damaged(_))),
            "{kind:?}: {r:?}"
        );
    }
}

#[test]
fn truncated_body_fails() {
    let data = random_bytes(9, 3000);
    let a: Vec<(&str, &[u8])> = vec![("a.kap", &data)];
    for (kind, bytes) in [
        (ArchiveKind::Zip, zip(&a)),
        (ArchiveKind::SevenZ, seven_z(&a)),
    ] {
        let cut = &bytes[..bytes.len() / 2];
        let dir = tempfile::tempdir().unwrap();
        let mut sink = DirSink {
            root: dir.path().to_path_buf(),
        };
        let r = run(kind, cut, &s(&["*.kap"]), &[], &mut sink);
        assert!(
            matches!(r, Err(ArchiveError::Truncated | ArchiveError::Damaged(_))),
            "{kind:?}: {r:?}"
        );
        assert_no_complete(dir.path(), &data);
    }
}

#[test]
fn truncated_zip_data_with_intact_directory_fails() {
    // Take 1000 bytes out of the file data and fix the directory offset.
    let data = random_bytes(11, 3000);
    let mut bytes = zip(&[("a.kap", &data[..])]);
    let at = bytes.windows(16).position(|w| w == &data[..16]).unwrap();
    bytes.drain(at + 500..at + 1500);
    let eocd = bytes.len() - 22;
    let off = u32::from_le_bytes(bytes[eocd + 16..eocd + 20].try_into().unwrap()) - 1000;
    bytes[eocd + 16..eocd + 20].copy_from_slice(&off.to_le_bytes());
    let dir = tempfile::tempdir().unwrap();
    let mut sink = DirSink {
        root: dir.path().to_path_buf(),
    };
    let r = run(ArchiveKind::Zip, &bytes, &s(&["*.kap"]), &[], &mut sink);
    assert!(
        matches!(r, Err(ArchiveError::Truncated | ArchiveError::Damaged(_))),
        "{r:?}"
    );
    assert_no_complete(dir.path(), &data);
}

fn assert_no_complete(dir: &Path, data: &[u8]) {
    if let Ok(got) = std::fs::read(dir.join("a.kap")) {
        assert_ne!(got, data, "a complete file was left under its name");
    }
}

/// A sink whose files accept `room` bytes in all, then say the disk is full.
struct FullSink {
    room: usize,
    used: Arc<Mutex<usize>>,
}

struct FullWriter {
    room: usize,
    used: Arc<Mutex<usize>>,
}

impl Write for FullWriter {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let mut u = self.used.lock().unwrap();
        if *u + b.len() > self.room {
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        *u += b.len();
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl FileSink for FullSink {
    fn create(&mut self, _rel: &str) -> io::Result<Box<dyn Write>> {
        Ok(Box::new(FullWriter {
            room: self.room,
            used: self.used.clone(),
        }))
    }
}

#[test]
fn disk_full_is_no_room() {
    let big = random_bytes(3, 3 << 20);
    let bytes = zip(&[("a.kap", &big[..]), ("b.kap", &big[..1 << 20])]);
    let mut sink = FullSink {
        room: 1 << 20,
        used: Arc::new(Mutex::new(0)),
    };
    let total = (4u64) << 20;
    match run(ArchiveKind::Zip, &bytes, &s(&["*.kap"]), &[], &mut sink) {
        Err(ArchiveError::NoRoom { need_bytes }) => {
            assert!(
                need_bytes >= total - (1 << 20) && need_bytes <= total,
                "{need_bytes}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn raw_enospc_is_no_room_too() {
    struct Enospc;
    impl FileSink for Enospc {
        fn create(&mut self, _: &str) -> io::Result<Box<dyn Write>> {
            Err(io::Error::from_raw_os_error(28))
        }
    }
    let bytes = zip(&[("a.kap", b"abc")]);
    let r = run(ArchiveKind::Zip, &bytes, &s(&["*.kap"]), &[], &mut Enospc);
    assert!(
        matches!(r, Err(ArchiveError::NoRoom { need_bytes: 3 })),
        "{r:?}"
    );
}

#[test]
fn other_sink_errors_are_io() {
    struct Broken;
    impl FileSink for Broken {
        fn create(&mut self, _: &str) -> io::Result<Box<dyn Write>> {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        }
    }
    let bytes = zip(&[("a.kap", b"abc")]);
    let r = run(ArchiveKind::Zip, &bytes, &s(&["*.kap"]), &[], &mut Broken);
    assert!(matches!(r, Err(ArchiveError::Io(_))), "{r:?}");
}

#[test]
fn stop_mid_unpack() {
    let big = random_bytes(5, 3 << 20);
    for (kind, bytes) in [
        (ArchiveKind::Zip, zip(&[("a.kap", &big[..])])),
        (ArchiveKind::SevenZ, seven_z(&[("a.kap", &big[..])])),
    ] {
        let stop = Arc::new(AtomicBool::new(false));
        struct StopSink(Arc<AtomicBool>);
        struct StopWriter(Arc<AtomicBool>);
        impl Write for StopWriter {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                self.0.store(true, Ordering::SeqCst);
                Ok(b.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        impl FileSink for StopSink {
            fn create(&mut self, _: &str) -> io::Result<Box<dyn Write>> {
                Ok(Box::new(StopWriter(self.0.clone())))
            }
        }
        let mut sink = StopSink(stop.clone());
        let r = unpack(
            kind,
            Cursor::new(bytes.clone()),
            bytes.len() as u64,
            &s(&["*.kap"]),
            &[],
            &limits(),
            &mut sink,
            &stop,
            &mut |_, _| {},
        );
        assert!(matches!(r, Err(ArchiveError::Stopped)), "{kind:?}: {r:?}");
    }
}

#[test]
fn progress_ends_with_the_total() {
    let bytes = zip(&osm());
    let stop = AtomicBool::new(false);
    let mut seen = Vec::new();
    unpack(
        ArchiveKind::Zip,
        Cursor::new(bytes.clone()),
        bytes.len() as u64,
        &keep_kap(),
        &[],
        &limits(),
        &mut MemSink::default(),
        &stop,
        &mut |a, b| seen.push((a, b)),
    )
    .unwrap();
    assert_eq!(seen.last(), Some(&(12, 12)));
}

/// Patch the sizes of a one-entry zip's local and central records.
fn set_zip_sizes(bytes: &mut [u8], compressed: Option<u32>, uncompressed: u32) {
    let local = bytes
        .windows(4)
        .position(|w| w == [0x50, 0x4b, 3, 4])
        .unwrap();
    let cd = bytes
        .windows(4)
        .position(|w| w == [0x50, 0x4b, 1, 2])
        .unwrap();
    for at in [local + 18, cd + 20] {
        if let Some(c) = compressed {
            bytes[at..at + 4].copy_from_slice(&c.to_le_bytes());
        }
        bytes[at + 4..at + 8].copy_from_slice(&uncompressed.to_le_bytes());
    }
}

#[test]
fn entry_longer_than_declared_fails() {
    // Stored: the header says 5 bytes, the data is 10.
    let mut bytes = zip(&[("a.kap", b"0123456789")]);
    set_zip_sizes(&mut bytes, Some(5), 5);
    let mut sink = MemSink::default();
    let r = run(ArchiveKind::Zip, &bytes, &s(&["*.kap"]), &[], &mut sink);
    assert!(matches!(r, Err(ArchiveError::Damaged(_))), "{r:?}");

    // Deflated: only the real size is understated.
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file(
        "a.kap",
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated),
    )
    .unwrap();
    w.write_all(&[b'x'; 1000]).unwrap();
    let mut bytes = w.finish().unwrap().into_inner();
    set_zip_sizes(&mut bytes, None, 10);
    let mut sink = MemSink::default();
    let r = run(ArchiveKind::Zip, &bytes, &s(&["*.kap"]), &[], &mut sink);
    assert!(matches!(r, Err(ArchiveError::Damaged(_))), "{r:?}");
    // Never more than the declared 10 bytes reach the sink.
    let n = sink
        .files
        .lock()
        .unwrap()
        .get("a.kap")
        .map_or(0, |v| v.len());
    assert!(n <= 10, "{n}");
}

#[test]
fn noaa_layout_keep() {
    let keep = s(&["*.000", "*.0[0-9][0-9]", "*.[1-9][0-9][0-9]", "CATALOG.031"]);
    let bytes = zip(&[
        ("ENC_ROOT/", b""),
        ("ENC_ROOT/US5CA12M/", b""),
        ("ENC_ROOT/US5CA12M/US5CA12M.000", b"base"),
        ("ENC_ROOT/US5CA12M/US5CA12M.001", b"upd"),
        ("ENC_ROOT/CATALOG.031", b"cat"),
        ("readme.html", b"<html>"),
    ]);
    let mut sink = MemSink::default();
    let u = run(ArchiveKind::Zip, &bytes, &keep, &[], &mut sink).unwrap();
    assert_eq!(
        names(&sink),
        [
            "ENC_ROOT/CATALOG.031",
            "ENC_ROOT/US5CA12M/US5CA12M.000",
            "ENC_ROOT/US5CA12M/US5CA12M.001"
        ]
    );
    assert_eq!((u.files, u.skipped), (3, 1));
}

#[test]
fn gshhg_rename() {
    let keep = s(&[
        "GSHHS_shp/f/GSHHS_f_L1.shp",
        "GSHHS_shp/f/GSHHS_f_L1.shx",
        "GSHHS_shp/f/GSHHS_f_L1.dbf",
    ]);
    let rename = pairs(&[("GSHHS_shp/f/GSHHS_f_L1", "basemap_full")]);
    let bytes = zip(&[
        ("COPYING.txt", b"licence"),
        ("GSHHS_shp/f/GSHHS_f_L1.shp", b"shp"),
        ("GSHHS_shp/f/GSHHS_f_L1.shx", b"shx"),
        ("GSHHS_shp/f/GSHHS_f_L1.dbf", b"dbf"),
        ("GSHHS_shp/f/GSHHS_f_L2.shp", b"other"),
    ]);
    let mut sink = MemSink::default();
    let u = run(ArchiveKind::Zip, &bytes, &keep, &rename, &mut sink).unwrap();
    assert_eq!(
        names(&sink),
        ["basemap_full.dbf", "basemap_full.shp", "basemap_full.shx"]
    );
    assert_eq!(u.files, 3);
}

#[test]
fn rename_to_unsafe_name_is_refused() {
    let bytes = zip(&[("a.shp", b"x")]);
    let mut sink = MemSink::default();
    let r = run(
        ArchiveKind::Zip,
        &bytes,
        &s(&["*.shp"]),
        &pairs(&[("a", "../evil")]),
        &mut sink,
    );
    assert!(matches!(r, Err(ArchiveError::BadName(_))), "{r:?}");
    assert!(names(&sink).is_empty());
}

#[test]
fn duplicate_names_write_nothing() {
    // Two entries with one name, and a file that is a folder of another.
    // (The zip crate folds a repeated name itself; 7z keeps both.)
    let bytes = seven_z(&[("a.kap", b"1"), ("b.kap", b"2"), ("a.kap", b"3")]);
    let mut sink = MemSink::default();
    let r = run(ArchiveKind::SevenZ, &bytes, &s(&["*.kap"]), &[], &mut sink);
    assert!(matches!(r, Err(ArchiveError::BadName(_))), "{r:?}");
    assert!(names(&sink).is_empty());

    let bytes = zip(&[("a.kap", b"1"), ("a.kap/x.kap", b"2")]);
    let r = run(ArchiveKind::Zip, &bytes, &s(&["*.kap"]), &[], &mut sink);
    assert!(matches!(r, Err(ArchiveError::BadName(_))), "{r:?}");
    assert!(names(&sink).is_empty());

    // Two renames landing on one name.
    let bytes = zip(&[("x/a.shp", b"1"), ("y/b.shp", b"2")]);
    let r = run(
        ArchiveKind::Zip,
        &bytes,
        &s(&["*.shp"]),
        &pairs(&[("x/a", "m"), ("y/b", "m")]),
        &mut sink,
    );
    assert!(matches!(r, Err(ArchiveError::BadName(_))), "{r:?}");
    assert!(names(&sink).is_empty());
}

#[test]
fn dir_sink_makes_parents_and_refuses_links() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = DirSink {
        root: dir.path().to_path_buf(),
    };
    sink.create("a/b/c.kap").unwrap().write_all(b"x").unwrap();
    assert_eq!(std::fs::read(dir.path().join("a/b/c.kap")).unwrap(), b"x");
    // The file exists now.
    let e = sink.create("a/b/c.kap").err().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    // A symlinked folder under the root.
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
    let e = sink.create("link/evil.kap").err().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    assert!(!outside.path().join("evil.kap").exists());
    // A symlink as the target.
    std::os::unix::fs::symlink(outside.path().join("t"), dir.path().join("t.kap")).unwrap();
    let e = sink.create("t.kap").err().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn dir_sink_unpack_maps_unsafe_target_to_bad_name() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("d")).unwrap();
    let mut sink = DirSink {
        root: dir.path().to_path_buf(),
    };
    let bytes = zip(&[("d/a.kap", b"x"), ("z.txt", b"y")]);
    let r = run(ArchiveKind::Zip, &bytes, &s(&["*.kap"]), &[], &mut sink);
    assert!(matches!(r, Err(ArchiveError::BadName(_))), "{r:?}");
}

#[test]
fn mbtiles_good_and_junk() {
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("good.mbtiles");
    {
        let c = rusqlite::Connection::open(&good).unwrap();
        c.execute_batch(
            "CREATE TABLE metadata (name TEXT, value TEXT);
             INSERT INTO metadata VALUES ('name','x');
             CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);
             INSERT INTO tiles VALUES (1,0,0,x'89504e47');",
        )
        .unwrap();
    }
    check_mbtiles(&good, &Arc::new(AtomicBool::new(false))).unwrap();

    let junk = dir.path().join("junk.mbtiles");
    std::fs::write(&junk, random_bytes(1, 5000)).unwrap();
    assert!(
        matches!(check_mbtiles(&junk, &Arc::new(AtomicBool::new(false))), Err(ArchiveError::Damaged(n)) if n == "junk.mbtiles")
    );

    let missing = dir.path().join("missing.mbtiles");
    assert!(matches!(
        check_mbtiles(&missing, &Arc::new(AtomicBool::new(false))),
        Err(ArchiveError::Damaged(_))
    ));
    assert!(!missing.exists(), "a check must not create the file");

    let empty = dir.path().join("empty.mbtiles");
    {
        let c = rusqlite::Connection::open(&empty).unwrap();
        c.execute_batch(
            "CREATE TABLE metadata (name TEXT, value TEXT);
             CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
        )
        .unwrap();
    }
    assert!(matches!(
        check_mbtiles(&empty, &Arc::new(AtomicBool::new(false))),
        Err(ArchiveError::Damaged(_))
    ));

    let no_meta = dir.path().join("nometa.mbtiles");
    {
        let c = rusqlite::Connection::open(&no_meta).unwrap();
        c.execute_batch(
            "CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);
             INSERT INTO tiles VALUES (1,0,0,x'89');",
        )
        .unwrap();
    }
    assert!(matches!(
        check_mbtiles(&no_meta, &Arc::new(AtomicBool::new(false))),
        Err(ArchiveError::Damaged(_))
    ));
}

#[test]
fn mbtiles_check_can_be_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("endless.mbtiles");
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE metadata (name TEXT, value TEXT);
             CREATE VIEW tiles AS WITH RECURSIVE c(x) AS
               (SELECT 1 UNION ALL SELECT x + 1 FROM c)
               SELECT 1 AS zoom_level, 0 AS tile_column, 0 AS tile_row, x AS tile_data
               FROM c WHERE x < 0;",
        )
        .unwrap();
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stopper = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            stop.store(true, Ordering::SeqCst);
        })
    };
    let r = check_mbtiles(&path, &stop);
    stopper.join().unwrap();
    assert!(matches!(r, Err(ArchiveError::Stopped)), "{r:?}");
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
        }
    }
    !c
}

#[test]
fn truncated_7z_body_with_intact_header_fails() {
    let data = random_bytes(13, 3000);
    let whole = seven_z(&[("a.kap", &data[..])]);
    // Packed data starts at 32; cut 1000 bytes out of its middle.
    let mut cut = whole.clone();
    cut.drain(32 + 500..32 + 1500);
    for fix_start_header in [false, true] {
        let mut bytes = cut.clone();
        if fix_start_header {
            // Point the start header at the (moved) end header again.
            let off = u64::from_le_bytes(bytes[12..20].try_into().unwrap()) - 1000;
            bytes[12..20].copy_from_slice(&off.to_le_bytes());
            let crc = crc32(&bytes[12..32]);
            bytes[8..12].copy_from_slice(&crc.to_le_bytes());
        }
        let dir = tempfile::tempdir().unwrap();
        let mut sink = DirSink {
            root: dir.path().to_path_buf(),
        };
        let r = run(ArchiveKind::SevenZ, &bytes, &s(&["*.kap"]), &[], &mut sink);
        assert!(
            matches!(r, Err(ArchiveError::Truncated | ArchiveError::Damaged(_))),
            "fixed={fix_start_header}: {r:?}"
        );
        assert_no_complete(dir.path(), &data);
    }
}
