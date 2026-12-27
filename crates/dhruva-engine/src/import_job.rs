// SPDX-License-Identifier: GPL-3.0-or-later
//! A running chart import, shared by every thread of the process.
//!
//! Worker threads ask the job for the next file ([`Job::next`]), open it, and
//! hand the bytes to [`Job::copy`]. A file is named in `DONE` only after it
//! was written and synced. The job outlives the engine that started it: an
//! engine attaches an observer, and without a live one the job commits the
//! set itself.

use crate::import::{
    self, DoneLog, ImportError, ImportPlan, SourceEntry, lock_staging, margin_bytes, write_job,
};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// Progress is passed on at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// How a job ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobEnd {
    /// The set is in place.
    Done(PathBuf),
    /// Stopped with the staging folder kept, so it can resume. `Some(why)`
    /// for a failure (the file is named), `None` for a user or Android stop.
    Stopped(Option<String>),
    /// Cancelled; the staging folder is gone.
    Cancelled,
}

/// What an attached engine does for a job.
pub trait JobObserver: Send + Sync {
    fn progress(&self, id: &str, bytes_done: u64, bytes_total: u64);
    /// Move the finished set into place (under the engine's catalog lock,
    /// then rescan).
    fn commit(&self, plan: &ImportPlan) -> Result<PathBuf, ImportError>;
    fn ended(&self, id: &str, end: &JobEnd);
}

/// Where a job stands. Bytes and files count those done before a resume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobSnapshot {
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: usize,
    pub files_total: usize,
    /// `finish` has started.
    pub ending: bool,
}

struct State {
    claimed: Vec<bool>,
    done: Vec<bool>,
    /// First index that may be unclaimed.
    cursor: usize,
    /// Bytes of finished files.
    bytes_done: u64,
    /// Bytes of files being copied now, by index.
    inflight: Vec<u64>,
    files_done: usize,
    done_log: DoneLog,
    error: Option<String>,
    last_progress: Option<Instant>,
}

pub struct Job {
    plan: ImportPlan,
    root: PathBuf,
    /// Set by stop and cancel: copies in progress end at their next chunk.
    interrupt: AtomicBool,
    stop: AtomicBool,
    cancel: AtomicBool,
    ending: AtomicBool,
    /// Held across the whole of `finish`; holds the end once there is one.
    finished: Mutex<Option<JobEnd>>,
    state: Mutex<State>,
    observer: Mutex<Option<Weak<dyn JobObserver>>>,
    lock: Mutex<Option<import::StagingLock>>,
    /// Test hook: writes for this file index fail with a full disk.
    fail_writes: AtomicUsize,
    /// Test hooks: creating / syncing this file index fails with ENOSPC.
    fail_create: AtomicUsize,
    fail_sync: AtomicUsize,
    /// Test hook: the free space "now" (`u64::MAX`: ask the disk).
    free_now: AtomicU64,
}

static JOBS: Mutex<Vec<Arc<Job>>> = Mutex::new(Vec::new());

fn jobs() -> MutexGuard<'static, Vec<Arc<Job>>> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

fn norm(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn busy() -> ImportError {
    ImportError::Folder {
        what: "import".to_owned(),
        source: io::ErrorKind::AlreadyExists.into(),
    }
}

/// Start (or resume) the copy of `plan`: take the staging folder's lock,
/// write `JOB`, open `DONE` and register the job.
pub fn start(plan: ImportPlan) -> Result<Arc<Job>, ImportError> {
    if !plan.fits {
        return Err(ImportError::NoRoom {
            need_bytes: plan.bytes.saturating_add(margin_bytes(plan.bytes)),
            free_bytes: plan.free_bytes,
        });
    }
    let root = plan
        .staging
        .parent()
        .ok_or_else(|| ImportError::BadName(plan.staging.display().to_string()))?
        .to_path_buf();
    let mut reg = jobs();
    if reg.iter().any(|j| norm(&j.root) == norm(&root)) {
        return Err(busy());
    }
    let folder = |source| ImportError::Folder {
        what: "import".to_owned(),
        source,
    };
    fs::create_dir_all(&plan.staging).map_err(folder)?;
    let file = lock_staging(&plan.staging).map_err(|e| {
        if e.kind() == io::ErrorKind::WouldBlock {
            busy()
        } else {
            folder(e)
        }
    })?;
    // Always rewritten, also on resume: cheap, atomic, keeps totals right.
    write_job(&plan)?;
    let done_log = DoneLog::open(&plan.staging).map_err(folder)?;
    let n = plan.copy.len();
    let done = plan.done.clone();
    let files_done = done.iter().filter(|d| **d).count();
    let state = State {
        claimed: done.clone(),
        done,
        cursor: 0,
        bytes_done: plan.total_bytes.saturating_sub(plan.bytes),
        inflight: vec![0; n],
        files_done,
        done_log,
        error: None,
        last_progress: None,
    };
    let job = Arc::new(Job {
        plan,
        root,
        interrupt: AtomicBool::new(false),
        stop: AtomicBool::new(false),
        cancel: AtomicBool::new(false),
        ending: AtomicBool::new(false),
        finished: Mutex::new(None),
        state: Mutex::new(state),
        observer: Mutex::new(None),
        lock: Mutex::new(Some(file)),
        fail_writes: AtomicUsize::new(usize::MAX),
        fail_create: AtomicUsize::new(usize::MAX),
        fail_sync: AtomicUsize::new(usize::MAX),
        free_now: AtomicU64::new(u64::MAX),
    });
    reg.push(job.clone());
    Ok(job)
}

pub fn get(id: &str) -> Option<Arc<Job>> {
    jobs().iter().find(|j| j.plan.id == id).cloned()
}

/// The job running in the Charts folder `root`, if any.
pub fn running_in(root: &Path) -> Option<Arc<Job>> {
    let want = norm(root);
    jobs().iter().find(|j| norm(&j.root) == want).cloned()
}

/// A writer that is always out of space.
struct Full;

impl Write for Full {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::StorageFull.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Job {
    pub fn id(&self) -> &str {
        &self.plan.id
    }

    pub fn plan(&self) -> &ImportPlan {
        &self.plan
    }

    /// Replace the observer (an earlier one is dropped).
    pub fn attach(&self, o: Weak<dyn JobObserver>) {
        *lock(&self.observer) = Some(o);
    }

    fn observer(&self) -> Option<Arc<dyn JobObserver>> {
        lock(&self.observer).as_ref().and_then(Weak::upgrade)
    }

    /// The next file not done and not claimed, with its document URI. `None`
    /// when none is left, or a stop, cancel or failure was asked.
    pub fn next(&self) -> Option<(usize, String)> {
        if self.interrupt.load(Ordering::Relaxed) {
            return None;
        }
        let mut st = lock(&self.state);
        if st.error.is_some() {
            return None;
        }
        while st.cursor < st.claimed.len() {
            let i = st.cursor;
            st.cursor += 1;
            if !st.claimed[i] {
                st.claimed[i] = true;
                return Some((i, self.plan.copy[i].doc.clone()));
            }
        }
        None
    }

    fn entry(&self, index: usize) -> Result<&SourceEntry, ImportError> {
        self.plan
            .copy
            .get(index)
            .ok_or(ImportError::BadIndex(index))
    }

    /// Copy file `index` from `src` into staging, set its time, sync it and
    /// record it in `DONE`. On a failure the job records it and `next` ends.
    /// An interrupted copy (stop, cancel) returns `Cancelled` and records
    /// nothing; its half file is not in `DONE`.
    pub fn copy(&self, index: usize, src: impl Read) -> Result<(), ImportError> {
        let entry = self.entry(index)?;
        match self.copy_inner(index, entry, src) {
            Ok(()) => Ok(()),
            Err(ImportError::Cancelled) => {
                lock(&self.state).inflight[index] = 0;
                Err(ImportError::Cancelled)
            }
            Err(e) => Err(self.record(index, e)),
        }
    }

    fn copy_inner(
        &self,
        index: usize,
        entry: &SourceEntry,
        src: impl Read,
    ) -> Result<(), ImportError> {
        let file = entry.rel_path.as_str();
        let io_err = |source| ImportError::Io {
            file: file.to_owned(),
            source,
        };
        // Create and sync can hit a full disk too: a space stop, not an I/O one.
        let space_err = |source| import::write_err(file, source);
        let enospc = || io::Error::from(io::ErrorKind::StorageFull);
        if self.interrupt.load(Ordering::Relaxed) {
            return Err(ImportError::Cancelled);
        }
        let path = self.plan.staging.join(file);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(space_err)?;
        }
        if self.fail_create.load(Ordering::Relaxed) == index {
            return Err(space_err(enospc()));
        }
        let mut out = File::create(&path).map_err(space_err)?;
        let mut progress = |n: u64| {
            lock(&self.state).inflight[index] = n;
            self.report(false);
        };
        let copied = if self.fail_writes.load(Ordering::Relaxed) == index {
            import::copy_stream(file, src, Full, &self.interrupt, &mut progress)
        } else {
            import::copy_stream(file, src, &mut out, &self.interrupt, &mut progress)
        }?;
        if copied != entry.size {
            // The source ended early or grew while we read it.
            return Err(io_err(io::ErrorKind::UnexpectedEof.into()));
        }
        if entry.modified_ms > 0
            && let Ok(t) = u64::try_from(entry.modified_ms)
        {
            // A time we cannot set only costs a re-copy on the next update.
            let _ = out.set_modified(UNIX_EPOCH + Duration::from_millis(t));
        }
        if self.fail_sync.load(Ordering::Relaxed) == index {
            return Err(space_err(enospc()));
        }
        out.sync_all().map_err(space_err)?;
        let mut st = lock(&self.state);
        st.done_log.add(entry).map_err(io_err)?;
        st.done[index] = true;
        st.inflight[index] = 0;
        st.bytes_done += entry.size;
        st.files_done += 1;
        drop(st);
        self.report(false);
        Ok(())
    }

    /// Keep the first failure; return the error to hand back.
    fn record(&self, index: usize, err: ImportError) -> ImportError {
        let rel = &self.plan.copy[index].rel_path;
        let err = match err {
            // The disk filled while writing: say what is still to copy and
            // what is free right now, not what planning saw.
            ImportError::NoRoom { need_bytes: 0, .. } => {
                let left = {
                    let st = lock(&self.state);
                    self.plan.total_bytes.saturating_sub(st.bytes_done)
                };
                ImportError::NoRoom {
                    need_bytes: left,
                    free_bytes: self.free_now(),
                }
            }
            e => e,
        };
        let msg = match &err {
            // Already starts with the file.
            ImportError::Io { .. } => err.to_string(),
            _ => format!("{rel}: {err}"),
        };
        let mut st = lock(&self.state);
        st.inflight[index] = 0;
        st.error.get_or_insert(msg);
        err
    }

    /// Free bytes on the volume of the staging folder at this moment.
    fn free_now(&self) -> u64 {
        match self.free_now.load(Ordering::Relaxed) {
            u64::MAX => import::free_bytes(&self.plan.staging).unwrap_or(0),
            n => n,
        }
    }

    /// The source file could not be opened.
    pub fn fail(&self, index: usize, message: &str) {
        let Some(e) = self.plan.copy.get(index) else {
            return;
        };
        let mut st = lock(&self.state);
        st.inflight[index] = 0;
        st.error.get_or_insert(format!("{}: {message}", e.rel_path));
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.interrupt.store(true, Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.interrupt.store(true, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> JobSnapshot {
        let st = lock(&self.state);
        self.snap(&st)
    }

    fn snap(&self, st: &State) -> JobSnapshot {
        JobSnapshot {
            bytes_done: st.bytes_done + st.inflight.iter().sum::<u64>(),
            bytes_total: self.plan.total_bytes,
            files_done: st.files_done,
            files_total: self.plan.copy.len(),
            ending: self.ending.load(Ordering::Relaxed),
        }
    }

    /// Tell the observer, at most every 250 ms unless `force`.
    fn report(&self, force: bool) {
        let Some(o) = self.observer() else { return };
        let snap = {
            let mut st = lock(&self.state);
            let due = st
                .last_progress
                .is_none_or(|t| t.elapsed() >= PROGRESS_EVERY);
            if !force && !due {
                return;
            }
            st.last_progress = Some(Instant::now());
            self.snap(&st)
        };
        o.progress(&self.plan.id, snap.bytes_done, snap.bytes_total);
    }

    /// End the job; call once, after every worker returned. Commits when all
    /// is copied, deletes on cancel, else keeps staging for a resume. Always
    /// releases the lock, unregisters, and tells the observer.
    pub fn finish(&self) -> JobEnd {
        self.ending.store(true, Ordering::Relaxed);
        // One caller commits; later ones get the same end, no second event.
        let mut finished = lock(&self.finished);
        if let Some(e) = finished.clone() {
            return e;
        }
        let (all_done, error) = {
            let st = lock(&self.state);
            (st.done.iter().all(|d| *d), st.error.clone())
        };
        let observer = self.observer();
        let end = if self.cancel.load(Ordering::Relaxed) {
            import::abort(&self.plan);
            JobEnd::Cancelled
        } else if error.is_none() && all_done && !self.stop.load(Ordering::Relaxed) {
            self.report(true);
            let res = match &observer {
                Some(o) => o.commit(&self.plan),
                None => import::commit(&self.plan),
            };
            match res {
                Ok(dest) => JobEnd::Done(dest),
                Err(e) => JobEnd::Stopped(Some(e.to_string())),
            }
        } else {
            let _ = lock(&self.state).done_log.sync();
            JobEnd::Stopped(error)
        };
        *finished = Some(end.clone());
        self.release();
        if let Some(o) = observer {
            o.ended(&self.plan.id, &end);
        }
        end
    }

    /// Drop the lock and the registration.
    fn release(&self) {
        *lock(&self.lock) = None;
        jobs().retain(|j| j.plan.id != self.plan.id);
    }

    /// Unregister and release the lock without finishing, as if the app
    /// had been killed. For tests only.
    #[doc(hidden)]
    pub fn forget(&self) {
        self.release();
    }

    /// Make the writes of file `index` fail with a full disk. For tests only.
    #[doc(hidden)]
    pub fn fail_writes_for(&self, index: usize) {
        self.fail_writes.store(index, Ordering::Relaxed);
    }

    /// Make creating file `index` fail with a full disk. For tests only.
    #[doc(hidden)]
    pub fn fail_create_for(&self, index: usize) {
        self.fail_create.store(index, Ordering::Relaxed);
    }

    /// Make syncing file `index` fail with a full disk. For tests only.
    #[doc(hidden)]
    pub fn fail_sync_for(&self, index: usize) {
        self.fail_sync.store(index, Ordering::Relaxed);
    }

    /// Fix the free space the disk-full message reports. For tests only.
    #[doc(hidden)]
    pub fn free_now_for_test(&self, bytes: u64) {
        self.free_now.store(bytes, Ordering::Relaxed);
    }
}
