// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine runs chart imports as jobs that outlive it: start, drive,
//! finish, stop, resume, discard.

mod common;

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{FakeClock, config, drain, open};
use dhruva_core::Bounds;
use dhruva_engine::import::{ImportPlan, SourceEntry};
use dhruva_engine::import_job::{self, JobEnd};
use dhruva_engine::{Engine, EngineConfig, EngineError, EngineEvent, ImportReport};
use tempfile::TempDir;

const SRC: &str = "content://tree/charts";
const WAIT: Duration = Duration::from_secs(10);

fn kap(path: &Path, west: f64) {
    let b = Bounds {
        north: 16.0,
        south: 15.0,
        west,
        east: west + 1.0,
    };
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

struct Fx {
    dir: TempDir,
    clock: FakeClock,
    lib: PathBuf,
}

fn fx() -> Fx {
    let dir = TempDir::new().unwrap();
    let lib = dir.path().join("lib");
    Fx {
        dir,
        clock: FakeClock::new(),
        lib,
    }
}

impl Fx {
    fn cfg(&self) -> EngineConfig {
        let mut c = config(self.dir.path(), &self.clock);
        c.library_dirs = vec![self.lib.clone()];
        c
    }

    /// A folder of `n` charts outside the library, as a picker would show.
    fn source(&self, n: usize) -> (PathBuf, Vec<SourceEntry>) {
        let src = self.dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        let mut v = Vec::new();
        for i in 0..n {
            let name = format!("c{i}.kap");
            kap(&src.join(&name), 70.0 + i as f64 * 2.0);
            let size = fs::metadata(src.join(&name)).unwrap().len();
            v.push(SourceEntry {
                rel_path: name,
                size,
                modified_ms: 1_700_000_000_000,
                doc: format!("content://doc/{i}"),
            });
        }
        (src, v)
    }
}

/// Charts the user has: the built-in base map is not counted.
fn nc(e: &Engine) -> usize {
    e.charts()
        .iter()
        .filter(|c| c.kind != dhruva_charts::ChartKind::Basemap)
        .count()
}

/// Copy the next `n` files the job hands out (all of them for `None`).
fn drive(e: &Engine, id: &str, src: &Path, plan: &ImportPlan, n: Option<usize>) -> usize {
    let mut done = 0;
    while n.is_none_or(|n| done < n) {
        let Some((i, _doc)) = e.import_next(id).unwrap() else {
            break;
        };
        let f = File::open(src.join(&plan.copy[i].rel_path)).unwrap();
        e.import_file(id, i, f).unwrap();
        done += 1;
    }
    done
}

fn start(e: &Engine, f: &Fx, name: &str, n: usize) -> (PathBuf, ImportPlan) {
    let (src, entries) = f.source(n);
    let p = e.import_plan(&f.lib, name, SRC, entries).unwrap();
    e.import_start(&p.id).unwrap();
    (src, p)
}

#[test]
fn start_drive_finish_adds_set_and_rescans() {
    let f = fx();
    let e = open(f.cfg());
    let rx = e.subscribe();
    let (src, p) = start(&e, &f, "NOAA", 3);
    assert_eq!(drive(&e, &p.id, &src, &p, None), 3);
    let end = e.import_finish(&p.id).unwrap();
    assert_eq!(end, JobEnd::Done(f.lib.join("NOAA")));
    assert_eq!(nc(&e), 3);
    assert!(f.lib.join("NOAA/c0.kap").is_file());
    assert!(!p.staging.exists());
    let evs = drain(&rx);
    assert!(evs.contains(&EngineEvent::ChartsChanged), "{evs:?}");
    assert!(
        evs.contains(&EngineEvent::ImportEnded {
            id: p.id.clone(),
            end: JobEnd::Done(f.lib.join("NOAA")),
        }),
        "{evs:?}"
    );
    // The slot is free again.
    let (_, entries) = f.source(1);
    e.import_plan(&f.lib, "Next", SRC, entries).unwrap();
}

#[test]
fn progress_events_are_throttled_and_end_at_total() {
    let f = fx();
    let e = open(f.cfg());
    let rx = e.subscribe();
    let src = f.dir.path().join("many");
    fs::create_dir_all(&src).unwrap();
    let entries: Vec<SourceEntry> = (0..300)
        .map(|i| {
            let name = format!("f{i}.kap");
            fs::write(src.join(&name), b"tiny").unwrap();
            SourceEntry {
                rel_path: name,
                size: 4,
                modified_ms: 1_700_000_000_000,
                doc: String::new(),
            }
        })
        .collect();
    let p = e.import_plan(&f.lib, "Many", SRC, entries).unwrap();
    e.import_start(&p.id).unwrap();
    let t = std::time::Instant::now();
    drive(&e, &p.id, &src, &p, None);
    e.import_finish(&p.id).unwrap();
    let ms = t.elapsed().as_millis() as usize;
    let prog: Vec<u64> = drain(&rx)
        .into_iter()
        .filter_map(|ev| match ev {
            EngineEvent::ImportProgress {
                id,
                bytes_done,
                bytes_total,
            } => {
                assert_eq!(id, p.id);
                assert_eq!(bytes_total, 300 * 4);
                Some(bytes_done)
            }
            _ => None,
        })
        .collect();
    // At most one per 250 ms, plus the first and the last.
    assert!(
        prog.len() <= ms / 250 + 2,
        "{} events in {ms} ms",
        prog.len()
    );
    assert_eq!(*prog.last().unwrap(), 300 * 4);
    assert!(prog.windows(2).all(|w| w[0] <= w[1]));
}

#[test]
fn plan_refused_while_running_or_stopped() {
    let f = fx();
    let e = open(f.cfg());
    let (src, p) = start(&e, &f, "A", 3);
    let (_, entries) = f.source(1);
    // Running.
    assert!(matches!(
        e.import_plan(&f.lib, "B", SRC, entries.clone()),
        Err(EngineError::ImportBusy)
    ));
    assert!(matches!(
        e.import_update_plan(&f.lib, "A", SRC, entries.clone()),
        Err(EngineError::ImportBusy)
    ));
    assert!(matches!(
        e.import_files_plan(&f.lib, entries.clone()),
        Err(EngineError::ImportBusy)
    ));
    // Stopped.
    drive(&e, &p.id, &src, &p, Some(1));
    e.import_stop(&p.id).unwrap();
    assert_eq!(e.import_finish(&p.id).unwrap(), JobEnd::Stopped(None));
    assert!(matches!(
        e.import_plan(&f.lib, "B", SRC, entries.clone()),
        Err(EngineError::ImportBusy)
    ));
    assert!(matches!(
        e.import_files_plan(&f.lib, entries.clone()),
        Err(EngineError::ImportBusy)
    ));
    // Discarded: free.
    e.import_discard(&p.id).unwrap();
    e.import_plan(&f.lib, "B", SRC, entries).unwrap();
}

#[test]
fn plan_refused_while_other_folder_busy() {
    let f = fx();
    let lib2 = f.dir.path().join("lib2");
    fs::create_dir_all(&f.lib).unwrap();
    fs::create_dir_all(&lib2).unwrap();
    let mut c = f.cfg();
    c.library_dirs = vec![f.lib.clone(), lib2.clone()];
    let e = open(c);
    let (src, p) = start(&e, &f, "A", 3);
    let (_, entries) = f.source(1);
    // Running in the first folder: the second is refused too.
    assert!(matches!(
        e.import_plan(&lib2, "B", SRC, entries.clone()),
        Err(EngineError::ImportBusy)
    ));
    assert!(matches!(
        e.import_files_plan(&lib2, entries.clone()),
        Err(EngineError::ImportBusy)
    ));
    // Stopped in the first folder: still refused.
    drive(&e, &p.id, &src, &p, Some(1));
    e.import_stop(&p.id).unwrap();
    assert_eq!(e.import_finish(&p.id).unwrap(), JobEnd::Stopped(None));
    assert!(matches!(
        e.import_plan(&lib2, "B", SRC, entries.clone()),
        Err(EngineError::ImportBusy)
    ));
    assert!(matches!(
        e.import_update_plan(&lib2, "B", SRC, entries.clone()),
        Err(EngineError::ImportBusy)
    ));
    // Discarded: free.
    e.import_discard(&p.id).unwrap();
    e.import_plan(&lib2, "B", SRC, entries).unwrap();
}

#[test]
fn stopped_import_survives_reopen() {
    let f = fx();
    let (src, p, done_bytes) = {
        let e = open(f.cfg());
        let (src, p) = start(&e, &f, "Keep", 3);
        drive(&e, &p.id, &src, &p, Some(2));
        e.import_stop(&p.id).unwrap();
        assert_eq!(e.import_finish(&p.id).unwrap(), JobEnd::Stopped(None));
        let done: u64 = p.copy.iter().take(2).map(|c| c.size).sum();
        (src, p, done)
    };
    let e = open(f.cfg()); // waits for the first scan and its clean-up
    assert!(p.staging.is_dir(), "staging was cleaned away");
    match e.import_state() {
        Some(dhruva_engine::ImportState::Stopped(s)) => {
            assert_eq!(s.id, p.id);
            assert_eq!(s.done_bytes, done_bytes);
            assert_eq!(s.total_bytes, p.total_bytes);
            assert_eq!((s.files, s.files_done), (3, 2));
        }
        other => panic!("{other:?}"),
    }
    drop(src);
}

#[test]
fn reopened_engine_attaches_to_running_job() {
    let f = fx();
    let a = open(f.cfg());
    let (src, p) = start(&a, &f, "Live", 6);
    drive(&a, &p.id, &src, &p, Some(2));
    drop(a);
    // The job is still registered: engine B must not touch its staging.
    let b = open(f.cfg());
    let rx = b.subscribe();
    assert!(p.staging.is_dir(), "the live staging folder was cleaned");
    match b.import_state() {
        Some(dhruva_engine::ImportState::Running { id, dest, snapshot }) => {
            assert_eq!(id, p.id);
            assert_eq!(dest, f.lib.join("Live"));
            assert_eq!(snapshot.files_done, 2);
            assert_eq!(snapshot.files_total, 6);
        }
        other => panic!("{other:?}"),
    }
    drive(&b, &p.id, &src, &p, None);
    assert_eq!(
        b.import_finish(&p.id).unwrap(),
        JobEnd::Done(f.lib.join("Live"))
    );
    let evs = drain(&rx);
    let total = p.total_bytes;
    assert!(
        evs.iter().any(|e| matches!(e,
            EngineEvent::ImportProgress { id, bytes_done, bytes_total }
                if *id == p.id && *bytes_done == total && *bytes_total == total)),
        "{evs:?}"
    );
    assert!(evs.contains(&EngineEvent::ChartsChanged), "{evs:?}");
    assert_eq!(nc(&b), 6);
    assert!(b.import_state().is_none());
}

#[test]
fn second_engine_keeps_running_import_when_lock_unsupported() {
    use dhruva_engine::import::{DONE_NAME, JOB_NAME, LOCK_NAME};
    const ENOSYS: i32 = 38;
    let f = fx();
    let a = open(f.cfg());
    let (src, entries) = f.source(5);
    let p = a.import_plan(&f.lib, "Fuse", SRC, entries).unwrap();
    // As on Android's FUSE storage: flock is not implemented.
    dhruva_engine::import::force_lock_errno(&p.staging, ENOSYS);
    a.import_start(&p.id).unwrap();
    drive(&a, &p.id, &src, &p, Some(2));
    // A newer stopped import sits beside it. Start-up keeps only the newest
    // stopped import, so without the guard it would take A's folder for an
    // older leftover and delete it.
    let newer = f.lib.join(".importing-newer");
    fs::create_dir_all(&newer).unwrap();
    let job = fs::read_to_string(p.staging.join(JOB_NAME)).unwrap();
    let (head, rest) = job.split_once('\n').unwrap();
    let mut head: serde_json::Value = serde_json::from_str(head).unwrap();
    head["id"] = "newer".into();
    head["created_ms"] = (head["created_ms"].as_i64().unwrap() + 3_600_000).into();
    fs::write(newer.join(JOB_NAME), format!("{head}\n{rest}")).unwrap();
    // Engine B opens (and finishes its first scan and clean-up) while A's
    // job is still registered.
    let b = open(f.cfg());
    assert!(p.staging.is_dir(), "the live staging folder was cleaned");
    let copied = fs::read_dir(&p.staging)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".kap")
        })
        .count();
    assert_eq!(copied, 2, "copied files were removed");
    assert!(matches!(
        b.import_state(),
        Some(dhruva_engine::ImportState::Running { .. })
    ));
    drive(&a, &p.id, &src, &p, None);
    assert_eq!(
        a.import_finish(&p.id).unwrap(),
        JobEnd::Done(f.lib.join("Fuse"))
    );
    let dest = f.lib.join("Fuse");
    for i in 0..5 {
        assert!(dest.join(format!("c{i}.kap")).is_file(), "c{i}.kap");
    }
    for n in [JOB_NAME, DONE_NAME, LOCK_NAME] {
        assert!(!dest.join(n).exists(), "{n} left in the set");
    }
    assert!(!p.staging.exists());
}

#[test]
fn a_job_without_its_engine_still_commits() {
    let f = fx();
    let e = open(f.cfg());
    let (src, p) = start(&e, &f, "Orphan", 2);
    drop(e);
    let job = import_job::get(&p.id).expect("the job outlives the engine");
    while let Some((i, _)) = job.next() {
        let file = File::open(src.join(&p.copy[i].rel_path)).unwrap();
        job.copy(i, file).unwrap();
    }
    assert_eq!(job.finish(), JobEnd::Done(f.lib.join("Orphan")));
    assert!(f.lib.join("Orphan/c1.kap").is_file());
    // A new engine sees the set.
    let e = open(f.cfg());
    assert_eq!(nc(&e), 2);
}

#[test]
fn resume_after_reopen() {
    let f = fx();
    let (src, entries) = f.source(3);
    let id = {
        let e = open(f.cfg());
        let p = e.import_plan(&f.lib, "Res", SRC, entries.clone()).unwrap();
        e.import_start(&p.id).unwrap();
        drive(&e, &p.id, &src, &p, Some(2));
        e.import_stop(&p.id).unwrap();
        e.import_finish(&p.id).unwrap();
        p.id
    };
    let e = open(f.cfg());
    let rp = e.import_resume_plan(&id, entries).unwrap();
    assert_eq!(rp.id, id);
    assert_eq!(rp.done.iter().filter(|d| **d).count(), 2);
    // A resumed plan holds the slot until it starts.
    let (_, other) = f.source(1);
    assert!(matches!(
        e.import_plan(&f.lib, "X", SRC, other),
        Err(EngineError::ImportBusy)
    ));
    e.import_start(&rp.id).unwrap();
    assert_eq!(drive(&e, &rp.id, &src, &rp, None), 1);
    assert_eq!(
        e.import_finish(&rp.id).unwrap(),
        JobEnd::Done(f.lib.join("Res"))
    );
    assert_eq!(nc(&e), 3);
    for i in 0..3 {
        assert!(f.lib.join(format!("Res/c{i}.kap")).is_file());
    }
    assert!(e.import_state().is_none());
}

#[test]
fn aborting_a_resume_plan_keeps_the_stopped_import() {
    let f = fx();
    let (src, entries) = f.source(2);
    let e = open(f.cfg());
    let p = e.import_plan(&f.lib, "K", SRC, entries.clone()).unwrap();
    e.import_start(&p.id).unwrap();
    drive(&e, &p.id, &src, &p, Some(1));
    e.import_stop(&p.id).unwrap();
    e.import_finish(&p.id).unwrap();
    let rp = e.import_resume_plan(&p.id, entries).unwrap();
    e.import_abort(&rp.id);
    assert!(rp.staging.is_dir());
    assert!(matches!(
        e.import_state(),
        Some(dhruva_engine::ImportState::Stopped(_))
    ));
}

#[test]
fn discard_frees_bytes_and_slot() {
    let f = fx();
    let e = open(f.cfg());
    let (src, p) = start(&e, &f, "Gone", 3);
    drive(&e, &p.id, &src, &p, Some(2));
    e.import_stop(&p.id).unwrap();
    e.import_finish(&p.id).unwrap();
    let on_disk: u64 = p.copy.iter().take(2).map(|c| c.size).sum();
    let freed = e.import_discard(&p.id).unwrap();
    assert!(freed >= on_disk, "{freed} < {on_disk}");
    // No longer a stopped import, at once.
    assert!(e.import_state().is_none());
    assert!(e.wait_for_import_deletes(WAIT));
    assert!(!p.staging.exists());
    assert!(matches!(
        e.import_discard(&p.id),
        Err(EngineError::NotFound)
    ));
    let (_, entries) = f.source(1);
    e.import_plan(&f.lib, "Again", SRC, entries).unwrap();
}

#[test]
fn a_running_import_cannot_be_discarded() {
    let f = fx();
    let e = open(f.cfg());
    let (_, p) = start(&e, &f, "Busy", 2);
    assert!(e.import_discard(&p.id).is_err());
    assert!(p.staging.is_dir());
    e.import_cancel(&p.id).unwrap();
    assert_eq!(e.import_finish(&p.id).unwrap(), JobEnd::Cancelled);
    assert!(!p.staging.exists());
}

#[test]
fn download_commit_waits_while_job_runs() {
    let f = fx();
    let e = open(f.cfg());
    assert!(!e.import_open_for_tests());
    let (_, p) = start(&e, &f, "L", 1);
    assert!(e.import_open_for_tests());
    e.import_cancel(&p.id).unwrap();
    e.import_finish(&p.id).unwrap();
    assert!(!e.import_open_for_tests());
    // An open plan counts too.
    let (_, entries) = f.source(1);
    let p = e.import_plan(&f.lib, "M", SRC, entries).unwrap();
    assert!(e.import_open_for_tests());
    e.import_abort(&p.id);
    assert!(!e.import_open_for_tests());
}

#[test]
fn remove_set_refused_while_running() {
    let f = fx();
    let e = open(f.cfg());
    let (src, p) = start(&e, &f, "NOAA", 2);
    drive(&e, &p.id, &src, &p, None);
    let dest = match e.import_finish(&p.id).unwrap() {
        JobEnd::Done(d) => d,
        other => panic!("{other:?}"),
    };
    let (_, entries) = f.source(1);
    let q = e.import_plan(&f.lib, "Next", SRC, entries).unwrap();
    e.import_start(&q.id).unwrap();
    assert!(matches!(
        e.remove_library_set(&dest),
        Err(EngineError::ImportBusy)
    ));
    assert!(dest.is_dir());
    e.import_cancel(&q.id).unwrap();
    e.import_finish(&q.id).unwrap();
    assert!(e.remove_library_set(&dest).is_ok());
}

#[test]
fn unknown_ids_are_not_found() {
    let f = fx();
    let e = open(f.cfg());
    let (src, p) = start(&e, &f, "A", 1);
    let f0 = || File::open(src.join("c0.kap")).unwrap();
    assert!(matches!(e.import_start("nope"), Err(EngineError::NotFound)));
    assert!(matches!(e.import_next("nope"), Err(EngineError::NotFound)));
    assert!(matches!(
        e.import_file("nope", 0, f0()),
        Err(EngineError::NotFound)
    ));
    assert!(matches!(
        e.import_finish("nope"),
        Err(EngineError::NotFound)
    ));
    assert!(matches!(e.import_stop("nope"), Err(EngineError::NotFound)));
    assert!(matches!(
        e.import_cancel("nope"),
        Err(EngineError::NotFound)
    ));
    assert!(matches!(
        e.import_discard("nope"),
        Err(EngineError::NotFound)
    ));
    assert!(matches!(
        e.import_resume_plan("nope", vec![]),
        Err(EngineError::NotFound)
    ));
    // A wrong id changes nothing.
    e.import_abort("nope");
    assert!(p.staging.is_dir());
    e.import_cancel(&p.id).unwrap();
    e.import_finish(&p.id).unwrap();
}

#[test]
fn a_failed_file_stops_the_import_and_names_it() {
    let f = fx();
    let e = open(f.cfg());
    let (src, p) = start(&e, &f, "Bad", 3);
    let (i, _) = e.import_next(&p.id).unwrap().unwrap();
    e.import_file(&p.id, i, File::open(src.join(&p.copy[i].rel_path)).unwrap())
        .unwrap();
    let (j, _) = e.import_next(&p.id).unwrap().unwrap();
    e.import_fail(&p.id, j, "cannot open it");
    assert_eq!(e.import_next(&p.id).unwrap(), None);
    match e.import_finish(&p.id).unwrap() {
        JobEnd::Stopped(Some(why)) => assert!(why.contains("cannot open it"), "{why}"),
        other => panic!("{other:?}"),
    }
    // Resumable.
    assert!(matches!(
        e.import_state(),
        Some(dhruva_engine::ImportState::Stopped(_))
    ));
}

// The report the end of an import shows (issue #377).

/// Put `name` in the source folder, with `bytes`, or a good chart.
fn src_file(f: &Fx, name: &str, bytes: Option<&[u8]>) -> SourceEntry {
    let path = f.dir.path().join("src").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    match bytes {
        Some(b) => fs::write(&path, b).unwrap(),
        None => kap(&path, 70.0),
    }
    SourceEntry {
        rel_path: name.to_owned(),
        size: fs::metadata(&path).unwrap().len(),
        modified_ms: 1_700_000_000_000,
        doc: format!("content://doc/{name}"),
    }
}

/// Copy all of `p` and move it into place.
fn finish(e: &Engine, f: &Fx, p: &ImportPlan) -> ImportReport {
    drive(e, &p.id, &f.dir.path().join("src"), p, None);
    assert_eq!(
        e.import_finish(&p.id).unwrap(),
        JobEnd::Done(p.dest.clone())
    );
    e.import_report(&p.id).unwrap()
}

/// Import `entries` as the set "Maps".
fn report_of(e: &Engine, f: &Fx, entries: Vec<SourceEntry>) -> ImportReport {
    let p = e.import_plan(&f.lib, "Maps", SRC, entries).unwrap();
    e.import_start(&p.id).unwrap();
    finish(e, f, &p)
}

/// Import `entries` as single files.
fn report_of_files(e: &Engine, f: &Fx, entries: Vec<SourceEntry>) -> ImportReport {
    let p = e.import_files_plan(&f.lib, entries).unwrap();
    e.import_start(&p.id).unwrap();
    finish(e, f, &p)
}

fn counts(r: &ImportReport) -> (u64, u64, u64) {
    (r.charts, r.unreadable, r.cancelled)
}

const DAMAGED: &[u8] = b"not a chart";

#[test]
fn report_names_a_damaged_file() {
    let f = fx();
    let e = open(f.cfg());
    let r = report_of_files(&e, &f, vec![src_file(&f, "broken.kap", Some(DAMAGED))]);
    assert_eq!(counts(&r), (0, 1, 0));
    assert_eq!(r.first_unreadable.as_deref(), Some("broken.kap"));
}

#[test]
fn report_counts_good_and_damaged() {
    let f = fx();
    let e = open(f.cfg());
    let r = report_of(
        &e,
        &f,
        vec![
            src_file(&f, "a.kap", None),
            src_file(&f, "deep/b.kap", None),
            src_file(&f, "deep/c.kap", Some(DAMAGED)),
            src_file(&f, "d.mbtiles", Some(DAMAGED)),
        ],
    );
    assert_eq!(counts(&r), (2, 2, 0), "{:?}", e.chart_errors());
}

#[test]
fn report_of_good_files_has_no_problems_and_is_for_its_id_only() {
    let f = fx();
    let e = open(f.cfg());
    let (src, p) = start(&e, &f, "NOAA", 3);
    assert_eq!(e.import_report(&p.id), None, "not done yet");
    drive(&e, &p.id, &src, &p, None);
    e.import_finish(&p.id).unwrap();
    let r = e.import_report(&p.id).unwrap();
    assert_eq!(counts(&r), (3, 0, 0));
    assert_eq!(r.first_unreadable, None);
    assert_eq!(e.import_report("another"), None);
}

#[test]
fn report_leaves_out_an_older_damaged_file_in_the_same_folder() {
    let f = fx();
    let e = open(f.cfg());
    report_of_files(&e, &f, vec![src_file(&f, "old.kap", Some(DAMAGED))]);
    let r = report_of_files(&e, &f, vec![src_file(&f, "new.kap", None)]);
    assert_eq!(counts(&r), (1, 0, 0), "{:?}", e.chart_errors());
    assert!(!e.chart_errors().is_empty());
}

#[test]
fn report_of_files_with_no_chart() {
    let f = fx();
    let e = open(f.cfg());
    let r = report_of_files(&e, &f, vec![src_file(&f, "readme.txt", Some(b"hello"))]);
    assert_eq!(counts(&r), (0, 0, 0));
}

fn cell(f: &Fx, name: &str) -> SourceEntry {
    let path = f.dir.path().join("src").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    s57_writer::write_cell(
        &path,
        s57_writer::CellSpec {
            name: "DH5TEST1".into(),
            ..Default::default()
        },
    );
    entry_for(f, name)
}

fn update(f: &Fx, name: &str, edition: u32) -> SourceEntry {
    let path = f.dir.path().join("src").join(name);
    s57_writer::write_update(
        &path,
        &s57_writer::UpdateSpec {
            name: "DH5TEST1".into(),
            edition,
            update: 1,
            records: Vec::new(),
        },
    );
    entry_for(f, name)
}

fn entry_for(f: &Fx, name: &str) -> SourceEntry {
    let size = fs::metadata(f.dir.path().join("src").join(name))
        .unwrap()
        .len();
    SourceEntry {
        rel_path: name.to_owned(),
        size,
        modified_ms: 1_700_000_000_000,
        doc: format!("content://doc/{name}"),
    }
}

#[test]
fn report_counts_the_cell_of_an_imported_update_file() {
    let f = fx();
    let e = open(f.cfg());
    let r = report_of_files(&e, &f, vec![cell(&f, "DH5TEST1.000")]);
    assert_eq!(counts(&r), (1, 0, 0), "{:?}", e.chart_errors());
    let r = report_of_files(&e, &f, vec![update(&f, "DH5TEST1.001", 7)]);
    assert_eq!(counts(&r), (1, 0, 0), "{:?}", e.chart_errors());
}

#[test]
fn report_says_a_cancelled_cell_is_withdrawn_not_unreadable() {
    let f = fx();
    let e = open(f.cfg());
    report_of_files(&e, &f, vec![cell(&f, "DH5TEST1.000")]);
    let r = report_of_files(&e, &f, vec![update(&f, "DH5TEST1.001", 0)]);
    assert_eq!(
        (r.unreadable, r.cancelled),
        (0, 1),
        "{:?}",
        e.chart_errors()
    );
}

#[test]
fn report_of_a_resumed_import_counts_what_was_copied_before() {
    let f = fx();
    let entries = vec![
        src_file(&f, "a.kap", Some(DAMAGED)),
        src_file(&f, "b.kap", None),
        src_file(&f, "c.kap", None),
    ];
    let src = f.dir.path().join("src");
    let id = {
        let e = open(f.cfg());
        let p = e.import_plan(&f.lib, "Maps", SRC, entries.clone()).unwrap();
        e.import_start(&p.id).unwrap();
        drive(&e, &p.id, &src, &p, Some(2));
        e.import_stop(&p.id).unwrap();
        e.import_finish(&p.id).unwrap();
        p.id
    };
    let e = open(f.cfg());
    let p = e.import_resume_plan(&id, entries).unwrap();
    e.import_start(&p.id).unwrap();
    let r = finish(&e, &f, &p);
    assert_eq!(counts(&r), (2, 1, 0));
}
