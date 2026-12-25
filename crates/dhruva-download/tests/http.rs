// SPDX-License-Identifier: GPL-3.0-or-later
// Run with: cargo test -p dhruva-download --features test-server
use dhruva_download::http::{Client, JobRecord, NetError};
use dhruva_download::test_support::Server;
use std::sync::atomic::{AtomicBool, Ordering};

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 % 251) as u8).collect()
}

fn job(url: String, length: u64) -> JobRecord {
    JobRecord {
        source_id: "s".into(),
        pack_id: "p".into(),
        url,
        length,
        etag: None,
        last_modified: None,
        done_bytes: 0,
        unpacked_bytes: 0,
        update_of: None,
    }
}

#[test]
fn head_reads_length_and_etag() {
    let s = Server::start(vec![("/a.bin", data(1000))]);
    let r = Client::for_tests().head(&s.url("/a.bin")).unwrap();
    assert_eq!(r.length, 1000);
    assert!(r.etag.is_some());
    assert!(r.last_modified.is_some());
}

#[test]
fn download_whole_file() {
    let d = data(1 << 20);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    let mut last = (0, 0);
    Client::for_tests()
        .download(&mut j, &part, &stop, &mut |a, b| last = (a, b))
        .unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), d);
    assert_eq!(j.done_bytes, d.len() as u64);
    assert!(j.etag.is_some());
    assert_eq!(last, (d.len() as u64, d.len() as u64));
}

#[test]
fn resume_after_drop() {
    let d = data(1 << 20);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    let c = Client::for_tests();
    s.drop_after_bytes(300 * 1024);
    let e = c
        .download(&mut j, &part, &stop, &mut |_, _| {})
        .unwrap_err();
    assert!(matches!(e, NetError::NoInternet), "{e:?}");
    assert_eq!(j.done_bytes, 300 * 1024);
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 300 * 1024);
    c.download(&mut j, &part, &stop, &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), d);
    assert_eq!(s.bytes_served(), d.len() as u64);
}

#[test]
fn if_range_mismatch_restarts() {
    let d = data(1 << 20);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    let c = Client::for_tests();
    s.drop_after_bytes(d.len() as u64 / 2);
    let _ = c.download(&mut j, &part, &stop, &mut |_, _| {});
    assert_eq!(j.done_bytes, d.len() as u64 / 2);
    s.replace_file("/a.bin", data(2 << 20));
    let e = c
        .download(&mut j, &part, &stop, &mut |_, _| {})
        .unwrap_err();
    assert!(matches!(e, NetError::Changed), "{e:?}");
    assert_eq!(
        e.to_string(),
        "This pack changed on the server. Starting again."
    );
    assert_eq!(j.done_bytes, 0);
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 0);
}

#[test]
fn stop_keeps_part() {
    let d = data(1 << 20);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    let e = Client::for_tests()
        .download(&mut j, &part, &stop, &mut |done, _| {
            if done >= 1 {
                stop.store(true, Ordering::SeqCst);
            }
        })
        .unwrap_err();
    assert!(matches!(e, NetError::Stopped), "{e:?}");
    assert!(j.done_bytes > 0 && j.done_bytes < d.len() as u64);
    assert_eq!(std::fs::metadata(&part).unwrap().len(), j.done_bytes);
}

#[test]
fn server_404_named() {
    let s = Server::start(vec![("/a.bin", data(10))]);
    s.status("/a.bin", 404);
    let e = Client::for_tests().head(&s.url("/a.bin")).unwrap_err();
    match e {
        NetError::Server { host, status } => {
            assert_eq!(status, 404);
            assert!(host.starts_with("127.0.0.1"), "{host}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn https_only_in_new() {
    let e = Client::new().head("http://127.0.0.1:1/x").unwrap_err();
    assert!(matches!(e, NetError::NotHttps(u) if u == "http://127.0.0.1:1/x"));
}

#[test]
fn no_server_is_no_internet() {
    let url = {
        let s = Server::start(vec![("/a", data(1))]);
        s.url("/a")
    };
    let e = Client::for_tests().head(&url).unwrap_err();
    assert!(matches!(e, NetError::NoInternet), "{e:?}");
}

#[test]
fn fetch_range_and_get_text() {
    let s = Server::start(vec![("/a.bin", data(1000)), ("/t.txt", b"hello".to_vec())]);
    let c = Client::for_tests();
    assert_eq!(
        c.fetch_range(&s.url("/a.bin"), 10, 20).unwrap(),
        data(1000)[10..30]
    );
    assert_eq!(c.get_text(&s.url("/t.txt"), 100).unwrap(), "hello");
    assert!(c.get_text(&s.url("/a.bin"), 100).is_err());
}

#[test]
fn wrong_content_range_restarts() {
    let d = data(1 << 20);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    let c = Client::for_tests();
    s.drop_after_bytes(1000);
    let _ = c.download(&mut j, &part, &stop, &mut |_, _| {});
    s.bad_content_range("/a.bin");
    let e = c
        .download(&mut j, &part, &stop, &mut |_, _| {})
        .unwrap_err();
    assert!(matches!(e, NetError::Changed), "{e:?}");
    assert_eq!(j.done_bytes, 0);
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 0);
}

#[test]
fn range_416_restarts() {
    let d = data(1 << 20);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    let c = Client::for_tests();
    s.drop_after_bytes(5000);
    let _ = c.download(&mut j, &part, &stop, &mut |_, _| {});
    // No validators saved, so no If-Range: the server answers 416.
    j.etag = None;
    j.last_modified = None;
    s.replace_file("/a.bin", data(100));
    let e = c
        .download(&mut j, &part, &stop, &mut |_, _| {})
        .unwrap_err();
    assert!(matches!(e, NetError::Changed), "{e:?}");
    assert_eq!(j.done_bytes, 0);
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 0);
}

#[test]
fn fetch_range_must_be_exact() {
    let s = Server::start(vec![("/a.bin", data(100))]);
    let c = Client::for_tests();
    // Past the end of the file: the server cannot give 50 bytes.
    let e = c.fetch_range(&s.url("/a.bin"), 80, 50).unwrap_err();
    assert!(matches!(e, NetError::BadRange(_)), "{e:?}");
    let e = c.fetch_range(&s.url("/a.bin"), 200, 10).unwrap_err();
    assert!(matches!(e, NetError::Server { status: 416, .. }), "{e:?}");
}

#[test]
fn local_http_check_is_strict() {
    let c = Client::for_tests();
    for u in ["http://127.0.0.1.evil.com/x", "http://localhost.evil.com/x"] {
        assert!(
            matches!(c.head(u).unwrap_err(), NetError::NotHttps(_)),
            "{u}"
        );
    }
}

#[test]
fn replace_file_changes_last_modified() {
    let s = Server::start(vec![("/a.bin", data(10))]);
    let c = Client::for_tests();
    let a = c.head(&s.url("/a.bin")).unwrap();
    s.replace_file("/a.bin", data(10));
    let b = c.head(&s.url("/a.bin")).unwrap();
    assert_ne!(a.etag, b.etag);
    assert_ne!(a.last_modified, b.last_modified);
}

#[test]
fn empty_file_range_does_not_panic() {
    let s = Server::start(vec![("/e.bin", Vec::new())]);
    let c = Client::for_tests();
    assert_eq!(c.head(&s.url("/e.bin")).unwrap().length, 0);
    assert!(c.fetch_range(&s.url("/e.bin"), 0, 5).is_err());
}

#[test]
fn bad_uri_is_not_a_file_error() {
    let e = Client::for_tests().head("https://").unwrap_err();
    assert!(
        matches!(e, NetError::Secure(_) | NetError::NotHttps(_)),
        "{e:?}"
    );
}

#[test]
fn stalled_head_times_out() {
    let s = Server::start(vec![("/a.bin", data(1000))]);
    s.stall_next(None);
    let t = std::time::Instant::now();
    let r = Client::for_tests().head(&s.url("/a.bin"));
    // The server stopped answering: not "No internet" (#100).
    assert!(matches!(r, Err(NetError::NoAnswer)), "{r:?}");
    // The tests' bound is 3 s; well under the per-read 60 s.
    assert!(
        t.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        t.elapsed()
    );
}

#[test]
fn range_read_stalled_mid_body_times_out() {
    let s = Server::start(vec![("/a.bin", data(100_000))]);
    s.stall_next(Some(1000));
    let t = std::time::Instant::now();
    let r = Client::for_tests().fetch_range(&s.url("/a.bin"), 0, 50_000);
    assert!(matches!(r, Err(NetError::NoAnswer)), "{r:?}");
    assert!(
        t.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        t.elapsed()
    );
}

#[test]
fn stalled_text_fetch_times_out() {
    let s = Server::start(vec![("/list.json", b"{}".to_vec())]);
    s.stall_next(None);
    let t = std::time::Instant::now();
    let r = Client::for_tests().get_text(&s.url("/list.json"), 1000);
    assert!(matches!(r, Err(NetError::NoAnswer)), "{r:?}");
    assert!(
        t.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        t.elapsed()
    );
}

#[test]
fn download_stalled_mid_body_is_no_answer() {
    // The server stops sending part way: the per-read limit ends it, the
    // bytes so far are kept, and it is not "No internet" (#100).
    let d = data(200_000);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    s.stall_next(Some(10_000));
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    let c = Client::for_tests();
    let t = std::time::Instant::now();
    let e = c
        .download(&mut j, &part, &stop, &mut |_, _| {})
        .unwrap_err();
    assert!(matches!(e, NetError::NoAnswer), "{e:?}");
    assert_eq!(e.to_string(), "The server stopped responding.");
    assert!(
        t.elapsed() < std::time::Duration::from_secs(30),
        "{:?}",
        t.elapsed()
    );
    assert_eq!(j.done_bytes, 10_000);
    s.release();
    c.download(&mut j, &part, &stop, &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), d);
}

#[test]
fn download_body_is_not_bound_by_the_quick_timeout() {
    // A body held longer than the 3 s bound still completes.
    let d = data(200_000);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    s.hold_plain_get_after(10_000);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    let c = Client::for_tests();
    std::thread::scope(|sc| {
        let h = sc.spawn(|| c.download(&mut j, &part, &stop, &mut |_, _| {}));
        // Wait past the bound, then let the body go on.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        s.release();
        h.join().unwrap().unwrap();
    });
    assert_eq!(std::fs::read(&part).unwrap(), d);
}

#[test]
fn weak_etag_is_not_sent_in_if_range() {
    let d = data(1 << 20);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    s.weak_etag("/a.bin");
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    let c = Client::for_tests();
    s.drop_after_bytes(300_000);
    assert!(matches!(
        c.download(&mut j, &part, &stop, &mut |_, _| {}),
        Err(NetError::NoInternet)
    ));
    assert!(j.etag.as_deref().is_some_and(|t| t.starts_with("W/")));
    assert!(j.done_bytes > 0);
    c.download(&mut j, &part, &stop, &mut |_, _| {}).unwrap();
    assert_eq!(s.last_if_range(), j.last_modified);
    assert_eq!(std::fs::read(&part).unwrap(), d);
}

#[test]
fn weak_etag_alone_starts_again() {
    let d = data(1 << 20);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    std::fs::write(&part, &d[..1000]).unwrap();
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    j.done_bytes = 1000;
    j.etag = Some("W/\"x\"".into());
    let stop = AtomicBool::new(false);
    Client::for_tests()
        .download(&mut j, &part, &stop, &mut |_, _| {})
        .unwrap();
    assert_eq!(s.last_if_range(), None);
    assert_eq!(std::fs::read(&part).unwrap(), d);
}

#[test]
fn no_content_length_stops_at_the_checked_length() {
    let d = data(100_000);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    s.no_length_with_extra("/a.bin", 5000);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    let r = Client::for_tests().download(&mut j, &part, &stop, &mut |_, _| {});
    assert!(matches!(r, Err(NetError::Changed)), "{r:?}");
    assert_eq!(j.done_bytes, 0);
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 0);
}

#[test]
fn no_content_length_of_the_right_size_completes() {
    let d = data(100_000);
    let s = Server::start(vec![("/a.bin", d.clone())]);
    s.no_length_with_extra("/a.bin", 0);
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a.part");
    let mut j = job(s.url("/a.bin"), d.len() as u64);
    let stop = AtomicBool::new(false);
    Client::for_tests()
        .download(&mut j, &part, &stop, &mut |_, _| {})
        .unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), d);
}
