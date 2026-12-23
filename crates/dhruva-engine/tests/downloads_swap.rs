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
use dhruva_engine::downloads::{CommitStep, JobPhase, PauseWhy};
use dhruva_engine::{Engine, EngineError, OpenHooks};
use dl_support::*;

/// The second edition of the KAP bundle: a.kap kept, b.kap dropped, c.kap
/// new.
fn kap_bundle_v2(dir: &Path) -> Vec<u8> {
    let a = kap_bytes(dir, "a.kap", 70.0);
    let c = kap_bytes(dir, "c.kap", 74.0);
    archives::seven_z(&[("OSM-Baltic/a.kap", &a), ("OSM-Baltic/c.kap", &c)])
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
    let rx = e.subscribe();
    let id = e.download_pack(source_id, pack_id, false).unwrap();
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
                return true;
            }
            false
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
    install(&e, "osm-kap", "baltic-kap");
    assert_eq!(files_in(&folder), OLD_FILES);
    assert_eq!(charts_under(&e, &folder, ChartKind::MbTiles), 0);
    assert_eq!(charts_under(&e, &folder, ChartKind::Bsb), 2);
    let installed = e.installed_packs();
    assert_eq!(installed.len(), 1, "{installed:?}");
    assert_eq!(installed[0].pack_id, "baltic-kap");
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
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
    assert_eq!(j.phase, JobPhase::Failed(want));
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
        .download_pack("osm-mbtiles", "baltic-mbtiles", false)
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
    // The finished archive is kept: Resume does not download again.
    let served = s.bytes_served();
    let rx = e.subscribe();
    e.resume_download(&id, false).unwrap();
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
    install(&e, "osm-kap", "baltic-kap");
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
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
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
    assert!(matches!(
        e.resume_download(&id, true),
        Err(EngineError::MeteredUpdate)
    ));
    assert_eq!(job(&e, &id).phase, JobPhase::Paused(PauseWhy::Metered));
    assert_eq!(files_in(&f.lib.join(BALTIC)), OLD_FILES);
    // Back on Wi-Fi it finishes.
    e.set_metered(false);
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert_eq!(files_in(&f.lib.join(BALTIC)), NEW_FILES);
}
