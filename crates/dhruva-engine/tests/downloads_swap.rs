// SPDX-License-Identifier: GPL-3.0-or-later
//! Download jobs that replace a pack folder: new editions, the other form
//! of a region, a crash inside the swap, update checks and metered rules.

mod common;
mod dl_support;

use std::fs;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use dhruva_charts::ChartKind;
use dhruva_download::sources::{ArchiveKind, Format, SourceList};
use dhruva_download::test_support::{Server, archives};
use std::sync::atomic::{AtomicUsize, Ordering};

use dhruva_core::LatLon;
use dhruva_engine::downloads::{CommitStep, JobPhase, PauseWhy, StepAction};
use dhruva_engine::{
    AnchorState, Engine, EngineError, EngineEvent, FixSource, OpenHooks, PositionFix,
};
use dl_support::*;

/// The second edition of the KAP bundle: a.kap kept, b.kap dropped, c.kap
/// new, and a file not kept that makes it big enough to stop part way.
fn kap_bundle_v2(dir: &Path) -> Vec<u8> {
    let a = kap_bytes(dir, "a.kap", 70.0);
    let c = kap_bytes(dir, "c.kap", 74.0);
    let filler = archives::random_bytes(5, 20_000);
    archives::seven_z(&[
        ("OSM-Baltic/a.kap", &a),
        ("OSM-Baltic/c.kap", &c),
        ("OSM-Baltic/readme.html", &filler),
    ])
}

/// Both forms of the Baltic region, one source each.
fn both_forms(f: &Fx) -> (Server, SourceList, Vec<u8>) {
    let (kap, _) = kap_bundle(f.dir.path(), ArchiveKind::SevenZ);
    let mbt = mbtiles_bytes(f.dir.path());
    let s = Server::start(vec![("/baltic.7z", kap), ("/baltic.mbtiles", mbt.clone())]);
    let l = list(vec![
        source(
            "osm-kap",
            Format::Kap,
            ArchiveKind::SevenZ,
            &["*.kap", "info.txt"],
            vec![pack("baltic-kap", "Baltic", s.url("/baltic.7z"))],
        ),
        source(
            "osm-mbtiles",
            Format::Mbtiles,
            ArchiveKind::None,
            &["*.mbtiles"],
            vec![pack("baltic-mbtiles", "Baltic", s.url("/baltic.mbtiles"))],
        ),
    ]);
    (s, l, mbt)
}

fn install(e: &Engine, source_id: &str, pack_id: &str) -> String {
    install_with(e, source_id, pack_id, false)
}

/// `install` after the user said yes to "Replace?".
fn install_replacing(e: &Engine, source_id: &str, pack_id: &str) -> String {
    install_with(e, source_id, pack_id, true)
}

fn install_with(e: &Engine, source_id: &str, pack_id: &str, replace: bool) -> String {
    let rx = e.subscribe();
    let id = if replace {
        e.download_pack_replacing(source_id, pack_id, false)
    } else {
        e.download_pack(source_id, pack_id, false)
    }
    .unwrap();
    let j = wait_job(&rx, &mut Vec::new(), &id, "Done or Failed", |j| {
        matches!(j.phase, JobPhase::Done | JobPhase::Failed(_))
    });
    assert_eq!(j.phase, JobPhase::Done, "{j:?}");
    id
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for ent in fs::read_dir(&d).unwrap().flatten() {
            let p = ent.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p.strip_prefix(dir).unwrap().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out
}

/// Open with a hook that "kills" the next commit at `at`: the hook says
/// "reached" and the commit stops there, touching nothing more.
fn open_crashing(f: &Fx, l: &SourceList, at: CommitStep) -> (Engine, Receiver<()>) {
    let (tx, rx) = channel::<()>();
    let tx = Mutex::new(tx);
    let hooks = OpenHooks {
        download_commit_step: Some(Arc::new(move |step| {
            if step == at {
                let _ = tx.lock().unwrap().send(());
                return StepAction::Crash;
            }
            StepAction::Go
        })),
        ..Default::default()
    };
    let e = Engine::open_with_hooks(f.cfg(), hooks).unwrap();
    assert!(e.wait_for_first_chart_scan(WAIT));
    e.set_chart_sources_for_tests(Some(l.clone()));
    (e, rx)
}

const BALTIC: &str = "OpenSeaMap Baltic";
const OLD_FILES: [&str; 4] = [".dhruva-import", "a.kap", "info.txt", "sub/b.kap"];
const NEW_FILES: [&str; 3] = [".dhruva-import", "a.kap", "c.kap"];

/// Install the first edition, then put the second on the server.
fn first_then_second(f: &Fx) -> (Server, SourceList) {
    let (s, l, _, _) = kap_fixture(f);
    {
        let e = f.open(&l);
        install(&e, "osm-kap", "baltic-kap");
    }
    s.replace_file("/baltic.7z", kap_bundle_v2(f.dir.path()));
    (s, l)
}

#[test]
fn new_edition_swaps() {
    let f = fx();
    let (s, l) = first_then_second(&f);
    let e = f.open(&l);
    let folder = f.lib.join(BALTIC);
    let old_etag = record(&folder)["etag"].clone();
    assert_eq!(files_in(&folder), OLD_FILES);
    let c = e.check_pack("osm-kap", "baltic-kap").unwrap();
    assert_eq!(c.replaces.as_deref(), Some(BALTIC));
    install(&e, "osm-kap", "baltic-kap");
    // All new: the file the new edition dropped is gone.
    assert_eq!(files_in(&folder), NEW_FILES);
    assert_ne!(record(&folder)["etag"], old_etag);
    assert_eq!(charts_under(&e, &folder, ChartKind::Bsb), 2);
    assert!(
        e.charts().iter().all(|c| !c.path.ends_with("sub/b.kap")),
        "{:?}",
        e.charts()
    );
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert_eq!(e.installed_packs().len(), 1);
    drop(s);
}

#[test]
fn other_form_replaces_folder() {
    let f = fx();
    let (_s, l, _) = both_forms(&f);
    let e = f.open(&l);
    install(&e, "osm-mbtiles", "baltic-mbtiles");
    let folder = f.lib.join(BALTIC);
    assert_eq!(
        files_in(&folder),
        [".dhruva-import", "baltic-mbtiles.mbtiles"]
    );
    // Without the user's yes to "Replace?" it is refused (#99).
    match e.download_pack("osm-kap", "baltic-kap", false) {
        Err(EngineError::ReplaceNeeded(name)) => assert_eq!(name, BALTIC),
        other => panic!("{other:?}"),
    }
    assert_eq!(e.downloads().len(), 1, "no job queued");
    install_replacing(&e, "osm-kap", "baltic-kap");
    assert_eq!(files_in(&folder), OLD_FILES);
    assert_eq!(charts_under(&e, &folder, ChartKind::MbTiles), 0);
    assert_eq!(charts_under(&e, &folder, ChartKind::Bsb), 2);
    let installed = e.installed_packs();
    assert_eq!(installed.len(), 1, "{installed:?}");
    assert_eq!(installed[0].pack_id, "baltic-kap");
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn other_form_queued_while_the_first_is_listed_is_refused() {
    // Two forms of one region go into one folder. While the first is in
    // Downloads, the second is refused: it would replace the first
    // without a "Replace?" (#99).
    let f = fx();
    let (s, l, _) = both_forms(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    let want = format!(
        "The other form of {BALTIC} is already in Downloads. Wait until it \
         is done, or cancel it first."
    );
    let refused = |e: &Engine| match e.download_pack("osm-mbtiles", "baltic-mbtiles", false) {
        Err(EngineError::Busy(m)) => assert_eq!(m, want),
        other => panic!("{other:?}"),
    };

    // While the first downloads.
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "progress", |j| {
        j.phase == JobPhase::Downloading && j.done_bytes > 0
    });
    let before = s.requests();
    refused(&e);
    assert_eq!(s.requests(), before, "refused before any server call");
    assert_eq!(e.downloads().len(), 1);

    // While the first is paused.
    e.pause_download(&id).unwrap();
    s.release();
    wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    refused(&e);

    // Once it is done, the other form may replace it (the app asks first).
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut seen, &id, "Done", |j| j.phase == JobPhase::Done);
    let folder = f.lib.join(BALTIC);
    assert_eq!(files_in(&folder), OLD_FILES);
    // The screen's size check was made before the folder existed: a
    // retry without a yes is refused, never a silent replace.
    match e.download_pack("osm-mbtiles", "baltic-mbtiles", false) {
        Err(EngineError::ReplaceNeeded(name)) => assert_eq!(name, BALTIC),
        other => panic!("{other:?}"),
    }
    assert_eq!(files_in(&folder), OLD_FILES);
    let c = e.check_pack("osm-mbtiles", "baltic-mbtiles").unwrap();
    assert_eq!(c.replaces.as_deref(), Some(BALTIC));
    install_replacing(&e, "osm-mbtiles", "baltic-mbtiles");
    assert_eq!(
        files_in(&folder),
        [".dhruva-import", "baltic-mbtiles.mbtiles"]
    );
}

#[test]
fn failed_form_tried_again_while_the_other_is_listed_is_refused() {
    // A failed job is not listed, so the other form may be queued; trying
    // the failed one again then would replace it with no "Replace?" (#99).
    let f = fx();
    let (s, l, _) = both_forms(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.cut_plain_get_after(2000);
    let a = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &a, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    s.status("/baltic.7z", 500);
    e.resume_download(&a, false).unwrap();
    wait_job(&rx, &mut seen, &a, "Failed", |j| {
        matches!(j.phase, JobPhase::Failed(_))
    });
    s.hold_plain_get_after(3000);
    let b = e
        .download_pack("osm-mbtiles", "baltic-mbtiles", false)
        .unwrap();
    match e.resume_download(&a, false) {
        Err(EngineError::Busy(m)) => assert!(m.starts_with("The other form of"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(job(&e, &a).phase, JobPhase::Failed(_)));
    s.release();
    wait_job(&rx, &mut seen, &b, "Done", |j| j.phase == JobPhase::Done);
    let folder = f.lib.join(BALTIC);
    let mbt = [".dhruva-import", "baltic-mbtiles.mbtiles"];
    assert_eq!(files_in(&folder), mbt);

    // "Download again" on the failed form now would replace the other
    // form's folder: refused without a yes, kept failed.
    match e.resume_download(&a, false) {
        Err(EngineError::ReplaceNeeded(name)) => assert_eq!(name, BALTIC),
        other => panic!("{other:?}"),
    }
    assert!(matches!(job(&e, &a).phase, JobPhase::Failed(_)));
    assert_eq!(files_in(&folder), mbt);
    // With the yes it is taken (here the server still fails it).
    e.resume_download_replacing(&a, false).unwrap();
    assert_ne!(job(&e, &a).phase, JobPhase::Done);
    wait_job(&rx, &mut seen, &a, "Failed again", |j| {
        matches!(j.phase, JobPhase::Failed(_))
    });
    assert_eq!(files_in(&folder), mbt);
}

#[test]
fn replace_yes_holds_for_the_job_through_a_pause() {
    let f = fx();
    let (s, l, _) = both_forms(&f);
    let e = f.open(&l);
    install(&e, "osm-mbtiles", "baltic-mbtiles");
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.cut_plain_get_after(2000);
    let id = e
        .download_pack_replacing("osm-kap", "baltic-kap", false)
        .unwrap();
    wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    // The yes was given when it was queued: Resume does not ask again.
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut seen, &id, "Done", |j| j.phase == JobPhase::Done);
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
}

#[test]
fn folder_not_made_by_a_download_is_kept() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let mine = f.lib.join(BALTIC);
    fs::create_dir_all(&mine).unwrap();
    fs::write(mine.join("my.kap"), b"mine").unwrap();
    let e = f.open(&l);
    let want = format!("A folder named \"{BALTIC}\" is already in the Charts folder.");
    // Refused before anything is downloaded.
    match e.download_pack("osm-kap", "baltic-kap", false) {
        Err(EngineError::InvalidInput(m)) => assert_eq!(m, want),
        other => panic!("{other:?}"),
    }
    assert!(e.downloads().is_empty());
    assert_eq!(files_in(&mine), ["my.kap"]);

    // Made while the pack downloads: the commit refuses it.
    fs::remove_dir_all(&mine).unwrap();
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "progress", |j| {
        j.phase == JobPhase::Downloading && j.done_bytes > 0
    });
    fs::create_dir_all(&mine).unwrap();
    fs::write(mine.join("my.kap"), b"mine").unwrap();
    s.release();
    let j = wait_job(&rx, &mut seen, &id, "Failed", |j| {
        matches!(j.phase, JobPhase::Failed(_) | JobPhase::Done)
    });
    assert_eq!(
        j.phase,
        JobPhase::Failed("Could not save the charts. Try again.".into())
    );
    assert_eq!(j.failed_detail, Some(want));
    assert_eq!(files_in(&mine), ["my.kap"]);
    assert!(!f.lib.join(format!(".importing-{id}")).exists());
}

/// Install the KAP form, then download the MBTiles form and kill it at
/// `at`. Returns the job id; the engine is closed.
fn other_form_killed_at(f: &Fx, l: &SourceList, at: CommitStep) -> String {
    {
        let e = f.open(l);
        install(&e, "osm-kap", "baltic-kap");
    }
    let (e, reached) = open_crashing(f, l, at);
    let id = e
        .download_pack_replacing("osm-mbtiles", "baltic-mbtiles", false)
        .unwrap();
    reached
        .recv_timeout(WAIT)
        .expect("the commit never got there");
    id
}

#[test]
fn other_form_swap_killed_midway_recovers() {
    // Killed after the KAP folder moved aside: KAP comes back, the
    // MBTiles file goes back to its job, and Resume needs no download.
    let f = fx();
    let (s, l, mbt) = both_forms(&f);
    let id = other_form_killed_at(&f, &l, CommitStep::OldMoved);
    let e = f.open(&l);
    let folder = f.lib.join(BALTIC);
    assert_eq!(files_in(&folder), OLD_FILES);
    assert_eq!(
        job(&e, &id).phase,
        JobPhase::Failed("Stopped while replacing; your old charts are back".into())
    );
    let part = f.lib.join(format!(".download-{id}/pack.part"));
    assert_eq!(fs::metadata(&part).unwrap().len(), mbt.len() as u64);
    let served = s.bytes_served();
    let rx = e.subscribe();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    assert_eq!(s.bytes_served(), served);
    assert_eq!(
        files_in(&folder),
        [".dhruva-import", "baltic-mbtiles.mbtiles"]
    );
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    drop(e);

    // Killed after the MBTiles folder moved in: MBTiles only.
    let f = fx();
    let (_s, l, _) = both_forms(&f);
    let id = other_form_killed_at(&f, &l, CommitStep::NewMoved);
    let e = f.open(&l);
    assert_eq!(job(&e, &id).phase, JobPhase::Done);
    assert_eq!(
        files_in(&f.lib.join(BALTIC)),
        [".dhruva-import", "baltic-mbtiles.mbtiles"]
    );
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

/// Run the update of `first_then_second` and kill it at `at`. Returns the
/// job id; the engine is closed.
fn update_killed_at(f: &Fx, l: &SourceList, at: CommitStep) -> String {
    let (e, reached) = open_crashing(f, l, at);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    reached
        .recv_timeout(WAIT)
        .expect("the commit never got there");
    id
}

#[test]
fn swap_killed_midway_recovers() {
    // Killed after the old edition moved aside: the old one comes back.
    let f = fx();
    let (_s, l) = first_then_second(&f);
    let id = update_killed_at(&f, &l, CommitStep::OldMoved);
    assert!(f.lib.join(format!(".replaced-{id}")).is_dir());
    assert!(!f.lib.join(BALTIC).exists());
    let e = f.open(&l);
    let folder = f.lib.join(BALTIC);
    assert_eq!(files_in(&folder), OLD_FILES);
    assert_eq!(charts_under(&e, &folder, ChartKind::Bsb), 2);
    assert_eq!(
        job(&e, &id).phase,
        JobPhase::Failed("Stopped while replacing; your old charts are back".into())
    );
    assert!(
        f.work_dirs().iter().all(|d| !d.starts_with(".replaced-")),
        "{:?}",
        f.work_dirs()
    );
    // Trying again installs the new edition.
    let rx = e.subscribe();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    assert_eq!(files_in(&folder), NEW_FILES);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());

    // Killed after the new edition moved in: the new one stays.
    let f = fx();
    let (_s, l) = first_then_second(&f);
    let id = update_killed_at(&f, &l, CommitStep::NewMoved);
    assert!(f.lib.join(format!(".replaced-{id}")).is_dir());
    let e = f.open(&l);
    let folder = f.lib.join(BALTIC);
    assert_eq!(files_in(&folder), NEW_FILES);
    assert_eq!(job(&e, &id).phase, JobPhase::Done);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert_eq!(charts_under(&e, &folder, ChartKind::Bsb), 2);
}

#[test]
fn swap_killed_before_any_rename_keeps_old_and_resumes() {
    let f = fx();
    let (s, l) = first_then_second(&f);
    let id = update_killed_at(&f, &l, CommitStep::Saved);
    let e = f.open(&l);
    let folder = f.lib.join(BALTIC);
    assert_eq!(files_in(&folder), OLD_FILES);
    assert_eq!(job(&e, &id).phase, JobPhase::Paused(PauseWhy::Restarted));
    // The finished archive is kept: Resume does not download again, so
    // it is allowed on mobile data even for an update.
    let served = s.bytes_served();
    let rx = e.subscribe();
    e.set_metered(true);
    e.resume_download(&id, true).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    assert_eq!(s.bytes_served(), served);
    assert_eq!(files_in(&folder), NEW_FILES);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn mbtiles_killed_after_moving_part_keeps_file() {
    let f = fx();
    let (s, l, mbt) = both_forms(&f);
    let id = {
        let (e, reached) = open_crashing(&f, &l, CommitStep::PartMoved);
        let id = e
            .download_pack("osm-mbtiles", "baltic-mbtiles", false)
            .unwrap();
        reached.recv_timeout(WAIT).unwrap();
        id
    };
    let e = f.open(&l);
    let j = job(&e, &id);
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Restarted));
    assert_eq!(j.done_bytes, mbt.len() as u64);
    let served = s.bytes_served();
    let rx = e.subscribe();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    assert_eq!(s.bytes_served(), served, "nothing downloaded again");
    assert_eq!(
        fs::read(f.lib.join(BALTIC).join("baltic-mbtiles.mbtiles")).unwrap(),
        mbt
    );
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn first_install_killed_after_rename_is_done() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let id = {
        let (e, reached) = open_crashing(&f, &l, CommitStep::NewMoved);
        let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
        reached.recv_timeout(WAIT).unwrap();
        id
    };
    let e = f.open(&l);
    assert_eq!(job(&e, &id).phase, JobPhase::Done);
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn check_updates_detects_change() {
    let f = fx();
    let (s, l, len, _) = kap_fixture(&f);
    let e = f.open(&l);
    assert!(e.check_updates().unwrap().is_empty());
    install(&e, "osm-kap", "baltic-kap");
    let u = e.check_updates().unwrap();
    assert_eq!(u.len(), 1, "{u:?}");
    assert!(!u[0].newer);
    assert_eq!(u[0].length, len);
    assert_eq!(u[0].pack.pack_id, "baltic-kap");
    let v2 = kap_bundle_v2(f.dir.path());
    let v2_len = v2.len() as u64;
    s.replace_file("/baltic.7z", v2);
    let u = e.check_updates().unwrap();
    assert!(u[0].newer);
    assert_eq!(u[0].length, v2_len);
    assert_eq!(u[0].pack.folder, f.lib.join(BALTIC));
    assert_eq!(u[0].error, None);
    // A server that stops answering is said so, not "No internet" (#100).
    s.stall_next(None);
    let u = e.check_updates().unwrap();
    s.release();
    assert_eq!(
        u[0].error.as_deref(),
        Some("The server stopped responding. Try again.")
    );
}

#[test]
fn check_updates_reports_each_pack() {
    let f = fx();
    let (s, l, _) = both_forms(&f);
    // Two packs in two folders: rename the KAP one after it is in.
    let e = f.open(&l);
    install(&e, "osm-kap", "baltic-kap");
    fs::rename(f.lib.join(BALTIC), f.lib.join("Baltic KAP")).unwrap();
    install(&e, "osm-mbtiles", "baltic-mbtiles");
    // One server error does not hide the other pack.
    s.status("/baltic.7z", 404);
    let u = e.check_updates().unwrap();
    assert_eq!(u.len(), 2, "{u:?}");
    let kap = u.iter().find(|u| u.pack.pack_id == "baltic-kap").unwrap();
    let mbt = u
        .iter()
        .find(|u| u.pack.pack_id == "baltic-mbtiles")
        .unwrap();
    assert!(kap.error.is_some(), "{kap:?}");
    assert!(!kap.newer);
    assert_eq!(mbt.error, None);
    assert!(!mbt.newer);
    // A pack no longer in the list is named, not dropped.
    let mut l2 = l.clone();
    l2.sources.retain(|s| s.id != "osm-kap");
    e.set_chart_sources_for_tests(Some(l2));
    let u = e.check_updates().unwrap();
    let kap = u.iter().find(|u| u.pack.pack_id == "baltic-kap").unwrap();
    assert_eq!(kap.error.as_deref(), Some("Not listed"));
}

#[test]
fn metered_update_refused() {
    let f = fx();
    let (_s, l) = first_then_second(&f);
    let e = f.open(&l);
    assert!(matches!(
        e.download_pack("osm-kap", "baltic-kap", true),
        Err(EngineError::MeteredUpdate)
    ));
    // Told by the app the network is metered: refused as well.
    e.set_metered(true);
    assert!(matches!(
        e.download_pack("osm-kap", "baltic-kap", false),
        Err(EngineError::MeteredUpdate)
    ));
    assert!(e.downloads().is_empty());
    e.set_metered(false);
    let id = install(&e, "osm-kap", "baltic-kap");
    // A job says whether it is an update.
    assert!(job(&e, &id).is_update);
    assert_eq!(files_in(&f.lib.join(BALTIC)), NEW_FILES);
}

#[test]
fn metered_first_download_allowed() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    e.set_metered(true);
    let rx = e.subscribe();
    let id = e.download_pack("osm-kap", "baltic-kap", true).unwrap();
    assert!(!job(&e, &id).is_update, "a first download is no update");
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
}

#[test]
fn metered_consent_ends_at_pause() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    e.set_metered(true);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.cut_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", true).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::NoInternet));
    // Resumed without consent on mobile data: it waits for Wi-Fi.
    e.resume_download(&id, false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Metered));
    e.resume_download(&id, true).unwrap();
    wait_job(&rx, &mut seen, &id, "Done", is_done);
}

/// An update whose move in fails, and whose old edition then cannot be
/// put back either: the old edition waits at `.replaced-<id>`.
fn update_failed_both_renames(f: &Fx, l: &SourceList) -> (Engine, String) {
    update_failed_both_renames_with(f, l, OpenHooks::default())
}

fn update_failed_both_renames_with(f: &Fx, l: &SourceList, hooks: OpenHooks) -> (Engine, String) {
    let fails = Arc::new(AtomicUsize::new(0));
    let n = fails.clone();
    let hooks = OpenHooks {
        download_commit_step: Some(Arc::new(move |step| match step {
            CommitStep::MoveNew | CommitStep::RestoreOld if n.load(Ordering::SeqCst) < 2 => {
                n.fetch_add(1, Ordering::SeqCst);
                StepAction::Fail
            }
            _ => StepAction::Go,
        })),
        ..hooks
    };
    let e = Engine::open_with_hooks(f.cfg(), hooks).unwrap();
    assert!(e.wait_for_first_chart_scan(WAIT));
    e.set_chart_sources_for_tests(Some(l.clone()));
    let rx = e.subscribe();
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    let j = wait_job(&rx, &mut Vec::new(), &id, "Failed", |j| {
        matches!(j.phase, JobPhase::Failed(_) | JobPhase::Done)
    });
    assert!(
        matches!(&j.phase, JobPhase::Failed(m) if m == "Could not save the charts. Try again."),
        "{j:?}"
    );
    assert_eq!(fails.load(Ordering::SeqCst), 2);
    assert!(!f.lib.join(BALTIC).exists());
    assert_eq!(files_in(&f.lib.join(format!(".replaced-{id}"))), OLD_FILES);
    (e, id)
}

#[test]
fn failed_swap_puts_old_edition_back_in_session() {
    // Discard puts the old edition back.
    let f = fx();
    let (_s, l) = first_then_second(&f);
    let (e, id) = update_failed_both_renames(&f, &l);
    // A scan while the old edition is aside drops its charts.
    e.set_chart_dirs(Vec::new());
    assert_eq!(charts_under(&e, &f.lib.join(BALTIC), ChartKind::Bsb), 0);
    e.cancel_download(&id).unwrap();
    e.wait_for_download_discards_for_tests();
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
    assert_old_charts_listed(&e, &f);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    drop(e);

    // Trying again puts it back first, then swaps.
    let f = fx();
    let (_s, l) = first_then_second(&f);
    let (e, id) = update_failed_both_renames(&f, &l);
    let rx = e.subscribe();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    assert_eq!(files_in(&f.lib.join(BALTIC)), NEW_FILES);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

/// The old edition's charts are in the catalog again.
fn assert_old_charts_listed(e: &Engine, f: &Fx) {
    let folder = f.lib.join(BALTIC);
    assert_eq!(charts_under(e, &folder, ChartKind::Bsb), 2);
    assert!(
        e.charts()
            .iter()
            .any(|c| c.path == folder.join("sub/b.kap")),
        "{:?}",
        e.charts()
    );
}

/// Hooks that hold each discard until `go` is sent or dropped; `held`
/// says a discard reached the hold.
fn discard_hold() -> (OpenHooks, Receiver<()>, std::sync::mpsc::Sender<()>) {
    let (go, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let (held_tx, held) = channel::<()>();
    let held_tx = Mutex::new(held_tx);
    let hooks = OpenHooks {
        before_download_discard: Some(Arc::new(move || {
            let _ = held_tx.lock().unwrap().send(());
            // Bounded: a cancel that waited for this would fail, not hang.
            let _ = wait.lock().unwrap().recv_timeout(WAIT);
        })),
        ..Default::default()
    };
    (hooks, held, go)
}

#[test]
fn discard_after_a_newer_install_deletes_the_old_edition() {
    let f = fx();
    let (_s, l) = first_then_second(&f);
    let (hooks, held, go) = discard_hold();
    let (e, id) = update_failed_both_renames_with(&f, &l, hooks);
    // A second download of the same pack installs (the folder was free).
    install(&e, "osm-kap", "baltic-kap");
    let replaced = f.lib.join(format!(".replaced-{id}"));
    let trash = f.lib.join(format!(".download-{id}.gone"));
    e.cancel_download(&id).unwrap();
    held.recv_timeout(WAIT).expect("the discard started");
    assert!(replaced.is_dir());
    assert!(trash.is_dir());
    drop(go);
    e.wait_for_download_discards_for_tests();
    // The old edition is superseded: gone, and the newer install stays.
    assert!(!replaced.exists());
    assert!(!trash.exists());
    assert_eq!(files_in(&f.lib.join(BALTIC)), NEW_FILES);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn discard_moves_folders_off_the_calling_thread() {
    let f = fx();
    let (_s, l) = first_then_second(&f);
    let (hooks, held, go) = discard_hold();
    let (e, id) = update_failed_both_renames_with(&f, &l, hooks);
    e.set_chart_dirs(Vec::new());
    assert_eq!(charts_under(&e, &f.lib.join(BALTIC), ChartKind::Bsb), 0);
    let replaced = f.lib.join(format!(".replaced-{id}"));
    let job_dir = f.lib.join(format!(".download-{id}"));
    let trash = f.lib.join(format!(".download-{id}.gone"));
    let staging = f.lib.join(format!(".importing-{id}"));
    fs::create_dir_all(staging.join("x")).unwrap();
    // Returns at once; the folders are dealt with on another thread.
    e.cancel_download(&id).unwrap();
    assert!(e.downloads().iter().all(|j| j.id != id));
    held.recv_timeout(WAIT).expect("the discard started");
    // Held: only the job folder was renamed, so no start shows it again.
    assert!(replaced.is_dir());
    assert!(staging.is_dir());
    assert!(trash.join("job.json").is_file());
    assert!(!job_dir.exists());
    assert!(!f.lib.join(BALTIC).exists());
    assert!(e.charts().iter().all(|c| !c.path.starts_with(&trash)));
    drop(go);
    e.wait_for_download_discards_for_tests();
    assert!(!replaced.exists());
    assert!(!staging.exists());
    assert!(!trash.exists());
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
    assert_old_charts_listed(&e, &f);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn discard_stopped_by_a_kill_finishes_at_start() {
    let f = fx();
    let (_s, l) = first_then_second(&f);
    let id = {
        let (_e, id) = update_failed_both_renames(&f, &l);
        id
    };
    // As a kill right after Discard's rename would leave it.
    let trash = f.lib.join(format!(".download-{id}.gone"));
    fs::rename(f.lib.join(format!(".download-{id}")), &trash).unwrap();
    let e = f.open(&l);
    // The job is not shown again; the old edition is back.
    assert!(e.downloads().is_empty(), "{:?}", e.downloads());
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
    assert!(!trash.exists(), "deleted by the first scan");
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert_eq!(charts_under(&e, &f.lib.join(BALTIC), ChartKind::Bsb), 2);
}

#[test]
fn recovery_deletes_old_edition_on_the_scan_thread() {
    let f = fx();
    let (_s, l) = first_then_second(&f);
    let id = update_killed_at(&f, &l, CommitStep::NewMoved);
    let replaced = f.lib.join(format!(".replaced-{id}"));
    let job_dir = f.lib.join(format!(".download-{id}"));
    // A big old edition.
    fs::write(replaced.join("big.bin"), vec![7u8; 8 << 20]).unwrap();

    let (go, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let (held_tx, held) = channel::<()>();
    let held_tx = Mutex::new(held_tx);
    let hooks = OpenHooks {
        before_chart_scan: Some(Arc::new(move || {
            let _ = held_tx.lock().unwrap().send(());
            let _ = wait.lock().unwrap().recv();
        })),
        ..Default::default()
    };
    let e = Engine::open_with_hooks(f.cfg(), hooks).unwrap();
    held.recv_timeout(WAIT).expect("the first scan started");
    // `open` only renamed and listed: nothing deleted yet.
    assert_eq!(job(&e, &id).phase, JobPhase::Done);
    assert!(replaced.join("big.bin").is_file());
    assert!(job_dir.is_dir());
    assert_eq!(files_in(&f.lib.join(BALTIC)), NEW_FILES);
    // The anchor alarm works while the scan is held.
    e.set_boat_gps(true).unwrap();
    e.push_fix(PositionFix {
        pos: LatLon {
            lat: 15.5,
            lon: 73.5,
        },
        sog_kn: Some(0.0),
        cog_deg: None,
        accuracy_m: Some(5.0),
        time: f.clock.now(),
        source: FixSource::Device,
    });
    e.arm_anchor(None, 30.0).unwrap();
    f.clock.advance(120);
    e.tick();
    assert!(
        matches!(e.anchor_state(), AnchorState::GpsLost { .. }),
        "{:?}",
        e.anchor_state()
    );
    drop(go);
    assert!(e.wait_for_first_chart_scan(WAIT));
    assert!(!replaced.exists());
    assert!(!job_dir.exists());
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn metered_change_pauses_job() {
    // A first download pauses, and Resume on mobile data carries on.
    let f = fx();
    let (s, l, len, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "progress", |j| {
        j.phase == JobPhase::Downloading && j.done_bytes > 0
    });
    e.set_metered(true);
    s.release();
    let j = wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Metered));
    e.resume_download(&id, true).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert_eq!(j.done_bytes, len);
    drop(e);

    // An update pauses too, and stays refused on mobile data.
    let f = fx();
    let (s, l) = first_then_second(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "progress", |j| {
        j.phase == JobPhase::Downloading && j.done_bytes > 0
    });
    e.set_metered(true);
    s.release();
    let j = wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Metered));
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
    drop(e);

    // An update with bytes still to fetch stays refused on mobile data.
    let f = fx();
    let (s, l) = first_then_second(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.cut_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    assert_eq!(j.done_bytes, 2000);
    e.set_metered(true);
    for agreed in [true, false] {
        assert!(matches!(
            e.resume_download(&id, agreed),
            Err(EngineError::MeteredUpdate)
        ));
    }
    assert_eq!(job(&e, &id).phase, JobPhase::Paused(PauseWhy::NoInternet));
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
    // Back on Wi-Fi it finishes.
    e.set_metered(false);
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert_eq!(files_in(&f.lib.join(BALTIC)), NEW_FILES);
}

/// An update paused part way (2000 bytes), with the old edition aside at
/// `.replaced-<id>` as an earlier failed try can leave it, and the
/// catalog rescanned without it. Then Resume, with the server holding the
/// download after a few more bytes; returns once the job reports them.
fn retry_with_old_aside(f: &Fx, foreign: bool) -> (Server, Engine, String, Receiver<EngineEvent>) {
    let (s, l) = first_then_second(f);
    let e = f.open(&l);
    let rx = e.subscribe();
    s.cut_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    fs::rename(f.lib.join(BALTIC), f.lib.join(format!(".replaced-{id}"))).unwrap();
    if foreign {
        // A folder no download made took the pack's name meanwhile.
        fs::create_dir(f.lib.join(BALTIC)).unwrap();
        fs::write(f.lib.join(BALTIC).join("mine.txt"), b"mine").unwrap();
    }
    e.set_chart_dirs(Vec::new());
    assert_eq!(charts_under(&e, &f.lib.join(BALTIC), ChartKind::Bsb), 0);
    s.stall_next(Some(1000));
    e.resume_download(&id, false).unwrap();
    // Progress events are spaced out: read the job instead (bounded).
    let end = std::time::Instant::now() + WAIT;
    while job(&e, &id).done_bytes <= 2000 {
        assert!(std::time::Instant::now() < end, "{:?}", job(&e, &id));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    (s, e, id, rx)
}

#[test]
fn old_edition_is_back_while_the_retry_downloads() {
    let f = fx();
    let (s, e, id, rx) = retry_with_old_aside(&f, false);
    // Back in place, and in the catalog, while the new edition downloads.
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
    assert!(!f.lib.join(format!(".replaced-{id}")).exists());
    assert_old_charts_listed(&e, &f);
    s.release();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    assert_eq!(files_in(&f.lib.join(BALTIC)), NEW_FILES);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn cancel_during_a_retry_keeps_the_old_edition() {
    let f = fx();
    let (s, e, id, rx) = retry_with_old_aside(&f, false);
    e.cancel_download(&id).unwrap();
    s.release();
    let j = wait_job(&rx, &mut Vec::new(), &id, "Failed", |j| {
        matches!(j.phase, JobPhase::Failed(_))
    });
    assert_eq!(j.phase, JobPhase::Failed("Cancelled".into()));
    assert!(!j.kept_after_cancel, "a dropped job is not kept");
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
    assert_old_charts_listed(&e, &f);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert!(e.downloads().is_empty());
}

#[test]
fn cancel_keeps_the_job_while_the_old_edition_cannot_go_back() {
    let f = fx();
    let (s, e, id, rx) = retry_with_old_aside(&f, true);
    e.cancel_download(&id).unwrap();
    s.release();
    let j = wait_job(&rx, &mut Vec::new(), &id, "Failed", |j| {
        matches!(j.phase, JobPhase::Failed(_))
    });
    assert!(
        matches!(&j.phase, JobPhase::Failed(m) if m.starts_with("Cancelled, but the old charts")),
        "{j:?}"
    );
    // Nothing is lost: the old edition and the job's record stay.
    assert_eq!(files_in(&f.lib.join(format!(".replaced-{id}"))), OLD_FILES);
    assert!(f.lib.join(format!(".download-{id}/job.json")).is_file());
    assert_eq!(files_in(&f.lib.join(BALTIC)), ["mine.txt"]);
    // The app tells this from a dropped job by the flag, not the text.
    assert!(j.kept_after_cancel, "{j:?}");
    let listed = e.downloads().into_iter().find(|j| j.id == id).unwrap();
    assert!(listed.kept_after_cancel, "{listed:?}");
    // Discarding it then drops it: that answer is not "kept".
    e.cancel_download(&id).unwrap();
    let gone = wait_job(&rx, &mut Vec::new(), &id, "dropped", |j| {
        j.phase == JobPhase::Failed("Cancelled".into())
    });
    assert!(!gone.kept_after_cancel, "{gone:?}");
    assert!(e.downloads().iter().all(|j| j.id != id));
}

/// #121: "Wait for Wi-Fi" holds that download only, and does not tell the
/// engine the network is metered. On a Linux network of unknown type the
/// flag then stays off: an update the user asks for still runs, and the
/// held job waits for Resume (no network change ever releases it).
#[test]
fn wait_for_wifi_holds_only_that_job() {
    let f = fx();
    let (s, mut l) = first_then_second(&f);
    let (north, _) = kap_bundle(f.dir.path(), ArchiveKind::SevenZ);
    s.replace_file("/north.7z", north);
    l.sources[0]
        .packs
        .push(pack("north-kap", "North", s.url("/north.7z")));
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    let held = e
        .download_pack_on_wifi("osm-kap", "north-kap", false)
        .unwrap();
    assert_eq!(job(&e, &held).phase, JobPhase::Paused(PauseWhy::Metered));
    // "Update anyway" is not refused as a metered update.
    install(&e, "osm-kap", "baltic-kap");
    assert_eq!(files_in(&f.lib.join(BALTIC)), NEW_FILES);
    // The held job did not run, and a reading of "not metered" does not
    // start it.
    e.set_metered(false);
    assert!(
        wait_job_for(
            &rx,
            &mut seen,
            &held,
            std::time::Duration::from_millis(300),
            |j| { j.phase != JobPhase::Paused(PauseWhy::Metered) }
        )
        .is_none(),
        "{seen:?}"
    );
    assert!(!f.lib.join("OpenSeaMap North").exists());
    // Resume runs it.
    e.resume_download(&held, false).unwrap();
    wait_job(&rx, &mut seen, &held, "Done", is_done);
    assert!(f.lib.join("OpenSeaMap North").exists());
}

/// A held job is still held after a restart, and an update of an installed
/// pack asked to wait for Wi-Fi is refused while the network is metered,
/// as any update is.
#[test]
fn wait_for_wifi_survives_a_restart_and_keeps_the_update_rule() {
    let f = fx();
    let (s, l) = first_then_second(&f);
    let id = {
        let e = f.open(&l);
        e.set_metered(true);
        assert!(matches!(
            e.download_pack_on_wifi("osm-kap", "baltic-kap", false),
            Err(EngineError::MeteredUpdate)
        ));
        e.set_metered(false);
        e.download_pack_on_wifi("osm-kap", "baltic-kap", false)
            .unwrap()
    };
    let served = s.bytes_served();
    let e = f.open(&l);
    assert_eq!(job(&e, &id).phase, JobPhase::Paused(PauseWhy::Metered));
    assert_eq!(s.bytes_served(), served);
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
}
