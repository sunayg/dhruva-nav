// SPDX-License-Identifier: GPL-3.0-or-later
//! Library chart folders and the import methods of the engine.

mod common;

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;

use std::fs::{self, File};
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{FakeClock, config, open};
use dhruva_charts::ChartKind;
use dhruva_core::Bounds;
use dhruva_engine::import::{ImportError, SourceEntry};
use dhruva_engine::import_job::JobEnd;
use dhruva_engine::{ChartNotice, Engine, EngineConfig, EngineError, EngineEvent, GroupNotice};
use tempfile::TempDir;

const SRC: &str = "content://tree/charts";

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
                doc: String::new(),
            });
        }
        (src, v)
    }
}

/// Start the open plan and copy every file the job hands out.
fn copy_all(e: &Engine, id: &str, src: &Path, entries: &[SourceEntry]) {
    e.import_start(id).unwrap();
    while let Some((i, _)) = e.import_next(id).unwrap() {
        let name = &entries[i].rel_path;
        e.import_file(id, i, File::open(src.join(name)).unwrap())
            .unwrap();
    }
}

/// End the job; the set must be in place. Returns its folder.
fn finish(e: &Engine, id: &str) -> PathBuf {
    match e.import_finish(id).unwrap() {
        JobEnd::Done(p) => p,
        other => panic!("{other:?}"),
    }
}

fn import_set(e: &Engine, f: &Fx, name: &str, n: usize) -> PathBuf {
    let (src, entries) = f.source(n);
    let p = e.import_plan(&f.lib, name, SRC, entries.clone()).unwrap();
    copy_all(e, &p.id, &src, &entries);
    finish(e, &p.id)
}

/// Charts the user has: the built-in base map is not counted.
fn nc(e: &Engine) -> usize {
    e.charts()
        .iter()
        .filter(|c| c.kind != ChartKind::Basemap)
        .count()
}

fn error_for<'a>(errs: &'a [(PathBuf, String)], p: &Path) -> Option<&'a str> {
    errs.iter().find(|(q, _)| q == p).map(|(_, m)| m.as_str())
}

#[test]
fn library_dirs_always_scanned() {
    let f = fx();
    fs::create_dir_all(f.lib.join("Set")).unwrap();
    kap(&f.lib.join("Set/a.kap"), 70.0);
    let e = open(f.cfg());
    assert_eq!(nc(&e), 1);
    // The saved folders do not list it, and it is not saved.
    assert!(e.chart_dirs().is_empty());
    let errs = e.set_chart_dirs(vec![]);
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(nc(&e), 1);
    drop(e);
    let e = open(f.cfg());
    assert_eq!(nc(&e), 1);
    assert!(e.chart_dirs().is_empty());
}

#[test]
fn library_dir_not_removable() {
    let f = fx();
    fs::create_dir_all(&f.lib).unwrap();
    kap(&f.lib.join("a.kap"), 70.0);
    let other = f.dir.path().join("other");
    fs::create_dir_all(&other).unwrap();
    kap(&other.join("b.kap"), 80.0);
    let e = open(f.cfg());
    assert!(e.set_chart_dirs(vec![other.clone()]).is_empty());
    assert_eq!(nc(&e), 2);
    assert_eq!(e.chart_dirs(), vec![other.clone()]);
    // Asking for the library as a saved folder saves nothing extra.
    assert!(
        e.set_chart_dirs(vec![other.clone(), f.lib.clone()])
            .is_empty()
    );
    assert_eq!(e.chart_dirs(), vec![other.clone()]);
    // Removing every saved folder leaves the library.
    assert!(e.set_chart_dirs(vec![]).is_empty());
    assert_eq!(nc(&e), 1);
}

#[test]
fn missing_library_dir_is_named_others_load() {
    let f = fx();
    // The second library folder cannot be made: its parent is a file.
    let blocker = f.dir.path().join("sdcard");
    fs::write(&blocker, b"not a folder").unwrap();
    let gone = blocker.join("Charts");
    fs::create_dir_all(&f.lib).unwrap();
    kap(&f.lib.join("a.kap"), 70.0);
    let mut cfg = f.cfg();
    cfg.library_dirs.push(gone.clone());
    let e = open(cfg);
    assert_eq!(nc(&e), 1);
    let errs = e.set_chart_dirs(vec![]);
    assert!(error_for(&errs, &gone).is_some(), "{errs:?}");
    assert_eq!(nc(&e), 1);
}

#[test]
fn library_dir_is_made_at_open() {
    let f = fx();
    let _e = open(f.cfg());
    assert!(f.lib.is_dir());
}

#[test]
fn saved_folder_outside_library_is_unreadable() {
    let f = fx();
    let old = f.dir.path().join("old-charts");
    fs::create_dir_all(&old).unwrap();
    let mut cfg = f.cfg();
    cfg.storage_limited = true;
    cfg.chart_dirs = vec![old.clone()];
    let e = open(cfg);
    let errs = e.set_chart_dirs(vec![old.clone()]);
    assert_eq!(
        error_for(&errs, &old),
        Some(format!("No access to {}", old.display()).as_str()),
        "{errs:?}"
    );
    // With charts in it the folder is fine.
    kap(&old.join("a.kap"), 70.0);
    let errs = e.set_chart_dirs(vec![old.clone()]);
    assert!(error_for(&errs, &old).is_none(), "{errs:?}");
    // The library itself is never reported, empty or not.
    let errs = e.set_chart_dirs(vec![f.lib.clone()]);
    assert!(error_for(&errs, &f.lib).is_none(), "{errs:?}");
}

#[test]
fn saved_folder_not_limited_is_not_reported() {
    let f = fx();
    let old = f.dir.path().join("old-charts");
    fs::create_dir_all(&old).unwrap();
    let e = open(f.cfg());
    let errs = e.set_chart_dirs(vec![old.clone()]);
    assert!(error_for(&errs, &old).is_none(), "{errs:?}");
}

#[test]
fn commit_rescans_and_sends_charts_changed() {
    let f = fx();
    let e = open(f.cfg());
    let rx = e.subscribe();
    assert_eq!(nc(&e), 0);
    let dest = import_set(&e, &f, "NOAA", 2);
    assert_eq!(dest, f.lib.join("NOAA"));
    assert_eq!(nc(&e), 2);
    let evs: Vec<_> = rx.try_iter().collect();
    assert!(evs.contains(&EngineEvent::ChartsChanged), "{evs:?}");
    // Nothing is open any more: the next import may start.
    let (_, entries) = f.source(1);
    e.import_plan(&f.lib, "Next", SRC, entries).unwrap();
}

#[test]
fn progress_counts_the_whole_plan() {
    let f = fx();
    let e = open(f.cfg());
    let rx = e.subscribe();
    let (src, entries) = f.source(2);
    let total: u64 = entries.iter().map(|x| x.size).sum();
    let p = e.import_plan(&f.lib, "P", SRC, entries.clone()).unwrap();
    copy_all(&e, &p.id, &src, &entries);
    finish(&e, &p.id);
    let prog: Vec<(u64, u64)> = rx
        .try_iter()
        .filter_map(|ev| match ev {
            EngineEvent::ImportProgress {
                id,
                bytes_done,
                bytes_total,
            } => {
                assert_eq!(id, p.id);
                Some((bytes_done, bytes_total))
            }
            _ => None,
        })
        .collect();
    assert!(!prog.is_empty());
    assert!(prog.iter().all(|&(_, t)| t == total));
    assert_eq!(prog.last().unwrap().0, total);
    assert!(prog.windows(2).all(|w| w[0].0 <= w[1].0));
}

#[test]
fn second_plan_is_refused_until_commit_or_abort() {
    let f = fx();
    let e = open(f.cfg());
    let (_, entries) = f.source(1);
    let p = e.import_plan(&f.lib, "A", SRC, entries.clone()).unwrap();
    let busy = e.import_plan(&f.lib, "B", SRC, entries.clone());
    match busy {
        Err(EngineError::ImportBusy) => {}
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        e.import_update_plan(&f.lib, "A", SRC, entries.clone()),
        Err(EngineError::ImportBusy)
    ));
    assert_eq!(
        EngineError::ImportBusy.to_string(),
        "An import is already running"
    );
    e.import_abort(&p.id);
    // Abort leaves nothing behind.
    let names: Vec<_> = fs::read_dir(&f.lib).unwrap().collect();
    assert!(names.is_empty());
    e.import_plan(&f.lib, "B", SRC, entries).unwrap();
}

#[test]
fn plan_outside_library_is_refused() {
    let f = fx();
    let e = open(f.cfg());
    let (_, entries) = f.source(1);
    let elsewhere = f.dir.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    assert!(matches!(
        e.import_plan(&elsewhere, "A", SRC, entries.clone()),
        Err(EngineError::InvalidInput(_))
    ));
    assert!(matches!(
        e.import_files_plan(&elsewhere, entries),
        Err(EngineError::InvalidInput(_))
    ));
    // A refused plan does not hold the slot.
    let (_, entries) = f.source(1);
    e.import_plan(&f.lib, "A", SRC, entries).unwrap();
}

#[test]
fn unknown_plan_id_is_not_found() {
    let f = fx();
    let e = open(f.cfg());
    let (_, entries) = f.source(1);
    let p = e.import_plan(&f.lib, "A", SRC, entries).unwrap();
    let f0 = File::open(f.dir.path().join("src/c0.kap")).unwrap();
    assert!(matches!(
        e.import_file("nope", 0, f0),
        Err(EngineError::NotFound)
    ));
    assert!(matches!(
        e.import_finish("nope"),
        Err(EngineError::NotFound)
    ));
    assert!(matches!(
        e.import_cancel("nope"),
        Err(EngineError::NotFound)
    ));
    // A wrong id does not close the open import.
    e.import_abort("nope");
    assert!(matches!(
        e.import_plan(&f.lib, "B", SRC, vec![]),
        Err(EngineError::ImportBusy)
    ));
    e.import_abort(&p.id);
}

#[test]
fn cancel_works_while_a_file_is_copying() {
    let f = fx();
    let e = open(f.cfg());
    let entries = vec![SourceEntry {
        rel_path: "big.kap".into(),
        size: 10_000_000,
        modified_ms: 1,
        doc: String::new(),
    }];
    let p = e.import_plan(&f.lib, "Big", SRC, entries).unwrap();
    e.import_start(&p.id).unwrap();
    // A socket whose far end says nothing: the copy blocks in read.
    let (mut tx, rx) = UnixStream::pair().unwrap();
    let fd = File::from(OwnedFd::from(rx));
    let staged = p.staging.join("big.kap");
    let res = std::thread::scope(|s| {
        let h = s.spawn(|| e.import_file(&p.id, 0, fd));
        // The copy has started once its staging file exists.
        let t0 = Instant::now();
        while !staged.exists() {
            assert!(t0.elapsed() < Duration::from_secs(10), "copy did not start");
            std::thread::yield_now();
        }
        e.import_cancel(&p.id).unwrap();
        // Let the blocked read return.
        tx.write_all(&[0u8; 16]).unwrap();
        drop(tx);
        h.join().unwrap()
    });
    assert!(
        matches!(res, Err(EngineError::Import(ImportError::Cancelled))),
        "{res:?}"
    );
    assert_eq!(e.import_finish(&p.id).unwrap(), JobEnd::Cancelled);
    assert!(fs::read_dir(&f.lib).unwrap().next().is_none());
    assert_eq!(nc(&e), 0);
}

#[test]
fn failed_copy_leaves_nothing_in_the_catalog() {
    let f = fx();
    let e = open(f.cfg());
    let (src, mut entries) = f.source(2);
    entries[1].size += 5; // The file is shorter than the picker said.
    let p = e.import_plan(&f.lib, "Bad", SRC, entries.clone()).unwrap();
    e.import_start(&p.id).unwrap();
    e.import_file(&p.id, 0, File::open(src.join("c0.kap")).unwrap())
        .unwrap();
    assert!(
        e.import_file(&p.id, 1, File::open(src.join("c1.kap")).unwrap())
            .is_err()
    );
    // The import stops with the file named; what was copied is kept.
    match e.import_finish(&p.id).unwrap() {
        JobEnd::Stopped(Some(why)) => assert!(why.contains("c1.kap"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(nc(&e), 0);
    assert!(p.staging.join("c0.kap").is_file());
    e.import_discard(&p.id).unwrap();
    assert!(e.wait_for_import_deletes(Duration::from_secs(10)));
    assert!(fs::read_dir(&f.lib).unwrap().next().is_none());
}
#[test]
fn update_rescans_and_replaces() {
    let f = fx();
    let e = open(f.cfg());
    import_set(&e, &f, "Set", 1);
    assert_eq!(nc(&e), 1);
    let (src, entries) = f.source(2);
    let p = e
        .import_update_plan(&f.lib, "Set", SRC, entries.clone())
        .unwrap();
    assert!(p.update);
    assert_eq!(p.copy.len(), 1); // c0 is unchanged
    copy_all_plan(&e, &p, &src);
    finish(&e, &p.id);
    assert_eq!(nc(&e), 2);
}

fn copy_all_plan(e: &Engine, p: &dhruva_engine::import::ImportPlan, src: &Path) {
    copy_all(e, &p.id, src, &p.copy);
}

#[test]
fn files_go_to_imported_files() {
    let f = fx();
    let e = open(f.cfg());
    let (src, entries) = f.source(1);
    let p = e.import_files_plan(&f.lib, entries).unwrap();
    assert_eq!(p.dest, f.lib.join("Imported files"));
    copy_all_plan(&e, &p, &src);
    finish(&e, &p.id);
    assert_eq!(nc(&e), 1);
    assert!(f.lib.join("Imported files/c0.kap").is_file());
}

#[test]
fn library_sets_lists_folders_with_size_and_source() {
    let f = fx();
    let e = open(f.cfg());
    let dest = import_set(&e, &f, "NOAA", 2);
    fs::create_dir_all(f.lib.join("Hand made")).unwrap();
    fs::write(f.lib.join("Hand made/x.kap"), vec![0u8; 100]).unwrap();
    fs::create_dir_all(f.lib.join(".importing-zz")).unwrap();
    fs::write(f.lib.join("loose.kap"), b"x").unwrap();
    let sets = e.library_sets();
    let names: Vec<_> = sets.iter().map(|s| s.0.clone()).collect();
    assert_eq!(names, vec![f.lib.join("Hand made"), dest.clone()]);
    let noaa = sets.iter().find(|s| s.0 == dest).unwrap();
    let expect: u64 = fs::read_dir(&dest)
        .unwrap()
        .map(|d| d.unwrap().metadata().unwrap().len())
        .sum();
    assert_eq!(noaa.1, expect);
    assert_eq!(noaa.2.as_deref(), Some(SRC));
    let hand = sets
        .iter()
        .find(|s| s.0 == f.lib.join("Hand made"))
        .unwrap();
    assert_eq!(hand.1, 100);
    assert_eq!(hand.2, None);
}

#[test]
fn library_sets_skip_work_dirs() {
    let f = fx();
    let e = open(f.cfg());
    for work in [".importing-a", ".download-b", ".replaced-c"] {
        fs::create_dir_all(f.lib.join(work)).unwrap();
        fs::write(f.lib.join(work).join("x.kap"), b"x").unwrap();
    }
    fs::create_dir_all(f.lib.join("Real")).unwrap();
    let names: Vec<_> = e.library_sets().into_iter().map(|s| s.0).collect();
    assert_eq!(names, vec![f.lib.join("Real")]);
    for work in [".download-b", ".replaced-c"] {
        assert!(e.remove_library_set(&f.lib.join(work)).is_err());
        assert!(f.lib.join(work).exists());
    }
}

#[test]
fn remove_deletes_the_set_and_rescans() {
    let f = fx();
    let e = open(f.cfg());
    let dest = import_set(&e, &f, "NOAA", 2);
    let before = e.library_sets()[0].1;
    let rx = e.subscribe();
    let freed = e.remove_library_set(&dest).unwrap();
    assert_eq!(freed, before);
    assert!(!dest.exists());
    assert_eq!(nc(&e), 0);
    let evs: Vec<_> = rx.try_iter().collect();
    assert!(evs.contains(&EngineEvent::ChartsChanged), "{evs:?}");
}

#[test]
fn remove_refuses_paths_outside_library() {
    let f = fx();
    let e = open(f.cfg());
    import_set(&e, &f, "NOAA", 1);
    let other = f.dir.path().join("mine");
    fs::create_dir_all(other.join("keep")).unwrap();
    fs::write(other.join("keep/x"), b"x").unwrap();
    for bad in [
        other.clone(),
        other.join("keep"),
        f.lib.clone(),
        f.lib.join("NOAA/c0.kap"),
        f.lib.join("NOAA/.."),
        f.lib.join("../mine"),
        f.lib.join(".importing-abc"),
        f.lib.join("missing"),
        f.dir.path().to_path_buf(),
    ] {
        assert!(
            matches!(
                e.remove_library_set(&bad),
                Err(EngineError::InvalidInput(_))
            ),
            "{}",
            bad.display()
        );
    }
    assert!(other.join("keep/x").is_file());
    assert!(f.lib.join("NOAA/c0.kap").is_file());
    // A link that points out of the library is not followed.
    std::os::unix::fs::symlink(&other, f.lib.join("link")).unwrap();
    assert!(e.remove_library_set(&f.lib.join("link")).is_err());
    assert!(other.join("keep/x").is_file());
}

#[test]
fn remove_refused_while_an_import_is_open() {
    let f = fx();
    let e = open(f.cfg());
    let dest = import_set(&e, &f, "NOAA", 1);
    let (_, entries) = f.source(1);
    let p = e.import_update_plan(&f.lib, "NOAA", SRC, entries).unwrap();
    assert!(matches!(
        e.remove_library_set(&dest),
        Err(EngineError::ImportBusy)
    ));
    e.import_abort(&p.id);
    assert!(e.remove_library_set(&dest).is_ok());
}

#[test]
fn stale_staging_cleaned_by_the_first_scan() {
    let f = fx();
    fs::create_dir_all(f.lib.join(".importing-dead/sub")).unwrap();
    fs::write(f.lib.join(".importing-dead/sub/a.kap"), b"half").unwrap();
    fs::create_dir_all(f.lib.join("Keep")).unwrap();
    kap(&f.lib.join("Keep/a.kap"), 70.0);
    let e = Engine::open(f.cfg()).unwrap();
    // Not deleted by `open` itself (a big folder must not delay the alarm),
    // but gone once the first scan has run.
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert!(!f.lib.join(".importing-dead").exists());
    assert!(f.lib.join("Keep/a.kap").is_file());
    assert_eq!(nc(&e), 1);
}

#[test]
fn an_import_started_right_after_open_is_not_cleaned_away() {
    let f = fx();
    fs::create_dir_all(f.lib.join(".importing-dead")).unwrap();
    fs::write(f.lib.join(".importing-dead/a.kap"), b"half").unwrap();
    let e = Engine::open(f.cfg()).unwrap();
    let (src, entries) = f.source(1);
    let p = e.import_plan(&f.lib, "P", SRC, entries.clone()).unwrap();
    copy_all(&e, &p.id, &src, &entries);
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert!(!f.lib.join(".importing-dead").exists());
    assert!(p.staging.join("c0.kap").is_file());
    finish(&e, &p.id);
    assert_eq!(nc(&e), 1);
}

#[test]
fn commit_right_after_open_is_not_lost_to_the_first_scan() {
    let f = fx();
    // No wait for the first scan: commit waits for it itself.
    let e = Engine::open(f.cfg()).unwrap();
    import_set(&e, &f, "NOAA", 2);
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert_eq!(nc(&e), 2);
}

#[test]
fn a_refused_file_step_does_not_leave_the_import_busy() {
    let f = fx();
    let e = open(f.cfg());
    let (src, entries) = f.source(1);
    let p = e.import_plan(&f.lib, "A", SRC, entries).unwrap();
    // A bad index fails inside the step; the import must stay usable.
    assert!(
        e.import_file(&p.id, 9, File::open(src.join("c0.kap")).unwrap())
            .is_err()
    );
    e.import_file(&p.id, 0, File::open(src.join("c0.kap")).unwrap())
        .unwrap();
    finish(&e, &p.id);
}

#[test]
fn a_panicking_first_scan_does_not_block_an_import() {
    let f = fx();
    let hooks = dhruva_engine::OpenHooks {
        first_scan_panics: true,
        ..Default::default()
    };
    let e = Engine::open_with_hooks(f.cfg(), hooks).unwrap();
    // The scan thread has panicked, yet it counts as done.
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    // Finish (which waits for the first scan) returns.
    let (src, entries) = f.source(1);
    let p = e.import_plan(&f.lib, "A", SRC, entries.clone()).unwrap();
    copy_all(&e, &p.id, &src, &entries);
    finish(&e, &p.id);
    assert_eq!(nc(&e), 1);
    let p = e.import_update_plan(&f.lib, "A", SRC, entries).unwrap();
    e.import_abort(&p.id);
    assert!(!p.staging.exists());
}

#[test]
fn imported_files_has_no_source_to_update_from() {
    let f = fx();
    let e = open(f.cfg());
    let (src, entries) = f.source(1);
    let p = e.import_files_plan(&f.lib, entries).unwrap();
    copy_all_plan(&e, &p, &src);
    finish(&e, &p.id);
    let sets = e.library_sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].0, f.lib.join("Imported files"));
    assert_eq!(sets[0].2, None);
}

#[test]
fn progress_across_many_files_is_throttled() {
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
    let p = e.import_plan(&f.lib, "Many", SRC, entries.clone()).unwrap();
    let t = Instant::now();
    copy_all(&e, &p.id, &src, &entries);
    finish(&e, &p.id);
    let ms = t.elapsed().as_millis() as usize;
    let prog: Vec<u64> = rx
        .try_iter()
        .filter_map(|ev| match ev {
            EngineEvent::ImportProgress { bytes_done, .. } => Some(bytes_done),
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
}

#[test]
fn removed_library_set_drops_its_auto_group_on_a_limited_platform() {
    let f = fx();
    let mut cfg = f.cfg();
    cfg.storage_limited = true;
    let e = open(cfg);
    let dest = import_set(&e, &f, "NOAA", 1);
    let id = dhruva_charts::auto_groups::auto_group_id(&dest);
    e.set_active_chart_group(Some(&id)).unwrap();
    e.remove_library_set(&dest).unwrap();
    // The folder is gone, not out of reach: the group is dropped, not kept
    // aside for a scan that will never have it.
    assert_eq!(
        e.take_group_notice(),
        Some(GroupNotice::Gone {
            name: "NOAA".into()
        })
    );
    assert_eq!(e.active_chart_group(), None);
}

// ---- Follow-ups from #81 (issue #90) ----

#[test]
fn discard_returns_before_its_files_are_deleted() {
    let f = fx();
    let e = open(f.cfg());
    let (src, entries) = f.source(2);
    let p = e.import_plan(&f.lib, "Big", SRC, entries.clone()).unwrap();
    e.import_start(&p.id).unwrap();
    let (i, _) = e.import_next(&p.id).unwrap().unwrap();
    let name = &entries[i].rel_path;
    e.import_file(&p.id, i, File::open(src.join(name)).unwrap())
        .unwrap();
    e.import_stop(&p.id).unwrap();
    e.import_finish(&p.id).unwrap();
    e.hold_import_deletes(true);
    // Returns at once, though the delete is held.
    e.import_discard(&p.id).unwrap();
    assert!(p.staging.exists());
    // The next import may start meanwhile.
    let (_, more) = f.source(1);
    let next = e.import_plan(&f.lib, "Next", SRC, more).unwrap();
    e.hold_import_deletes(false);
    assert!(e.wait_for_import_deletes(Duration::from_secs(10)));
    assert!(!p.staging.exists());
    assert!(!f.lib.join("Big").exists());
    e.import_abort(&next.id);
    assert!(fs::read_dir(&f.lib).unwrap().next().is_none());
}
#[test]
fn a_rolled_forward_update_is_finished_by_the_first_scan() {
    let f = fx();
    let e = open(f.cfg());
    let dest = import_set(&e, &f, "Set", 1);
    drop(e);
    // An update killed after its move list was written.
    let new = vec![SourceEntry {
        rel_path: "c0.kap".into(),
        size: 5,
        modified_ms: 1_700_000_000_001,
        doc: String::new(),
    }];
    let p = dhruva_engine::import::plan_update(&f.lib, "Set", SRC, new.clone(), |_| Ok(1 << 40))
        .unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    dhruva_engine::import::copy_file(&p, 0, &b"12345"[..], &cancel, &mut |_| {}).unwrap();
    dhruva_engine::import::commit_update_partial(&p, 0).unwrap();
    let e = Engine::open(f.cfg()).unwrap();
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(10)));
    assert_eq!(fs::read(dest.join("c0.kap")).unwrap(), b"12345");
    assert!(!p.staging.exists());
}

/// Remember the Charts folders, and name one Android no longer gives (an
/// SD card that is out).
#[test]
fn a_charts_folder_on_a_card_that_is_out_is_named_and_its_group_waits() {
    let f = fx();
    let card = f.dir.path().join("card");
    let card_lib = card.join("Charts");
    let with_card = || {
        let mut c = f.cfg();
        c.storage_limited = true;
        c.library_dirs.push(card_lib.clone());
        c
    };
    let without_card = || {
        let mut c = f.cfg();
        c.storage_limited = true;
        c
    };
    fs::create_dir_all(card_lib.join("Set")).unwrap();
    kap(&card_lib.join("Set/a.kap"), 70.0);
    fs::create_dir_all(&f.lib).unwrap();
    kap(&f.lib.join("here.kap"), 71.0);
    let e = open(with_card());
    assert_eq!(nc(&e), 2);
    let id = dhruva_charts::auto_groups::auto_group_id(&card_lib.join("Set"));
    e.set_active_chart_group(Some(&id)).unwrap();
    drop(e);

    // The card is out: Android gives only the first folder.
    let out = f.dir.path().join("card-out");
    fs::rename(&card, &out).unwrap();
    let e = open(without_card());
    assert_eq!(nc(&e), 1);
    let errs = e.chart_errors();
    let msg = error_for(&errs, &card_lib).unwrap_or_else(|| panic!("{errs:?}"));
    assert!(msg.contains(&card_lib.display().to_string()), "{msg}");
    assert!(
        !msg.starts_with(dhruva_engine::NO_ACCESS_PREFIX),
        "not a v0.1.0 folder: {msg}"
    );
    // Put aside, not dropped.
    assert_eq!(e.active_chart_group(), None);
    assert!(
        matches!(e.take_group_notice(), Some(GroupNotice::Unreadable { .. })),
        "the group waits for the card"
    );
    // A rescan still names it.
    let errs = e.set_chart_dirs(vec![]);
    assert!(error_for(&errs, &card_lib).is_some(), "{errs:?}");
    assert!(e.chart_dirs().is_empty());
    drop(e);

    // The card is back: the group applies, as switches.
    fs::rename(&out, &card).unwrap();
    let e = open(with_card());
    assert_eq!(nc(&e), 2);
    applied(&e);
    assert!(error_for(&e.chart_errors(), &card_lib).is_none());
    // Picked again, for what follows.
    e.set_active_chart_group(Some(&id)).unwrap();
    drop(e);

    // Out for longer than a month, the folder is forgotten.
    fs::rename(&card, &out).unwrap();
    let e = open(without_card());
    assert!(error_for(&e.chart_errors(), &card_lib).is_some());
    drop(e);
    f.clock.advance(31 * 24 * 3600);
    let e = open(without_card());
    assert!(error_for(&e.chart_errors(), &card_lib).is_none());
    assert!(matches!(
        e.take_group_notice(),
        Some(GroupNotice::Gone { .. })
    ));
}

/// A card whose folder was out at open and is put back while the app runs
/// is found again by a rescan, without a restart (#168).
#[test]
fn a_card_put_back_while_running_is_found_again() {
    let f = fx();
    let card = f.dir.path().join("card");
    let out = f.dir.path().join("card-out");
    let card_lib = card.join("Charts");
    let with = vec![f.lib.clone(), card_lib.clone()];
    let cfg = |dirs: &[PathBuf]| {
        let mut c = f.cfg();
        c.storage_limited = true;
        c.library_dirs = dirs.to_vec();
        c
    };
    fs::create_dir_all(card_lib.join("Set")).unwrap();
    kap(&card_lib.join("Set/a.kap"), 70.0);
    fs::create_dir_all(&f.lib).unwrap();
    kap(&f.lib.join("here.kap"), 71.0);
    let e = open(cfg(&with));
    assert_eq!(nc(&e), 2);
    let id = dhruva_charts::auto_groups::auto_group_id(&card_lib.join("Set"));
    e.set_active_chart_group(Some(&id)).unwrap();
    drop(e);

    fs::rename(&card, &out).unwrap();
    let e = open(cfg(std::slice::from_ref(&f.lib)));
    assert_eq!(nc(&e), 1);
    assert!(error_for(&e.chart_errors(), &card_lib).is_some());
    assert_eq!(e.active_chart_group(), None);

    fs::rename(&out, &card).unwrap();
    assert!(e.set_library_dirs(with.clone(), false));
    let errs = e.set_chart_dirs(vec![]);
    assert!(error_for(&errs, &card_lib).is_none(), "{errs:?}");
    assert_eq!(nc(&e), 2);
    applied(&e);
    // The same list again changes nothing.
    assert!(!e.set_library_dirs(with, false));
}

/// Failure path: a card taken out while the app runs is named "Cannot
/// find", its charts are not forgotten (#168).
#[test]
fn a_card_taken_out_while_running_is_named_and_its_group_waits() {
    let f = fx();
    let card = f.dir.path().join("card");
    let out = f.dir.path().join("card-out");
    let card_lib = card.join("Charts");
    let with = vec![f.lib.clone(), card_lib.clone()];
    let mut c = f.cfg();
    c.storage_limited = true;
    c.library_dirs = with.clone();
    fs::create_dir_all(card_lib.join("Set")).unwrap();
    kap(&card_lib.join("Set/a.kap"), 70.0);
    fs::create_dir_all(&f.lib).unwrap();
    kap(&f.lib.join("here.kap"), 71.0);
    let e = open(c);
    assert_eq!(nc(&e), 2);
    let id = dhruva_charts::auto_groups::auto_group_id(&card_lib.join("Set"));
    e.set_active_chart_group(Some(&id)).unwrap();

    fs::rename(&card, &out).unwrap();
    assert!(e.set_library_dirs(vec![f.lib.clone()], false));
    let errs = e.set_chart_dirs(vec![]);
    let msg = error_for(&errs, &card_lib).unwrap_or_else(|| panic!("{errs:?}"));
    assert!(msg.contains("Cannot find"), "{msg}");
    assert!(!msg.starts_with(dhruva_engine::NO_ACCESS_PREFIX), "{msg}");
    assert_eq!(nc(&e), 1);
    assert_eq!(e.active_chart_group(), None);
    assert!(
        matches!(e.take_group_notice(), Some(GroupNotice::Unreadable { .. })),
        "the group waits for the card"
    );
    // The card is not made again as an empty folder.
    assert!(!card_lib.exists());
    // Back in: the group applies, as switches.
    fs::rename(&out, &card).unwrap();
    assert!(e.set_library_dirs(with, true));
    assert_eq!(nc(&e), 2);
    applied(&e);
}

/// The waiting group has applied and is gone: of the two charts, the one
/// outside it is switched off.
fn applied(e: &Engine) {
    assert_eq!(e.active_chart_group(), None);
    assert_eq!(e.take_chart_notice(), Some(ChartNotice::GroupCleared));
    assert_eq!(e.take_chart_notice(), None);
}

/// An always-on device that runs for more than a month with the card in
/// still names the card when it is taken out: each refresh counts as
/// "given", even when the list did not change.
#[test]
fn a_card_in_for_over_a_month_without_a_restart_is_still_named_when_out() {
    let f = fx();
    let card = f.dir.path().join("card");
    let out = f.dir.path().join("card-out");
    let card_lib = card.join("Charts");
    let with = vec![f.lib.clone(), card_lib.clone()];
    let mut c = f.cfg();
    c.storage_limited = true;
    c.library_dirs = with.clone();
    fs::create_dir_all(card_lib.join("Set")).unwrap();
    kap(&card_lib.join("Set/a.kap"), 70.0);
    let e = open(c);
    assert_eq!(nc(&e), 1);
    f.clock.advance(31 * 24 * 3600);
    // A resume: the same list, so nothing to scan.
    assert!(!e.set_library_dirs(with.clone(), true));
    fs::rename(&card, &out).unwrap();
    assert!(e.set_library_dirs(vec![f.lib.clone()], false));
    let errs = e.set_chart_dirs(vec![]);
    let msg = error_for(&errs, &card_lib).unwrap_or_else(|| panic!("{errs:?}"));
    assert!(msg.contains("Cannot find"), "{msg}");
}

/// `set_library_dirs` with `rescan` scans on its own and tells listeners.
#[test]
fn set_library_dirs_with_rescan_scans_and_sends_charts_changed() {
    let f = fx();
    let card_lib = f.dir.path().join("card/Charts");
    let e = open(f.cfg());
    let rx = e.subscribe();
    assert_eq!(nc(&e), 0);
    // The folder does not exist yet: it is made, and a chart put in.
    assert!(e.set_library_dirs(vec![f.lib.clone(), card_lib.clone()], false));
    fs::create_dir_all(card_lib.join("Set")).unwrap();
    kap(&card_lib.join("Set/a.kap"), 70.0);
    assert!(e.set_library_dirs(vec![f.lib.clone()], true));
    assert!(e.set_library_dirs(vec![f.lib.clone(), card_lib.clone()], true));
    assert_eq!(nc(&e), 1);
    let evs: Vec<_> = rx.try_iter().collect();
    assert!(evs.contains(&EngineEvent::ChartsChanged), "{evs:?}");
}

/// An import into a card folder that was given after open is accepted.
#[test]
fn an_import_into_a_card_folder_given_later_is_accepted() {
    let f = fx();
    let card_lib = f.dir.path().join("card/Charts");
    let e = open(f.cfg());
    let (_, entries) = f.source(1);
    assert!(matches!(
        e.import_plan(&card_lib, "A", SRC, entries.clone()),
        Err(EngineError::InvalidInput(_))
    ));
    assert!(e.set_library_dirs(vec![f.lib.clone(), card_lib.clone()], false));
    e.import_plan(&card_lib, "A", SRC, entries).unwrap();
}

// ---- The Charts folder's own automatic group ----

fn auto_ids(e: &Engine) -> Vec<String> {
    e.list_auto_chart_groups()
        .into_iter()
        .map(|g| g.id)
        .collect()
}

fn auto_id(p: &Path) -> String {
    dhruva_charts::auto_groups::auto_group_id(p)
}

/// A chart in the library itself, one in a set below it, and one in a
/// folder of the user's outside it.
fn library_and_outside(f: &Fx) -> PathBuf {
    let out = f.dir.path().join("mine");
    fs::create_dir_all(f.lib.join("Set")).unwrap();
    fs::create_dir_all(&out).unwrap();
    kap(&f.lib.join("a.kap"), 70.0);
    kap(&f.lib.join("Set/b.kap"), 72.0);
    kap(&out.join("c.kap"), 74.0);
    out
}

#[test]
fn the_charts_folder_has_no_group_of_its_own_when_it_is_all_charts() {
    let f = fx();
    fs::create_dir_all(f.lib.join("Set")).unwrap();
    kap(&f.lib.join("a.kap"), 70.0);
    kap(&f.lib.join("Set/b.kap"), 72.0);
    let e = open(f.cfg());
    assert_eq!(auto_ids(&e), [auto_id(&f.lib.join("Set"))]);
    assert!(
        e.set_active_chart_group(Some(&auto_id(&f.lib))).is_err(),
        "a group that is not listed cannot be picked"
    );
}

#[test]
fn the_charts_folder_keeps_its_group_when_other_charts_exist() {
    let f = fx();
    let out = library_and_outside(&f);
    let e = open(f.cfg());
    e.set_chart_dirs(vec![out.clone()]);
    assert!(
        auto_ids(&e).contains(&auto_id(&f.lib)),
        "{:?}",
        auto_ids(&e)
    );
    assert!(auto_ids(&e).contains(&auto_id(&out)));
}

#[test]
fn an_active_charts_folder_group_that_becomes_all_charts_is_dropped_quietly() {
    let f = fx();
    let out = library_and_outside(&f);
    let e = open(f.cfg());
    e.set_chart_dirs(vec![out.clone()]);
    e.set_active_chart_group(Some(&auto_id(&f.lib))).unwrap();
    e.set_chart_dirs(vec![]);
    assert_eq!(e.active_chart_group(), None);
    assert_eq!(e.take_group_notice(), None);
    assert!(!auto_ids(&e).contains(&auto_id(&f.lib)));
    // Saved as all charts: more charts later do not bring the group back.
    e.set_chart_dirs(vec![out]);
    assert_eq!(e.active_chart_group(), None);
    drop(e);
    assert_eq!(open(f.cfg()).active_chart_group(), None);
}

#[test]
fn a_saved_charts_folder_group_that_is_all_charts_is_dropped_at_start() {
    let f = fx();
    let out = library_and_outside(&f);
    {
        let e = open(f.cfg());
        e.set_chart_dirs(vec![out.clone()]);
        e.set_active_chart_group(Some(&auto_id(&f.lib))).unwrap();
    }
    fs::remove_file(out.join("c.kap")).unwrap();
    let e = open(f.cfg());
    assert_eq!(e.active_chart_group(), None);
    assert_eq!(e.take_group_notice(), None);
}

#[test]
fn a_listed_folder_that_is_not_there_is_missing() {
    let f = fx();
    let gone = f.dir.path().join("usb/charts");
    let e = open(f.cfg());
    let errs = e.set_chart_dirs(vec![gone.clone()]);
    let msg = error_for(&errs, &gone).unwrap_or_else(|| panic!("{errs:?}"));
    assert_eq!(
        dhruva_engine::chart_problem(msg),
        dhruva_engine::ChartProblem::Missing,
        "{msg}"
    );
}

#[cfg(unix)]
#[test]
fn a_folder_that_may_not_be_read_has_no_access() {
    use std::os::unix::fs::PermissionsExt;
    let f = fx();
    let locked = f.dir.path().join("locked");
    fs::create_dir_all(&locked).unwrap();
    let mode = |m| fs::set_permissions(&locked, fs::Permissions::from_mode(m)).unwrap();
    mode(0o000);
    // Root reads it anyway: the kinds are tested in dhruva-charts.
    if fs::read_dir(&locked).is_ok() {
        mode(0o755);
        return;
    }
    let e = open(f.cfg());
    let errs = e.set_chart_dirs(vec![locked.clone()]);
    mode(0o755);
    let msg = error_for(&errs, &locked).unwrap_or_else(|| panic!("{errs:?}"));
    assert_eq!(
        dhruva_engine::chart_problem(msg),
        dhruva_engine::ChartProblem::NoAccess,
        "{msg}"
    );
}

#[test]
fn a_charts_folder_group_is_not_quietly_dropped_while_another_folder_cannot_be_read() {
    let f = fx();
    let out = library_and_outside(&f);
    let e = open(f.cfg());
    e.set_chart_dirs(vec![out.clone()]);
    let id = auto_id(&f.lib);
    e.set_active_chart_group(Some(&id)).unwrap();
    // The other folder's drive is unplugged for a moment: the group still
    // counts, so it is cleared with its notice, not dropped as All charts.
    // What is out shows when it is back.
    let away = f.dir.path().join("away");
    fs::rename(&out, &away).unwrap();
    e.set_chart_dirs(vec![out.clone()]);
    applied(&e);
    fs::rename(&away, &out).unwrap();
    e.set_chart_dirs(vec![out]);
    assert_eq!(e.take_chart_notice(), None);
}
