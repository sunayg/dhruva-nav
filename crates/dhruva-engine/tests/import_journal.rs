// SPDX-License-Identifier: GPL-3.0-or-later
//! Chart import journal: JOB, DONE, LOCK, start-up rules, resume planning.

use dhruva_engine::import::{
    DONE_NAME, DoneLog, ImportError, ImportPlan, JOB_NAME, SourceEntry, list_stale, lock_staging,
    margin_bytes, plan, read_done, read_job, resume_plan, stopped_import, write_job,
};
use std::fs;
use std::io;
use std::path::Path;

const SRC: &str = "content://tree/charts";

fn entry(rel: &str, size: u64, ms: i64) -> SourceEntry {
    SourceEntry {
        rel_path: rel.to_owned(),
        size,
        modified_ms: ms,
        doc: format!("content://doc/{rel}"),
    }
}

fn plenty(_: &Path) -> io::Result<u64> {
    Ok(1 << 40)
}

fn planned(root: &Path, entries: Vec<SourceEntry>) -> ImportPlan {
    plan(root, "Set", SRC, entries, plenty).unwrap()
}

/// A staged file of the right size, named in DONE.
fn finish(p: &ImportPlan, log: &mut DoneLog, e: &SourceEntry) {
    let path = p.staging.join(&e.rel_path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![7u8; e.size as usize]).unwrap();
    log.add(e).unwrap();
}

#[test]
fn job_round_trips() {
    let d = tempfile::tempdir().unwrap();
    let es = vec![entry("a.kap", 10, 5), entry("sub/b.kap", 20, 6)];
    let p = planned(d.path(), es.clone());
    write_job(&p).unwrap();
    let job = read_job(&p.staging).unwrap();
    assert_eq!(job.id, p.id);
    assert_eq!(job.dest, p.dest);
    assert!(!job.update);
    assert_eq!(job.source, SRC);
    assert_eq!(job.entries, es);
    assert!(!p.staging.join("JOB.tmp").exists());
}

#[test]
fn job_is_atomic() {
    let d = tempfile::tempdir().unwrap();
    let p = planned(d.path(), vec![entry("a.kap", 10, 5)]);
    write_job(&p).unwrap();
    let good = fs::read(p.staging.join(JOB_NAME)).unwrap();
    fs::remove_file(p.staging.join(JOB_NAME)).unwrap();
    fs::write(p.staging.join("JOB.tmp"), &good).unwrap();
    assert!(read_job(&p.staging).is_none());
    // A cut-short or foreign JOB is no job either.
    fs::write(p.staging.join(JOB_NAME), &good[..good.len() / 2]).unwrap();
    assert!(read_job(&p.staging).is_none());
    fs::write(p.staging.join(JOB_NAME), b"garbage").unwrap();
    assert!(read_job(&p.staging).is_none());
}

#[test]
fn job_with_unsafe_name_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let p = planned(d.path(), vec![entry("a.kap", 10, 5)]);
    write_job(&p).unwrap();
    let text = fs::read_to_string(p.staging.join(JOB_NAME)).unwrap();
    fs::write(
        p.staging.join(JOB_NAME),
        text.replace("\"a.kap\"", "\"../a.kap\""),
    )
    .unwrap();
    assert!(read_job(&p.staging).is_none());
}

#[test]
fn done_ignores_torn_line() {
    let d = tempfile::tempdir().unwrap();
    let mut log = DoneLog::open(d.path()).unwrap();
    log.add(&entry("a", 1, 2)).unwrap();
    log.add(&entry("b", 3, 4)).unwrap();
    drop(log);
    let mut f = fs::OpenOptions::new()
        .append(true)
        .open(d.path().join(DONE_NAME))
        .unwrap();
    io::Write::write_all(&mut f, b"{\"p\":\"a").unwrap();
    let got = read_done(d.path());
    assert_eq!(got.len(), 2);
    assert!(got.contains(&("a".to_owned(), 1, 2)));
    assert!(got.contains(&("b".to_owned(), 3, 4)));
}

#[test]
fn list_stale_keeps_newest_job_folder_and_skips_locked() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let keep = planned(root, vec![entry("a", 1, 1)]);
    let old = planned(root, vec![entry("b", 1, 1)]);
    let locked = planned(root, vec![entry("c", 1, 1)]);
    // `write_job` stamps the time; make the order certain.
    write_job(&old).unwrap();
    let text = fs::read_to_string(old.staging.join(JOB_NAME)).unwrap();
    let at = text.find("\"created_ms\":").unwrap();
    let end = text[at..].find('}').unwrap() + at;
    let text = format!("{}\"created_ms\":1{}", &text[..at], &text[end..]);
    fs::write(old.staging.join(JOB_NAME), text).unwrap();
    write_job(&keep).unwrap();
    write_job(&locked).unwrap();
    let plain = root.join(".importing-plain");
    fs::create_dir_all(plain.join("x")).unwrap();
    // The locked folder is the newest of all, yet is not even listed.
    let _held = lock_staging(&locked.staging).unwrap();
    let mut got = list_stale(root);
    got.sort();
    let mut want = vec![old.staging.clone(), plain];
    want.sort();
    assert_eq!(got, want);
    assert!(keep.staging.exists() && locked.staging.exists());
}

#[test]
fn list_stale_rolls_forward_moves_before_job() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let p = planned(root, vec![entry("a.kap", 4, 1)]);
    write_job(&p).unwrap();
    // A complete MOVES list wins over JOB: the update is committed.
    fs::write(p.staging.join("a.kap"), b"data").unwrap();
    fs::write(p.staging.join("MOVES"), "{\"dest\":\"Set\"}\n\"a.kap\"\n").unwrap();
    let got = list_stale(root);
    assert_eq!(got, vec![p.staging.clone()]);
    assert_eq!(fs::read(root.join("Set/a.kap")).unwrap(), b"data");
}

#[test]
fn stopped_import_reports_progress() {
    let d = tempfile::tempdir().unwrap();
    let es = vec![entry("a", 10, 1), entry("b", 20, 1), entry("c", 30, 1)];
    let p = planned(d.path(), es.clone());
    write_job(&p).unwrap();
    let mut log = DoneLog::open(&p.staging).unwrap();
    log.add(&es[1]).unwrap();
    drop(log);
    let s = stopped_import(d.path()).unwrap();
    assert_eq!(s.id, p.id);
    assert_eq!(s.staging, p.staging);
    assert_eq!(s.dest, p.dest);
    assert_eq!(s.source, SRC);
    assert_eq!((s.total_bytes, s.done_bytes), (60, 20));
    assert_eq!((s.files, s.files_done), (3, 1));
    // Held by a runner: not stopped.
    let _held = lock_staging(&p.staging).unwrap();
    assert!(stopped_import(d.path()).is_none());
}

#[test]
fn resume_plan_skips_done() {
    let d = tempfile::tempdir().unwrap();
    let es = vec![entry("a", 10, 1), entry("b", 20, 1), entry("c", 30, 1)];
    let p = planned(d.path(), es.clone());
    write_job(&p).unwrap();
    let mut log = DoneLog::open(&p.staging).unwrap();
    finish(&p, &mut log, &es[0]);
    drop(log);
    let r = resume_plan(d.path(), &p.id, es.clone(), plenty).unwrap();
    assert_eq!(r.id, p.id);
    assert_eq!(r.staging, p.staging);
    assert_eq!(r.dest, p.dest);
    assert_eq!(r.copy, es);
    assert_eq!(r.sources, vec![0, 1, 2]);
    assert_eq!(r.done, vec![true, false, false]);
    assert_eq!(r.total_bytes, 60);
    assert_eq!(r.bytes, 50);
    assert!(r.fits);
    assert_eq!(r.source, SRC);
}

#[test]
fn resume_plan_recopies_changed_and_drops_gone() {
    let d = tempfile::tempdir().unwrap();
    let es = vec![entry("a", 10, 1), entry("gone", 5, 1)];
    let p = planned(d.path(), es.clone());
    write_job(&p).unwrap();
    let mut log = DoneLog::open(&p.staging).unwrap();
    finish(&p, &mut log, &es[0]);
    finish(&p, &mut log, &es[1]);
    drop(log);
    // `a` grew; `gone` left the source.
    let r = resume_plan(d.path(), &p.id, vec![entry("a", 11, 1)], plenty).unwrap();
    assert_eq!(r.done, vec![false]);
    assert_eq!(r.copy.len(), 1);
    assert_eq!(r.bytes, 11);
    // The set equals the new listing: the staged copy of `gone` is removed.
    assert!(!p.staging.join("gone").exists());
    // An empty listing is an error.
    match resume_plan(d.path(), &p.id, vec![], plenty) {
        Err(ImportError::Io { source, .. }) => {
            assert_eq!(source.kind(), io::ErrorKind::NotFound)
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn resume_plan_needs_file_in_staging() {
    let d = tempfile::tempdir().unwrap();
    let es = vec![entry("a", 10, 1), entry("b", 20, 1)];
    let p = planned(d.path(), es.clone());
    write_job(&p).unwrap();
    let mut log = DoneLog::open(&p.staging).unwrap();
    finish(&p, &mut log, &es[0]);
    log.add(&es[1]).unwrap(); // named, but never staged
    drop(log);
    let r = resume_plan(d.path(), &p.id, es, plenty).unwrap();
    assert_eq!(r.done, vec![true, false]);
}

#[test]
fn resume_plan_space_counts_only_remaining() {
    let d = tempfile::tempdir().unwrap();
    let es = vec![entry("a", 400_000_000, 1), entry("b", 600_000_000, 1)];
    let p = planned(d.path(), es.clone());
    write_job(&p).unwrap();
    let mut log = DoneLog::open(&p.staging).unwrap();
    let a = es[0].clone();
    // Stage `a` by hand: a sparse file of the right size.
    let f = fs::File::create({
        fs::create_dir_all(&p.staging).unwrap();
        p.staging.join("a")
    })
    .unwrap();
    f.set_len(a.size).unwrap();
    log.add(&a).unwrap();
    drop(log);
    let need = 600_000_000 + margin_bytes(600_000_000);
    let exact = resume_plan(d.path(), &p.id, es.clone(), |_| Ok(need)).unwrap();
    assert!(exact.fits);
    assert_eq!(exact.bytes, 600_000_000);
    let short = resume_plan(d.path(), &p.id, es, |_| Ok(need - 1)).unwrap();
    assert!(!short.fits);
}

#[test]
fn job_stores_a_folder_name_not_a_path() {
    let d = tempfile::tempdir().unwrap();
    let p = planned(d.path(), vec![entry("a.kap", 10, 5)]);
    write_job(&p).unwrap();
    let text = fs::read_to_string(p.staging.join(JOB_NAME)).unwrap();
    assert!(text.lines().next().unwrap().contains("\"dest\":\"Set\""));
    // A path, or a name that is not allowed, is no job.
    for bad in ["../Set", "/etc/x", ".importing-x", ""] {
        fs::write(
            p.staging.join(JOB_NAME),
            text.replace("\"dest\":\"Set\"", &format!("\"dest\":{bad:?}")),
        )
        .unwrap();
        assert!(read_job(&p.staging).is_none(), "{bad}");
    }
    // The folder moves with the Charts folder.
    fs::write(p.staging.join(JOB_NAME), &text).unwrap();
    assert_eq!(read_job(&p.staging).unwrap().dest, d.path().join("Set"));
}

#[test]
fn our_own_names_are_refused_without_case() {
    let d = tempfile::tempdir().unwrap();
    for rel in ["job", "Done", "lock", "moves", "Moves.TMP", "JOB.tmp"] {
        let r = plan(d.path(), "Set", SRC, vec![entry(rel, 1, 1)], plenty);
        assert!(
            matches!(r, Err(ImportError::BadName(_))),
            "{rel}: {:?}",
            r.map(|p| p.copy.len())
        );
    }
    // Only the top level is ours.
    assert!(plan(d.path(), "Set", SRC, vec![entry("sub/job", 1, 1)], plenty).is_ok());
}

#[test]
fn resume_plan_refuses_a_committed_move_list() {
    let d = tempfile::tempdir().unwrap();
    let es = vec![entry("a.kap", 10, 5)];
    let p = planned(d.path(), es.clone());
    write_job(&p).unwrap();
    fs::write(p.staging.join("MOVES"), "{\"dest\":\"Set\"}\n\"a.kap\"\n").unwrap();
    let r = resume_plan(d.path(), &p.id, es, plenty);
    assert!(matches!(r, Err(ImportError::Folder { ref what, .. }) if what == "import"));
}

#[test]
fn list_stale_skips_a_registered_job_even_when_flock_is_not_implemented() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let live = planned(root, vec![entry("c", 1, 1)]);
    fs::create_dir_all(&live.staging).unwrap();
    dhruva_engine::import::force_lock_errno(&live.staging, 38);
    let _held = lock_staging(&live.staging).unwrap();
    assert!(list_stale(root).is_empty());
    assert!(live.staging.exists());
    // Given back, the folder is no one's.
    drop(_held);
    assert_eq!(list_stale(root), vec![live.staging.clone()]);
}

#[test]
fn resume_plan_counts_a_partly_copied_file_as_free_space() {
    let d = tempfile::tempdir().unwrap();
    let es = vec![entry("a", 400_000_000, 1), entry("b", 600_000_000, 1)];
    let p = planned(d.path(), es.clone());
    write_job(&p).unwrap();
    fs::create_dir_all(&p.staging).unwrap();
    let mut log = DoneLog::open(&p.staging).unwrap();
    fs::File::create(p.staging.join("a"))
        .unwrap()
        .set_len(400_000_000)
        .unwrap();
    log.add(&es[0]).unwrap();
    drop(log);
    // `b` was cut at 500 MB: on disk, not in DONE. It is copied again from
    // the start over the same space.
    fs::File::create(p.staging.join("b"))
        .unwrap()
        .set_len(500_000_000)
        .unwrap();
    let need = 600_000_000 + margin_bytes(600_000_000);
    let free = need - 500_000_000;
    let r = resume_plan(d.path(), &p.id, es.clone(), |_| Ok(free)).unwrap();
    assert_eq!(r.bytes, 600_000_000);
    assert!(r.fits, "{} free, need {need}", r.free_bytes);
    // Not by more than that space.
    let r = resume_plan(d.path(), &p.id, es, |_| Ok(free - 1)).unwrap();
    assert!(!r.fits);
}
