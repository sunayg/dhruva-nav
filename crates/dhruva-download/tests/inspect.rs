// SPDX-License-Identifier: GPL-3.0-or-later
use dhruva_download::archive::{ArchiveError, Inspection, Limits, inspect, keep_matches};
use dhruva_download::http::Client;
use dhruva_download::range_reader::RangeReader;
use dhruva_download::sources::ArchiveKind;
use dhruva_download::test_support::Server;
use dhruva_download::test_support::archives::*;
use std::io::{Cursor, Read, Seek, SeekFrom};

fn limits() -> Limits {
    Limits {
        max_entries: 100_000,
        max_ratio: 10,
        max_dict_bytes: 64 << 20,
    }
}

fn keep_kap() -> Vec<String> {
    vec!["*.kap".to_string(), "info.txt".to_string()]
}

fn run(kind: ArchiveKind, bytes: &[u8], keep: &[String]) -> Result<Inspection, ArchiveError> {
    inspect(
        kind,
        Cursor::new(bytes.to_vec()),
        bytes.len() as u64,
        keep,
        &limits(),
    )
}

fn osm_entries() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("OSM-seamark-20260525-0000/", b""),
        ("OSM-seamark-20260525-0000/a.kap", b"aaaa"),
        ("OSM-seamark-20260525-0000/b.kap", b"bbbbbb"),
        ("OSM-seamark-20260525-0000/info.txt", b"hi"),
        ("OSM-seamark-20260525-0000/readme.md", b"skip me"),
    ]
}

#[test]
fn osm_layout_inspected() {
    for (kind, bytes) in [
        (ArchiveKind::SevenZ, seven_z(&osm_entries())),
        (ArchiveKind::Zip, zip(&osm_entries())),
    ] {
        let i = run(kind, &bytes, &keep_kap()).unwrap();
        assert_eq!(i.top_folder.as_deref(), Some("OSM-seamark-20260525-0000"));
        assert_eq!(i.kept_entries, 3);
        assert_eq!(i.kept_bytes, 12);
        assert_eq!(i.unpacked_bytes, 19);
        assert_eq!(i.entries, 5);
    }
}

#[test]
fn no_single_top_folder_keeps_names() {
    let bytes = zip(&[("a/x.kap", b"1"), ("b/y.kap", b"22"), ("info.txt", b"3")]);
    let i = run(ArchiveKind::Zip, &bytes, &keep_kap()).unwrap();
    assert_eq!(i.top_folder, None);
    assert_eq!(i.kept_entries, 3);
    // A loose file next to one folder: no top folder either.
    let bytes = seven_z(&[("d/x.kap", b"1"), ("info.txt", b"3")]);
    assert_eq!(
        run(ArchiveKind::SevenZ, &bytes, &keep_kap())
            .unwrap()
            .top_folder,
        None
    );
}

#[test]
fn keep_patterns() {
    let k = |p: &[&str], rel: &str| {
        keep_matches(&p.iter().map(|s| s.to_string()).collect::<Vec<_>>(), rel)
    };
    assert!(k(&["*.kap"], "x.kap"));
    assert!(k(&["*.kap"], "deep/dir/x.kap")); // no "/": file name only
    assert!(!k(&["*.kap"], "x.kap.txt"));
    assert!(k(&["info.txt"], "sub/info.txt"));
    assert!(k(&["*.0[0-9][0-9]"], "US1/US1AK1.001"));
    assert!(!k(&["*.0[0-9][0-9]"], "US1AK1.0a1"));
    assert!(k(&["*.[1-9][0-9][0-9]"], "c.123"));
    assert!(!k(&["*.[1-9][0-9][0-9]"], "c.023"));
    assert!(k(&["CATALOG.031"], "ENC_ROOT/CATALOG.031"));
    // With "/": the whole path, and `*` does not cross "/".
    assert!(k(
        &["GSHHS_shp/c/GSHHS_c_L1.shp"],
        "GSHHS_shp/c/GSHHS_c_L1.shp"
    ));
    assert!(!k(
        &["GSHHS_shp/c/GSHHS_c_L1.shp"],
        "x/GSHHS_shp/c/GSHHS_c_L1.shp"
    ));
    assert!(k(&["a/*.kap"], "a/x.kap"));
    assert!(!k(&["a/*.kap"], "a/b/x.kap"));
    assert!(k(&["a/?.kap"], "a/x.kap"));
    assert!(!k(&["a?x.kap"], "a/x.kap"));
    assert!(k(&["x[!0-9].kap"], "xa.kap"));
    assert!(!k(&["x[!0-9].kap"], "x1.kap"));
    assert!(!k(&[], "x.kap"));
}

#[test]
fn bomb_refused() {
    let bytes = zeros_7z(50_000_000);
    assert!(bytes.len() < 1_000_000, "fixture is tiny: {}", bytes.len());
    let e = run(ArchiveKind::SevenZ, &bytes, &[]).unwrap_err();
    assert!(
        matches!(
            e,
            ArchiveError::TooBig {
                unpacked_bytes: 50_000_000
            }
        ),
        "{e:?}"
    );
}

#[test]
fn too_many_entries_refused() {
    let names: Vec<String> = (0..11).map(|i| format!("f{i}.kap")).collect();
    let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
    let small = Limits {
        max_entries: 10,
        ..limits()
    };
    for (kind, bytes) in [
        (ArchiveKind::SevenZ, seven_z(&entries)),
        (ArchiveKind::Zip, zip(&entries)),
    ] {
        let e = inspect(
            kind,
            Cursor::new(bytes.clone()),
            bytes.len() as u64,
            &keep_kap(),
            &small,
        )
        .unwrap_err();
        assert!(matches!(e, ArchiveError::TooManyEntries(11)), "{e:?}");
    }
}

#[test]
fn escape_path_refused_7z() {
    let bytes = seven_z(&[("../evil.kap", b"x")]);
    let e = run(ArchiveKind::SevenZ, &bytes, &keep_kap()).unwrap_err();
    assert!(
        matches!(&e, ArchiveError::BadName(n) if n == "../evil.kap"),
        "{e:?}"
    );
}

#[test]
fn escape_path_refused_zip() {
    let bytes = zip(&[("../evil.kap", b"x")]);
    let e = run(ArchiveKind::Zip, &bytes, &keep_kap()).unwrap_err();
    assert!(
        matches!(&e, ArchiveError::BadName(n) if n == "../evil.kap"),
        "{e:?}"
    );
}

#[test]
fn escape_below_top_folder_refused() {
    // Every entry shares the first part "..": it must not be dropped as a
    // top folder before the name rule.
    let bytes = zip(&[("../a.kap", b"x"), ("../b.kap", b"y")]);
    let e = run(ArchiveKind::Zip, &bytes, &keep_kap()).unwrap_err();
    assert!(matches!(e, ArchiveError::BadName(_)), "{e:?}");
    let bytes = zip(&[("top/", b""), ("top/../../x.kap", b"y")]);
    let e = run(ArchiveKind::Zip, &bytes, &keep_kap()).unwrap_err();
    assert!(matches!(e, ArchiveError::BadName(_)), "{e:?}");
}

#[test]
fn absolute_path_refused() {
    let e = run(
        ArchiveKind::SevenZ,
        &seven_z(&[("/etc/x.kap", b"x")]),
        &keep_kap(),
    )
    .unwrap_err();
    assert!(
        matches!(&e, ArchiveError::BadName(n) if n == "/etc/x.kap"),
        "{e:?}"
    );
    let e = run(ArchiveKind::Zip, &zip(&[("/etc/x.kap", b"x")]), &keep_kap()).unwrap_err();
    assert!(
        matches!(&e, ArchiveError::BadName(n) if n == "/etc/x.kap"),
        "{e:?}"
    );
}

#[test]
fn own_names_are_not_kept() {
    let bytes = zip(&[(".dhruva-import", b"forged"), ("a.kap", b"x")]);
    let i = run(ArchiveKind::Zip, &bytes, &["*".to_string()]).unwrap();
    assert_eq!(i.kept_entries, 1);
}

#[test]
fn symlink_refused() {
    let e = run(
        ArchiveKind::SevenZ,
        &seven_z_symlink("link.kap", "/etc/passwd"),
        &keep_kap(),
    )
    .unwrap_err();
    assert!(
        matches!(&e, ArchiveError::Link(n) if n == "link.kap"),
        "{e:?}"
    );
    let e = run(
        ArchiveKind::Zip,
        &zip_symlink("link.kap", "/etc/passwd"),
        &keep_kap(),
    )
    .unwrap_err();
    assert!(
        matches!(&e, ArchiveError::Link(n) if n == "link.kap"),
        "{e:?}"
    );
}

#[test]
fn devices_refused_regular_modes_allowed() {
    for mode in [0o060644, 0o020644, 0o010644, 0o140644] {
        let e = run(
            ArchiveKind::SevenZ,
            &seven_z_mode("dev.kap", b"x", mode),
            &keep_kap(),
        )
        .unwrap_err();
        assert!(matches!(e, ArchiveError::Link(_)), "7z {mode:o}: {e:?}");
        let e = run(
            ArchiveKind::Zip,
            &zip_mode("dev.kap", b"x", mode),
            &keep_kap(),
        )
        .unwrap_err();
        assert!(matches!(e, ArchiveError::Link(_)), "zip {mode:o}: {e:?}");
    }
    let ok = run(
        ArchiveKind::SevenZ,
        &seven_z_mode("a.kap", b"x", 0o100644),
        &keep_kap(),
    )
    .unwrap();
    assert_eq!(ok.kept_entries, 1);
    let ok = run(
        ArchiveKind::Zip,
        &zip_mode("a.kap", b"x", 0o100644),
        &keep_kap(),
    )
    .unwrap();
    assert_eq!(ok.kept_entries, 1);
}

#[test]
fn truncated_header_refused() {
    for (kind, bytes) in [
        (ArchiveKind::SevenZ, seven_z(&osm_entries())),
        (ArchiveKind::Zip, zip(&osm_entries())),
    ] {
        let cut = &bytes[..bytes.len() - 100];
        let e = run(kind, cut, &keep_kap()).unwrap_err();
        assert!(
            matches!(e, ArchiveError::Truncated | ArchiveError::Damaged(_)),
            "{kind:?}: {e:?}"
        );
    }
}

#[test]
fn encrypted_or_wrong_kind_is_an_error_not_a_panic() {
    let e = run(ArchiveKind::SevenZ, &zip(&osm_entries()), &keep_kap()).unwrap_err();
    assert!(matches!(e, ArchiveError::Damaged(_)), "{e:?}");
    let e = run(ArchiveKind::None, b"abc", &keep_kap()).unwrap_err();
    assert!(matches!(e, ArchiveError::Damaged(_)), "{e:?}");
}

#[test]
fn random_bytes_never_panic() {
    // A panic inside the readers is caught and reported as Damaged; this
    // test also checks the panic hook was never reached.
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let h = hits.clone();
    struct Restore(std::sync::Arc<dyn Fn(&std::panic::PanicHookInfo) + Send + Sync>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let old = self.0.clone();
            std::panic::set_hook(Box::new(move |i| old(i)));
        }
    }
    let me = std::thread::current().id();
    let old: std::sync::Arc<dyn Fn(&std::panic::PanicHookInfo) + Send + Sync> =
        std::sync::Arc::from(std::panic::take_hook());
    let _restore = Restore(old.clone());
    let o = old.clone();
    std::panic::set_hook(Box::new(move |info| {
        // Only panics on this test's own thread count; other tests run
        // in parallel and may panic for their own reasons.
        if std::thread::current().id() == me {
            h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        } else {
            o(info);
        }
    }));
    let good7 = seven_z(&osm_entries());
    let goodz = zip(&osm_entries());
    for n in 0..200u64 {
        let len = (n * 37 % 700) as usize;
        let mut buf = random_bytes(n + 1, len);
        // Half of them start like a real archive, then turn to noise.
        if n % 2 == 0 {
            let good = if n % 4 == 0 { &good7 } else { &goodz };
            let k = good.len().min(len.max(8));
            let mut b = good[..k].to_vec();
            for (i, x) in buf.iter().enumerate().take(b.len()).skip(6) {
                if i % 3 == 0 {
                    b[i] = *x;
                }
            }
            buf = b;
        }
        for kind in [ArchiveKind::SevenZ, ArchiveKind::Zip] {
            let _ = inspect(
                kind,
                Cursor::new(buf.clone()),
                buf.len() as u64,
                &keep_kap(),
                &limits(),
            );
        }
    }
    std::panic::set_hook(Box::new(move |i| old(i)));
    assert_eq!(
        hits.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a panic was caught"
    );
}

#[test]
fn range_reader_reads_and_seeks() {
    let data = random_bytes(7, 700_000);
    let server = Server::start(vec![("/a.bin", data.clone())]);
    let client = Client::for_tests();
    let mut r = RangeReader::new(&client, &server.url("/a.bin"), data.len() as u64);
    let mut buf = vec![0u8; 1000];
    r.seek(SeekFrom::Start(262_000)).unwrap(); // crosses a block edge
    r.read_exact(&mut buf).unwrap();
    assert_eq!(buf, data[262_000..263_000]);
    assert_eq!(r.seek(SeekFrom::End(-10)).unwrap(), 699_990);
    let mut tail = Vec::new();
    r.read_to_end(&mut tail).unwrap();
    assert_eq!(tail, data[699_990..]);
    assert_eq!(r.read(&mut buf).unwrap(), 0);
    assert!(r.seek(SeekFrom::Current(-1_000_000)).is_err());
    // Reading a block again costs nothing.
    let before = server.bytes_served();
    r.seek(SeekFrom::Start(262_000)).unwrap();
    r.read_exact(&mut buf).unwrap();
    assert_eq!(server.bytes_served(), before);
}

#[test]
fn range_reader_caches_at_most_32_blocks() {
    // 40 blocks: reading all, then the first again, fetches it again.
    let data = random_bytes(9, 40 * 256 * 1024);
    let server = Server::start(vec![("/a.bin", data.clone())]);
    let client = Client::for_tests();
    let mut r = RangeReader::new(&client, &server.url("/a.bin"), data.len() as u64);
    let mut all = Vec::new();
    r.read_to_end(&mut all).unwrap();
    assert_eq!(all, data);
    let before = server.bytes_served();
    r.seek(SeekFrom::Start(0)).unwrap();
    let mut b = [0u8; 10];
    r.read_exact(&mut b).unwrap();
    assert_eq!(server.bytes_served() - before, 256 * 1024);
}

#[test]
fn remote_inspect_reads_only_header() {
    let kap = random_bytes(42, 5_000_000);
    let bytes = seven_z(&[("OSM-x-1/a.kap", &kap), ("OSM-x-1/info.txt", b"hello")]);
    assert!(
        bytes.len() > 4_900_000,
        "archive is really 5 MB: {}",
        bytes.len()
    );
    let server = Server::start(vec![("/osm.7z", bytes.clone())]);
    let client = Client::for_tests();
    let url = server.url("/osm.7z");
    let remote = client.head(&url).unwrap();
    let r = RangeReader::new(&client, &url, remote.length);
    let i = inspect(
        ArchiveKind::SevenZ,
        r,
        remote.length,
        &keep_kap(),
        &limits(),
    )
    .unwrap();
    assert_eq!(i.kept_entries, 2);
    assert_eq!(i.kept_bytes, 5_000_005);
    assert_eq!(i.top_folder.as_deref(), Some("OSM-x-1"));
    assert!(
        server.bytes_served() < 1_000_000,
        "{}",
        server.bytes_served()
    );
}

#[test]
fn remote_fetch_error_becomes_io_error() {
    let bytes = seven_z(&osm_entries());
    let server = Server::start(vec![("/osm.7z", bytes.clone())]);
    let client = Client::for_tests();
    let url = server.url("/osm.7z");
    server.status("/osm.7z", 500);
    let r = RangeReader::new(&client, &url, bytes.len() as u64);
    let e = inspect(
        ArchiveKind::SevenZ,
        r,
        bytes.len() as u64,
        &keep_kap(),
        &limits(),
    )
    .unwrap_err();
    assert!(matches!(e, ArchiveError::Io(_)), "{e:?}");
}

#[test]
fn seven_z_codecs_checked() {
    // Allowed: copy, LZMA, LZMA2, delta, BCJ filters.
    let lzma = [0x5d, 0, 0, 0, 1];
    let allowed: [(&[u8], &[u8]); 6] = [
        (&[0x00], &[]),
        (&[3, 1, 1], &lzma),
        (&[0x21], &[24]),
        (&[0x03], &[0]),
        (&[3, 3, 5, 1], &[]),
        (&[0x0A], &[]),
    ];
    for (id, props) in allowed {
        let bytes = seven_z_coder(id, props, "a.kap", b"xyz", 3);
        let i = run(ArchiveKind::SevenZ, &bytes, &keep_kap())
            .unwrap_or_else(|e| panic!("{id:?}: {e:?}"));
        assert_eq!(i.kept_entries, 1);
    }
    // Refused: bzip2, PPMd, deflate, zstd, AES, BCJ2, and an unknown id.
    for id in [
        &[4, 2, 2][..],
        &[3, 4, 1],
        &[4, 1, 8],
        &[4, 0xF7, 0x11, 1],
        &[6, 0xF1, 7, 1],
        &[3, 3, 1, 0x1B],
        &[0x7F],
    ] {
        let bytes = seven_z_coder(id, &[], "a.kap", b"xyz", 3);
        let e = run(ArchiveKind::SevenZ, &bytes, &keep_kap()).unwrap_err();
        assert!(matches!(e, ArchiveError::Codec(_)), "{id:?}: {e:?}");
    }
    let e = run(
        ArchiveKind::SevenZ,
        &seven_z_coder(&[4, 2, 2], &[], "a.kap", b"xyz", 3),
        &keep_kap(),
    )
    .unwrap_err();
    assert!(e.to_string().contains("BZIP2"), "{e}");
}

#[test]
fn zip_codecs_checked() {
    let e = run(
        ArchiveKind::Zip,
        &zip_method("a.kap", b"xyz", 12),
        &keep_kap(),
    )
    .unwrap_err();
    assert!(matches!(e, ArchiveError::Codec(_)), "{e:?}");
    for m in [0u16, 8] {
        let i = run(
            ArchiveKind::Zip,
            &zip_method("a.kap", b"xyz", m),
            &keep_kap(),
        )
        .unwrap();
        assert_eq!(i.kept_entries, 1);
    }
}

#[test]
fn zip_forged_entry_count_refused_before_the_directory_is_read() {
    // Zip64 record claims 100,001 entries; there is no directory at all.
    let bytes = zip_forged_eocd(100_001, 4_600_046, true);
    let e = run(ArchiveKind::Zip, &bytes, &keep_kap()).unwrap_err();
    assert!(matches!(e, ArchiveError::TooManyEntries(100_001)), "{e:?}");
    // Plain record, lowered limit.
    let small = Limits {
        max_entries: 10,
        ..limits()
    };
    let bytes = zip_forged_eocd(11, 506, false);
    let e = inspect(
        ArchiveKind::Zip,
        Cursor::new(bytes.clone()),
        bytes.len() as u64,
        &keep_kap(),
        &small,
    )
    .unwrap_err();
    assert!(matches!(e, ArchiveError::TooManyEntries(11)), "{e:?}");
    // A directory bigger than the limit (here 64 MiB + 1) is refused.
    let bytes = zip_forged_eocd(5, (64 << 20) + 1, true);
    let e = run(ArchiveKind::Zip, &bytes, &keep_kap()).unwrap_err();
    assert!(matches!(e, ArchiveError::Damaged(_)), "{e:?}");
}

#[test]
fn remote_zip_inspect_reads_only_the_end() {
    let kap = random_bytes(43, 5_000_000);
    let bytes = zip(&[("OSM-x-1/a.kap", &kap), ("OSM-x-1/info.txt", b"hello")]);
    let server = Server::start(vec![("/osm.zip", bytes.clone())]);
    let client = Client::for_tests();
    let url = server.url("/osm.zip");
    let remote = client.head(&url).unwrap();
    let r = RangeReader::new(&client, &url, remote.length);
    let i = inspect(ArchiveKind::Zip, r, remote.length, &keep_kap(), &limits()).unwrap();
    assert_eq!(i.kept_entries, 2);
    assert_eq!(i.kept_bytes, 5_000_005);
    assert!(
        server.bytes_served() < 1_000_000,
        "{}",
        server.bytes_served()
    );
}
