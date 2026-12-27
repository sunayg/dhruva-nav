// SPDX-License-Identifier: GPL-3.0-or-later
//! The import job: workers copy, the journal keeps what is done.

use dhruva_engine::import::{
    self, ImportError, ImportPlan, SourceEntry, plan, read_done, resume_plan, stopped_import,
};
use dhruva_engine::import_job::{self, Job, JobEnd, JobObserver};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

const SRC: &str = "content://tree/charts";

fn plenty(_: &Path) -> io::Result<u64> {
    Ok(1 << 40)
}

fn entry(rel: &str, size: u64) -> SourceEntry {
    SourceEntry {
        rel_path: rel.to_owned(),
        size,
        modified_ms: 1_700_000_000_000,
        doc: format!("content://doc/{rel}"),
    }
}

fn data_for(e: &SourceEntry) -> Vec<u8> {
    let seed = e.rel_path.bytes().map(usize::from).sum::<usize>();
    (0..e.size as usize)
        .map(|k| ((seed + k) % 251) as u8)
        .collect()
}

fn set_of(root: &Path, n: usize) -> ImportPlan {
    let es = (0..n)
        .map(|i| entry(&format!("f{i:03}.kap"), 1000 + (i as u64 * 977) % 49_000))
        .collect();
    plan(root, "Set", SRC, es, plenty).unwrap()
}

/// Counts how many readers were made for each file.
type Opens = Arc<Mutex<HashMap<String, usize>>>;

struct Counted {
    inner: Cursor<Vec<u8>>,
}

impl Read for Counted {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.inner.read(b)
    }
}

fn reader(job: &Job, i: usize, opens: &Opens) -> Counted {
    let e = &job.plan().copy[i];
    *opens.lock().unwrap().entry(e.rel_path.clone()).or_default() += 1;
    Counted {
        inner: Cursor::new(data_for(e)),
    }
}

fn drive(job: &Arc<Job>, workers: usize, opens: &Opens) -> JobEnd {
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                while let Some((i, _)) = job.next() {
                    let _ = job.copy(i, reader(job, i, opens));
                }
            });
        }
    });
    job.finish()
}

fn new_opens() -> Opens {
    Arc::default()
}

fn check_set(dest: &Path, p: &ImportPlan) {
    for e in &p.copy {
        assert_eq!(fs::read(dest.join(&e.rel_path)).unwrap(), data_for(e));
    }
}

#[test]
fn one_worker_imports_set() {
    let d = tempfile::tempdir().unwrap();
    let p = set_of(d.path(), 3);
    let job = import_job::start(p.clone()).unwrap();
    let JobEnd::Done(dest) = drive(&job, 1, &new_opens()) else {
        panic!("not done")
    };
    assert_eq!(dest, p.dest);
    check_set(&dest, &p);
    assert!(!p.staging.exists());
    for n in ["JOB", "JOB.tmp", "DONE", "LOCK"] {
        assert!(!dest.join(n).exists(), "{n} reached the set");
    }
    assert!(import_job::get(job.id()).is_none());
}

#[test]
fn four_workers_copy_each_file_once() {
    let d = tempfile::tempdir().unwrap();
    let p = set_of(d.path(), 200);
    let job = import_job::start(p.clone()).unwrap();
    let opens = new_opens();
    let end = drive(&job, 4, &opens);
    assert!(matches!(end, JobEnd::Done(_)), "{end:?}");
    let opens = opens.lock().unwrap();
    assert_eq!(opens.len(), 200);
    assert!(opens.values().all(|&n| n == 1));
    let s = job.snapshot();
    assert_eq!(s.bytes_done, p.total_bytes);
    assert_eq!(s.files_done, 200);
    check_set(&p.dest, &p);
}

struct HalfThenFail {
    left: usize,
}

impl Read for HalfThenFail {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Err(io::Error::other("provider went away"));
        }
        let n = b.len().min(self.left);
        b[..n].fill(1);
        self.left -= n;
        Ok(n)
    }
}

fn fail_second(job: &Arc<Job>) -> JobEnd {
    let opens = new_opens();
    while let Some((i, _)) = job.next() {
        if i == 2 {
            let half = job.plan().copy[i].size as usize / 2;
            let _ = job.copy(i, HalfThenFail { left: half });
        } else {
            let _ = job.copy(i, reader(job, i, &opens));
        }
    }
    job.finish()
}

#[test]
fn done_written_only_after_copy() {
    let d = tempfile::tempdir().unwrap();
    let p = set_of(d.path(), 5);
    let job = import_job::start(p.clone()).unwrap();
    fail_second(&job);
    let done = read_done(&p.staging);
    let has = |i: usize| {
        let e = &p.copy[i];
        done.contains(&(e.rel_path.clone(), e.size, e.modified_ms))
    };
    assert!(has(0) && has(1) && !has(2));
}

#[test]
fn read_error_stops_resumable() {
    let d = tempfile::tempdir().unwrap();
    let p = set_of(d.path(), 5);
    let job = import_job::start(p.clone()).unwrap();
    let JobEnd::Stopped(Some(msg)) = fail_second(&job) else {
        panic!("not stopped with a message")
    };
    assert!(
        msg.starts_with(&format!("{}:", p.copy[2].rel_path)),
        "{msg}"
    );
    assert!(p.staging.join("JOB").exists());
    let s = stopped_import(d.path()).unwrap();
    assert_eq!(s.files_done, 2);
    let r = resume_plan(d.path(), &s.id, p.copy.clone(), plenty).unwrap();
    assert_eq!(r.done, vec![true, true, false, false, false]);
    let job = import_job::start(r).unwrap();
    let JobEnd::Done(dest) = drive(&job, 2, &new_opens()) else {
        panic!("resume did not finish")
    };
    check_set(&dest, &p);
    assert!(!dest.join("JOB").exists());
}

#[test]
fn disk_full_stops_resumable() {
    let d = tempfile::tempdir().unwrap();
    let p = set_of(d.path(), 4);
    let job = import_job::start(p.clone()).unwrap();
    job.fail_writes_for(1);
    let end = drive(&job, 1, &new_opens());
    let JobEnd::Stopped(Some(msg)) = end else {
        panic!("{end:?}")
    };
    assert!(msg.contains("not enough free space"), "{msg}");
    assert!(msg.contains(&p.copy[1].rel_path), "{msg}");
    let s = stopped_import(d.path()).unwrap();
    assert_eq!(s.files_done, 1);
    let r = resume_plan(d.path(), &s.id, p.copy.clone(), plenty).unwrap();
    let job = import_job::start(r).unwrap();
    assert!(matches!(drive(&job, 1, &new_opens()), JobEnd::Done(_)));
}

#[test]
fn stop_keeps_copy() {
    let d = tempfile::tempdir().unwrap();
    let p = set_of(d.path(), 5);
    let job = import_job::start(p.clone()).unwrap();
    let opens = new_opens();
    for _ in 0..2 {
        let (i, _) = job.next().unwrap();
        job.copy(i, reader(&job, i, &opens)).unwrap();
    }
    job.stop();
    assert!(job.next().is_none());
    assert_eq!(job.finish(), JobEnd::Stopped(None));
    assert_eq!(read_done(&p.staging).len(), 2);
    assert_eq!(stopped_import(d.path()).unwrap().files_done, 2);
}

#[test]
fn cancel_deletes_staging() {
    let d = tempfile::tempdir().unwrap();
    let p = set_of(d.path(), 5);
    let job = import_job::start(p.clone()).unwrap();
    let opens = new_opens();
    let (i, _) = job.next().unwrap();
    job.copy(i, reader(&job, i, &opens)).unwrap();
    job.cancel();
    assert!(job.next().is_none());
    assert_eq!(job.finish(), JobEnd::Cancelled);
    assert!(!p.staging.exists());
    assert!(!p.dest.exists());
}

#[derive(Default)]
struct Obs {
    commits: Mutex<Vec<String>>,
    ended: Mutex<Vec<JobEnd>>,
}

impl JobObserver for Obs {
    fn progress(&self, _: &str, _: u64, _: u64) {}
    fn commit(&self, plan: &ImportPlan) -> Result<PathBuf, ImportError> {
        self.commits.lock().unwrap().push(plan.id.clone());
        import::commit(plan)
    }
    fn ended(&self, _: &str, end: &JobEnd) {
        self.ended.lock().unwrap().push(end.clone());
    }
}

#[test]
fn observer_does_commit_and_gets_end() {
    let d = tempfile::tempdir().unwrap();
    let p = set_of(d.path(), 3);
    let job = import_job::start(p.clone()).unwrap();
    let obs = Arc::new(Obs::default());
    let weak: Weak<Obs> = Arc::downgrade(&obs);
    job.attach(weak);
    assert!(matches!(drive(&job, 2, &new_opens()), JobEnd::Done(_)));
    assert_eq!(*obs.commits.lock().unwrap(), vec![p.id.clone()]);
    assert_eq!(
        *obs.ended.lock().unwrap(),
        vec![JobEnd::Done(p.dest.clone())]
    );
}

#[test]
fn dead_observer_commits_directly() {
    let d = tempfile::tempdir().unwrap();
    let p = set_of(d.path(), 3);
    let job = import_job::start(p.clone()).unwrap();
    let obs = Arc::new(Obs::default());
    let weak: Weak<Obs> = Arc::downgrade(&obs);
    job.attach(weak);
    drop(obs);
    assert!(matches!(drive(&job, 1, &new_opens()), JobEnd::Done(_)));
    check_set(&p.dest, &p);
}

#[test]
fn second_job_in_same_root_refused() {
    let d = tempfile::tempdir().unwrap();
    let a = set_of(d.path(), 2);
    let b = plan(d.path(), "Other", SRC, vec![entry("x.kap", 10)], plenty).unwrap();
    let job = import_job::start(a).unwrap();
    let r = import_job::start(b);
    assert!(matches!(
        r,
        Err(ImportError::Folder { ref what, ref source })
            if what == "import" && source.kind() == io::ErrorKind::AlreadyExists
    ));
    assert!(Arc::ptr_eq(
        &import_job::running_in(d.path()).unwrap(),
        &job
    ));
    assert!(Arc::ptr_eq(&import_job::get(job.id()).unwrap(), &job));
    job.stop();
    job.finish();
    assert!(import_job::running_in(d.path()).is_none());
}

#[test]
fn plan_that_does_not_fit_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let p = plan(d.path(), "Set", SRC, vec![entry("x.kap", 10)], |_| Ok(5)).unwrap();
    assert!(matches!(
        import_job::start(p),
        Err(ImportError::NoRoom { .. })
    ));
}

#[test]
fn kill_mid_copy_recopies_unfinished() {
    let d = tempfile::tempdir().unwrap();
    let p = set_of(d.path(), 4);
    let job = import_job::start(p.clone()).unwrap();
    let opens = new_opens();
    for _ in 0..2 {
        let (i, _) = job.next().unwrap();
        job.copy(i, reader(&job, i, &opens)).unwrap();
    }
    // File 2 reached the disk at full size but the app died before DONE.
    fs::write(p.staging.join(&p.copy[2].rel_path), data_for(&p.copy[2])).unwrap();
    job.forget();
    drop(job);
    assert!(import_job::running_in(d.path()).is_none());
    let s = stopped_import(d.path()).unwrap();
    assert_eq!(s.files_done, 2);
    let r = resume_plan(d.path(), &s.id, p.copy.clone(), plenty).unwrap();
    assert_eq!(r.done, vec![true, true, false, false]);
    let job = import_job::start(r).unwrap();
    let opens = new_opens();
    assert!(matches!(drive(&job, 1, &opens), JobEnd::Done(_)));
    assert_eq!(opens.lock().unwrap().len(), 2);
    check_set(&p.dest, &p);
}
