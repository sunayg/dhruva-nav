// SPDX-License-Identifier: GPL-3.0-or-later
//! Chart download jobs: size check, a queue run by one worker thread,
//! pause, resume, cancel, unpack into staging and the commit into the
//! Charts folder.
//!
//! Every network call here starts from a person's tap (a method below);
//! nothing runs at start or on a timer. A job lives in
//! `<lib>/.download-<id>/` (`job.json` and `pack.part`), unpacks into
//! `<lib>/.importing-<id>/` (#81's staging, removed at start) and ends as
//! `<lib>/<dest_name>/` with one rename. Alarms, route following and chart
//! drawing never call or wait on any of this.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dhruva_core::names::{DOWNLOAD_PREFIX, REPLACED_PREFIX, STAGING_PREFIX, is_work_dir, part_ok};
use dhruva_download::archive::{self, ArchiveError, DirSink, FileSink, Limits};
use dhruva_download::http::{Client, JobRecord, NetError, Remote};
use dhruva_download::mbtiles_check::check_mbtiles;
use dhruva_download::range_reader::RangeReader;
use dhruva_download::sources::{self, ArchiveKind, ListError, Pack, Source, SourceList};
use serde::{Deserialize, Serialize};

use crate::chart_problem::{ChartProblem, chart_problem};
use crate::engine::{Engine, EngineEvent, Inner, InstallPause, OpenHooks, lock};
use crate::error::EngineError;
use crate::import::{self, Record, margin_bytes};

type Result<T> = std::result::Result<T, EngineError>;

const JOB_FILE: &str = "job.json";
const JOB_TMP: &str = "job.json.tmp";
const PART_FILE: &str = "pack.part";
/// At most one progress event per job in this time.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// `job.json` is saved after this many more bytes.
const SAVE_EVERY_BYTES: u64 = 8 * 1024 * 1024;
/// How long a commit waits for an open folder import to end ...
const IMPORT_WAIT: Duration = Duration::from_secs(10 * 60);
/// ... trying again this often.
const IMPORT_RETRY: Duration = Duration::from_secs(1);
/// How long closing the engine waits for the download thread. A worker
/// stuck in a network read is let go after this: it may outlive the
/// engine's drop by up to one read timeout (`timeout_per_read` in
/// dhruva-download's client, 60 s), then sees its stop flag, saves the
/// job and ends.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(3);
/// Finished jobs kept in the list (the oldest go first).
const MAX_DONE_JOBS: usize = 20;
/// Largest source list "Refresh list" accepts.
const MAX_LIST_BYTES: u64 = 4 * 1024 * 1024;
/// The text of the last event of a cancelled job that was dropped. The app
/// does not read it: it tells a kept job by `kept_after_cancel`.
const CANCELLED: &str = "Cancelled";
/// A user-started network call while another is still running.
const ONE_AT_A_TIME: &str = "Still checking. Try again soon.";
/// A second Download of a pack that is queued, running or paused.
const ALREADY_LISTED: &str = "Already in Downloads.";
/// Cancel or pause after the move into the Charts folder began.
const INSTALLING: &str = "Already installing";
/// The end of a job whose step panicked.
const INTERNAL_ERROR: &str = "Something went wrong. Try again.";
// The short texts of a failed job; the technical reason goes beside them.
const NOT_SAVED: &str = "Could not save the download. Try again.";
const DAMAGED: &str = "Download damaged. Try again.";
const NOT_UNPACKED: &str = "Could not unpack the charts. Try again.";
const REFUSED: &str = "This download can't be used. Try again later.";
const NOT_MOVED: &str = "Could not save the charts. Try again.";
/// A cancelled job whose old edition could not be put back: the job and
/// the old edition at `.replaced-<id>` are kept.
const CANCEL_KEPT_OLD: &str =
    "Old charts not put back. Move the folder that has their name, then remove this download.";
/// A job stopped inside its swap: the old edition was put back at start.
const SWAP_ROLLED_BACK: &str = "Stopped while replacing; your old charts are back";
/// Ending of a discarded job's folder (`.download-<id>.gone`) waiting to
/// be deleted. It keeps the `.download-` prefix, so the catalog and the
/// library list skip it, but it is never shown as a job again.
const GONE_SUFFIX: &str = ".gone";
/// "Check for updates" on a pack the source list no longer has.
const NOT_LISTED: &str = "Not listed";
/// The record source of a folder a download made starts with this.
const DOWNLOAD_SOURCE: &str = "download:";

/// A step of a job's commit, for the test hook.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitStep {
    /// `Committing` is saved; nothing is moved yet.
    Saved,
    /// An MBTiles file was moved from the job folder into staging.
    PartMoved,
    /// The old edition was renamed to `.replaced-<id>`.
    OldMoved,
    /// Just before the new edition is renamed into place.
    MoveNew,
    /// The new edition was renamed into place.
    NewMoved,
    /// Just before the old edition is renamed back after a failed move.
    RestoreOld,
}

/// What the commit test hook asks for at a step.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepAction {
    Go,
    /// Stop here and touch nothing more, as a kill would (`Saved`,
    /// `PartMoved`, `OldMoved`, `NewMoved`).
    Crash,
    /// The rename about to run fails (`MoveNew`, `RestoreOld`).
    Fail,
}

/// Test hook: called at each `CommitStep`.
#[doc(hidden)]
pub type CommitHook = Arc<dyn Fn(CommitStep) -> StepAction + Send + Sync>;

/// What a pack needs, from one HEAD (and, for an archive, its header).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackCheck {
    /// Download size.
    pub length: u64,
    /// Size of the kept files after unpacking (an MBTiles file: its length).
    pub unpacked_bytes: u64,
    /// Free bytes on the Charts folder's volume.
    pub free_bytes: u64,
    /// Bytes left to download + kept unpacked bytes + #81's margin. An
    /// MBTiles file is moved, not copied: bytes left + margin.
    pub need_bytes: u64,
    pub fits: bool,
    /// The folder the pack goes into, below the Charts folder.
    pub dest_name: String,
    /// `dest_name` when that folder exists already.
    pub replaces: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobPhase {
    Queued,
    Downloading,
    Unpacking,
    Committing,
    Paused(PauseWhy),
    Done,
    /// The text says why, in plain words.
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PauseWhy {
    /// The user tapped Pause.
    User,
    /// The connection was lost.
    NoInternet,
    /// The server stopped answering (a time limit ran out).
    NoAnswer,
    /// The network became metered.
    Metered,
    /// The file changed on the server; Resume starts again from zero.
    Changed,
    /// The app was restarted; a job never resumes on its own.
    Restarted,
    TimedOut,
    /// Not enough free space; the archive is kept and Resume unpacks it.
    NoRoom,
    /// Android refused to keep the app running in the background.
    ServiceRefused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadJob {
    pub id: String,
    pub source_id: String,
    pub pack_id: String,
    /// The pack's title or name, e.g. "Baltic".
    pub name: String,
    pub phase: JobPhase,
    /// The technical reason of a failed job; `phase` holds the short text.
    pub failed_detail: Option<String>,
    pub done_bytes: u64,
    pub total_bytes: u64,
    /// What the pack added, once it is `Done` in this run. `None` before,
    /// and for a job finished by recovery at start.
    pub counts: Option<DoneCounts>,
    /// Set when the job is paused for room (`Paused(NoRoom)`).
    pub no_room: Option<NoRoom>,
    /// It replaces an installed edition: it never uses mobile data.
    pub is_update: bool,
    /// The archive is whole and checked: Resume only unpacks, with no
    /// network, so mobile data does not matter.
    pub only_unpack_left: bool,
    /// The user cancelled the job but the engine kept it, failed (for
    /// example its old charts could not be put back), so it must still be
    /// shown. False for a cancelled job that was dropped (its last event,
    /// `Failed("Cancelled")`) and for every job not cancelled. Not saved:
    /// after a restart a kept job is simply failed.
    pub kept_after_cancel: bool,
    /// Queued, and held until the first chart scan after open ends: a job
    /// from an earlier run lets the scan finish first, as it may delete
    /// that job's folders (#105). Never set for a job made in this run.
    pub waiting_for_scan: bool,
}

/// How much room a job paused for space needs, as the size check counts
/// it: bytes left to download, plus the kept unpacked bytes, plus the
/// margin. The free space is as it was at the pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoRoom {
    pub need_bytes: u64,
    pub free_bytes: u64,
}

/// What a finished pack put in the Charts folder, from the unpack and the
/// rescan after the commit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DoneCounts {
    /// Charts the catalog found in the pack's folder.
    pub added: u64,
    /// Files in the archive that are not chart files (not kept).
    pub skipped: u64,
    /// The names of the cells their producer has cancelled: left out, and
    /// not counted as added or unreadable.
    pub cancelled: Vec<String>,
    /// Files in the pack's folder the scan could not read.
    pub unreadable: u64,
    /// The first of those, as "<file below the folder>: <why>".
    pub unreadable_files: Vec<String>,
    /// Bytes of the pack on this device.
    pub bytes: u64,
}

/// At most this many unreadable files are named in `DoneCounts`.
const MAX_UNREADABLE_NAMED: usize = 10;

/// A pack folder in the Charts folder that a download made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPack {
    pub folder: PathBuf,
    pub source_id: String,
    pub pack_id: String,
    pub edition: Option<String>,
    pub attribution: Option<String>,
    pub licence: String,
}

/// What "Check for updates" found for one installed pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackUpdate {
    pub pack: InstalledPack,
    /// The server's file differs (ETag, Last-Modified or length) from the
    /// one installed.
    pub newer: bool,
    /// The server's file size (0 when `error` is set).
    pub length: u64,
    /// Why this pack could not be checked: "Not listed" when the source
    /// list no longer has it, else what a failed download would say.
    pub error: Option<String>,
}

/// `job.json`: the HTTP record plus what the job needs to finish without
/// the source list (the source and pack as they were at Download).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct JobFile {
    #[serde(flatten)]
    record: JobRecord,
    phase: JobPhase,
    /// The technical reason of `JobPhase::Failed` (older records lack it).
    /// Set and cleared only by `set_phase`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed_detail: Option<String>,
    dest_name: String,
    created_ms: i64,
    /// The next run starts with a new size check (the file changed).
    #[serde(default)]
    needs_check: bool,
    /// The source with no packs.
    source: Source,
    pack: Pack,
    /// The user agreed to use mobile data for this (first) download.
    #[serde(default)]
    allow_metered: bool,
    /// Room needed at the last pause for space (older records lack it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    no_room: Option<NoRoom>,
    /// The user said yes to "Replace?" for this job: it may replace a
    /// folder of other charts a download made (#99).
    #[serde(default)]
    replace_ok: bool,
}

impl JobFile {
    /// The one way to change the phase: a failure's reason comes with
    /// `Failed` and goes with any other phase.
    fn set_phase(&mut self, phase: JobPhase, detail: Option<String>) {
        self.failed_detail = detail.filter(|_| matches!(phase, JobPhase::Failed(_)));
        self.phase = phase;
    }

    /// May download on a metered network: a first download the user
    /// agreed to. An update never is.
    fn metered_ok(&self) -> bool {
        self.allow_metered && self.record.update_of.is_none()
    }

    /// The archive is whole and needs no new size check: Resume only
    /// unpacks and uses no network.
    fn only_unpack_left(&self) -> bool {
        !self.needs_check && self.record.length > 0 && self.record.done_bytes >= self.record.length
    }
}

/// A new job's phase: queued, or held for Wi-Fi until Resume.
fn held_or_queued(hold: bool) -> JobPhase {
    if hold {
        JobPhase::Paused(PauseWhy::Metered)
    } else {
        JobPhase::Queued
    }
}

/// Why the running job was asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopFor {
    Pause,
    Cancel,
    /// The platform ended the background service (Android's time limit).
    TimedOut,
    /// The platform refused to start the background service.
    ServiceRefused,
    /// The network became metered.
    Metered,
}

struct Job {
    id: String,
    /// The library folder it downloads into.
    lib: PathBuf,
    /// `<lib>/.download-<id>`.
    dir: PathBuf,
    /// `None` when `job.json` could not be read: the job can only be
    /// discarded.
    file: Option<JobFile>,
    /// Shown while `file` is `None`.
    phase: JobPhase,
    stop: Arc<AtomicBool>,
    stop_for: Option<StopFor>,
    /// When the last progress event went out.
    last_progress: Option<Instant>,
    saved_bytes: u64,
    /// The commit is moving the pack into place: too late to cancel.
    installing: bool,
    /// From the unpack of this run: files not kept, bytes written.
    unpacked: Option<(u64, u64)>,
    /// Set when the job is done in this run.
    counts: Option<DoneCounts>,
    /// See `DownloadJob::kept_after_cancel`.
    kept_after_cancel: bool,
    /// Found on disk at open. The first scan may delete folders of such a
    /// job (its staging folder, an old edition): it waits for the scan
    /// before it touches them. A job made in this run has no folder the
    /// scan knows of, so it downloads and unpacks at once (#102); only its
    /// move into the Charts folder waits.
    from_open: bool,
    /// The job thread waits for the first scan before this job starts.
    scan_wait: bool,
}

impl Job {
    fn view(&self) -> DownloadJob {
        match &self.file {
            Some(f) => DownloadJob {
                id: self.id.clone(),
                source_id: f.record.source_id.clone(),
                pack_id: f.record.pack_id.clone(),
                name: f.pack.shown_name().to_string(),
                phase: f.phase.clone(),
                failed_detail: f.failed_detail.clone(),
                done_bytes: f.record.done_bytes,
                total_bytes: f.record.length,
                counts: self.counts.clone(),
                no_room: if f.phase == JobPhase::Paused(PauseWhy::NoRoom) {
                    f.no_room
                } else {
                    None
                },
                is_update: f.record.update_of.is_some(),
                only_unpack_left: f.only_unpack_left(),
                kept_after_cancel: self.kept_after_cancel,
                waiting_for_scan: self.scan_wait && f.phase == JobPhase::Queued,
            },
            None => DownloadJob {
                id: self.id.clone(),
                source_id: String::new(),
                pack_id: String::new(),
                name: self
                    .dir
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                phase: self.phase.clone(),
                failed_detail: None,
                done_bytes: 0,
                total_bytes: 0,
                counts: None,
                no_room: None,
                is_update: false,
                only_unpack_left: false,
                kept_after_cancel: self.kept_after_cancel,
                waiting_for_scan: false,
            },
        }
    }

    fn phase(&self) -> &JobPhase {
        self.file.as_ref().map_or(&self.phase, |f| &f.phase)
    }

    fn staging(&self) -> PathBuf {
        self.lib.join(format!("{STAGING_PREFIX}{}", self.id))
    }

    fn created_ms(&self) -> i64 {
        self.file.as_ref().map_or(i64::MAX, |f| f.created_ms)
    }
}

#[derive(Default)]
struct State {
    /// In the order they were made.
    jobs: Vec<Job>,
    queue: VecDeque<String>,
    /// The job the worker owns. Only the worker changes its folders.
    running: Option<String>,
    shutdown: bool,
    worker: Option<JoinHandle<()>>,
    /// The worker has returned.
    worker_done: bool,
}

impl State {
    fn job(&mut self, id: &str) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }

    /// A job for this pack is queued, running or paused.
    fn listed(&self, source_id: &str, pack_id: &str) -> bool {
        self.jobs.iter().any(|j| {
            j.file
                .as_ref()
                .is_some_and(|f| f.record.source_id == source_id && f.record.pack_id == pack_id)
                && !matches!(j.phase(), JobPhase::Done | JobPhase::Failed(_))
        })
    }

    /// A job for another pack that goes into the folder `dest_name` (the
    /// other form of the region) is in the list, not finished.
    fn other_form_listed(&self, source_id: &str, pack_id: &str, dest_name: &str) -> bool {
        self.jobs.iter().any(|j| {
            j.file.as_ref().is_some_and(|f| {
                f.dest_name == dest_name
                    && (f.record.source_id != source_id || f.record.pack_id != pack_id)
            }) && !matches!(j.phase(), JobPhase::Done | JobPhase::Failed(_))
        })
    }
}

/// Why a second form of a region is refused while the first is listed.
fn other_form_text(dest_name: &str) -> String {
    format!("{dest_name} is already downloading in the other format. Wait, or cancel it first.")
}

/// The download side of the engine. Lock order: `state` is a leaf, apart
/// from events sent while it is held (the subscriber list is a leaf too).
pub(crate) struct Downloads {
    state: Mutex<State>,
    /// Wakes the worker: a new job, a stop, the shutdown.
    cv: Condvar,
    client: Client,
    free: fn(&Path) -> io::Result<u64>,
    data_dir: PathBuf,
    /// Test hooks: a source list in place of the saved one, and where
    /// "Refresh list" fetches from.
    sources_override: Mutex<Option<SourceList>>,
    list_url: Mutex<String>,
    /// Test hook: the next job's run panics.
    panic_next: AtomicBool,
    /// Test hook: `OpenHooks::before_download_commit`.
    before_commit: Option<InstallPause>,
    /// Test hook: `OpenHooks::download_commit_step`.
    commit_step: Option<CommitHook>,
    /// The app says the network is metered (mobile data).
    metered: Arc<AtomicBool>,
    /// Work folders recovery at open left for the first scan thread to
    /// delete: each group in order, stopping at a folder that stays.
    later: Mutex<Vec<Vec<PathBuf>>>,
    /// Test hook: `OpenHooks::before_download_discard`.
    before_discard: Option<InstallPause>,
    /// `IMPORT_WAIT`; a test hook shortens it.
    import_wait: Duration,
    /// A network call a person started (size check, Download, Refresh
    /// list, Check for updates) is running. One at a time: they run on
    /// the app's shared worker threads, which also draw the chart.
    net_busy: AtomicBool,
    /// The threads that deal with discarded jobs' folders (finished ones
    /// are dropped as new ones start).
    discards: Mutex<Vec<JoinHandle<()>>>,
}

impl Downloads {
    /// Whether the network is metered now, to read without this service.
    pub(crate) fn metered_flag(&self) -> Arc<AtomicBool> {
        self.metered.clone()
    }

    /// Read the paused jobs in the library folders. Runs in `open`, before
    /// the first scan: one `read_dir` per folder, one small file per job,
    /// and renames only. A staging folder that must stay is taken out of
    /// `stale` (the staging folders the first scan deletes); old editions
    /// and job folders to delete wait for the first scan (`take_later`).
    pub(crate) fn open(
        libs: &[PathBuf],
        stale: &mut Vec<PathBuf>,
        data_dir: &Path,
        free: fn(&Path) -> io::Result<u64>,
        local_http: bool,
        hooks: &OpenHooks,
    ) -> Downloads {
        let mut jobs = Vec::new();
        let mut keep = Vec::new();
        let mut later = Vec::new();
        for lib in libs {
            jobs.extend(recover(lib, &mut keep, &mut later));
        }
        stale.retain(|p| !keep.contains(p));
        jobs.sort_by_key(Job::created_ms);
        Downloads {
            state: Mutex::new(State {
                jobs,
                ..State::default()
            }),
            cv: Condvar::new(),
            client: if local_http {
                Client::for_tests()
            } else {
                Client::new()
            },
            free,
            data_dir: data_dir.to_path_buf(),
            sources_override: Mutex::new(None),
            list_url: Mutex::new(sources::REMOTE_URL.to_string()),
            panic_next: AtomicBool::new(false),
            before_commit: hooks.before_download_commit.clone(),
            commit_step: hooks.download_commit_step.clone(),
            metered: Arc::default(),
            later: Mutex::new(later),
            before_discard: hooks.before_download_discard.clone(),
            import_wait: hooks.download_import_wait.unwrap_or(IMPORT_WAIT),
            discards: Mutex::new(Vec::new()),
            net_busy: AtomicBool::new(false),
        }
    }

    /// Take the one slot for a user-started network call, or `Busy`.
    /// The slot is free again when the guard drops (also on a panic).
    fn net_slot(&self) -> Result<NetSlot<'_>> {
        if self
            .net_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(EngineError::Busy(ONE_AT_A_TIME.into()));
        }
        Ok(NetSlot(&self.net_busy))
    }

    /// The commit test hook's answer at `step`.
    fn hook_at(&self, step: CommitStep) -> StepAction {
        self.commit_step
            .as_ref()
            .map_or(StepAction::Go, |h| h(step))
    }

    /// The commit test hook says "stop here".
    fn crash_at(&self, step: CommitStep) -> bool {
        self.hook_at(step) == StepAction::Crash
    }

    /// A rename, unless the commit test hook makes it fail at `step`.
    fn rename(&self, step: CommitStep, from: &Path, to: &Path) -> io::Result<()> {
        if self.hook_at(step) == StepAction::Fail {
            return Err(io::Error::other("test hook: the rename fails"));
        }
        fs::rename(from, to)
    }

    /// Take the work folders recovery left to delete (see `remove_later`).
    pub(crate) fn take_later(&self) -> Vec<Vec<PathBuf>> {
        std::mem::take(&mut *lock(&self.later))
    }

    /// Stop the running job (it stays as it is on disk: paused at the next
    /// start) and wait a moment for the worker to end. A worker stuck in a
    /// network read is let go: it stops at its next read, saves the job
    /// and ends by itself.
    pub(crate) fn shutdown(&self) {
        let mut st = lock(&self.state);
        st.shutdown = true;
        if let Some(id) = st.running.clone()
            && let Some(j) = st.job(&id)
        {
            j.stop.store(true, Ordering::SeqCst);
        }
        self.cv.notify_all();
        let Some(worker) = st.worker.take() else {
            return;
        };
        let (st, _) = self
            .cv
            .wait_timeout_while(st, SHUTDOWN_WAIT, |st| !st.worker_done)
            .unwrap_or_else(|e| e.into_inner());
        let done = st.worker_done;
        drop(st);
        if done {
            let _ = worker.join();
        }
    }

    fn sources(&self) -> SourceList {
        lock(&self.sources_override)
            .clone()
            .unwrap_or_else(|| sources::load(&self.data_dir))
    }

    /// HEAD the pack, and read an archive's header through range requests.
    /// Returns what the server said and the kept unpacked bytes.
    fn check_remote(&self, src: &Source, pack: &Pack) -> Result<(Remote, u64)> {
        let remote = self.client.head(&pack.url).map_err(net_error)?;
        if src.archive == ArchiveKind::None {
            let len = remote.length;
            return Ok((remote, len));
        }
        let mut r = KeepNetError {
            inner: RangeReader::new(&self.client, &pack.url, remote.length),
            net: None,
        };
        let limits = Limits::for_source(src);
        match archive::inspect(src.archive, &mut r, remote.length, &src.keep, &limits) {
            Ok(i) => Ok((remote, i.kept_bytes)),
            Err(e) => Err(r
                .net
                .take()
                .unwrap_or_else(|| EngineError::BadArchive(format!("{}: {e}", pack.name)))),
        }
    }

    fn free_bytes(&self, lib: &Path) -> Result<u64> {
        (self.free)(lib).map_err(|source| {
            EngineError::Import(import::ImportError::Folder {
                what: "free space".to_owned(),
                source,
            })
        })
    }

    /// Send the job's state now (a phase change).
    fn emit_now(&self, inner: &Inner, st: &mut State, id: &str) {
        if let Some(j) = st.job(id) {
            inner.emit(EngineEvent::Download(j.view()));
        }
    }

    /// Mark a job as held for the first chart scan (sent at once), or no
    /// longer held (sent with its next change).
    fn set_scan_wait(&self, inner: &Inner, id: &str, wait: bool) {
        let mut st = lock(&self.state);
        let Some(j) = st.job(id) else { return };
        j.scan_wait = wait;
        if wait {
            self.emit_now(inner, &mut st, id);
        }
    }

    /// Set a job's phase, save `job.json` and send the change. The file is
    /// saved under the lock: once a job has ended, a cancel may delete its
    /// folder at once, and no late write must land in it.
    fn set_phase(&self, inner: &Inner, id: &str, phase: JobPhase) {
        self.set_phase_if(inner, id, phase, None, false);
    }

    /// `set_phase` to `Failed` with the short text and the technical one.
    fn set_failed(&self, inner: &Inner, id: &str, why: &str, detail: String) {
        let phase = JobPhase::Failed(why.into());
        self.set_phase_if(inner, id, phase, Some(detail), false);
    }

    /// `set_phase`; with `unless_stopped`, nothing changes and the answer
    /// is false when the user asked the job to pause or be cancelled (the
    /// ask wins over how the step ended, a lost connection for example).
    fn set_phase_if(
        &self,
        inner: &Inner,
        id: &str,
        phase: JobPhase,
        detail: Option<String>,
        unless_stopped: bool,
    ) -> bool {
        let mut st = lock(&self.state);
        let Some(j) = st.job(id) else { return true };
        if unless_stopped && j.stop_for.is_some() {
            return false;
        }
        let Some(f) = j.file.as_mut() else {
            return true;
        };
        let last = matches!(
            phase,
            JobPhase::Paused(_) | JobPhase::Failed(_) | JobPhase::Done
        );
        if matches!(phase, JobPhase::Paused(_)) {
            // Consent to mobile data ends when a job stops.
            f.allow_metered = false;
        }
        // A job asked to cancel that ends failed here is kept, not dropped.
        j.kept_after_cancel =
            matches!(phase, JobPhase::Failed(_)) && j.stop_for == Some(StopFor::Cancel);
        f.set_phase(phase, detail);
        let _ = save(&j.dir, f);
        // The worker is done with a job that ended: from now on a cancel
        // or resume acts on it at once.
        if last && st.running.as_deref() == Some(id) {
            st.running = None;
        }
        self.emit_now(inner, &mut st, id);
        true
    }

    /// Change the job's saved file (not its phase) under the lock.
    /// Every write of `job.json` happens under this lock, so two writers
    /// never meet in the temp file, and a cancel never races a write.
    fn update(&self, id: &str, f: impl FnOnce(&mut JobFile)) {
        let mut st = lock(&self.state);
        let Some(j) = st.job(id) else { return };
        let Some(file) = j.file.as_mut() else { return };
        f(file);
        let _ = save(&j.dir, file);
    }

    /// The job's file as it is now.
    fn snapshot(&self, id: &str) -> Option<JobFile> {
        lock(&self.state).job(id).and_then(|j| j.file.clone())
    }
}

/// Holds `Downloads::net_busy` while a user-started network call runs.
struct NetSlot<'a>(&'a AtomicBool);

impl Drop for NetSlot<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Keeps the first network error of a `RangeReader`, so a lost connection
/// during a header read is not reported as a bad archive.
struct KeepNetError<'a> {
    inner: RangeReader<'a>,
    net: Option<EngineError>,
}

impl KeepNetError<'_> {
    fn keep(&mut self, e: io::Error) -> io::Error {
        if self.net.is_none()
            && let Some(n) = e.get_ref().and_then(|i| i.downcast_ref::<NetError>())
        {
            self.net = Some(engine_error(n));
        }
        e
    }
}

impl Read for KeepNetError<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf).map_err(|e| self.keep(e))
    }
}

impl Seek for KeepNetError<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to).map_err(|e| self.keep(e))
    }
}

fn net_error(e: NetError) -> EngineError {
    engine_error(&e)
}

fn engine_error(e: &NetError) -> EngineError {
    match e {
        NetError::NoInternet => EngineError::NoInternet,
        NetError::NoAnswer => EngineError::NoAnswer,
        NetError::Unreachable(_) | NetError::Secure(_) => EngineError::Unreachable(e.to_string()),
        // Only an answer we cannot use gets here: a request makes no file.
        NetError::Io(io) => EngineError::Server(io.to_string()),
        other => EngineError::Server(other.to_string()),
    }
}

/// The short name of a source's publisher, cut as the app's `sourceLine`
/// does it: "NOAA Office of Coast Survey" is "NOAA".
fn short_publisher(publisher: &str) -> &str {
    let first = publisher.split(' ').next().unwrap_or(publisher);
    if first == first.to_uppercase() {
        first
    } else {
        publisher
    }
}

/// What a person can do about an error from a chart server or from the
/// checks on a download; the error's own text is the technical reason.
fn short_text(e: &EngineError, publisher: &str) -> String {
    let who = short_publisher(publisher);
    match e {
        EngineError::Unreachable(_) => {
            format!("Can't reach {who}. Check the internet and try again.")
        }
        EngineError::Server(_) => format!("{who} answered with an error. Try again later."),
        EngineError::BadArchive(_) => REFUSED.into(),
        // The free space could not be read.
        EngineError::Import(_) => NOT_MOVED.into(),
        // No internet and no answer say it well themselves.
        other => other.to_string(),
    }
}

fn is_full(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded)
}

/// Free bytes needed: bytes left to download, the kept unpacked bytes
/// (none for a file that is moved, not unpacked) and #81's margin.
fn need_bytes(left: u64, unpacked: u64, kind: ArchiveKind) -> u64 {
    let copy = if kind == ArchiveKind::None {
        0
    } else {
        unpacked
    };
    left.saturating_add(copy)
        .saturating_add(margin_bytes(unpacked))
}

/// The pack's folder: "<publisher> <pack name>", e.g. "OpenSeaMap Baltic".
/// The KAP and MBTiles forms of a region share it. Characters that some
/// file systems refuse become spaces.
fn folder_name(src: &Source, pack: &Pack) -> Result<String> {
    let raw = format!("{} {}", src.publisher, pack.name);
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    while name.ends_with('.') {
        name.pop();
    }
    let name: String = name.chars().take(100).collect();
    let name = name.trim_end().to_string();
    if part_ok(&name) && !name.starts_with('.') {
        Ok(name)
    } else {
        Err(EngineError::InvalidInput(format!(
            "no folder name for {}",
            pack.id
        )))
    }
}

/// Write `job.json` through a temp file, then sync the job folder.
fn save(dir: &Path, f: &JobFile) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(f).map_err(io::Error::other)?;
    let tmp = dir.join(JOB_TMP);
    let mut out = File::create(&tmp)?;
    out.write_all(&json)?;
    out.sync_all()?;
    fs::rename(&tmp, dir.join(JOB_FILE))?;
    File::open(dir)?.sync_all()
}

/// Remove a work folder we made (staging, a job folder or an old
/// edition). Never fails loudly; true when the folder is gone.
fn remove_dir(p: &Path) -> bool {
    if p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(is_work_dir)
    {
        let _ = fs::remove_dir_all(p);
    }
    fs::symlink_metadata(p).is_err()
}

/// Sync a folder's entries (after a rename in it). Best effort.
fn sync_dir(p: &Path) {
    let _ = File::open(p).and_then(|d| d.sync_all());
}

/// The folder holds a pack a download made (its record says so).
/// May a download go into `dest`? Yes when it is not there. A folder a
/// download made is replaced only with the user's yes (`replace`); any
/// other folder never.
fn replace_allowed(dest: &Path, dest_name: &str, replace: bool) -> Result<()> {
    if fs::symlink_metadata(dest).is_err() {
        return Ok(());
    }
    if !made_by_download(dest) {
        return Err(EngineError::InvalidInput(foreign_text(dest_name)));
    }
    if !replace {
        return Err(EngineError::ReplaceNeeded(dest_name.to_string()));
    }
    Ok(())
}

fn made_by_download(dir: &Path) -> bool {
    import::read_record(dir).is_some_and(|r| r.source.starts_with(DOWNLOAD_SOURCE))
}

/// Why a pack cannot go into a folder that no download made.
fn foreign_text(dest_name: &str) -> String {
    format!("A folder named \"{dest_name}\" is already in the Charts folder.")
}

/// The name of an MBTiles pack's file in its folder.
fn single_name(f: &JobFile) -> String {
    format!("{}.mbtiles", f.pack.id)
}

/// Delete the groups of work folders `Downloads::take_later` gave, each
/// in order; a folder that cannot be deleted keeps the rest of its group
/// (the next start tries again). For the first scan thread.
pub(crate) fn remove_later(groups: Vec<Vec<PathBuf>>) {
    for g in groups {
        for p in g {
            if !remove_dir(&p) {
                break;
            }
        }
    }
}

/// The jobs in one library folder, as paused jobs. `keep` gets staging
/// folders that must not be deleted; `later` the folders to delete.
fn recover(lib: &Path, keep: &mut Vec<PathBuf>, later: &mut Vec<Vec<PathBuf>>) -> Vec<Job> {
    let Ok(rd) = fs::read_dir(lib) else {
        return Vec::new();
    };
    let mut jobs = Vec::new();
    for ent in rd.flatten() {
        let name = ent.file_name();
        let Some(id) = name.to_str().and_then(|n| n.strip_prefix(DOWNLOAD_PREFIX)) else {
            continue;
        };
        if !ent.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if let Some(id) = id.strip_suffix(GONE_SUFFIX) {
            if part_ok(id) {
                recover_gone(lib, id, &ent.path(), keep, later);
            }
            continue;
        }
        if !part_ok(id) {
            continue;
        }
        let dir = ent.path();
        let read = |name: &str| {
            fs::read(dir.join(name))
                .ok()
                .and_then(|b| serde_json::from_slice::<JobFile>(&b).ok())
        };
        // A temp file is a save that did not finish its rename. Whole (it
        // is synced before the rename) it is the newer record; used only
        // when `job.json` cannot be read. Either way it goes.
        let file = read(JOB_FILE).or_else(|| read(JOB_TMP));
        let _ = fs::remove_file(dir.join(JOB_TMP));
        let file = file.map(|mut f| {
            match recover_commit(lib, id, &dir, &f, keep, later) {
                Some(phase) => f.set_phase(phase, None),
                // A failure stays a failure. Anything else waits for the
                // user's tap. A job stopped in its commit before anything
                // moved goes back to paused too: its archive is whole.
                // A job paused for room still needs it; one waiting for
                // Wi-Fi still waits (the row says to tap Resume on Wi-Fi).
                None if matches!(
                    f.phase,
                    JobPhase::Failed(_)
                        | JobPhase::Paused(PauseWhy::NoRoom)
                        | JobPhase::Paused(PauseWhy::Metered)
                ) => {}
                None => f.set_phase(JobPhase::Paused(PauseWhy::Restarted), None),
            }
            // Consent to mobile data ends when a job stops.
            f.allow_metered = false;
            if matches!(f.phase, JobPhase::Failed(_)) {
                let _ = save(&dir, &f);
            }
            f
        });
        let saved_bytes = file.as_ref().map_or(0, |f| f.record.done_bytes);
        jobs.push(Job {
            id: id.to_string(),
            lib: lib.to_path_buf(),
            dir,
            file,
            phase: JobPhase::Failed("This download's record cannot be read.".into()),
            stop: Arc::new(AtomicBool::new(false)),
            stop_for: None,
            kept_after_cancel: false,
            from_open: true,
            scan_wait: false,
            last_progress: None,
            saved_bytes,
            installing: false,
            unpacked: None,
            counts: None,
        });
    }
    jobs
}

/// Finish or roll back a job's commit that a kill stopped. Runs at open
/// for every job (the saved phase may lag behind the folders), and only
/// renames: deleting waits for the first scan thread.
///
/// - First, an MBTiles file already moved into staging goes back to the
///   job folder, so the archive stays whole. If it cannot, the staging
///   folder is kept (`keep`).
/// - The pack folder's record names this job: the commit was done. The
///   old edition, then the job folder, are deleted later; the job is
///   `Done`.
/// - The old edition is at `.replaced-<id>` and the pack folder is
///   missing: the old edition is renamed back; the job fails with
///   `SWAP_ROLLED_BACK`, its archive kept.
/// - Else nothing moved into place: the job is left as it was.
///
/// The staging folder is in the first scan's list already. Returns the
/// job's new phase, or `None` to leave it as it was.
fn recover_commit(
    lib: &Path,
    id: &str,
    dir: &Path,
    f: &JobFile,
    keep: &mut Vec<PathBuf>,
    later: &mut Vec<Vec<PathBuf>>,
) -> Option<JobPhase> {
    let staging = lib.join(format!("{STAGING_PREFIX}{id}"));
    if f.source.archive == ArchiveKind::None {
        let part = dir.join(PART_FILE);
        let moved = staging.join(single_name(f));
        if fs::symlink_metadata(&part).is_err() && moved.is_file() {
            if fs::rename(&moved, &part).is_ok() {
                sync_dir(dir);
            } else {
                keep.push(staging.clone());
            }
        }
    }
    if !part_ok(&f.dest_name) || f.dest_name.starts_with('.') {
        return None;
    }
    let dest = lib.join(&f.dest_name);
    let replaced = lib.join(format!("{REPLACED_PREFIX}{id}"));
    if is_ours(&dest, id) {
        // The job folder goes last: while it is there, the next start
        // tries again.
        later.push(vec![replaced, dir.to_path_buf()]);
        return Some(JobPhase::Done);
    }
    // An `.replaced-<id>` beside a pack folder this job did not make is
    // left alone: it may be the only copy of that edition.
    if fs::symlink_metadata(&replaced).is_ok() && fs::symlink_metadata(&dest).is_err() {
        if fs::rename(&replaced, &dest).is_err() {
            // Left as it is: the next start tries again.
            return None;
        }
        sync_dir(lib);
        return Some(JobPhase::Failed(SWAP_ROLLED_BACK.into()));
    }
    None
}

/// A discarded job's folder (`.download-<id>.gone`) whose delete a kill
/// stopped. An old edition it left aside is renamed back first (as for a
/// job); then the folder is deleted on the first scan thread. If the old
/// edition is still aside, it is deleted first when a newer install of
/// the same pack is in place; otherwise both stay.
fn recover_gone(
    lib: &Path,
    id: &str,
    gone: &Path,
    keep: &mut Vec<PathBuf>,
    later: &mut Vec<Vec<PathBuf>>,
) {
    let read = |name: &str| {
        fs::read(gone.join(name))
            .ok()
            .and_then(|b| serde_json::from_slice::<JobFile>(&b).ok())
    };
    let Some(f) = read(JOB_FILE).or_else(|| read(JOB_TMP)) else {
        later.push(vec![gone.to_path_buf()]);
        return;
    };
    if recover_commit(lib, id, gone, &f, keep, later) == Some(JobPhase::Done) {
        // `later` has the old edition, then this folder.
        return;
    }
    let replaced = lib.join(format!("{REPLACED_PREFIX}{id}"));
    if fs::symlink_metadata(&replaced).is_ok() {
        let dest = lib.join(&f.dest_name);
        if part_ok(&f.dest_name) && !f.dest_name.starts_with('.') && same_pack(&dest, &f) {
            // A newer install of the same pack is in place: the old
            // edition is superseded.
            later.push(vec![replaced, gone.to_path_buf()]);
        }
        // Else it could not be put back, or the pack folder is something
        // else: both stay, so nothing is lost.
        return;
    }
    later.push(vec![gone.to_path_buf()]);
}

/// The pack folder's record names job `id`: that job put it there.
fn is_ours(dest: &Path, id: &str) -> bool {
    import::read_record(dest).and_then(|r| r.job).as_deref() == Some(id)
}

/// The folder holds a download of the same pack as job file `f` (this
/// job's install, or a newer one that won the race).
fn same_pack(dest: &Path, f: &JobFile) -> bool {
    let want = format!(
        "{DOWNLOAD_SOURCE}{}/{}",
        f.record.source_id, f.record.pack_id
    );
    import::read_record(dest).is_some_and(|r| r.source == want)
}

/// What `put_back_old` did.
struct PutBack {
    /// The job's record is no longer needed for the old edition: it is
    /// back, deleted, or there was none.
    done: bool,
    /// The old edition was renamed back into its pack folder: the caller
    /// rescans.
    renamed: bool,
}

/// An old edition left at `.replaced-<id>` by a failed move. Renamed back
/// when its pack folder is missing; deleted when the pack folder holds a
/// download of the same pack (this job's or a newer one: the old edition
/// is superseded); kept, with the job's record, when the pack folder is
/// anything else, so nothing is lost. Never called from `open` (the
/// delete may be long) nor on an app-facing call's thread.
fn put_back_old(inner: &Inner, lib: &Path, f: &JobFile, id: &str) -> PutBack {
    let none = PutBack {
        done: true,
        renamed: false,
    };
    if !part_ok(&f.dest_name) || f.dest_name.starts_with('.') {
        return none;
    }
    let dest = lib.join(&f.dest_name);
    let replaced = lib.join(format!("{REPLACED_PREFIX}{id}"));
    if fs::symlink_metadata(&replaced).is_err() {
        return none;
    }
    // (renamed, superseded)
    let (renamed, superseded) = inner.with_library_locked(|_| {
        if fs::symlink_metadata(&dest).is_err() {
            let back = fs::rename(&replaced, &dest).is_ok();
            if back {
                sync_dir(lib);
            }
            (back, false)
        } else {
            (false, same_pack(&dest, f))
        }
    });
    let done = if renamed {
        true
    } else {
        superseded && remove_dir(&replaced)
    };
    PutBack { done, renamed }
}

/// A sink that refuses to write more than `budget` bytes in all: the free
/// space less the margin. Over it, a write fails as a full disk would.
struct BudgetSink {
    dir: DirSink,
    left: Arc<Mutex<u64>>,
}

struct BudgetWriter {
    out: Box<dyn Write>,
    left: Arc<Mutex<u64>>,
}

impl FileSink for BudgetSink {
    fn create(&mut self, rel: &str) -> io::Result<Box<dyn Write>> {
        Ok(Box::new(BudgetWriter {
            out: self.dir.create(rel)?,
            left: self.left.clone(),
        }))
    }
}

impl Write for BudgetWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        {
            let mut left = lock(&self.left);
            if (buf.len() as u64) > *left {
                return Err(io::Error::from(ErrorKind::StorageFull));
            }
            *left -= buf.len() as u64;
        }
        self.out.write_all(buf)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// How one step of a job ended, when it did not go on.
enum Stop {
    /// The phase is set; nothing more to do.
    Ended,
    /// The stop flag was seen.
    Stopped,
}

impl Engine {
    /// The chart sources: a newer list saved by "Refresh list", else the
    /// one built in. No network.
    pub fn chart_sources(&self) -> SourceList {
        self.inner.downloads.sources()
    }

    /// Fetch the newest source list (network; a person tapped "Refresh
    /// list"). `true` when it was newer and is now used. A broken list is
    /// `BadFile` and the old list stays. `Busy` while another
    /// user-started network call runs.
    pub fn refresh_chart_sources(&self) -> Result<bool> {
        let d = &self.inner.downloads;
        let _slot = d.net_slot()?;
        let url = lock(&d.list_url).clone();
        let text = d.client.get_text(&url, MAX_LIST_BYTES).map_err(net_error)?;
        sources::accept_newer(&d.data_dir, &text).map_err(|e| match e {
            ListError::Invalid(m) => {
                EngineError::BadFile(format!("Could not read the new list: {m}"))
            }
            ListError::Io(e) => EngineError::BadFile(format!("Could not save the new list: {e}")),
        })
    }

    /// Test hook: use this source list (`None`: the saved or built-in one).
    #[doc(hidden)]
    pub fn set_chart_sources_for_tests(&self, list: Option<SourceList>) {
        *lock(&self.inner.downloads.sources_override) = list;
    }

    /// Test hook: where "Refresh list" fetches from.
    #[doc(hidden)]
    pub fn set_chart_sources_url_for_tests(&self, url: &str) {
        *lock(&self.inner.downloads.list_url) = url.to_string();
    }

    /// Test hook: the next download job to run panics inside its run.
    #[doc(hidden)]
    pub fn panic_next_download_for_tests(&self) {
        self.inner
            .downloads
            .panic_next
            .store(true, Ordering::SeqCst);
    }

    /// The Charts folder downloads go into: the first library folder.
    fn download_lib(&self) -> Result<PathBuf> {
        self.inner
            .library_dirs()
            .first()
            .cloned()
            .ok_or_else(|| EngineError::InvalidInput("there is no Charts folder".into()))
    }

    fn find_pack(&self, source_id: &str, pack_id: &str) -> Result<(Source, Pack)> {
        let list = self.inner.downloads.sources();
        let mut src = list
            .sources
            .into_iter()
            .find(|s| s.id == source_id)
            .ok_or(EngineError::NotFound)?;
        let pack = src
            .packs
            .iter()
            .find(|p| p.id == pack_id)
            .cloned()
            .ok_or(EngineError::NotFound)?;
        src.packs.clear();
        Ok((src, pack))
    }

    /// The size check before a download (network: one HEAD, and for an
    /// archive a few range requests for its header). A header that breaks
    /// a limit is `BadArchive`, before any byte of the pack is downloaded.
    /// While another user-started network call runs (a check, Download,
    /// Refresh list or Check for updates) it is refused with `Busy`.
    pub fn check_pack(&self, source_id: &str, pack_id: &str) -> Result<PackCheck> {
        self.check_pack_full(source_id, pack_id).map(|c| c.0)
    }

    fn check_pack_full(
        &self,
        source_id: &str,
        pack_id: &str,
    ) -> Result<(PackCheck, Remote, Source, Pack)> {
        let lib = self.download_lib()?;
        let (src, pack) = self.find_pack(source_id, pack_id)?;
        let dest_name = folder_name(&src, &pack)?;
        let d = &self.inner.downloads;
        let (remote, unpacked_bytes) = {
            let _slot = d.net_slot()?;
            d.check_remote(&src, &pack)?
        };
        let free_bytes = d.free_bytes(&lib)?;
        let need = need_bytes(remote.length, unpacked_bytes, src.archive);
        let replaces = fs::symlink_metadata(lib.join(&dest_name))
            .is_ok()
            .then(|| dest_name.clone());
        let check = PackCheck {
            length: remote.length,
            unpacked_bytes,
            free_bytes,
            need_bytes: need,
            fits: need <= free_bytes,
            dest_name,
            replaces,
        };
        Ok((check, remote, src, pack))
    }

    /// Check the pack and queue its download; returns the job id at once
    /// (the transfer runs on the download thread). Refused with `NoRoom`
    /// when it does not fit. A pack already in the list, not finished,
    /// is refused with `Busy`, as is any Download while another
    /// user-started network call runs (its size check is one).
    ///
    /// `metered`: the user agreed to download on mobile data. A first
    /// download may; an update of an installed pack is refused with
    /// `MeteredUpdate` (also when `set_metered(true)` was the last word).
    /// A pack whose folder exists (a new edition, or the other form of the
    /// region) replaces that folder whole when it is in place.
    ///
    /// While the other form of the region is in the list, not finished,
    /// Download is refused with `Busy`: it would replace that one's folder
    /// with no "Replace?" asked (#99).
    ///
    /// A pack whose folder holds other charts a download made (the other
    /// form of the region) is refused with `ReplaceNeeded` unless the user
    /// said yes to "Replace?": then use [`Engine::download_pack_replacing`].
    /// A new edition of the same pack needs no such yes.
    pub fn download_pack(&self, source_id: &str, pack_id: &str, metered: bool) -> Result<String> {
        self.download_pack_with(source_id, pack_id, metered, false, false)
    }

    /// [`Engine::download_pack`] after the user said yes to "Replace?".
    pub fn download_pack_replacing(
        &self,
        source_id: &str,
        pack_id: &str,
        metered: bool,
    ) -> Result<String> {
        self.download_pack_with(source_id, pack_id, metered, true, false)
    }

    /// "Wait for Wi-Fi": as [`Engine::download_pack`] with no mobile data
    /// agreed, but the job is listed paused (`Paused(Metered)`) and runs
    /// only when the user taps Resume. Only this job waits: the engine's
    /// metered flag still comes from the network alone, so a network of
    /// unknown type does not hold other jobs or updates (#121).
    /// `replace`: the user said yes to "Replace?".
    pub fn download_pack_on_wifi(
        &self,
        source_id: &str,
        pack_id: &str,
        replace: bool,
    ) -> Result<String> {
        self.download_pack_with(source_id, pack_id, false, replace, true)
    }

    fn download_pack_with(
        &self,
        source_id: &str,
        pack_id: &str,
        metered: bool,
        replace: bool,
        hold: bool,
    ) -> Result<String> {
        let dest_name = {
            let (src, pack) = self.find_pack(source_id, pack_id)?;
            let dest_name = folder_name(&src, &pack)?;
            let st = lock(&self.inner.downloads.state);
            if st.listed(source_id, pack_id) {
                return Err(EngineError::Busy(ALREADY_LISTED.into()));
            }
            if st.other_form_listed(source_id, pack_id, &dest_name) {
                return Err(EngineError::Busy(other_form_text(&dest_name)));
            }
            dest_name
        };
        let update = self
            .installed_packs()
            .iter()
            .any(|p| p.source_id == source_id && p.pack_id == pack_id);
        if update && (metered || self.inner.downloads.metered.load(Ordering::SeqCst)) {
            return Err(EngineError::MeteredUpdate);
        }
        // Other charts in the folder are replaced only after a yes. Asked
        // here, not from the size check the screen made earlier: the
        // folder may have appeared since (#99).
        if !update {
            replace_allowed(&self.download_lib()?.join(&dest_name), &dest_name, replace)?;
        }
        let (check, remote, src, pack) = self.check_pack_full(source_id, pack_id)?;
        if !check.fits {
            return Err(EngineError::NoRoom {
                need_bytes: check.need_bytes,
                free_bytes: check.free_bytes,
            });
        }
        let lib = self.download_lib()?;
        // Only a folder a download made is ever replaced. The commit
        // checks again: the folder may appear meanwhile.
        if check.replaces.is_some() && !made_by_download(&lib.join(&check.dest_name)) {
            return Err(EngineError::InvalidInput(foreign_text(&check.dest_name)));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let dir = lib.join(format!("{DOWNLOAD_PREFIX}{id}"));
        let file = JobFile {
            record: JobRecord {
                source_id: source_id.to_string(),
                pack_id: pack_id.to_string(),
                url: pack.url.clone(),
                length: remote.length,
                etag: remote.etag,
                last_modified: remote.last_modified,
                done_bytes: 0,
                unpacked_bytes: check.unpacked_bytes,
                update_of: update.then(|| check.dest_name.clone()),
            },
            phase: held_or_queued(hold),
            failed_detail: None,
            dest_name: check.dest_name,
            created_ms: import::now_ms(),
            needs_check: false,
            source: src,
            pack,
            allow_metered: metered,
            no_room: None,
            replace_ok: replace,
        };
        let made = fs::create_dir_all(&lib)
            .and_then(|_| fs::create_dir(&dir))
            .and_then(|_| save(&dir, &file));
        if let Err(source) = made {
            remove_dir(&dir);
            return Err(EngineError::Import(import::ImportError::Folder {
                what: dir.display().to_string(),
                source,
            }));
        }
        let d = &self.inner.downloads;
        {
            let mut st = lock(&d.state);
            // Two taps may have raced past the first check.
            if st.listed(source_id, pack_id) {
                drop(st);
                remove_dir(&dir);
                return Err(EngineError::Busy(ALREADY_LISTED.into()));
            }
            if st.other_form_listed(source_id, pack_id, &file.dest_name) {
                let text = other_form_text(&file.dest_name);
                drop(st);
                remove_dir(&dir);
                return Err(EngineError::Busy(text));
            }
            st.jobs.push(Job {
                id: id.clone(),
                lib,
                dir,
                file: Some(file),
                phase: held_or_queued(hold),
                stop: Arc::new(AtomicBool::new(false)),
                stop_for: None,
                kept_after_cancel: false,
                from_open: false,
                scan_wait: false,
                last_progress: None,
                saved_bytes: 0,
                installing: false,
                unpacked: None,
                counts: None,
            });
            if !hold {
                st.queue.push_back(id.clone());
            }
            d.emit_now(&self.inner, &mut st, &id);
        }
        if !hold {
            self.start_worker();
        }
        Ok(id)
    }

    /// Pause a job. A queued job leaves the queue; a running one stops
    /// soon after (its part file is kept). Pausing a paused job is fine.
    pub fn pause_download(&self, job_id: &str) -> Result<()> {
        self.pause_for(job_id, StopFor::Pause, PauseWhy::User)
    }

    /// Pause a job because the platform ended the background service (the
    /// Android time limit). As `pause_download`, but the job shows
    /// `Paused(TimedOut)`. A job already paused keeps its reason.
    pub fn pause_for_timeout(&self, job_id: &str) -> Result<()> {
        self.pause_for(job_id, StopFor::TimedOut, PauseWhy::TimedOut)
    }

    /// Pause a job because Android refused the background service. As
    /// `pause_download`, but the job shows `Paused(ServiceRefused)`.
    pub fn pause_for_service_refused(&self, job_id: &str) -> Result<()> {
        self.pause_for(job_id, StopFor::ServiceRefused, PauseWhy::ServiceRefused)
    }

    fn pause_for(&self, job_id: &str, stop: StopFor, why: PauseWhy) -> Result<()> {
        let d = &self.inner.downloads;
        {
            let mut st = lock(&d.state);
            let running = st.running.as_deref() == Some(job_id);
            let j = st.job(job_id).ok_or(EngineError::NotFound)?;
            if running && j.installing {
                return Err(EngineError::Busy(INSTALLING.into()));
            }
            if running {
                j.stop_for = Some(stop);
                j.stop.store(true, Ordering::SeqCst);
                drop(st);
                d.cv.notify_all();
                return Ok(());
            }
            match j.phase() {
                JobPhase::Paused(_) => return Ok(()),
                JobPhase::Queued => {}
                _ => {
                    return Err(EngineError::InvalidInput(
                        "this download is not running".into(),
                    ));
                }
            }
            let Some(f) = j.file.as_mut() else {
                return Err(EngineError::InvalidInput("this download cannot run".into()));
            };
            f.set_phase(JobPhase::Paused(why), None);
            f.allow_metered = false;
            let _ = save(&j.dir, f);
            st.queue.retain(|q| q != job_id);
            d.emit_now(&self.inner, &mut st, job_id);
        }
        Ok(())
    }

    /// Queue a paused or failed job again. A job paused for room unpacks
    /// its kept archive without downloading again. `metered`: the user
    /// agreed to go on with mobile data; an update is refused with
    /// `MeteredUpdate`, a first download carries on.
    ///
    /// A job whose folder now holds other charts a download made (the
    /// other form of the region, done since this job was made) is refused
    /// with `ReplaceNeeded` unless the user said yes to "Replace?" for it,
    /// now ([`Engine::resume_download_replacing`]) or when it was made.
    pub fn resume_download(&self, job_id: &str, metered: bool) -> Result<()> {
        self.resume_download_with(job_id, metered, false)
    }

    /// [`Engine::resume_download`] after the user said yes to "Replace?".
    pub fn resume_download_replacing(&self, job_id: &str, metered: bool) -> Result<()> {
        self.resume_download_with(job_id, metered, true)
    }

    fn resume_download_with(&self, job_id: &str, metered: bool, replace: bool) -> Result<()> {
        let d = &self.inner.downloads;
        let metered_now = d.metered.load(Ordering::SeqCst);
        {
            let mut st = lock(&d.state);
            if st.running.as_deref() == Some(job_id) {
                return Ok(());
            }
            // A failed job is not listed, so the other form of its region
            // may have been queued meanwhile: refused, as in Download (#99).
            let pack = st.job(job_id).and_then(|j| {
                j.file.as_ref().map(|f| {
                    (
                        f.record.source_id.clone(),
                        f.record.pack_id.clone(),
                        f.dest_name.clone(),
                    )
                })
            });
            if let Some((source_id, pack_id, dest_name)) = pack
                && st.other_form_listed(&source_id, &pack_id, &dest_name)
            {
                return Err(EngineError::Busy(other_form_text(&dest_name)));
            }
            let j = st.job(job_id).ok_or(EngineError::NotFound)?;
            let Some(f) = j.file.as_mut() else {
                return Err(EngineError::InvalidInput("this download cannot run".into()));
            };
            match f.phase {
                JobPhase::Queued => return Ok(()),
                JobPhase::Paused(_) | JobPhase::Failed(_) => {}
                _ => {
                    return Err(EngineError::InvalidInput(
                        "this download has finished".into(),
                    ));
                }
            }
            if f.record.update_of.is_none() {
                let dest = j.lib.join(&f.dest_name);
                replace_allowed(&dest, &f.dest_name, replace || f.replace_ok)?;
            }
            // An archive already whole needs no network.
            let whole = f.only_unpack_left();
            if f.record.update_of.is_some() && (metered || metered_now) && !whole {
                return Err(EngineError::MeteredUpdate);
            }
            // Consent to mobile data holds until the job next stops.
            f.allow_metered = metered;
            f.no_room = None;
            f.replace_ok |= replace;
            f.set_phase(JobPhase::Queued, None);
            j.kept_after_cancel = false;
            let _ = save(&j.dir, f);
            st.queue.push_back(job_id.to_string());
            d.emit_now(&self.inner, &mut st, job_id);
        }
        self.start_worker();
        Ok(())
    }

    /// Delete a job: its folder, its staging folder and its part file.
    /// Nothing from the pack is catalogued. A running job stops soon after
    /// and its last event is `Failed("Cancelled")`. Once the pack is being
    /// moved into place it is too late: `Busy("Already installing")`.
    pub fn cancel_download(&self, job_id: &str) -> Result<()> {
        let d = &self.inner.downloads;
        let gone = {
            let mut st = lock(&d.state);
            if st.running.as_deref() == Some(job_id) {
                if let Some(j) = st.job(job_id) {
                    if j.installing {
                        return Err(EngineError::Busy(INSTALLING.into()));
                    }
                    j.stop_for = Some(StopFor::Cancel);
                    j.stop.store(true, Ordering::SeqCst);
                }
                drop(st);
                d.cv.notify_all();
                return Ok(());
            }
            let i = st
                .jobs
                .iter()
                .position(|j| j.id == job_id)
                .ok_or(EngineError::NotFound)?;
            st.queue.retain(|q| q != job_id);
            let mut gone = st.jobs.remove(i);
            // One rename, so a restart never shows the job again.
            let trash = gone
                .lib
                .join(format!("{DOWNLOAD_PREFIX}{}{GONE_SUFFIX}", gone.id));
            if fs::rename(&gone.dir, &trash).is_ok() {
                gone.dir = trash;
            }
            gone
        };
        // Not the worker's job: no one else touches these folders. They
        // may hold whole editions, so they are dealt with on a thread.
        self.discard_folders(&gone);
        let mut view = gone.view();
        view.phase = JobPhase::Failed(CANCELLED.into());
        view.failed_detail = None;
        view.kept_after_cancel = false;
        self.inner.emit(EngineEvent::Download(view));
        Ok(())
    }

    /// Deal with a discarded job's folders on a short background thread,
    /// so the caller never waits on a big delete or on the library lock:
    /// an old edition at `.replaced-<id>` goes back (or, when the job's
    /// own edition is in place, is deleted), then staging goes, and the job
    /// folder last. If the thread cannot start, the folders stay and the
    /// next start deals with them.
    fn discard_folders(&self, gone: &Job) {
        let d = &self.inner.downloads;
        let weak = Arc::downgrade(&self.inner);
        let hook = d.before_discard.clone();
        let lib = gone.lib.clone();
        let id = gone.id.clone();
        let file = gone.file.clone();
        let staging = gone.staging();
        let dir = gone.dir.clone();
        let spawned = std::thread::Builder::new()
            .name("dhruva-download-discard".into())
            .spawn(move || {
                if let Some(h) = hook {
                    h();
                }
                let replaced = lib.join(format!("{REPLACED_PREFIX}{id}"));
                let old_done = match (&file, weak.upgrade()) {
                    (Some(f), Some(inner)) => {
                        // The first scan deletes folders named at open
                        // and must not race the library lock's users.
                        inner.wait_first_scan();
                        let p = put_back_old(&inner, &lib, f, &id);
                        if p.renamed {
                            inner.rescan_library();
                        }
                        p.done
                    }
                    _ => fs::symlink_metadata(&replaced).is_err(),
                };
                remove_dir(&staging);
                if old_done {
                    remove_dir(&dir);
                }
            });
        match spawned {
            Ok(h) => {
                let mut v = lock(&d.discards);
                v.retain(|h| !h.is_finished());
                v.push(h);
            }
            Err(e) => eprintln!("dhruva: cannot start a discard thread: {e}"),
        }
    }

    /// Test hook: wait until every discard thread has ended.
    #[doc(hidden)]
    pub fn wait_for_download_discards_for_tests(&self) {
        let v = std::mem::take(&mut *lock(&self.inner.downloads.discards));
        for h in v {
            let _ = h.join();
        }
    }

    /// The app reports whether the network is metered (mobile data). Going
    /// metered pauses a running download with `Paused(Metered)`, unless it
    /// is a first download the user agreed to run on mobile data. Nothing
    /// resumes by itself when it ends.
    pub fn set_metered(&self, metered: bool) {
        let d = &self.inner.downloads;
        // Before `d.state` is locked: nothing is held while waking.
        if d.metered.swap(metered, Ordering::SeqCst) != metered
            && let Some(p) = self.plugin_manager()
        {
            p.metered_changed();
        }
        if !metered {
            return;
        }
        let mut st = lock(&d.state);
        let Some(id) = st.running.clone() else { return };
        let Some(j) = st.job(&id) else { return };
        let fetching = matches!(j.phase(), JobPhase::Queued | JobPhase::Downloading);
        let ok = j.file.as_ref().is_some_and(JobFile::metered_ok);
        if fetching && !ok && !j.installing && j.stop_for.is_none() {
            j.stop_for = Some(StopFor::Metered);
            j.stop.store(true, Ordering::SeqCst);
            drop(st);
            d.cv.notify_all();
        }
    }

    /// "Check for updates" (network: one HEAD per installed pack still in
    /// the source list). A pack is newer when the server's ETag,
    /// Last-Modified or length differs from its folder's record. Nothing
    /// is downloaded. `Busy` while another user-started network call runs.
    pub fn check_updates(&self) -> Result<Vec<PackUpdate>> {
        let d = &self.inner.downloads;
        let _slot = d.net_slot()?;
        let mut out = Vec::new();
        for p in self.installed_packs() {
            let failed = |pack, why: String| PackUpdate {
                pack,
                newer: false,
                length: 0,
                error: Some(why),
            };
            let Ok((src, pack)) = self.find_pack(&p.source_id, &p.pack_id) else {
                out.push(failed(p, NOT_LISTED.into()));
                continue;
            };
            let Some(rec) = import::read_record(&p.folder) else {
                continue;
            };
            match d.client.head(&pack.url).map_err(net_error) {
                Ok(remote) => {
                    let newer = rec.etag != remote.etag
                        || rec.last_modified != remote.last_modified
                        || rec.length != Some(remote.length);
                    out.push(PackUpdate {
                        pack: p,
                        newer,
                        length: remote.length,
                        error: None,
                    });
                }
                Err(e) => out.push(failed(p, short_text(&e, &src.publisher))),
            }
        }
        Ok(out)
    }

    /// Every job: queued, running, paused, failed, and recently finished.
    pub fn downloads(&self) -> Vec<DownloadJob> {
        lock(&self.inner.downloads.state)
            .jobs
            .iter()
            .map(Job::view)
            .collect()
    }

    /// Pack folders a download made, from their records.
    pub fn installed_packs(&self) -> Vec<InstalledPack> {
        let mut out = Vec::new();
        for lib in &self.inner.library_dirs() {
            let Ok(rd) = fs::read_dir(lib) else { continue };
            for ent in rd.flatten() {
                let name = ent.file_name();
                if name.to_str().is_none_or(is_work_dir)
                    || !ent.file_type().is_ok_and(|t| t.is_dir())
                {
                    continue;
                }
                let folder = ent.path();
                let Some(rec) = import::read_record(&folder) else {
                    continue;
                };
                let Some((source_id, pack_id)) = rec
                    .source
                    .strip_prefix("download:")
                    .and_then(|s| s.split_once('/'))
                else {
                    continue;
                };
                out.push(InstalledPack {
                    source_id: source_id.to_string(),
                    pack_id: pack_id.to_string(),
                    folder,
                    edition: rec.edition,
                    attribution: rec.attribution,
                    licence: rec.licence.unwrap_or_default(),
                });
            }
        }
        out.sort_by(|a, b| a.folder.cmp(&b.folder));
        out
    }

    /// Start the download thread if it is not running.
    fn start_worker(&self) {
        let d = &self.inner.downloads;
        let mut st = lock(&d.state);
        if st.worker.is_some() || st.shutdown {
            d.cv.notify_all();
            return;
        }
        let downloads = d.clone();
        let weak = Arc::downgrade(&self.inner);
        match std::thread::Builder::new()
            .name("dhruva-download".into())
            .spawn(move || worker(downloads, weak))
        {
            Ok(h) => st.worker = Some(h),
            Err(e) => eprintln!("dhruva: cannot start the download thread: {e}"),
        }
    }
}

/// The download thread: runs queued jobs one at a time, in order.
fn worker(d: Arc<Downloads>, weak: Weak<Inner>) {
    /// Tells `shutdown` the thread has ended, however it ends.
    struct Done<'a>(&'a Downloads);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            lock(&self.0.state).worker_done = true;
            self.0.cv.notify_all();
        }
    }
    let _done = Done(&d);
    loop {
        let id = {
            let mut st = lock(&d.state);
            loop {
                if st.shutdown {
                    return;
                }
                if let Some(id) = st.queue.pop_front() {
                    let ok = st.job(&id).is_some_and(|j| {
                        j.stop.store(false, Ordering::SeqCst);
                        j.stop_for = None;
                        *j.phase() == JobPhase::Queued
                    });
                    if ok {
                        st.running = Some(id.clone());
                        break id;
                    }
                    continue;
                }
                st = d.cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some(inner) = weak.upgrade() else { return };
        let ran = catch_unwind(AssertUnwindSafe(|| run_job(&d, &inner, &id)));
        if let Err(panic) = ran {
            // A bug must not stop the queue: the job fails, the next runs.
            let staging = lock(&d.state).job(&id).map(|j| j.staging());
            if let Some(p) = staging {
                remove_dir(&p);
            }
            let detail = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a download step panicked".into());
            d.set_failed(&inner, &id, INTERNAL_ERROR, detail);
        }
        drop(inner);
        let mut st = lock(&d.state);
        if st.running.as_deref() == Some(id.as_str()) {
            st.running = None;
        }
        // Keep the list bounded: drop the oldest finished jobs.
        let done = st
            .jobs
            .iter()
            .filter(|j| *j.phase() == JobPhase::Done)
            .count();
        let mut extra = done.saturating_sub(MAX_DONE_JOBS);
        st.jobs.retain(|j| {
            if extra > 0 && *j.phase() == JobPhase::Done {
                extra -= 1;
                false
            } else {
                true
            }
        });
    }
}

/// What the worker needs of a job, read once under the lock.
struct Run {
    lib: PathBuf,
    dir: PathBuf,
    staging: PathBuf,
    stop: Arc<AtomicBool>,
    file: JobFile,
    /// `Job::from_open`.
    from_open: bool,
}

fn run_job(d: &Downloads, inner: &Inner, id: &str) {
    if d.panic_next.swap(false, Ordering::SeqCst) {
        panic!("test hook: a download job panics");
    }
    let run = {
        let mut st = lock(&d.state);
        let Some(j) = st.job(id) else { return };
        let Some(file) = j.file.clone() else { return };
        Run {
            lib: j.lib.clone(),
            dir: j.dir.clone(),
            staging: j.staging(),
            stop: j.stop.clone(),
            file,
            from_open: j.from_open,
        }
    };
    // An old edition a failed try left at `.replaced-<id>` goes back
    // first, so its charts stay in use while this run downloads. The
    // first scan deletes folders named at open: a job found at open lets
    // it end first. A job made in this run has no such folder and does
    // not wait: on a phone with many charts the scan may take minutes,
    // and the job sat in Queued all that time (#102).
    if run.from_open && !inner.first_scan_done() {
        d.set_scan_wait(inner, id, true);
        inner.wait_first_scan();
        // No event here: `Downloading` (or the stop) follows at once.
        d.set_scan_wait(inner, id, false);
    }
    if put_back_old(inner, &run.lib, &run.file, id).renamed {
        inner.rescan_library();
    }
    d.set_phase(inner, id, JobPhase::Downloading);
    let steps = [step_download, step_unpack, step_commit];
    for step in steps {
        if run.stop.load(Ordering::SeqCst) {
            stopped(d, inner, id, &run);
            return;
        }
        match step(d, inner, id, &run) {
            Ok(()) => {}
            Err(Stop::Ended) => return,
            Err(Stop::Stopped) => {
                stopped(d, inner, id, &run);
                return;
            }
        }
    }
}

/// The job saw its stop flag: pause it, delete it, or (at shutdown) leave
/// it as it is on disk.
fn stopped(d: &Downloads, inner: &Inner, id: &str, run: &Run) {
    remove_dir(&run.staging);
    let why = lock(&d.state).job(id).and_then(|j| j.stop_for);
    match why {
        Some(StopFor::Pause) => d.set_phase(inner, id, JobPhase::Paused(PauseWhy::User)),
        Some(StopFor::TimedOut) => d.set_phase(inner, id, JobPhase::Paused(PauseWhy::TimedOut)),
        Some(StopFor::ServiceRefused) => {
            d.set_phase(inner, id, JobPhase::Paused(PauseWhy::ServiceRefused))
        }
        Some(StopFor::Metered) => d.set_phase(inner, id, JobPhase::Paused(PauseWhy::Metered)),
        Some(StopFor::Cancel) => {
            // The job folder holds the only record of an old edition left
            // aside: it goes only once that edition is back or superseded.
            let back = put_back_old(inner, &run.lib, &run.file, id);
            if back.renamed {
                inner.rescan_library();
            }
            if !back.done {
                d.set_phase(inner, id, JobPhase::Failed(CANCEL_KEPT_OLD.into()));
                return;
            }
            remove_dir(&run.dir);
            let gone = {
                let mut st = lock(&d.state);
                st.running = None;
                let i = st.jobs.iter().position(|j| j.id == id);
                i.map(|i| st.jobs.remove(i))
            };
            if let Some(g) = gone {
                let mut view = g.view();
                view.phase = JobPhase::Failed(CANCELLED.into());
                view.failed_detail = None;
                view.kept_after_cancel = false;
                inner.emit(EngineEvent::Download(view));
            }
        }
        None => {
            // Shutdown: the saved file says where it got to.
            d.update(id, |_| {});
        }
    }
}

/// End the job with this phase, unless the user asked it to pause or be
/// cancelled meanwhile: then that happens instead.
fn end(
    d: &Downloads,
    inner: &Inner,
    id: &str,
    phase: JobPhase,
    detail: Option<String>,
) -> std::result::Result<(), Stop> {
    if d.set_phase_if(inner, id, phase, detail, true) {
        Err(Stop::Ended)
    } else {
        Err(Stop::Stopped)
    }
}

fn fail(
    d: &Downloads,
    inner: &Inner,
    id: &str,
    why: &str,
    detail: String,
) -> std::result::Result<(), Stop> {
    end(d, inner, id, JobPhase::Failed(why.into()), Some(detail))
}

/// `fail` for an error from a server or a check: see `short_text`.
fn fail_with(
    d: &Downloads,
    inner: &Inner,
    id: &str,
    e: &EngineError,
    publisher: &str,
) -> std::result::Result<(), Stop> {
    fail(d, inner, id, &short_text(e, publisher), e.to_string())
}

fn pause(d: &Downloads, inner: &Inner, id: &str, why: PauseWhy) -> std::result::Result<(), Stop> {
    end(d, inner, id, JobPhase::Paused(why), None)
}

/// Pause for room, saving how much the job needs and the free space now,
/// so the user knows how much to free.
fn pause_no_room(
    d: &Downloads,
    inner: &Inner,
    id: &str,
    lib: &Path,
) -> std::result::Result<(), Stop> {
    let free_bytes = (d.free)(lib).unwrap_or(0);
    d.update(id, |f| {
        let left = f.record.length.saturating_sub(f.record.done_bytes);
        f.no_room = Some(NoRoom {
            need_bytes: need_bytes(left, f.record.unpacked_bytes, f.source.archive),
            free_bytes,
        });
    });
    pause(d, inner, id, PauseWhy::NoRoom)
}

/// Delete the archive and forget its bytes: the next run downloads again.
fn drop_archive(d: &Downloads, id: &str, run: &Run) {
    let _ = fs::remove_file(run.dir.join(PART_FILE));
    d.update(id, |f| {
        f.record.done_bytes = 0;
        f.needs_check = true;
    });
}

fn step_download(
    d: &Downloads,
    inner: &Inner,
    id: &str,
    run: &Run,
) -> std::result::Result<(), Stop> {
    let now = lock(&d.state).job(id).and_then(|j| {
        j.file
            .as_ref()
            .map(|f| (f.record.clone(), f.needs_check, f.metered_ok()))
    });
    let Some((mut record, needs_check, metered_ok)) = now else {
        return Err(Stop::Ended);
    };
    let to_fetch = needs_check || record.length == 0 || record.done_bytes < record.length;
    if to_fetch && !metered_ok && d.metered.load(Ordering::SeqCst) {
        return pause(d, inner, id, PauseWhy::Metered);
    }
    if needs_check {
        // The file changed on the server: a new size check first.
        let f = &run.file;
        let (remote, unpacked) = match d.check_remote(&f.source, &f.pack) {
            Ok(r) => r,
            Err(EngineError::NoInternet) => return pause(d, inner, id, PauseWhy::NoInternet),
            Err(EngineError::NoAnswer) => return pause(d, inner, id, PauseWhy::NoAnswer),
            Err(e) => return fail_with(d, inner, id, &e, &f.source.publisher),
        };
        let free = match d.free_bytes(&run.lib) {
            Ok(n) => n,
            Err(e) => return fail_with(d, inner, id, &e, &f.source.publisher),
        };
        record.length = remote.length;
        record.etag = remote.etag;
        record.last_modified = remote.last_modified;
        record.unpacked_bytes = unpacked;
        record.done_bytes = 0;
        let r = record.clone();
        d.update(id, |f| {
            f.record = r;
            f.needs_check = false;
        });
        if need_bytes(remote.length, unpacked, f.source.archive) > free {
            return pause_no_room(d, inner, id, &run.lib);
        }
    }

    let part = run.dir.join(PART_FILE);
    let mut progress = |done: u64, total: u64| {
        let emit = {
            let mut st = lock(&d.state);
            let Some(j) = st.job(id) else { return };
            let Some(f) = j.file.as_mut() else { return };
            f.record.done_bytes = done;
            if total > 0 {
                f.record.length = total;
            }
            // `download` synced the part file just before this call, so the
            // record never claims bytes that are not on disk.
            if done >= j.saved_bytes.saturating_add(SAVE_EVERY_BYTES) {
                let _ = save(&j.dir, f);
                j.saved_bytes = done;
            }
            let emit = j
                .last_progress
                .is_none_or(|t| t.elapsed() >= PROGRESS_EVERY);
            if emit {
                j.last_progress = Some(Instant::now());
            }
            emit.then(|| j.view())
        };
        if let Some(v) = emit {
            inner.emit(EngineEvent::Download(v));
        }
    };
    let res = d
        .client
        .download(&mut record, &part, &run.stop, &mut progress);
    // Whatever happened, the record `download` left is the truth.
    let r = record.clone();
    d.update(id, |f| f.record = r);
    if let Some(j) = lock(&d.state).job(id) {
        j.saved_bytes = record.done_bytes;
    }
    match res {
        Ok(()) => Ok(()),
        Err(NetError::Stopped) => Err(Stop::Stopped),
        Err(NetError::NoInternet) => pause(d, inner, id, PauseWhy::NoInternet),
        Err(NetError::NoAnswer) => pause(d, inner, id, PauseWhy::NoAnswer),
        Err(NetError::Changed) => {
            d.update(id, |f| f.needs_check = true);
            pause(d, inner, id, PauseWhy::Changed)
        }
        Err(NetError::Io(e)) if is_full(&e) => pause_no_room(d, inner, id, &run.lib),
        Err(NetError::Io(e)) => fail(d, inner, id, NOT_SAVED, e.to_string()),
        Err(e) => fail_with(d, inner, id, &engine_error(&e), &run.file.source.publisher),
    }
}

fn step_unpack(d: &Downloads, inner: &Inner, id: &str, run: &Run) -> std::result::Result<(), Stop> {
    d.set_phase(inner, id, JobPhase::Unpacking);
    // The first scan deletes the staging folders found at open, this
    // job's among them: let it end before making ours. A job made in this
    // run had no staging folder at open.
    if run.from_open {
        inner.wait_first_scan();
    }
    let f = &run.file;
    let part = run.dir.join(PART_FILE);
    if f.source.archive == ArchiveKind::None {
        // A single file (MBTiles): check it; the commit moves it.
        return match check_mbtiles(&part, &run.stop) {
            Ok(()) => {
                let len = fs::metadata(&part).map_or(0, |m| m.len());
                if let Some(j) = lock(&d.state).job(id) {
                    j.unpacked = Some((0, len));
                }
                Ok(())
            }
            Err(ArchiveError::Stopped) => Err(Stop::Stopped),
            Err(e) => {
                drop_archive(d, id, run);
                fail(d, inner, id, DAMAGED, damaged_text(&e))
            }
        };
    }
    remove_dir(&run.staging);
    if let Err(e) = fs::create_dir(&run.staging) {
        return fail(d, inner, id, NOT_UNPACKED, e.to_string());
    }
    // From the state: a new size check may have changed them.
    let (length, kept) = lock(&d.state)
        .job(id)
        .and_then(|j| {
            j.file
                .as_ref()
                .map(|f| (f.record.length, f.record.unpacked_bytes))
        })
        .unwrap_or((f.record.length, f.record.unpacked_bytes));
    let budget = match d.free_bytes(&run.lib) {
        Ok(free) => free.saturating_sub(margin_bytes(kept)),
        Err(e) => {
            remove_dir(&run.staging);
            return fail_with(d, inner, id, &e, &f.source.publisher);
        }
    };
    let res = File::open(&part)
        .map_err(ArchiveError::Io)
        .and_then(|file| {
            let mut sink = BudgetSink {
                dir: DirSink {
                    root: run.staging.clone(),
                },
                left: Arc::new(Mutex::new(budget)),
            };
            archive::unpack(
                f.source.archive,
                io::BufReader::new(file),
                length,
                &f.source.keep,
                &f.source.rename,
                &Limits::for_source(&f.source),
                &mut sink,
                &run.stop,
                &mut |_, _| {},
            )
        });
    match res {
        Ok(u) => {
            if let Some(j) = lock(&d.state).job(id) {
                j.unpacked = Some((u.skipped, u.bytes));
            }
            Ok(())
        }
        Err(e) => {
            remove_dir(&run.staging);
            match e {
                ArchiveError::Stopped => Err(Stop::Stopped),
                ArchiveError::NoRoom { .. } => pause_no_room(d, inner, id, &run.lib),
                ArchiveError::Io(e) if is_full(&e) => pause_no_room(d, inner, id, &run.lib),
                // The archive may be fine: keep it for a retry.
                ArchiveError::Io(e) => fail(d, inner, id, NOT_UNPACKED, e.to_string()),
                e @ (ArchiveError::Damaged(_) | ArchiveError::Truncated) => {
                    drop_archive(d, id, run);
                    fail(d, inner, id, DAMAGED, damaged_text(&e))
                }
                e => {
                    drop_archive(d, id, run);
                    fail(d, inner, id, REFUSED, format!("Bad archive: {e}"))
                }
            }
        }
    }
}

fn damaged_text(e: &ArchiveError) -> String {
    match e {
        ArchiveError::Damaged(what) => format!("Download damaged: {what}"),
        ArchiveError::Truncated => "Download damaged: the archive is cut short.".to_string(),
        other => format!("Download damaged: {other}"),
    }
}

/// How one try at the commit ended.
enum Commit {
    /// In place; `true` when an old edition was moved aside.
    Done(bool),
    ImportOpen,
    /// The pack folder exists and no download made it.
    Foreign,
    Error(io::Error),
    /// The test hook stopped the commit here.
    Crashed,
}

fn step_commit(d: &Downloads, inner: &Inner, id: &str, run: &Run) -> std::result::Result<(), Stop> {
    d.set_phase(inner, id, JobPhase::Committing);
    let Some(f) = d.snapshot(id) else {
        return Err(Stop::Ended);
    };
    let single = (f.source.archive == ArchiveKind::None)
        .then(|| (run.dir.join(PART_FILE), run.staging.join(single_name(&f))));
    let fail_here = |detail: String| {
        remove_dir(&run.staging);
        fail(d, inner, id, NOT_MOVED, detail)
    };
    // What is wrong, in plain words: there is no other reason to show.
    let fail_saying = |why: String| {
        remove_dir(&run.staging);
        end(d, inner, id, JobPhase::Failed(why), None)
    };
    if single.is_some() {
        remove_dir(&run.staging);
        if let Err(e) = fs::create_dir(&run.staging) {
            return fail_here(e.to_string());
        }
    }
    let rec = Record {
        source: format!(
            "{DOWNLOAD_SOURCE}{}/{}",
            f.record.source_id, f.record.pack_id
        ),
        imported_ms: import::now_ms(),
        etag: f.record.etag.clone(),
        last_modified: f.record.last_modified.clone(),
        length: Some(f.record.length),
        edition: f.pack.edition.clone(),
        attribution: f.source.attribution.clone(),
        licence: Some(f.source.licence.clone()),
        job: Some(id.to_string()),
    };
    // Unpack does not sync: make every file durable before the rename.
    if let Err(e) =
        import::write_record(&run.staging, &rec).and_then(|_| import::sync_tree(&run.staging))
    {
        return fail_here(e.to_string());
    }
    // The first scan does not hold `rescan`; a commit must not race it.
    inner.wait_first_scan();
    // An old edition a failed try left aside goes back first.
    // The worker is a background thread: a delete here holds up only the
    // download queue, never a caller.
    if put_back_old(inner, &run.lib, &f, id).renamed {
        inner.rescan_library();
    }
    let dest = run.lib.join(&f.dest_name);
    let replaced = run.lib.join(format!("{REPLACED_PREFIX}{id}"));
    let started = Instant::now();
    // The test hook runs once, at the first try.
    let mut hook = d.before_commit.clone();
    let installing = |on: bool| {
        if let Some(j) = lock(&d.state).job(id) {
            j.installing = on;
        }
    };
    let swapped = loop {
        {
            // Checked and marked in one step: a cancel either comes first
            // and stops the job, or comes after and is refused.
            let mut st = lock(&d.state);
            let stop = run.stop.load(Ordering::SeqCst);
            if let Some(j) = st.job(id)
                && !stop
            {
                j.installing = true;
            }
            drop(st);
            if stop {
                remove_dir(&run.staging);
                return Err(Stop::Stopped);
            }
        }
        if let Some(hook) = hook.take() {
            hook();
        }
        if d.crash_at(CommitStep::Saved) {
            return Err(Stop::Ended);
        }
        let res = inner.with_library_locked(|import_open| {
            if import_open {
                return Commit::ImportOpen;
            }
            let swap = fs::symlink_metadata(&dest).is_ok();
            if swap && !made_by_download(&dest) {
                return Commit::Foreign;
            }
            move_in(d, &run.lib, &run.staging, &dest, &replaced, swap, &single)
        });
        if !matches!(res, Commit::Done(_) | Commit::Crashed) {
            installing(false);
        }
        match res {
            Commit::Done(swapped) => break swapped,
            Commit::Crashed => return Err(Stop::Ended),
            Commit::Foreign => return fail_saying(foreign_text(&f.dest_name)),
            Commit::Error(e) => return fail_here(e.to_string()),
            Commit::ImportOpen => {
                if started.elapsed() >= d.import_wait {
                    return fail_saying("A chart import is running".into());
                }
                let st = lock(&d.state);
                let st =
                    d.cv.wait_timeout_while(st, IMPORT_RETRY, |st| {
                        !st.shutdown && !run.stop.load(Ordering::SeqCst)
                    })
                    .map(|(g, _)| g)
                    .unwrap_or_else(|e| e.into_inner().0);
                drop(st);
            }
        }
    };
    // Named before the rescan, so the charts show under the name at once.
    if let Err(e) = inner.name_new_folder(&dest, f.pack.shown_name()) {
        eprintln!("dhruva: could not save chart folder names: {e}");
    }
    // The catalog moves to the new files before the old ones are deleted.
    inner.rescan_library();
    // `charts` is taken and let go before `state`: never both at once.
    let (added, mut errors) = inner.charts_below(&dest);
    let mut cancelled = Vec::new();
    errors.retain(|(p, why)| {
        let gone = chart_problem(why) == ChartProblem::Cancelled;
        if gone {
            // The update file's stem is the cell's name.
            cancelled.extend(p.file_stem().map(|n| n.to_string_lossy().into_owned()));
        }
        !gone
    });
    cancelled.sort();
    cancelled.dedup();
    // The pack is in place: the old edition, then the job folder and the
    // archive go. If the old edition cannot be deleted, the job folder
    // stays, and the next start tries again.
    if !swapped || remove_dir(&replaced) {
        remove_dir(&run.dir);
    }
    {
        let mut st = lock(&d.state);
        if let Some(j) = st.job(id) {
            j.installing = false;
            if let Some(f) = j.file.as_mut() {
                f.set_phase(JobPhase::Done, None);
            }
            let (skipped, bytes) = j.unpacked.unwrap_or_default();
            j.counts = Some(DoneCounts {
                added,
                skipped,
                cancelled,
                unreadable: errors.len() as u64,
                unreadable_files: errors
                    .iter()
                    .take(MAX_UNREADABLE_NAMED)
                    .map(|(p, why)| {
                        let rel = p.strip_prefix(&dest).unwrap_or(p);
                        format!("{}: {why}", rel.display())
                    })
                    .collect(),
                bytes,
            });
        }
        st.running = None;
        d.emit_now(inner, &mut st, id);
    }
    Err(Stop::Ended)
}

/// The renames of a commit, run with the library locked. With `swap`, the
/// old edition at `dest` moves to `replaced` first. Any error puts every
/// folder back as it was.
fn move_in(
    d: &Downloads,
    lib: &Path,
    staging: &Path,
    dest: &Path,
    replaced: &Path,
    swap: bool,
    single: &Option<(PathBuf, PathBuf)>,
) -> Commit {
    let undo_part = || {
        if let Some((from, to)) = single {
            let _ = fs::rename(to, from);
        }
    };
    if let Some((from, to)) = single {
        if let Err(e) = fs::rename(from, to) {
            return Commit::Error(e);
        }
        sync_dir(staging);
        if d.crash_at(CommitStep::PartMoved) {
            return Commit::Crashed;
        }
    }
    if swap {
        if let Err(e) = fs::rename(dest, replaced) {
            undo_part();
            return Commit::Error(e);
        }
        if d.crash_at(CommitStep::OldMoved) {
            return Commit::Crashed;
        }
    }
    if let Err(e) = d.rename(CommitStep::MoveNew, staging, dest) {
        // If this fails too, the old edition waits at `.replaced-<id>`:
        // a retry, Discard or the next start puts it back.
        if swap && d.rename(CommitStep::RestoreOld, replaced, dest).is_ok() {
            sync_dir(lib);
        }
        undo_part();
        return Commit::Error(e);
    }
    // Best effort: the renames are done; this makes them durable.
    sync_dir(lib);
    if d.crash_at(CommitStep::NewMoved) {
        return Commit::Crashed;
    }
    Commit::Done(swap)
}
