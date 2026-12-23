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
