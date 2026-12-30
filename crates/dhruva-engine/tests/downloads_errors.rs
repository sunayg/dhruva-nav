// SPDX-License-Identifier: GPL-3.0-or-later
//! What a failed download says: a short text a person can act on and, apart
//! from it, the technical reason. One test for each kind of failure.

mod common;
mod dl_support;

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use dhruva_download::sources::{ArchiveKind, SourceList};
use dhruva_download::test_support::{Server, archives};
use dhruva_engine::downloads::{CommitStep, DownloadJob, JobPhase, StepAction};
use dhruva_engine::import::SourceEntry;
use dhruva_engine::{Engine, EngineError, EngineEvent, OpenHooks};
use dl_support::*;

const NOT_REACHED: &str = "Can't reach OpenSeaMap. Check the internet and try again.";
const ANSWERED: &str = "OpenSeaMap answered with an error. Try again later.";
const NOT_SAVED: &str = "Could not save the download. Try again.";
const DAMAGED: &str = "Download damaged. Try again.";
const NOT_UNPACKED: &str = "Could not unpack the charts. Try again.";
const REFUSED: &str = "This download can't be used. Try again later.";
const NOT_MOVED: &str = "Could not save the charts. Try again.";
const BUG: &str = "Something went wrong. Try again.";

/// A server that answers every request with a header no client accepts, so
/// the request ends for a reason the HTTP code has no name for. With
/// `head_len`, a HEAD is answered well.
fn odd_server(head_len: Option<u64>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/x.7z", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(mut c) = conn else { continue };
            let mut req = [0u8; 4096];
            let n = c.read(&mut req).unwrap_or(0);
            let answer = match head_len {
                Some(len) if req[..n].starts_with(b"HEAD") => {
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n")
                }
                _ => format!("HTTP/1.1 200 OK\r\nX: {}\r\n\r\n", "a".repeat(200_000)),
            };
            let _ = c.write_all(answer.as_bytes());
        }
    });
    url
}

fn failed(rx: &Receiver<EngineEvent>, id: &str) -> DownloadJob {
    let j = wait_job(rx, &mut Vec::new(), id, "Done or Failed", |j| {
        matches!(j.phase, JobPhase::Done | JobPhase::Failed(_))
    });
    assert!(matches!(j.phase, JobPhase::Failed(_)), "{j:?}");
    j
}

/// The job says `short`, and its detail holds `detail`, apart from it.
fn assert_says(j: &DownloadJob, short: &str, detail: &str) {
    assert_eq!(j.phase, JobPhase::Failed(short.into()), "{j:?}");
    let d = j.failed_detail.as_deref().expect("a technical reason");
    assert!(d.contains(detail), "{d:?} lacks {detail:?}");
    assert!(!d.contains("File error"), "{d:?}");
}

/// A job that is listed and not yet started.
fn held(e: &Engine) -> String {
    e.download_pack_on_wifi("osm-kap", "baltic-kap", false)
        .unwrap()
}

/// Resume the job and wait for it to fail.
fn run(e: &Engine, id: &str) -> DownloadJob {
    let rx = e.subscribe();
    e.resume_download(id, false).unwrap();
    failed(&rx, id)
}

fn published_by(mut l: SourceList, publisher: &str) -> SourceList {
    l.sources[0].publisher = publisher.into();
    l
}

fn job_json(lib: &Path, id: &str) -> serde_json::Value {
    let p = lib.join(format!(".download-{id}/job.json"));
    serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
}

fn write_job_json(lib: &Path, id: &str, v: &serde_json::Value) {
    let p = lib.join(format!(".download-{id}/job.json"));
    fs::write(p, serde_json::to_vec(v).unwrap()).unwrap();
}

#[test]
fn server_not_reached() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let id = held(&e);
    drop(e);
    let mut v = job_json(&f.lib, &id);
    v["url"] = odd_server(None).into();
    write_job_json(&f.lib, &id, &v);
    let e = f.open(&l);
    assert_says(&run(&e, &id), NOT_REACHED, "header");
}

#[test]
fn a_check_of_a_server_not_reached_is_unreachable() {
    let f = fx();
    let (_s, mut l, len, _) = kap_fixture(&f);
    // At the HEAD, and later while reading the archive's header.
    for head in [None, Some(len)] {
        l.sources[0].packs[0].url = odd_server(head);
        let e = f.open(&l);
        match e.check_pack("osm-kap", "baltic-kap") {
            Err(EngineError::Unreachable(m)) => {
                assert!(m.contains("header") && !m.contains("File error"), "{m}")
            }
            other => panic!("{head:?}: {other:?}"),
        }
        e.set_chart_sources_url_for_tests(&odd_server(None));
        assert!(matches!(
            e.refresh_chart_sources(),
            Err(EngineError::Unreachable(_))
        ));
    }
}

#[test]
fn an_answer_we_cannot_use_has_no_file_error() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let big = Server::start(vec![("/list.json", vec![b' '; 5 * 1024 * 1024])]);
    e.set_chart_sources_url_for_tests(&big.url("/list.json"));
    match e.refresh_chart_sources() {
        Err(EngineError::Server(m)) => assert_eq!(m, "The answer is bigger than allowed."),
        other => panic!("{other:?}"),
    }
}

#[test]
fn server_answered_with_an_error() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let id = held(&e);
    s.status("/baltic.7z", 500);
    assert_says(&run(&e, &id), ANSWERED, "500");
}

#[test]
fn saving_the_download_failed() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let id = held(&e);
    fs::create_dir(f.lib.join(format!(".download-{id}/pack.part"))).unwrap();
    assert_says(&run(&e, &id), NOT_SAVED, "directory");
}

#[test]
fn download_damaged_or_cut_short() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let id = held(&e);
    let (mut bytes, _) = kap_bundle(f.dir.path(), ArchiveKind::SevenZ);
    bytes.truncate(bytes.len() / 2);
    s.replace_file("/baltic.7z", bytes);
    assert_says(&run(&e, &id), DAMAGED, "Download damaged: ");
}

#[test]
fn unpacking_failed() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let id = held(&e);
    // A file where the unpack folder goes.
    fs::write(f.lib.join(format!(".importing-{id}")), b"in the way").unwrap();
    assert_says(&run(&e, &id), NOT_UNPACKED, "exists");
}

#[test]
fn archive_refused() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let id = held(&e);
    s.replace_file(
        "/baltic.7z",
        archives::seven_z_symlink("link.kap", "/etc/passwd"),
    );
    assert_says(&run(&e, &id), REFUSED, "link.kap");
}

#[test]
fn moving_into_place_failed() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let hooks = OpenHooks {
        download_commit_step: Some(Arc::new(|step| match step {
            CommitStep::MoveNew => StepAction::Fail,
            _ => StepAction::Go,
        })),
        ..Default::default()
    };
    let e = Engine::open_with_hooks(f.cfg(), hooks).unwrap();
    assert!(e.wait_for_first_chart_scan(WAIT));
    e.set_chart_sources_for_tests(Some(l));
    let id = held(&e);
    assert_says(&run(&e, &id), NOT_MOVED, "the rename fails");
}

/// Free space, or an error when the folder holds `no-free-space`.
fn free_or_error(p: &Path) -> std::io::Result<u64> {
    if p.join("no-free-space").exists() {
        Err(std::io::Error::other("the volume is gone"))
    } else {
        fake_free(p)
    }
}

#[test]
fn reading_the_free_space_failed() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let mut cfg = f.cfg();
    cfg.free_bytes_for_tests = Some(free_or_error);
    let e = common::open(cfg);
    e.set_chart_sources_for_tests(Some(l));
    let id = held(&e);
    fs::write(f.lib.join("no-free-space"), b"").unwrap();
    assert_says(&run(&e, &id), NOT_MOVED, "the volume is gone");
}

#[test]
fn a_bug_says_something_went_wrong() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let id = held(&e);
    e.panic_next_download_for_tests();
    assert_says(&run(&e, &id), BUG, "test hook");
}

#[test]
fn the_publisher_is_cut_to_its_capitals() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    for (publisher, shown) in [
        ("NOAA Office of Coast Survey", "NOAA"),
        ("Inland Waterways", "Inland Waterways"),
    ] {
        let e = f.open(&published_by(l.clone(), publisher));
        let id = held(&e);
        s.status("/baltic.7z", 500);
        let want = format!("{shown} answered with an error. Try again later.");
        assert_says(&run(&e, &id), &want, "500");
        e.cancel_download(&id).unwrap();
        e.wait_for_download_discards_for_tests();
        s.clear_status("/baltic.7z");
    }
}

#[test]
fn check_updates_uses_the_same_words() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let l = published_by(l, "NOAA Office of Coast Survey");
    let e = f.open(&l);
    let rx = e.subscribe();
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    s.status("/baltic.7z", 500);
    assert_eq!(
        e.check_updates().unwrap()[0].error.as_deref(),
        Some("NOAA answered with an error. Try again later.")
    );
    let mut odd = l.clone();
    odd.sources[0].packs[0].url = odd_server(None);
    e.set_chart_sources_for_tests(Some(odd));
    assert_eq!(
        e.check_updates().unwrap()[0].error.as_deref(),
        Some("Can't reach NOAA. Check the internet and try again.")
    );
}

#[test]
fn the_reason_survives_a_restart_and_goes_on_resume() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let id = held(&e);
    assert_eq!(job(&e, &id).failed_detail, None);
    s.status("/baltic.7z", 500);
    let was = run(&e, &id);
    drop(e);

    let e = f.open(&l);
    let again = job(&e, &id);
    assert_eq!(again.phase, was.phase);
    assert_eq!(again.failed_detail, was.failed_detail);
    drop(e);

    // A record from before the reason was saved still loads.
    let mut v = job_json(&f.lib, &id);
    assert!(v.as_object_mut().unwrap().remove("failed_detail").is_some());
    write_job_json(&f.lib, &id, &v);
    let e = f.open(&l);
    let old = job(&e, &id);
    assert_eq!(old.phase, was.phase);
    assert_eq!(old.failed_detail, None);
    drop(e);
    v["failed_detail"] = "example.org answered with error 500.".into();
    write_job_json(&f.lib, &id, &v);

    let e = f.open(&l);
    assert!(job(&e, &id).failed_detail.is_some());
    s.clear_status("/baltic.7z");
    let rx = e.subscribe();
    let mut seen = Vec::new();
    e.resume_download(&id, false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert_eq!(j.failed_detail, None);
    for ev in &seen {
        if let EngineEvent::Download(j) = ev {
            assert_eq!(j.failed_detail, None, "{j:?}");
        }
    }
    // A job that is done is not saved; one queued again has no reason left.
    let id = held(&e);
    s.status("/baltic.7z", 500);
    run(&e, &id);
    s.clear_status("/baltic.7z");
    s.hold_plain_get_after(100);
    e.resume_download(&id, false).unwrap();
    assert_eq!(job(&e, &id).failed_detail, None);
    assert!(job_json(&f.lib, &id).get("failed_detail").is_none());
    s.release();
}

/// It says what is wrong: there is no other reason to show.
#[test]
fn a_chart_import_is_running() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let hooks = OpenHooks {
        download_import_wait: Some(std::time::Duration::from_millis(100)),
        ..Default::default()
    };
    let e = Engine::open_with_hooks(f.cfg(), hooks).unwrap();
    assert!(e.wait_for_first_chart_scan(WAIT));
    e.set_chart_sources_for_tests(Some(l));
    let id = held(&e);
    let files = vec![SourceEntry {
        rel_path: "m.kap".into(),
        size: 10,
        modified_ms: 1,
        doc: String::new(),
    }];
    let plan = e
        .import_plan(&f.lib, "Mine", "content://tree/charts", files)
        .unwrap();
    let j = run(&e, &id);
    assert_eq!(
        j.phase,
        JobPhase::Failed("A chart import is running".into())
    );
    assert_eq!(j.failed_detail, None);
    e.import_abort(&plan.id);
}
