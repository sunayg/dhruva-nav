// SPDX-License-Identifier: GPL-3.0-or-later
//! Download jobs in the engine: size check, queue, pause, resume, cancel,
//! unpack and commit into the Charts folder.

mod common;
mod dl_support;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::fs;
use std::time::Duration;

use common::open;
use dhruva_charts::ChartKind;
use dhruva_download::sources::{self, ArchiveKind, Format, SourceList};
use dhruva_download::test_support::{Server, archives};
use dhruva_engine::downloads::{JobPhase, PauseWhy};
use dhruva_engine::import::{SourceEntry, margin_bytes};
use dhruva_engine::{EngineError, EngineEvent};
use dl_support::*;

// ---- Tests ----

#[test]
fn download_commits_pack() {
    let f = fx();
    let (s, l, len, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    let done = wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert_eq!(done.done_bytes, len);
    assert_eq!(done.total_bytes, len);
    assert_eq!(done.source_id, "osm-kap");
    assert_eq!(done.pack_id, "baltic-kap");
    assert!(seen.contains(&EngineEvent::ChartsChanged), "{seen:?}");
    let phases: Vec<JobPhase> = seen
        .iter()
        .filter_map(|ev| match ev {
            EngineEvent::Download(j) if j.id == id => Some(j.phase.clone()),
            _ => None,
        })
        .collect();
    for p in [
        JobPhase::Queued,
        JobPhase::Downloading,
        JobPhase::Unpacking,
        JobPhase::Committing,
    ] {
        assert!(phases.contains(&p), "{p:?} missing in {phases:?}");
    }

    let folder = f.lib.join("OpenSeaMap Baltic");
    assert!(folder.join("a.kap").is_file());
    assert!(folder.join("sub/b.kap").is_file());
    assert!(folder.join("info.txt").is_file());
    assert!(!folder.join("readme.html").exists());
    let r = record(&folder);
    assert_eq!(r["source"], "download:osm-kap/baltic-kap");
    assert_eq!(r["length"], len);
    assert_eq!(r["edition"], "2026-05-25");
    assert_eq!(r["licence"], "Tiles CC BY-SA 2.0, data ODbL");
    assert_eq!(
        r["attribution"],
        "© OpenStreetMap contributors, © OpenSeaMap"
    );
    assert!(r["etag"].as_str().is_some_and(|t| !t.is_empty()), "{r}");
    assert!(r["last_modified"].as_str().is_some(), "{r}");
    assert!(r["imported_ms"].is_i64(), "{r}");
    assert_eq!(charts_under(&e, &folder, ChartKind::Bsb), 2);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());

    let installed = e.installed_packs();
    assert_eq!(installed.len(), 1, "{installed:?}");
    assert_eq!(installed[0].folder, folder);
    assert_eq!(installed[0].source_id, "osm-kap");
    assert_eq!(installed[0].pack_id, "baltic-kap");
    assert_eq!(installed[0].edition.as_deref(), Some("2026-05-25"));
    assert_eq!(installed[0].licence, "Tiles CC BY-SA 2.0, data ODbL");
    // The library list still reads the record (#81).
    let sets = e.library_sets();
    assert_eq!(sets[0].2.as_deref(), Some("download:osm-kap/baltic-kap"));
    drop(s);
}

#[test]
fn done_counts_cancelled_cells_apart_from_unreadable_ones() {
    use s57_writer::{CellSpec, UpdateSpec, write_cell, write_update};
    let f = fx();
    let tmp = f.dir.path().join("cells");
    fs::create_dir_all(&tmp).unwrap();
    let bytes = |name: &str, cancel: bool| {
        let base = tmp.join(format!("{name}.000"));
        write_cell(
            &base,
            CellSpec {
                name: name.into(),
                ..CellSpec::default()
            },
        );
        let update = tmp.join(format!("{name}.001"));
        if cancel {
            let spec = UpdateSpec {
                name: name.into(),
                edition: 0,
                update: 1,
                records: Vec::new(),
            };
            write_update(&update, &spec);
        }
        (
            fs::read(base).unwrap(),
            fs::read(update).unwrap_or_default(),
        )
    };
    let good = bytes("US5GOOD1", false);
    let gone = bytes("US2GONE1", true);
    let entries: Vec<(&str, &[u8])> = vec![
        ("ENC_ROOT/US5GOOD1/US5GOOD1.000", &good.0),
        ("ENC_ROOT/US2GONE1/US2GONE1.000", &gone.0),
        ("ENC_ROOT/US2GONE1/US2GONE1.001", &gone.1),
    ];
    let s = Server::start(vec![("/ri.7z", archives::seven_z(&entries))]);
    let l = list(vec![source(
        "noaa",
        Format::S57,
        ArchiveKind::SevenZ,
        &["*"],
        vec![pack("ri", "Rhode Island", s.url("/ri.7z"))],
    )]);
    let e = f.open(&l);
    let rx = e.subscribe();
    let id = e.download_pack("noaa", "ri", false).unwrap();
    let done = wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    let c = done.counts.expect("counts");
    assert_eq!(c.added, 1, "{c:?}");
    assert_eq!(c.unreadable, 0, "{c:?}");
    assert!(c.unreadable_files.is_empty(), "{c:?}");
    assert_eq!(c.cancelled, ["US2GONE1"], "{c:?}");
    drop(s);
}

#[test]
fn done_carries_counts() {
    let f = fx();
    let a = kap_bytes(f.dir.path(), "a.kap", 70.0);
    let b = kap_bytes(f.dir.path(), "b.kap", 72.0);
    let entries: Vec<(&str, &[u8])> = vec![
        ("OSM-Baltic/a.kap", &a),
        ("OSM-Baltic/sub/b.kap", &b),
        ("OSM-Baltic/bad.kap", b"not a chart at all"),
        ("OSM-Baltic/info.txt", b"credits"),
        ("OSM-Baltic/readme.html", b"<p>not kept</p>"),
    ];
    let s = Server::start(vec![("/baltic.7z", archives::seven_z(&entries))]);
    let l = list(vec![source(
        "osm-kap",
        Format::Kap,
        ArchiveKind::SevenZ,
        &["*.kap", "info.txt"],
        vec![pack("baltic-kap", "Baltic", s.url("/baltic.7z"))],
    )]);
    let e = f.open(&l);
    let rx = e.subscribe();
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    // Jobs that are not done carry no counts.
    let q = job(&e, &id);
    assert_eq!(q.counts, None);
    let done = wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    let c = done.counts.clone().expect("a finished job has counts");
    assert_eq!(c.added, 2, "{c:?}");
    assert_eq!(c.skipped, 1, "readme.html is not a chart file: {c:?}");
    assert_eq!(c.unreadable, 1, "{c:?}");
    assert_eq!(c.unreadable_files.len(), 1, "{c:?}");
    assert!(c.unreadable_files[0].starts_with("bad.kap: "), "{c:?}");
    let kept = (a.len() + b.len() + 18 + 7) as u64;
    assert_eq!(c.bytes, kept);
    // The list says the same as the event.
    assert_eq!(job(&e, &id).counts, Some(c));
    drop(s);
}

#[test]
fn mbtiles_pack_commits() {
    let f = fx();
    let bytes = mbtiles_bytes(f.dir.path());
    let len = bytes.len() as u64;
    let s = Server::start(vec![("/baltic.mbtiles", bytes.clone())]);
    let l = list(vec![source(
        "osm-mbtiles",
        Format::Mbtiles,
        ArchiveKind::None,
        &["*.mbtiles"],
        vec![pack("baltic-mbtiles", "Baltic", s.url("/baltic.mbtiles"))],
    )]);
    let e = f.open(&l);
    let c = e.check_pack("osm-mbtiles", "baltic-mbtiles").unwrap();
    assert_eq!(c.length, len);
    assert_eq!(c.unpacked_bytes, len);
    // The file is moved, not copied: no second copy of it is needed.
    assert_eq!(c.need_bytes, len + margin_bytes(len));
    assert_eq!(c.dest_name, "OpenSeaMap Baltic");
    let rx = e.subscribe();
    let id = e
        .download_pack("osm-mbtiles", "baltic-mbtiles", false)
        .unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    let folder = f.lib.join("OpenSeaMap Baltic");
    assert_eq!(
        fs::read(folder.join("baltic-mbtiles.mbtiles")).unwrap(),
        bytes
    );
    assert_eq!(charts_under(&e, &folder, ChartKind::MbTiles), 1);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    let c = job(&e, &id).counts.expect("counts");
    assert_eq!((c.added, c.skipped, c.unreadable), (1, 0, 0));
    assert_eq!(c.bytes, len);
}

#[test]
fn gshhg_pack_is_base_map() {
    let f = fx();
    let shp = include_bytes!("../../dhruva-charts/data/naturalearth/basemap_crude_10x10.shp");
    let shx = include_bytes!("../../dhruva-charts/data/naturalearth/basemap_crude_10x10.shx");
    let bytes = archives::zip(&[
        ("GSHHS_shp/c/GSHHS_c_L1.shp", shp),
        ("GSHHS_shp/c/GSHHS_c_L1.shx", shx),
        ("README.TXT", b"GSHHG"),
    ]);
    let s = Server::start(vec![("/gshhg.zip", bytes)]);
    let mut src = sources::bundled()
        .sources
        .into_iter()
        .find(|s| s.id == "gshhg")
        .unwrap();
    src.packs.truncate(1);
    src.packs[0].url = s.url("/gshhg.zip");
    let pack_id = src.packs[0].id.clone();
    let l = list(vec![src]);
    let e = f.open(&l);
    let rx = e.subscribe();
    let id = e.download_pack("gshhg", &pack_id, false).unwrap();
    let done = wait_job(&rx, &mut Vec::new(), &id, "Done or Failed", |j| {
        matches!(j.phase, JobPhase::Done | JobPhase::Failed(_))
    });
    assert_eq!(done.phase, JobPhase::Done, "{done:?}");
    let folder = e.installed_packs()[0].folder.clone();
    assert!(folder.join("basemap_crude_10x10.shp").is_file());
    assert_eq!(
        charts_under(&e, &folder, ChartKind::Basemap),
        1,
        "{:?}",
        e.charts()
    );
}

#[test]
fn check_pack_needs_and_fits() {
    let f = fx();
    let (s, l, len, kept) = kap_fixture(&f);
    let e = f.open(&l);
    let c = e.check_pack("osm-kap", "baltic-kap").unwrap();
    assert_eq!(c.length, len);
    assert_eq!(c.unpacked_bytes, kept);
    let need = len + kept + margin_bytes(kept);
    assert_eq!(c.need_bytes, need);
    assert_eq!(c.free_bytes, 1 << 40);
    assert!(c.fits);
    assert_eq!(c.dest_name, "OpenSeaMap Baltic");
    assert_eq!(c.replaces, None);

    set_free(&f.lib, need - 1);
    let c = e.check_pack("osm-kap", "baltic-kap").unwrap();
    assert!(!c.fits);
    assert_eq!(c.free_bytes, need - 1);
    let r = e.download_pack("osm-kap", "baltic-kap", false);
    match r {
        Err(EngineError::NoRoom {
            need_bytes,
            free_bytes,
        }) => {
            assert_eq!(need_bytes, need);
            assert_eq!(free_bytes, need - 1);
        }
        other => panic!("{other:?}"),
    }
    assert!(e.downloads().is_empty());
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());

    assert!(matches!(
        e.check_pack("osm-kap", "nope"),
        Err(EngineError::NotFound)
    ));
    // No server: no internet. A server error names the server.
    s.status("/baltic.7z", 500);
    assert!(
        matches!(
            e.check_pack("osm-kap", "baltic-kap"),
            Err(EngineError::Server(_))
        ),
        "{:?}",
        e.check_pack("osm-kap", "baltic-kap")
    );
    drop(s);
    assert!(matches!(
        e.check_pack("osm-kap", "baltic-kap"),
        Err(EngineError::NoInternet)
    ));
}

#[test]
fn check_pack_refuses_bad_header() {
    let f = fx();
    let bytes = archives::zip(&[("../evil.kap", b"x")]);
    let s = Server::start(vec![("/evil.zip", bytes)]);
    let l = list(vec![source(
        "osm-kap",
        Format::Kap,
        ArchiveKind::Zip,
        &["*.kap"],
        vec![pack("evil", "Evil", s.url("/evil.zip"))],
    )]);
    let e = f.open(&l);
    match e.check_pack("osm-kap", "evil") {
        Err(EngineError::BadArchive(m)) => assert!(m.contains("evil.kap"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        e.download_pack("osm-kap", "evil", false),
        Err(EngineError::BadArchive(_))
    ));
    assert!(f.work_dirs().is_empty());
}

#[test]
fn start_keeps_download_removes_staging() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let id = {
        let e = f.open(&l);
        let rx = e.subscribe();
        s.cut_plain_get_after(2000);
        let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
        let j = wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
            matches!(j.phase, JobPhase::Paused(_))
        });
        assert_eq!(j.phase, JobPhase::Paused(PauseWhy::NoInternet));
        assert_eq!(j.done_bytes, 2000);
        id
    };
    // A killed unpack of this job left its staging folder.
    let staging = f.lib.join(format!(".importing-{id}"));
    fs::create_dir_all(staging.join("x")).unwrap();
    fs::write(staging.join("x/half.kap"), b"half").unwrap();

    let e = f.open(&l);
    let j = job(&e, &id);
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Restarted));
    assert_eq!(j.done_bytes, 2000);
    assert_eq!(j.source_id, "osm-kap");
    assert!(!staging.exists(), "the first scan removes staging");
    let dl = f.lib.join(format!(".download-{id}"));
    assert!(dl.join("job.json").is_file());
    assert_eq!(fs::metadata(dl.join("pack.part")).unwrap().len(), 2000);
    // Never resumed on its own.
    let rx = e.subscribe();
    assert!(
        wait_job_for(
            &rx,
            &mut Vec::new(),
            &id,
            Duration::from_millis(500),
            |_| true
        )
        .is_none()
    );
    assert_eq!(job(&e, &id).phase, JobPhase::Paused(PauseWhy::Restarted));
}

/// Pause two jobs (one running, one queued) with `pause`, and check the
/// reason both end with, that a paused job keeps it, and that an unknown
/// id is refused. Resume still finishes the job.
fn paused_with_reason(
    pause: fn(&dhruva_engine::Engine, &str) -> Result<(), dhruva_engine::EngineError>,
    why: PauseWhy,
) {
    let f = fx();
    let (b1, _) = kap_bundle(f.dir.path(), ArchiveKind::SevenZ);
    let (b2, _) = kap_bundle(f.dir.path(), ArchiveKind::Zip);
    let s = Server::start(vec![("/one.7z", b1), ("/two.zip", b2)]);
    let l = list(vec![
        source(
            "osm-kap",
            Format::Kap,
            ArchiveKind::SevenZ,
            &["*.kap", "info.txt"],
            vec![pack("one", "One", s.url("/one.7z"))],
        ),
        source(
            "zips",
            Format::Kap,
            ArchiveKind::Zip,
            &["*.kap"],
            vec![pack("two", "Two", s.url("/two.zip"))],
        ),
    ]);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.hold_plain_get_after(3000);
    let one = e.download_pack("osm-kap", "one", false).unwrap();
    wait_job(&rx, &mut seen, &one, "progress", |j| j.done_bytes > 0);
    let two = e.download_pack("zips", "two", false).unwrap();
    assert_eq!(job(&e, &two).phase, JobPhase::Queued);
    // The queued job pauses at once.
    pause(&e, &two).unwrap();
    assert_eq!(job(&e, &two).phase, JobPhase::Paused(why));
    // The running one stops soon after.
    pause(&e, &one).unwrap();
    s.release();
    let j = wait_job(&rx, &mut seen, &one, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    assert_eq!(j.phase, JobPhase::Paused(why));
    pause(&e, &one).unwrap();
    assert_eq!(job(&e, &one).phase, JobPhase::Paused(why));
    assert!(matches!(
        pause(&e, "no-such-job"),
        Err(dhruva_engine::EngineError::NotFound)
    ));
    e.resume_download(&one, false).unwrap();
    wait_job(&rx, &mut seen, &one, "Done", is_done);
}

#[test]
fn timeout_pauses_running_and_queued_jobs() {
    paused_with_reason(|e, id| e.pause_for_timeout(id), PauseWhy::TimedOut);
}

#[test]
fn service_refused_pauses_running_and_queued_jobs() {
    paused_with_reason(
        |e, id| e.pause_for_service_refused(id),
        PauseWhy::ServiceRefused,
    );
}

#[test]
fn pause_and_resume_across_restart() {
    let f = fx();
    let (s, l, len, _) = kap_fixture(&f);
    let id = {
        let e = f.open(&l);
        let rx = e.subscribe();
        let mut seen = Vec::new();
        s.hold_plain_get_after(3000);
        let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
        wait_job(&rx, &mut seen, &id, "progress", |j| {
            j.phase == JobPhase::Downloading && j.done_bytes > 0
        });
        e.pause_download(&id).unwrap();
        s.release();
        let j = wait_job(&rx, &mut seen, &id, "Paused", |j| {
            matches!(j.phase, JobPhase::Paused(_))
        });
        assert_eq!(j.phase, JobPhase::Paused(PauseWhy::User));
        // The rest may have arrived before the stop was seen.
        assert!(j.done_bytes >= 3000 && j.done_bytes <= len, "{j:?}");
        // Pausing again is fine.
        e.pause_download(&id).unwrap();
        id
    };
    let e = f.open(&l);
    let j = job(&e, &id);
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Restarted));
    assert!(j.done_bytes >= 3000, "{j:?}");
    assert_eq!(j.total_bytes, len);
    let served = s.bytes_served();
    let rx = e.subscribe();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    // Only the rest was fetched.
    assert!(s.bytes_served() - served <= len - j.done_bytes);
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap Baltic"), ChartKind::Bsb),
        2
    );
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert!(matches!(
        e.pause_download("no-such-job"),
        Err(EngineError::NotFound)
    ));
}

#[test]
fn cancel_removes_everything() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    // While it downloads.
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "progress", |j| j.done_bytes > 0);
    e.cancel_download(&id).unwrap();
    s.release();
    wait_job(
        &rx,
        &mut seen,
        &id,
        "cancelled",
        |j| matches!(&j.phase, JobPhase::Failed(m) if m == "Cancelled"),
    );
    assert!(e.downloads().is_empty(), "{:?}", e.downloads());
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert!(!f.lib.join("OpenSeaMap Baltic").exists());

    // A cancel during a stalled read that then fails: still cancelled,
    // not paused for a lost connection.
    s.cut_plain_get_after(3000);
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "progress", |j| j.done_bytes > 0);
    e.cancel_download(&id).unwrap();
    s.release();
    let j = wait_job(&rx, &mut seen, &id, "end", |j| {
        matches!(j.phase, JobPhase::Paused(_) | JobPhase::Failed(_))
    });
    assert_eq!(j.phase, JobPhase::Failed("Cancelled".into()));
    assert!(!j.kept_after_cancel, "a dropped job is not kept");
    assert!(e.downloads().is_empty(), "{:?}", e.downloads());
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());

    // While paused: gone from the list at once, its folders soon after.
    s.cut_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    fs::create_dir_all(f.lib.join(format!(".importing-{id}"))).unwrap();
    e.cancel_download(&id).unwrap();
    assert!(e.downloads().is_empty());
    e.wait_for_download_discards_for_tests();
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert!(e.charts().iter().all(|c| !c.path.starts_with(&f.lib)));
    assert!(matches!(e.cancel_download(&id), Err(EngineError::NotFound)));
}

#[test]
fn changed_on_server_restarts() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.cut_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "Paused", |j| {
        j.phase == JobPhase::Paused(PauseWhy::NoInternet)
    });
    // A new edition of the bundle with one more chart.
    let a = kap_bytes(f.dir.path(), "a.kap", 70.0);
    let c = kap_bytes(f.dir.path(), "c.kap", 74.0);
    let newer = archives::seven_z(&[
        ("OSM-Baltic/a.kap", &a),
        ("OSM-Baltic/c.kap", &c),
        ("OSM-Baltic/d.kap", &kap_bytes(f.dir.path(), "d.kap", 76.0)),
    ]);
    let new_len = newer.len() as u64;
    s.replace_file("/baltic.7z", newer);
    e.resume_download(&id, false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Changed", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Changed));
    assert_eq!(j.done_bytes, 0);
    assert!(!j.only_unpack_left, "a changed pack downloads again");
    let part = f.lib.join(format!(".download-{id}/pack.part"));
    assert_eq!(fs::metadata(&part).unwrap().len(), 0);
    // Resume starts again from zero, with a new size check.
    e.resume_download(&id, false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert_eq!(j.total_bytes, new_len);
    let folder = f.lib.join("OpenSeaMap Baltic");
    assert_eq!(charts_under(&e, &folder, ChartKind::Bsb), 3);
    assert_eq!(record(&folder)["length"], new_len);
}

#[test]
fn queue_and_import_slot() {
    let f = fx();
    let (b1, _) = kap_bundle(f.dir.path(), ArchiveKind::SevenZ);
    let (b2, _) = kap_bundle(f.dir.path(), ArchiveKind::Zip);
    let s = Server::start(vec![("/one.7z", b1), ("/two.zip", b2)]);
    let l = list(vec![
        source(
            "osm-kap",
            Format::Kap,
            ArchiveKind::SevenZ,
            &["*.kap", "info.txt"],
            vec![pack("one", "One", s.url("/one.7z"))],
        ),
        source(
            "zips",
            Format::Kap,
            ArchiveKind::Zip,
            &["*.kap"],
            vec![pack("two", "Two", s.url("/two.zip"))],
        ),
    ]);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.hold_plain_get_after(3000);
    let one = e.download_pack("osm-kap", "one", false).unwrap();
    wait_job(&rx, &mut seen, &one, "progress", |j| j.done_bytes > 0);
    // A folder import may open while a download runs.
    let plan = e
        .import_plan(
            &f.lib,
            "Mine",
            "content://tree/charts",
            vec![SourceEntry {
                rel_path: "m.kap".into(),
                size: 10,
                modified_ms: 1,
                doc: String::new(),
            }],
        )
        .unwrap();
    let two = e.download_pack("zips", "two", false).unwrap();
    assert_eq!(job(&e, &two).phase, JobPhase::Queued);
    s.release();
    wait_job(&rx, &mut seen, &one, "Committing", |j| {
        j.phase == JobPhase::Committing
    });
    // It waits while the import is open; the second job waits behind it.
    assert!(
        wait_job_for(&rx, &mut seen, &one, Duration::from_millis(1500), is_done).is_none(),
        "{seen:?}"
    );
    assert_eq!(job(&e, &one).phase, JobPhase::Committing);
    assert_eq!(job(&e, &two).phase, JobPhase::Queued);
    assert!(!f.lib.join("OpenSeaMap One").exists());
    e.import_abort(&plan.id);
    wait_job(&rx, &mut seen, &one, "Done", is_done);
    wait_job(&rx, &mut seen, &two, "Done", is_done);
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap One"), ChartKind::Bsb),
        2
    );
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap Two"), ChartKind::Bsb),
        2
    );
    // The import slot is free again.
    e.import_plan(&f.lib, "Mine", "content://tree/charts", vec![])
        .unwrap();
}

#[test]
fn damaged_archive_fails_and_deletes() {
    let f = fx();
    let data = archives::random_bytes(7, 4000);
    let mut bytes = archives::zip(&[("Top/a.kap", &data), ("Top/b.kap", b"bbbb")]);
    // Flip one byte inside a.kap's stored data: its CRC no longer matches.
    let at = bytes
        .windows(64)
        .position(|w| w == &data[1000..1064])
        .unwrap();
    bytes[at] ^= 0xff;
    let s = Server::start(vec![("/bad.zip", bytes)]);
    let l = list(vec![source(
        "osm-kap",
        Format::Kap,
        ArchiveKind::Zip,
        &["*.kap"],
        vec![pack("bad", "Bad", s.url("/bad.zip"))],
    )]);
    let e = f.open(&l);
    let rx = e.subscribe();
    let id = e.download_pack("osm-kap", "bad", false).unwrap();
    let j = wait_job(&rx, &mut Vec::new(), &id, "Failed", |j| {
        matches!(j.phase, JobPhase::Failed(_) | JobPhase::Done)
    });
    assert_eq!(
        j.phase,
        JobPhase::Failed("Download damaged. Try again.".into())
    );
    let m = j.failed_detail.clone().unwrap_or_default();
    assert!(m.contains("damaged") && m.contains("a.kap"), "{m}");
    let dl = f.lib.join(format!(".download-{id}"));
    assert!(
        !dl.join("pack.part").exists(),
        "a damaged archive is deleted"
    );
    assert!(!f.lib.join(format!(".importing-{id}")).exists());
    assert!(!f.lib.join("OpenSeaMap Bad").exists());
    // The job stays in the list until it is discarded.
    assert!(matches!(job(&e, &id).phase, JobPhase::Failed(_)));
    e.cancel_download(&id).unwrap();
    e.wait_for_download_discards_for_tests();
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn no_room_during_unpack_keeps_archive() {
    let f = fx();
    let (s, l, len, kept_bytes) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.cut_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    // Cut off mid-download: Resume needs the network.
    assert!(!j.only_unpack_left);
    // The disk fills up before the unpack.
    set_free(&f.lib, 1000);
    e.resume_download(&id, false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "NoRoom", |j| {
        matches!(
            j.phase,
            JobPhase::Paused(_) | JobPhase::Failed(_) | JobPhase::Done
        )
    });
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::NoRoom));
    assert_eq!(j.done_bytes, len);
    // The archive is whole: Resume only unpacks, no network.
    assert!(j.only_unpack_left);
    // The pause says how much room the job needs: nothing left to
    // download, the kept files and the margin; and the free space then.
    let room = j.no_room.expect("a NoRoom pause carries the need");
    assert_eq!(room.free_bytes, 1000);
    assert_eq!(room.need_bytes, kept_bytes + margin_bytes(kept_bytes));
    // It is saved: a restart still knows it.
    drop(e);
    let e = f.open(&l);
    let again = job(&e, &id);
    assert_eq!(again.phase, JobPhase::Paused(PauseWhy::NoRoom));
    assert_eq!(again.no_room, Some(room));
    // A record from before the figure was saved still reads.
    drop(e);
    let rec = f.lib.join(format!(".download-{id}/job.json"));
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&rec).unwrap()).unwrap();
    assert!(v.as_object_mut().unwrap().remove("no_room").is_some());
    fs::write(&rec, serde_json::to_vec(&v).unwrap()).unwrap();
    let e = f.open(&l);
    let old = job(&e, &id);
    assert_eq!(old.phase, JobPhase::Paused(PauseWhy::NoRoom));
    assert_eq!(old.no_room, None);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    let part = f.lib.join(format!(".download-{id}/pack.part"));
    assert_eq!(
        fs::metadata(&part).unwrap().len(),
        len,
        "the archive is kept"
    );
    assert!(!f.lib.join(format!(".importing-{id}")).exists());
    // Room again: Resume only unpacks.
    set_free(&f.lib, 1 << 40);
    let served = s.bytes_served();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert_eq!(s.bytes_served(), served, "nothing downloaded again");
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap Baltic"), ChartKind::Bsb),
        2
    );
}

#[test]
fn no_library_folder_is_invalid_input() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let mut cfg = f.cfg();
    cfg.library_dirs.clear();
    let e = open(cfg);
    e.set_chart_sources_for_tests(Some(l));
    assert!(matches!(
        e.check_pack("osm-kap", "baltic-kap"),
        Err(EngineError::InvalidInput(_))
    ));
    assert!(matches!(
        e.download_pack("osm-kap", "baltic-kap", false),
        Err(EngineError::InvalidInput(_))
    ));
}

#[test]
fn refresh_saves_newer_list() {
    let f = fx();
    let mut newer = sources::bundled();
    newer.list_version += 10;
    let good = serde_json::to_string(&newer).unwrap();
    let s = Server::start(vec![
        ("/list.json", good.into_bytes()),
        ("/broken.json", b"{".to_vec()),
    ]);
    let e = open(f.cfg());
    assert_eq!(e.chart_sources(), sources::bundled());
    e.set_chart_sources_url_for_tests(&s.url("/broken.json"));
    assert!(matches!(
        e.refresh_chart_sources(),
        Err(EngineError::BadFile(_))
    ));
    assert_eq!(e.chart_sources(), sources::bundled());
    e.set_chart_sources_url_for_tests(&s.url("/list.json"));
    assert!(e.refresh_chart_sources().unwrap());
    assert_eq!(e.chart_sources().list_version, newer.list_version);
    assert!(
        !e.refresh_chart_sources().unwrap(),
        "not newer the second time"
    );
    drop(s);
    assert!(matches!(
        e.refresh_chart_sources(),
        Err(EngineError::NoInternet)
    ));
}

/// Two KAP packs, a 7z and a zip, on one server.
fn two_packs(f: &Fx) -> (Server, SourceList) {
    let (b1, _) = kap_bundle(f.dir.path(), ArchiveKind::SevenZ);
    let (b2, _) = kap_bundle(f.dir.path(), ArchiveKind::Zip);
    let s = Server::start(vec![("/one.7z", b1), ("/two.zip", b2)]);
    let l = list(vec![
        source(
            "osm-kap",
            Format::Kap,
            ArchiveKind::SevenZ,
            &["*.kap", "info.txt"],
            vec![pack("one", "One", s.url("/one.7z"))],
        ),
        source(
            "zips",
            Format::Kap,
            ArchiveKind::Zip,
            &["*.kap"],
            vec![pack("two", "Two", s.url("/two.zip"))],
        ),
    ]);
    (s, l)
}

/// Every job folder holds a readable `job.json` and no temp file.
fn assert_records_whole(f: &Fx) {
    for ent in fs::read_dir(&f.lib).unwrap().flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        if !name.starts_with(".download-") {
            continue;
        }
        let dir = ent.path();
        let v: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("job.json")).unwrap())
            .unwrap_or_else(|e| panic!("{name}/job.json: {e}"));
        assert!(v["phase"].is_object() || v["phase"].is_string(), "{v}");
        assert!(!dir.join("job.json.tmp").exists(), "{name}");
    }
}

#[test]
fn pause_resume_storm_keeps_records() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "progress", |j| j.done_bytes > 0);
    std::thread::scope(|sc| {
        for t in 0..4 {
            let (e, id) = (&e, &id);
            sc.spawn(move || {
                for i in 0..100 {
                    if (i + t) % 2 == 0 {
                        let _ = e.pause_download(id);
                    } else {
                        let _ = e.resume_download(id, false);
                    }
                }
            });
        }
        s.release();
    });
    let _ = e.pause_download(&id);
    drop(e);
    assert_records_whole(&f);
    let e = f.open(&l);
    for j in e.downloads() {
        assert!(
            !matches!(&j.phase, JobPhase::Failed(m) if m.contains("cannot be read")),
            "{j:?}"
        );
    }
    assert_records_whole(&f);
}

#[test]
fn stray_temp_record_is_ignored_and_removed() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let id = {
        let e = f.open(&l);
        let rx = e.subscribe();
        s.cut_plain_get_after(2000);
        let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
        wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
            matches!(j.phase, JobPhase::Paused(_))
        });
        id
    };
    let dir = f.lib.join(format!(".download-{id}"));
    fs::write(dir.join("job.json.tmp"), b"{\"half\":").unwrap();
    let e = f.open(&l);
    let j = job(&e, &id);
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Restarted));
    assert_eq!(j.done_bytes, 2000);
    assert!(!dir.join("job.json.tmp").exists());
}

#[test]
fn panicking_job_fails_and_queue_moves_on() {
    let f = fx();
    let (_s, l) = two_packs(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    e.panic_next_download_for_tests();
    let one = e.download_pack("osm-kap", "one", false).unwrap();
    let two = e.download_pack("zips", "two", false).unwrap();
    let j = wait_job(&rx, &mut seen, &one, "Failed", |j| {
        matches!(j.phase, JobPhase::Failed(_) | JobPhase::Done)
    });
    assert_eq!(
        j.phase,
        JobPhase::Failed("Something went wrong. Try again.".into())
    );
    wait_job(&rx, &mut seen, &two, "Done", is_done);
    // The failed one can run again.
    e.resume_download(&one, false).unwrap();
    wait_job(&rx, &mut seen, &one, "Done", is_done);
}

#[test]
fn second_download_of_a_listed_pack_is_busy() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "progress", |j| j.done_bytes > 0);
    assert!(matches!(
        e.download_pack("osm-kap", "baltic-kap", false),
        Err(EngineError::Busy(_))
    ));
    s.release();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    assert_eq!(e.downloads().len(), 1);
}

#[test]
fn drop_mid_transfer_then_resume() {
    let f = fx();
    let (s, l, len, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "progress", |j| j.done_bytes > 0);
    // The worker is stuck in a read: closing waits a moment, then lets it go.
    drop(e);
    s.release();
    // It stops at its next read, saves the job and lets the engine go:
    // then the event channel closes.
    loop {
        match rx.recv_timeout(WAIT) {
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(e) => panic!("the engine was never let go: {e}"),
        }
    }
    let e = f.open(&l);
    let j = job(&e, &id);
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Restarted));
    assert!(j.done_bytes >= 3000 && j.done_bytes <= len, "{j:?}");
    let rx = e.subscribe();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap Baltic"), ChartKind::Bsb),
        2
    );
}

/// Download `pack`, hold it at the move, check that cancel and pause are
/// refused, let it go, and check the folder holds exactly `files`.
fn installing_is_refused(
    f: &Fx,
    l: &SourceList,
    source_id: &str,
    pack_id: &str,
    files: &[(&str, u64)],
) {
    let (e, reached, go) = open_held(f, l);
    let rx = e.subscribe();
    let id = e.download_pack(source_id, pack_id, false).unwrap();
    reached
        .recv_timeout(WAIT)
        .expect("the job never reached its move");
    assert_eq!(job(&e, &id).phase, JobPhase::Committing);
    for r in [e.cancel_download(&id), e.pause_download(&id)] {
        match r {
            Err(EngineError::Busy(m)) => assert_eq!(m, "Already installing"),
            other => panic!("{other:?}"),
        }
    }
    go.send(()).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    let folder = f.lib.join("OpenSeaMap Baltic");
    for (rel, size) in files {
        let m = fs::metadata(folder.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_eq!(m.len(), *size, "{rel}");
    }
    let r = record(&folder);
    assert_eq!(r["source"], format!("download:{source_id}/{pack_id}"));
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert_eq!(job(&e, &id).phase, JobPhase::Done);
}

#[test]
fn cancel_and_pause_refused_while_installing_7z() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let a = kap_bytes(f.dir.path(), "a.kap", 70.0).len() as u64;
    let b = kap_bytes(f.dir.path(), "b.kap", 72.0).len() as u64;
    installing_is_refused(
        &f,
        &l,
        "osm-kap",
        "baltic-kap",
        &[("a.kap", a), ("sub/b.kap", b), ("info.txt", 20_000)],
    );
    assert!(!f.lib.join("OpenSeaMap Baltic/readme.html").exists());
}

#[test]
fn cancel_and_pause_refused_while_installing_mbtiles() {
    let f = fx();
    let bytes = mbtiles_bytes(f.dir.path());
    let len = bytes.len() as u64;
    let s = Server::start(vec![("/baltic.mbtiles", bytes)]);
    let l = list(vec![source(
        "osm-mbtiles",
        Format::Mbtiles,
        ArchiveKind::None,
        &["*.mbtiles"],
        vec![pack("baltic-mbtiles", "Baltic", s.url("/baltic.mbtiles"))],
    )]);
    installing_is_refused(
        &f,
        &l,
        "osm-mbtiles",
        "baltic-mbtiles",
        &[("baltic-mbtiles.mbtiles", len)],
    );
}

/// Wait, bounded, until the server has seen `n` requests.
fn wait_requests(s: &Server, n: u64) {
    let end = std::time::Instant::now() + WAIT;
    while s.requests() < n {
        assert!(
            std::time::Instant::now() < end,
            "no request reached the server"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn one_user_network_call_at_a_time() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    e.set_chart_sources_url_for_tests(&s.url("/list.json"));
    s.stall_next(None);
    std::thread::scope(|sc| {
        let first = sc.spawn(|| e.check_pack("osm-kap", "baltic-kap"));
        wait_requests(&s, 1);
        // Every other user-started network call is refused at once.
        let busy = |r: Result<(), EngineError>| {
            assert!(matches!(r, Err(EngineError::Busy(_))), "{r:?}");
        };
        busy(e.check_pack("osm-kap", "baltic-kap").map(|_| ()));
        busy(e.download_pack("osm-kap", "baltic-kap", false).map(|_| ()));
        busy(e.refresh_chart_sources().map(|_| ()));
        busy(e.check_updates().map(|_| ()));
        assert!(e.downloads().is_empty());
        s.release();
        first.join().unwrap().unwrap();
    });
    // The slot is free again.
    e.check_pack("osm-kap", "baltic-kap").unwrap();
    // Also after an error.
    s.status("/baltic.7z", 500);
    assert!(e.check_pack("osm-kap", "baltic-kap").is_err());
    assert!(matches!(
        e.check_pack("osm-kap", "baltic-kap"),
        Err(EngineError::Server(_))
    ));
}

#[test]
fn stalled_server_check_times_out() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    // The test client's bound is 3 s; the per-read timeout is 60 s.
    let bound = Duration::from_secs(15);
    // The HEAD stalls before any answer.
    s.stall_next(None);
    let t = std::time::Instant::now();
    let r = e.check_pack("osm-kap", "baltic-kap");
    // Not "No internet": the server stopped answering (#100).
    assert!(matches!(r, Err(EngineError::NoAnswer)), "{r:?}");
    assert!(t.elapsed() < bound, "{:?}", t.elapsed());
    s.release();
    // A range read of the archive's header stalls mid-body.
    s.stall_next(Some(10));
    let t = std::time::Instant::now();
    let r = e.check_pack("osm-kap", "baltic-kap");
    // Not "No internet": the server stopped answering (#100).
    assert!(matches!(r, Err(EngineError::NoAnswer)), "{r:?}");
    assert!(t.elapsed() < bound, "{:?}", t.elapsed());
    s.release();
    e.check_pack("osm-kap", "baltic-kap").unwrap();
}

#[test]
fn stalled_download_pauses_as_no_answer() {
    // The server stops sending part way: the job pauses with its own
    // reason, not "Connection lost" (#100), and Resume goes on.
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    // Held until the per-read limit runs out (the size check's range
    // reads are not held).
    s.hold_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::NoAnswer));
    assert_eq!(j.done_bytes, 2000);
    s.release();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut seen, &id, "Done", is_done);
}

#[test]
fn waiting_for_wifi_survives_a_restart() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let id = {
        let e = f.open(&l);
        e.set_metered(true);
        let rx = e.subscribe();
        let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
        let j = wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
            matches!(j.phase, JobPhase::Paused(_))
        });
        assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Metered));
        id
    };
    let served = s.bytes_served();
    let e = f.open(&l);
    assert_eq!(job(&e, &id).phase, JobPhase::Paused(PauseWhy::Metered));
    // Nothing starts by itself; Resume on Wi-Fi does.
    assert_eq!(s.bytes_served(), served);
    let rx = e.subscribe();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
}

/// Open with the first chart scan held at `before_chart_scan` until the
/// returned sender is dropped (a phone with a large chart set: the scan
/// may run for minutes after the chart is shown).
fn open_scan_held(f: &Fx, l: &SourceList) -> (dhruva_engine::Engine, std::sync::mpsc::Sender<()>) {
    use std::sync::{Arc, Mutex, mpsc::channel};
    let (go, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let (held_tx, held) = channel::<()>();
    let held_tx = Mutex::new(held_tx);
    let hooks = dhruva_engine::OpenHooks {
        before_chart_scan: Some(Arc::new(move || {
            let _ = held_tx.lock().unwrap().send(());
            let _ = wait.lock().unwrap().recv();
        })),
        ..Default::default()
    };
    let e = dhruva_engine::Engine::open_with_hooks(f.cfg(), hooks).unwrap();
    held.recv_timeout(WAIT).expect("the first scan started");
    e.set_chart_sources_for_tests(Some(l.clone()));
    (e, go)
}

/// #102: a new download starts while the first chart scan still runs; it
/// does not sit in Queued until the scan ends. Only its move into the
/// Charts folder waits for the scan.
#[test]
fn new_download_starts_during_first_scan() {
    let f = fx();
    let (s, l, len, _) = kap_fixture(&f);
    let (e, go) = open_scan_held(&f, &l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Downloading", |j| {
        j.phase == JobPhase::Downloading
    });
    assert_eq!(j.phase, JobPhase::Downloading);
    // A job of this run never waits for the scan to start (#105).
    assert!(
        !seen.iter().any(|ev| matches!(ev,
            EngineEvent::Download(j) if j.waiting_for_scan)),
        "{seen:?}"
    );
    // The whole archive comes while the scan is held.
    wait_requests_bytes(&s, len);
    // The move into the Charts folder waits for the first scan.
    assert!(
        wait_job_for(&rx, &mut seen, &id, Duration::from_millis(300), is_done).is_none(),
        "{seen:?}"
    );
    assert_eq!(charts_under(&e, &f.lib, ChartKind::Bsb), 0);
    drop(go);
    wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert!(e.wait_for_first_chart_scan(WAIT));
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap Baltic"), ChartKind::Bsb),
        2
    );
    drop(s);
}

/// Wait until the server has sent `n` bytes.
fn wait_requests_bytes(s: &Server, n: u64) {
    let end = std::time::Instant::now() + WAIT;
    while s.bytes_served() < n {
        assert!(
            std::time::Instant::now() < end,
            "served {} of {n}",
            s.bytes_served()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A job found at open still waits for the first scan before it runs: the
/// scan may delete folders of such a job that open named.
#[test]
fn job_from_open_waits_for_first_scan() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let id = {
        let e = f.open(&l);
        e.set_metered(true);
        let rx = e.subscribe();
        let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
        wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
            matches!(j.phase, JobPhase::Paused(_))
        });
        id
    };
    let (e, go) = open_scan_held(&f, &l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    e.resume_download(&id, false).unwrap();
    assert!(
        wait_job_for(&rx, &mut seen, &id, Duration::from_millis(300), |j| {
            j.phase != JobPhase::Queued
        })
        .is_none(),
        "{seen:?}"
    );
    assert_eq!(job(&e, &id).phase, JobPhase::Queued);
    // It says why it waits: not "in line", for the chart scan (#105).
    assert!(job(&e, &id).waiting_for_scan);
    assert!(
        seen.iter().any(|ev| matches!(ev,
            EngineEvent::Download(j) if j.id == id && j.waiting_for_scan)),
        "{seen:?}"
    );
    drop(go);
    let j = wait_job(&rx, &mut seen, &id, "Downloading", |j| {
        j.phase == JobPhase::Downloading
    });
    assert!(!j.waiting_for_scan);
    let j = wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert!(!j.waiting_for_scan);
    drop(s);
}

// ---- The shown name ----

/// Download the KAP pack with `title`; returns the job as queued and done.
fn download_titled(e: &dhruva_engine::Engine) -> (String, String) {
    let rx = e.subscribe();
    let mut seen = Vec::new();
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    let queued = job(e, &id).name;
    let done = wait_job(&rx, &mut seen, &id, "Done", is_done);
    (queued, done.name)
}

fn titled(l: &SourceList) -> SourceList {
    let mut l = l.clone();
    l.sources[0].packs[0].title = Some("The Baltic Sea".into());
    l
}

#[test]
fn folder_takes_the_packs_title() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let l = titled(&l);
    let e = f.open(&l);
    // The folder on disk is still made from `name`.
    let check = e.check_pack("osm-kap", "baltic-kap").unwrap();
    assert_eq!(check.dest_name, "OpenSeaMap Baltic");
    let (queued, done) = download_titled(&e);
    assert_eq!(queued, "The Baltic Sea");
    assert_eq!(done, "The Baltic Sea");
    let folder = f.lib.join("OpenSeaMap Baltic");
    assert!(folder.join("a.kap").is_file());
    assert_eq!(e.chart_folder_name(&folder), "The Baltic Sea");
    drop(e);
    let e = f.open(&l);
    assert_eq!(e.chart_folder_name(&folder), "The Baltic Sea");
}

#[test]
fn folder_takes_the_packs_name_without_a_title() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let (queued, done) = download_titled(&e);
    assert_eq!(queued, "Baltic");
    assert_eq!(done, "Baltic");
    let folder = f.lib.join("OpenSeaMap Baltic");
    assert_eq!(e.chart_folder_name(&folder), "Baltic");
}

#[test]
fn a_download_keeps_the_name_the_user_gave() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let l = titled(&l);
    let e = f.open(&l);
    let folder = f.lib.join("OpenSeaMap Baltic");
    e.rename_chart_folder(&folder, "Summer cruise").unwrap();
    download_titled(&e);
    assert_eq!(e.chart_folder_name(&folder), "Summer cruise");
}

#[test]
fn a_failed_name_save_does_not_fail_the_download() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let l = titled(&l);
    let e = f.open(&l);
    let db = f.dir.path().join("data").join("dhruva.sqlite");
    rusqlite::Connection::open(db)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse_names BEFORE INSERT ON settings
             WHEN NEW.key = 'chart_folder_names'
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .unwrap();
    download_titled(&e);
    let folder = f.lib.join("OpenSeaMap Baltic");
    assert_eq!(charts_under(&e, &folder, ChartKind::Bsb), 2);
    assert_eq!(e.chart_folder_name(&folder), "OpenSeaMap Baltic");
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}
