// SPDX-License-Identifier: GPL-3.0-or-later

//! The supervisor (spec §6.3, §6.4, §6.7).
//!
//! One thread owns every plugin's state and every host connection's state. It
//! never waits on a host (it only pushes to a bounded [`Outbox`]), never takes
//! the engine's `core` lock, and never trusts a message: everything from a
//! host passes [`validate::check`] first. A message that fails kills the host.
//!
//! All durations come from [`PluginTime`], so tests move the clock by hand.

use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::os::unix::net::UnixStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use dhruva_plugin_protocol::{
    Call, CallId, CallOutput, ColourModeKind, Event, EventKind, FaultKind, FieldShow, FixData,
    FollowState, FollowStatus, FrameError, FromHost, HostError, LatLon, Level, Limits,
    MAX_FILE_PART_BYTES, MAX_FRAME_BYTES, MAX_HOST_MSG_COST, Offers, PROTOCOL_VERSION, Permission,
    PluginId, Reply, ReqId, Request, SampleValues, StorageOp, StoredFile, SupplyEvent, TimeEvent,
    ToHost, Value, floats_to_le, read_frame_no_fds_measured, write_frame,
};

use sha2::{Digest as _, Sha256};

use super::code::PackageCode;
use super::launcher::{ExitReason, HostConn, HostLauncher};
use super::net::{self, PoolLimits};
use super::outbox::Outbox;
use super::panels::{ActionError, Gate};
use super::perms;
use super::services::{
    self, LogGate, NavPub, NavSource, NavView, QuotaCell, SCAN_EVERY, SCAN_MAX_DEPTH,
    SCAN_MAX_ENTRIES,
};
use super::storage::{self, Folder, MAX_PICKED_OPEN};
use super::supply::{Alive, Broker, Supplier};
use super::validate::{self, MAX_TEXT_CHARS};
use super::{
    Emitter, HOST_NOT_FOUND_TEXT, HostKind, InstalledPlugin, JIT_OFF_TEXT, NoticeView, PluginCode,
    PluginEvent, PluginManager, PluginState, PluginStore, PluginTime, PluginsStatus, Shared,
    Snapshot, StartArgs, UiCall, lock,
};
use crate::engine::EngineEvent;
use crate::position::FixSource;

/// Most messages from hosts waiting for the supervisor. A reader that finds
/// it full waits: that slows only that host.
pub(crate) const INBOX_HOST_CAP: usize = 512;
/// Most memory one message from a host may use at its peak while decoding:
/// the body, the strings copied out of it (at most the body again) and every
/// byte the decoder charged for its collections
/// (`read_frame_no_fds_measured`). A message that would go over is refused
/// at once, with the host told it sent a bad message. The cost kept for the
/// message in the queues is its body plus the charged bytes. Big layers come
/// in numbered parts of this size or less (plan Task 14).
pub(crate) const MSG_COST_MAX: usize = MAX_HOST_MSG_COST;
/// Most bytes of decoded messages waiting from hosts, both hosts together.
/// A message's cost leaves the count only after the supervisor has finished
/// with it (at its next `next`), not when it is taken out.
///
/// Worst case of host input against the 64 MiB engine budget of spec §6.6
/// (the Android figure):
///   inbox, the message being handled included    16 MiB
///   a message in each reader's hand: 2 readers x  4 MiB =  8 MiB
///   held requests: 2 host kinds x 8 MiB                 = 16 MiB
///   sum                                                   40 MiB
/// That leaves 24 MiB for allocator slack and the smaller buffers (frames,
/// strings, the plugins' queues). The margin is deliberate: the sum counts
/// the main buffers, not every byte.
pub(crate) const INBOX_HOST_BYTES: usize = 16 << 20;

/// The file workers (see the module doc of `plugins`): two threads, one task
/// of a plugin at a time (so a stuck disk holds one worker, for one plugin,
/// and the other plugins' files go on), and a short queue for each plugin.
/// Each queued write holds up to one part (1 MiB) of its plugin's data, so
/// the queues are short: 8 for one plugin and 24 in all is at most 24 MiB.
const FILE_POOL: PoolLimits = PoolLimits {
    per_plugin_running: 1,
    global_running: 2,
    per_plugin_waiting: 8,
    global_waiting: 24,
    thread_name: "dhruva-plugin-files",
};

/// The chart worker: one thread for every plugin (the work is CPU, and the
/// service has its own budget besides), one call of a plugin at a time and a
/// short queue for each. Each waiting call holds up to 20,000 segments.
const CHART_POOL: PoolLimits = PoolLimits {
    per_plugin_running: 1,
    global_running: 1,
    per_plugin_waiting: 4,
    global_waiting: 8,
    thread_name: "dhruva-plugin-charts",
};

/// Most control commands waiting.
pub(crate) const INBOX_CTL_CAP: usize = 256;

const PING_EVERY: Duration = Duration::from_secs(2);
const HEARTBEAT_DEAD: Duration = Duration::from_secs(10);
const MEMORY_EVERY: Duration = Duration::from_secs(5);
/// Unknown memory readings in a row (host pid known) that restart the host.
const MEMORY_UNKNOWN_LIMIT: u32 = 3;
const LOAD_TIMEOUT: Duration = Duration::from_secs(180);
/// A data folder that has not opened after this long (the disk does not
/// answer) stops its plugin, with the reason.
const OPEN_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a plugin that found the file pool full waits to try opening its
/// folder again.
const OPEN_RETRY: Duration = Duration::from_millis(250);
const STRIKE_WINDOW: Duration = Duration::from_secs(600);
const STRIKES_TO_TURN_OFF: usize = 3;
const UNCLEAR_TO_TURN_ALL_OFF: usize = 5;
const LOADING_DEATHS_FOR_SAFE_START: u32 = 3;
/// Requests a plugin may make while it is still loading.
const HELD_MAX: usize = 64;
/// Most bytes of such requests held for one plugin (same measure as the
/// inbox): 4 MiB. Over it is a bad message that strikes that plugin.
const HELD_BYTES: usize = 4 << 20;
/// Most bytes held for all the loading plugins of one host kind: 8 MiB (see
/// the sum at [`INBOX_HOST_BYTES`]). The per-plugin cap alone would let the
/// total grow with the number of plugins loading. Over it is a bad message
/// that names no plugin: the host is killed, and nobody is struck.
const HELD_TOTAL_BYTES: usize = 8 << 20;
/// Events waiting for one plugin (spec §6.6).
const QUEUE_MAX: usize = 64;
/// Calls from one plugin to the engine per second (spec §6.6).
const REQUESTS_PER_SECOND: u32 = 100;
/// Position fixes reach a plugin at most this often (spec §6.3).
const FIX_EVERY: Duration = Duration::from_secs(1);
/// The host process may use its plugins' caps plus this much (spec §6.6).
const HOST_EXTRA_BYTES: u64 = 256 << 20;
/// A plugin is told that the list of fields changed at most this often.
const FIELDS_EVERY: Duration = Duration::from_secs(1);
/// The app is told that fields changed at most this often.
const FIELDS_APP_EVERY: Duration = Duration::from_millis(250);
/// Longest the supervisor sleeps without looking at its timers.
const MAX_WAIT: Duration = Duration::from_secs(1);
const MIN_WAIT: Duration = Duration::from_millis(5);
/// Restart delays: 1 s, 5 s, 30 s, then every 5 minutes (spec §6.4).
const BACKOFF: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(300),
];
const QUIET_HOUR: Duration = Duration::from_secs(3600);

const KINDS: [HostKind; 2] = [HostKind::Gpl, HostKind::Other];

fn si(k: HostKind) -> usize {
    match k {
        HostKind::Gpl => 0,
        HostKind::Other => 1,
    }
}

// ---------------------------------------------------------------- inbox

/// A command from the engine's API.
pub(crate) enum Cmd {
    Colour(ColourModeKind),
    /// The chart time moved (`None`: back to now). The shared value is
    /// already set.
    ChartTime,
    /// The field store has something to tell (a field was published,
    /// replaced, removed or evicted).
    FieldNotices,
    /// A test switched a field layer or changed its look.
    #[cfg(any(test, feature = "test-hooks"))]
    FieldLayerChanged,
    /// The person switched a plugin's things on or off.
    ShownChanged(String),
    TurnOn(String),
    /// The user turned it off (the record already says so).
    TurnOff(String),
    Settings(String, String),
    /// Installed or updated: the store has the new record.
    Reload(String),
    /// Removed: the store no longer has it.
    Remove(String),
    /// The master switch (the store already has its value).
    Master(bool),
    /// A draft was approved, dismissed or expired: tell the plugin if it
    /// is running.
    DraftResult {
        plugin: String,
        draft: String,
        approved: bool,
    },
    /// The store changed (a permission was revoked).
    Sync,
    /// A person picked a file for a pending `PickFile` (already opened
    /// read-only, with its name), cancelled (`None`), or it could not be
    /// opened.
    Picked {
        req: u64,
        result: Result<Option<super::files::Picked>, HostError>,
    },
    /// Stop a plugin's job: a message of its own to the host.
    CancelJob {
        plugin: String,
        job: u64,
    },
    /// Start a job of a plugin (tests: the engine has no way of its own to
    /// start one before commands arrive).
    TestJob {
        plugin: String,
        job: u64,
        name: String,
    },
    /// Answered once everything before it has been handled and the timers
    /// have been looked at. Tests.
    Barrier(Sender<()>),
}

/// Something that came from a host connection.
pub(crate) enum HostInput {
    Msg {
        kind: HostKind,
        conn_gen: u64,
        msg: Box<FromHost>,
        /// Memory `msg` can use (wire size plus what the decoder charged).
        cost: usize,
    },
    /// The stream held something that is not a message.
    Bad {
        kind: HostKind,
        conn_gen: u64,
        text: String,
    },
    /// The connection ended.
    Gone {
        kind: HostKind,
        conn_gen: u64,
        reason: ExitReason,
    },
}

impl HostInput {
    fn cost(&self) -> usize {
        match self {
            HostInput::Msg { cost, .. } => *cost,
            _ => 0,
        }
    }
}

pub(crate) enum Next {
    Host(HostInput),
    Ctl(Cmd),
    Woken,
    Timeout,
    Closed,
}

#[derive(Default)]
struct Q {
    host: VecDeque<HostInput>,
    /// Cost of what waits in `host`, plus `in_hand`.
    host_bytes: usize,
    /// Cost of the message the supervisor took last. It still counts until
    /// the supervisor asks for the next one.
    in_hand: usize,
    ctl: VecDeque<Cmd>,
    wake: bool,
    closed: bool,
}

/// What the supervisor waits on.
pub(crate) struct Inbox {
    q: Mutex<Q>,
    not_empty: Condvar,
    not_full: Condvar,
}

impl Inbox {
    pub fn new() -> Self {
        Inbox {
            q: Mutex::new(Q::default()),
            not_empty: Condvar::new(),
            not_full: Condvar::new(),
        }
    }

    /// From a reader thread: waits while the queue is full. False once
    /// closed.
    pub fn push_host(&self, h: HostInput) -> bool {
        let mut q = lock(&self.q);
        let cost = h.cost();
        while (q.host.len() >= INBOX_HOST_CAP
            || q.host_bytes.saturating_add(cost) > INBOX_HOST_BYTES)
            && !q.closed
        {
            q = self.not_full.wait(q).unwrap_or_else(|e| e.into_inner());
        }
        if q.closed {
            return false;
        }
        q.host_bytes += cost;
        q.host.push_back(h);
        self.not_empty.notify_one();
        true
    }

    /// From the API: never waits. False if full or closed.
    pub fn push_ctl(&self, c: Cmd) -> bool {
        let mut q = lock(&self.q);
        if q.closed || q.ctl.len() >= INBOX_CTL_CAP {
            return false;
        }
        q.ctl.push_back(c);
        self.not_empty.notify_one();
        true
    }

    /// Anything waiting to be handled?
    pub fn pending(&self) -> bool {
        let q = lock(&self.q);
        !q.host.is_empty() || !q.ctl.is_empty()
    }

    pub fn wake(&self) {
        lock(&self.q).wake = true;
        self.not_empty.notify_one();
    }

    pub fn close(&self) {
        lock(&self.q).closed = true;
        self.not_empty.notify_all();
        self.not_full.notify_all();
    }

    pub fn next(&self, timeout: Duration) -> Next {
        let mut q = lock(&self.q);
        let deadline = std::time::Instant::now() + timeout;
        // Done with the last message: its bytes are free.
        if q.in_hand > 0 {
            q.host_bytes = q.host_bytes.saturating_sub(q.in_hand);
            q.in_hand = 0;
            self.not_full.notify_all();
        }
        loop {
            if q.closed {
                return Next::Closed;
            }
            if let Some(c) = q.ctl.pop_front() {
                return Next::Ctl(c);
            }
            if let Some(h) = q.host.pop_front() {
                q.in_hand = h.cost();
                return Next::Host(h);
            }
            if q.wake {
                q.wake = false;
                return Next::Woken;
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return Next::Timeout;
            }
            q = self
                .not_empty
                .wait_timeout(q, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

// ---------------------------------------------------------------- back-off

/// Restart delays: 1 s, 5 s, 30 s, then every 5 minutes; a quiet hour
/// resets them (spec §6.4).
pub(crate) struct Backoff {
    deaths: usize,
    last: Option<Duration>,
}

impl Backoff {
    pub fn new() -> Self {
        Backoff {
            deaths: 0,
            last: None,
        }
    }

    /// A host died at `now`: how long to wait before starting the next.
    pub fn on_death(&mut self, now: Duration) -> Duration {
        if self
            .last
            .is_some_and(|l| now.saturating_sub(l) >= QUIET_HOUR)
        {
            self.deaths = 0;
        }
        let d = BACKOFF[self.deaths.min(BACKOFF.len() - 1)];
        self.deaths += 1;
        self.last = Some(now);
        d
    }
}

// ---------------------------------------------------------------- state

/// Events waiting for one plugin. `Fix`, `ActiveRoute`, `ColourMode` and the
/// chart time keep only the latest (spec §6.3). The field events (dropped,
/// replaced) are all kept, in order, within [`QUEUE_MAX`].
#[derive(Default)]
struct PQueue {
    fix: Option<FixData>,
    route: Option<Option<String>>,
    colour: Option<ColourModeKind>,
    follow: Option<FollowState>,
    /// `ChartTimeChanged` or `ChartTimeNow`: the newest replaces the one
    /// waiting.
    chart_time: Option<TimeEvent>,
    /// `FieldDropped` and `FieldReplaced`, oldest first.
    time_fifo: VecDeque<TimeEvent>,
    /// Another plugin changed the list of fields: one `FieldsChanged`,
    /// however many changes.
    fields: bool,
    fifo: VecDeque<Event>,
}

/// What the supervisor sends next to a plugin.
enum Outgoing {
    Event(Event),
    Time(TimeEvent),
    Supply(SupplyEvent),
}

struct Plug {
    info: InstalledPlugin,
    state: PluginState,
    offers: Option<Offers>,
    /// Set from the moment `Load` is sent until `Loaded` or `LoadFailed`.
    load_sent_at: Option<Duration>,
    /// Requests made during init, answered once `Loaded` arrives.
    held: VecDeque<(ReqId, Request)>,
    held_bytes: usize,
    inflight: Option<CallId>,
    queue: PQueue,
    rate_start: Option<Duration>,
    rate_count: u32,
    last_fix_sent: Option<Duration>,
    /// When it was last told that the list of fields changed.
    last_fields_sent: Option<Duration>,
    /// The fix generation of the snapshot last looked at.
    snap_seen: u64,
    /// What this plugin was last told (or starts with) about the route.
    active_sent: Option<String>,
    follow_sent: FollowState,
    /// Log lines in the current second.
    log: LogGate,
    /// What the last scan of the data folder said, and the one count the
    /// storage service and the downloads share.
    quota: Arc<QuotaCell>,
    /// The data folder, open for this run (opened on the file pool before
    /// `Load` is sent; gone when the run ends).
    folder: Option<Arc<Folder>>,
    /// The folder is being opened on the file pool for this run.
    opening: Option<Arc<OpenSlot>>,
    /// When (supervisor time) the opening began: a disk that does not
    /// answer in [`OPEN_TIMEOUT`] stops the plugin with a reason.
    open_since: Option<Duration>,
    /// The file pool was full when the folder was to open: try again then
    /// (the plugin stays `Starting`).
    open_retry_at: Option<Duration>,
    /// The files the person picked for this run, by the number the plugin
    /// has (at most [`MAX_PICKED_OPEN`]). Closed when the run ends: the
    /// plugin is unloaded or stopped, or its host dies.
    picked: PickedSet,
    last_scan: Option<Duration>,
    /// An update came while the old version was loading: wait for its
    /// answer, throw it away, then load the new one. (One load at a time
    /// per plugin, so a late `Loaded` is never taken for the next one's.)
    reload_pending: bool,
    /// The sha256 of the component the last `Load` carried.
    wasm_sha: Option<[u8; 32]>,
    /// Navigation reads of this plugin that wait or run (at most
    /// `NAV_PER_PLUGIN`). The nav thread counts one off when it answers.
    nav_inflight: Arc<AtomicU32>,
    /// Why it was stopped and is kept stopped (not a fault: no strike).
    halt: Option<Halt>,
    /// Counts up each time the plugin's run ends (off, reload, fault, host
    /// gone): what the broker started for the old run stops.
    epoch: Arc<AtomicU64>,
    /// The job the call in flight runs, if it is one.
    job: Option<u64>,
    /// Set when that job ends: what it started on the network stops.
    job_over: Arc<AtomicBool>,
    /// The call in flight is an `on-ui` call (the only place `jobs.start`
    /// is allowed). Its id is compared with `inflight`, so it needs no
    /// clearing.
    ui_call: Option<UiRun>,
    /// A job the plugin started from `on-ui` that has not been sent yet: it
    /// goes out when that call is done.
    pending_job: Option<PendingJob>,
    /// A job that was running when the plugin was stopped: told to cancel
    /// just before the host is told to unload it.
    cancel_job: Cell<Option<u64>>,
    /// When a refusal of this plugin's request data was last logged.
    refusal_logged: Option<Duration>,
}

/// The `on-ui` call now running, or the press `jobs.wait` handed out.
struct UiRun {
    call: CallId,
    panel: String,
    /// The person's press was on a button that says it saves a route, and
    /// no route has been proposed for it yet.
    saves: bool,
}

/// A job that `jobs.start` accepted and that waits for its plugin's `on-ui`
/// call to end.
struct PendingJob {
    job: u64,
    name: String,
    args: Vec<(String, Value)>,
}

/// Where a folder opened on the file pool leaves its result for the
/// supervisor, which looks at it on its next pass.
#[derive(Default)]
struct OpenSlot {
    result: Mutex<Option<Result<Folder, HostError>>>,
}

/// Why a plugin is kept stopped until the cause is gone.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Halt {
    /// It used more than its storage; stays stopped until it is turned on
    /// again.
    Storage,
    /// The disk is nearly full; comes back when there is room.
    Disk,
}

impl Plug {
    fn new(info: InstalledPlugin, state: PluginState) -> Self {
        Plug {
            info,
            state,
            offers: None,
            load_sent_at: None,
            held: VecDeque::new(),
            held_bytes: 0,
            inflight: None,
            queue: PQueue::default(),
            rate_start: None,
            rate_count: 0,
            last_fix_sent: None,
            last_fields_sent: None,
            snap_seen: 0,
            active_sent: None,
            follow_sent: FollowState::Off,
            log: LogGate::default(),
            quota: Arc::new(QuotaCell::default()),
            folder: None,
            opening: None,
            open_since: None,
            open_retry_at: None,
            picked: PickedSet::default(),
            last_scan: None,
            reload_pending: false,
            wasm_sha: None,
            nav_inflight: Arc::new(AtomicU32::new(0)),
            halt: None,
            epoch: Arc::new(AtomicU64::new(0)),
            job: None,
            ui_call: None,
            job_over: Arc::default(),
            pending_job: None,
            cancel_job: Cell::new(None),
            refusal_logged: None,
        }
    }

    /// True (and remembered) if a refusal may be logged at `now`: once in
    /// ten seconds per plugin.
    fn refusal_log_due(&mut self, now: Duration) -> bool {
        if self
            .refusal_logged
            .is_some_and(|t| now < t + Duration::from_secs(10))
        {
            return false;
        }
        self.refusal_logged = Some(now);
        true
    }

    fn kind(&self) -> HostKind {
        self.info.host
    }

    /// Granted and not revoked.
    fn has(&self, p: Permission) -> bool {
        self.info.granted.contains(&p) && !self.info.revoked.contains(&p)
    }

    fn perms(&self) -> Vec<Permission> {
        self.info
            .granted
            .iter()
            .copied()
            .filter(|p| !self.info.revoked.contains(p))
            .collect()
    }

    fn wants(&self, k: EventKind) -> bool {
        self.offers.as_ref().is_some_and(|o| o.wants.contains(&k))
    }

    /// Should a host be running it?
    fn wanted(&self) -> bool {
        self.info.on
            && self.halt.is_none()
            && !matches!(self.state, PluginState::TurnedOff { .. } | PluginState::Off)
    }

    /// Does it have a call running (a call in flight, or a load: init runs
    /// inside `Load`)?
    fn running(&self) -> bool {
        self.inflight.is_some()
            || (self.state == PluginState::Starting && self.load_sent_at.is_some())
    }

    fn reset_runtime(&mut self) {
        self.offers = None;
        self.load_sent_at = None;
        self.held.clear();
        self.held_bytes = 0;
        self.inflight = None;
        self.queue = PQueue::default();
        self.last_fix_sent = None;
        self.last_fields_sent = None;
        self.snap_seen = 0;
        self.active_sent = None;
        self.follow_sent = FollowState::Off;
        self.last_scan = None;
        self.reload_pending = false;
        // What the run held on the disk goes with it. (A file task still
        // running keeps its own reference until it ends; its answer is not
        // sent, the epoch has moved on.)
        self.folder = None;
        self.opening = None;
        self.open_since = None;
        self.open_retry_at = None;
        self.picked.clear();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        if let Some(j) = self.job.take() {
            self.cancel_job.set(Some(j));
        }
        // A job that waited for its `on-ui` call is not the next run's.
        self.pending_job = None;
        self.ui_call = None;
    }

    /// It is turned on or updated: what held it stopped is over.
    fn clear_halt(&mut self) {
        self.halt = None;
        self.quota.clear();
    }
}

/// The picked files a plugin has open. A file let go of is closed on the
/// closer thread (`files::close_off_thread`), never on the supervisor.
#[derive(Default)]
struct PickedSet(BTreeMap<u64, Arc<std::fs::File>>);

impl PickedSet {
    fn len(&self) -> usize {
        self.0.len()
    }

    #[cfg(feature = "test-hooks")]
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn get(&self, pick: &u64) -> Option<&Arc<std::fs::File>> {
        self.0.get(pick)
    }

    fn insert(&mut self, pick: u64, file: Arc<std::fs::File>) {
        self.0.insert(pick, file);
    }

    fn remove(&mut self, pick: &u64) {
        if let Some(f) = self.0.remove(pick) {
            super::files::close_off_thread(f);
        }
    }

    fn clear(&mut self) {
        for f in std::mem::take(&mut self.0).into_values() {
            super::files::close_off_thread(f);
        }
    }
}

impl Drop for PickedSet {
    fn drop(&mut self) {
        // A plugin struck from the list.
        self.clear();
    }
}

struct Conn {
    conn_gen: u64,
    stream: UnixStream,
    outbox: Arc<Outbox>,
    /// The host's process id, if the launcher knows it.
    pid: Option<u32>,
}

/// Why we ended a host ourselves.
enum Cause {
    /// A message that failed its checks; the plugin it names, if it is ours.
    Bad(Option<String>),
    /// Over its memory budget; the biggest plugin.
    Memory(Option<String>),
    LoadTimeout(String),
    Heartbeat,
    /// Wrong protocol version: plugins stay off.
    Version,
    /// Nothing is wrong: no plugin is wanted any more.
    Quiet,
}

enum Verdict {
    Strike(String),
    Unclear,
    Nobody,
}

struct Slot {
    conn: Option<Conn>,
    hello: bool,
    closing: bool,
    cause: Option<Cause>,
    next_start: Duration,
    backoff: Backoff,
    loading_deaths: u32,
    failed: bool,
    last_ping: Duration,
    last_pong: Duration,
    ping_n: u64,
    last_mem: Duration,
    /// Memory readings in a row that said "unknown" while the pid is known.
    mem_unknown: u32,
}

impl Slot {
    fn new() -> Self {
        Slot {
            conn: None,
            hello: false,
            closing: false,
            cause: None,
            next_start: Duration::ZERO,
            backoff: Backoff::new(),
            loading_deaths: 0,
            failed: false,
            last_ping: Duration::ZERO,
            last_pong: Duration::ZERO,
            ping_n: 0,
            last_mem: Duration::ZERO,
            mem_unknown: 0,
        }
    }
}

struct Sup {
    shared: Arc<Shared>,
    launcher: Arc<dyn HostLauncher>,
    store: Arc<PluginStore>,
    code: Arc<dyn PluginCode>,
    time: PluginTime,
    emit: Emitter,
    wall_base_ms: i64,
    plugs: BTreeMap<String, Plug>,
    slots: [Slot; 2],
    /// `None` until the first launch is due; `Some(false)`: plugins are off
    /// for this run.
    jit: Option<bool>,
    next_call: u64,
    /// The next id for a job a plugin starts (`jobs.start`).
    next_job: u64,
    /// "Fields changed" for the app.
    fields_gate: Gate,
    /// Fields asked of one plugin by another.
    supply: Broker,
    /// `shared.metered` as the last pass saw it: what offers are sent with.
    metered_seen: bool,
    next_generation: u64,
    foreground: bool,
    /// The master switch.
    master: bool,
    colour: Option<ColourModeKind>,
    unclear: VecDeque<Duration>,
    /// Plugins removed, or moved to the other host, while this host
    /// connection lives: what the host sent before it saw the `Unload` is
    /// dropped quietly (no strike, no kill).
    gone: std::collections::BTreeSet<(usize, String)>,
    barriers: Vec<Sender<()>>,
    /// Navigation reads run on their own thread: a slow query never holds
    /// up the supervisor, and the supervisor never waits for one.
    nav: Option<SyncSender<NavJob>>,
    /// Data-folder scans run on their own thread too.
    scans: Option<SyncSender<ScanJob>>,
    /// File pickers the app was asked to show, by the number the app got.
    picks: BTreeMap<u64, Pick>,
    next_pick: u64,
    /// The next number a picked file gets (all plugins; never reused).
    next_picked: u64,
    /// The free space was read last at this time.
    last_disk: Option<Duration>,
    /// The disk is nearly full: plugins stay stopped.
    disk_low: bool,
    /// The notice that said so.
    disk_notice: Option<u64>,
}

/// A `PickFile` waiting for the person.
struct Pick {
    plugin: String,
    kind: HostKind,
    req: ReqId,
    epoch: Arc<AtomicU64>,
    want: u64,
}

/// A navigation read, handed to the nav thread. The answer goes straight
/// into the host's outbox.
struct NavJob {
    /// The plugin that asked: its reads take turns with the others'.
    plugin: String,
    outbox: Arc<Outbox>,
    req: ReqId,
    request: Request,
    view: NavView,
    queued: Instant,
    /// That plugin's count of reads waiting or running.
    inflight: Arc<AtomicU32>,
}

struct ScanJob {
    dir: std::path::PathBuf,
    limit_bytes: u64,
    cell: Arc<QuotaCell>,
}

/// Jobs waiting for the nav thread; more are answered "busy".
const NAV_QUEUE: usize = 64;
const SCAN_QUEUE: usize = 16;
/// Navigation reads of one plugin that may wait or run at once; more are
/// answered "busy" at once, so one plugin cannot fill the queue.
const NAV_PER_PLUGIN: u32 = 4;
/// A read that waited this long is answered "busy" without being run: the
/// plugin's own call deadline is 2 s, and a "busy" is not a strike.
const NAV_QUEUE_AGE: Duration = Duration::from_millis(500);
/// How often the free space on the plugins' disk is looked at.
const DISK_EVERY: Duration = Duration::from_secs(1);
/// Plugins stop when less than this is free ...
const DISK_STOP_BELOW: u64 = 512 << 20;
/// ... and start again only when more than this is free.
const DISK_RESUME_ABOVE: u64 = 768 << 20;
const DISK_NOTICE: &str = "Plugins stopped: the disk is nearly full";

/// What `serve` did with a request.
enum Served {
    Now(Result<Reply, HostError>),
    /// Handed to the nav thread, a broker worker or the file picker, which
    /// answer.
    Queued,
}

fn fix_data(f: &crate::position::PositionFix) -> FixData {
    FixData {
        at: LatLon {
            lat_deg: f.pos.lat,
            lon_deg: f.pos.lon,
        },
        cog_deg: f.cog_deg,
        sog_kn: f.sog_kn,
        accuracy_m: f.accuracy_m,
        utc_ms: f.time.timestamp_millis(),
        simulated: f.source == FixSource::Simulator,
    }
}

// ---------------------------------------------------------------- start

pub(crate) fn start(args: StartArgs) -> Arc<PluginManager> {
    let StartArgs {
        data_dir,
        wall_now_ms,
        launcher,
        hooks,
        events,
        emit,
        nav,
        nav_pub,
        drafts,
        charts,
        metered,
    } = args;
    let time = hooks.time.unwrap_or_else(PluginTime::real);
    #[cfg(feature = "test-hooks")]
    let net_knobs = hooks.net.map(net::Knobs::from).unwrap_or_default();
    #[cfg(not(feature = "test-hooks"))]
    let net_knobs = net::Knobs::default();
    #[cfg(feature = "test-hooks")]
    let project_keys = hooks.project_keys;
    #[cfg(feature = "test-hooks")]
    let storage_hook = hooks.storage_hook;
    #[cfg(feature = "test-hooks")]
    let (charts, chart_limits) = (hooks.charts.or(charts), hooks.chart_limits);
    #[cfg(not(feature = "test-hooks"))]
    let chart_limits = None;
    let charts = charts.map(|d| {
        Arc::new(match chart_limits {
            Some(l) => super::chart_query::ChartQuery::with_limits(d, l),
            None => super::chart_query::ChartQuery::new(d),
        })
    });
    let mut status = PluginsStatus::default();
    let mut store = None;
    match &launcher {
        None => status.error = Some(HOST_NOT_FOUND_TEXT.to_string()),
        Some(_) => match PluginStore::open(&data_dir) {
            Ok(s) => store = Some(Arc::new(s)),
            Err(e) => {
                eprintln!("dhruva: plugins are off: {e}");
                status.error = Some(format!(
                    "Plugins are off: the plugin database could not be read ({e})"
                ));
            }
        },
    }
    let files = store
        .as_ref()
        .map(|s| Arc::new(PackageCode::new(data_dir.join("plugins"), s.clone())));
    let shared = Arc::new(Shared {
        metered,
        inbox: Inbox::new(),
        states: Mutex::new(BTreeMap::new()),
        status: Mutex::new(status),
        snapshot: Mutex::new(Arc::new(Snapshot::default())),
        foreground: AtomicBool::new(true),
        closed: AtomicBool::new(false),
        supervised: AtomicBool::new(false),
        pongs: AtomicU64::new(0),
        pings: AtomicU64::new(0),
        store: store.clone(),
        time: time.clone(),
        files: files.clone(),
        offers: Mutex::new(std::collections::VecDeque::new()),
        install_lock: Mutex::new(()),
        offered_layers: Mutex::new(BTreeMap::new()),
        offered_panels: Mutex::new(BTreeMap::new()),
        place_buttons: Mutex::new(BTreeMap::new()),
        buttons: Default::default(),
        schemas: Mutex::new(BTreeMap::new()),
        nav,
        log_sink: Mutex::new(None),
        free_space: Mutex::new(None),
        stopped_panels: Mutex::new(BTreeMap::new()),
        panels: super::panels::Panels::default(),
        jobs: super::jobs::Jobs::default(),
        layers: super::layers::Layers::new(),
        notices: super::notices::Notices::default(),
        drafts,
        ui: Mutex::new(BTreeMap::new()),
        fetches: Arc::new(net::FetchPool::default()),
        file_pool: Arc::new(net::FetchPool::with_limits(FILE_POOL)),
        chart_pool: Arc::new(net::FetchPool::with_limits(CHART_POOL)),
        charts,
        fields: Arc::new(super::fields::FieldStore::new(
            data_dir.join("field-cache"),
            super::fields::Budget::platform(),
        )),
        chart_time: Mutex::new(None),
        field_render: super::field_render::FieldRender::new(),
        #[cfg(feature = "test-hooks")]
        picked_open: Mutex::new(BTreeMap::new()),
        #[cfg(feature = "test-hooks")]
        quota_cells: Mutex::new(BTreeMap::new()),
        #[cfg(feature = "test-hooks")]
        storage_hook,
        disk_low: AtomicBool::new(false),
        net_knobs,
        #[cfg(feature = "test-hooks")]
        project_keys,
    });
    {
        let s = shared.clone();
        time.set_waker(Arc::new(move || s.inbox.wake()));
    }
    // What a person switched off stays off.
    if let Some(prefs) = &store {
        for plugin in prefs.hidden_plugins() {
            shared.fields.set_hidden(&plugin, true);
        }
    }
    let manager = Arc::new(PluginManager::from_parts(shared.clone(), launcher.clone()));
    let (Some(store), Some(launcher)) = (store, launcher) else {
        // `events` is dropped: the engine stops sending to it.
        return manager;
    };
    #[cfg(feature = "test-hooks")]
    let hook_code = hooks.code;
    #[cfg(not(feature = "test-hooks"))]
    let hook_code: Option<Arc<dyn PluginCode>> = None;
    let code: Arc<dyn PluginCode> = match (hook_code, &files) {
        (Some(c), _) => c,
        (None, Some(f)) => f.clone(),
        (None, None) => return manager,
    };

    // Finish or undo an install that a crash cut short. No install runs
    // yet, so nothing is being written.
    if let Some(f) = &files {
        for row in store.list() {
            f.recover(&row.id);
        }
    }

    let sh = shared.clone();
    let spawned = std::thread::Builder::new()
        .name("dhruva-plugin-events".into())
        .spawn(move || events_loop(events, sh, nav_pub));
    let sup = Sup::new(
        shared.clone(),
        launcher,
        store,
        code,
        time.clone(),
        emit,
        wall_now_ms - i64::try_from(time.now().as_millis()).unwrap_or(0),
    );
    let spawned2 = spawned.and_then(|_| {
        std::thread::Builder::new()
            .name("dhruva-plugins".into())
            .spawn(move || sup.run())
    });
    match spawned2 {
        Ok(_) => shared.supervised.store(true, Ordering::SeqCst),
        Err(e) => {
            lock(&shared.status).error =
                Some(format!("Plugins are off: cannot start a thread ({e})"));
            shared.inbox.close();
        }
    }
    manager
}

/// Drains the engine's events and publishes what plugins may read: the
/// latest fix, the follow status and the id of the active route. Never waits
/// on anything but its channel and mutexes held for a few instructions; it
/// publishes a new snapshot only when something in it changed.
fn events_loop(rx: Receiver<EngineEvent>, shared: Arc<Shared>, nav_pub: Arc<NavPub>) {
    while let Ok(ev) = rx.recv() {
        match ev {
            EngineEvent::Fix { fix, .. } => {
                if fix.source != FixSource::Simulator {
                    nav_pub.set_device_time(fix.time);
                }
                let data = fix_data(&fix);
                publish(&shared, |s| {
                    s.fix = Some(data);
                    s.fix_gen += 1;
                });
            }
            EngineEvent::Follow(st) => {
                let active = nav_pub.active().map(|a| a.id.clone());
                let (follow, state) = match &st {
                    None => (None, FollowState::Off),
                    Some(f) => (
                        Some(FollowStatus {
                            leg: u32::try_from(f.next_index).unwrap_or(u32::MAX),
                            to_wp: f.next_name.clone(),
                            dist_nm: f.dtw_nm,
                            brg_deg: f.btw_deg,
                            xte_nm: f.xte_nm,
                        }),
                        if f.finished {
                            FollowState::Arrived
                        } else {
                            FollowState::Following
                        },
                    ),
                };
                publish(&shared, |s| {
                    s.follow = follow;
                    if s.follow_state != state {
                        s.follow_state = state;
                        s.follow_gen += 1;
                    }
                    if s.active_id != active {
                        s.active_id = active;
                        s.active_gen += 1;
                    }
                });
            }
            _ => {}
        }
    }
}

/// Change the snapshot: a new `Arc`, swapped in for a few instructions.
fn publish(shared: &Shared, f: impl FnOnce(&mut Snapshot)) {
    let mut g = lock(&shared.snapshot);
    let mut next = (**g).clone();
    f(&mut next);
    next.generation += 1;
    *g = Arc::new(next);
    drop(g);
    shared.inbox.wake();
}

// ---------------------------------------------------------------- the thread

impl Sup {
    fn new(
        shared: Arc<Shared>,
        launcher: Arc<dyn HostLauncher>,
        store: Arc<PluginStore>,
        code: Arc<dyn PluginCode>,
        time: PluginTime,
        emit: Emitter,
        wall_base_ms: i64,
    ) -> Sup {
        let nav_tx = shared.nav.clone().and_then(|nav| {
            let (tx, rx) = std::sync::mpsc::sync_channel::<NavJob>(NAV_QUEUE);
            std::thread::Builder::new()
                .name("dhruva-plugin-nav".into())
                .spawn(move || nav_thread(nav, rx))
                .ok()
                .map(|_| tx)
        });
        let scans = {
            let (tx, rx) = std::sync::mpsc::sync_channel::<ScanJob>(SCAN_QUEUE);
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("dhruva-plugin-scan".into())
                .spawn(move || scan_thread(rx, &shared))
                .ok()
                .map(|_| tx)
        };
        let mut sup = Sup {
            shared,
            launcher,
            store,
            code,
            time,
            emit,
            wall_base_ms,
            plugs: BTreeMap::new(),
            slots: [Slot::new(), Slot::new()],
            jit: None,
            next_call: 1,
            next_job: 1,
            fields_gate: Gate::default(),
            supply: Broker::default(),
            metered_seen: false,
            next_generation: 0,
            foreground: true,
            master: true,
            colour: None,
            unclear: VecDeque::new(),
            gone: Default::default(),
            barriers: Vec::new(),
            nav: nav_tx,
            scans,
            picks: BTreeMap::new(),
            next_pick: 1,
            next_picked: 1,
            last_disk: None,
            disk_low: false,
            disk_notice: None,
        };
        let (list, skipped) = sup.store.list_with_errors();
        for (id, why) in &skipped {
            eprintln!("dhruva: plugin {id:?} skipped: {why}");
        }
        lock(&sup.shared.status).skipped = skipped.into_iter().map(|(id, _)| id).collect();
        let master = sup.store.master_on();
        sup.master = master;
        for info in list {
            let state = if info.on && master {
                PluginState::Starting
            } else {
                PluginState::Off
            };
            lock(&sup.shared.states).insert(info.id.clone(), state.clone());
            sup.plugs.insert(info.id.clone(), Plug::new(info, state));
        }
        sup
    }

    fn now(&self) -> Duration {
        self.time.now()
    }

    fn wall_ms(&self, now: Duration) -> i64 {
        self.wall_base_ms
            .saturating_add(i64::try_from(now.as_millis()).unwrap_or(i64::MAX))
    }

    fn run(mut self) {
        loop {
            let timeout = self.timeout();
            let step = catch_unwind(AssertUnwindSafe(|| {
                match self.shared.inbox.next(timeout) {
                    Next::Closed => return false,
                    Next::Host(h) => self.on_host(h),
                    Next::Ctl(c) => self.on_cmd(c),
                    Next::Woken | Next::Timeout => {}
                }
                self.pass();
                true
            }));
            match step {
                Ok(true) => {}
                Ok(false) => break,
                Err(_) => {
                    // A bug here must not take anything else with it.
                    eprintln!("dhruva: the plugin supervisor failed; plugins are off");
                    lock(&self.shared.status).error =
                        Some("Plugins are off: an internal error stopped them".into());
                    self.shared.inbox.close();
                    break;
                }
            }
            // A barrier is answered once nothing is left waiting.
            if !self.shared.inbox.pending() {
                for b in self.barriers.drain(..) {
                    let _ = b.send(());
                }
            }
        }
        for b in self.barriers.drain(..) {
            let _ = b.send(());
        }
        self.stop_all();
    }

    fn stop_all(&mut self) {
        for k in KINDS {
            if let Some(c) = &self.slots[si(k)].conn {
                c.outbox.close();
                let _ = c.stream.shutdown(std::net::Shutdown::Both);
                self.launcher.kill(k);
            }
        }
    }

    /// How long to wait for the next message: until the nearest timer.
    fn timeout(&self) -> Duration {
        let now = self.now();
        let mut next = MAX_WAIT;
        let mut due = |at: Duration| next = next.min(at.saturating_sub(now));
        for k in KINDS {
            let s = &self.slots[si(k)];
            if s.conn.is_some() {
                if self.foreground {
                    due(s.last_ping + PING_EVERY);
                    due(s.last_pong + HEARTBEAT_DEAD);
                    due(s.last_mem + MEMORY_EVERY);
                }
            } else if self.foreground && !s.failed {
                due(s.next_start);
            }
        }
        if self.foreground {
            for p in self.plugs.values() {
                if let Some(t) = p.load_sent_at {
                    due(t + LOAD_TIMEOUT);
                }
                if p.queue.fix.is_some()
                    && let Some(t) = p.last_fix_sent
                {
                    due(t + FIX_EVERY);
                }
                // (While it is busy, the end of its call is what wakes us.)
                if p.queue.fields
                    && p.inflight.is_none()
                    && p.state == PluginState::Running
                    && let Some(t) = p.last_fields_sent
                {
                    due(t + FIELDS_EVERY);
                }
                if p.state == PluginState::Running
                    && let Some(t) = p.last_scan
                {
                    due(t + SCAN_EVERY);
                }
                if p.opening.is_some()
                    && let Some(t) = p.open_since
                {
                    due(t + OPEN_TIMEOUT);
                }
                if let Some(t) = p.open_retry_at {
                    due(t);
                }
            }
        }
        if let Some(t) = self.last_disk
            && self.watching_disk()
        {
            due(t + DISK_EVERY);
        }
        // A panel change the app was not told of yet (10 a second), and a
        // notice waiting for its minute.
        if let Some(t) = self.shared.panels.next_due() {
            due(t);
        }
        if let Some(t) = self.shared.buttons.next_due() {
            due(t);
        }
        if let Some(t) = self.fields_gate.next_due(FIELDS_APP_EVERY) {
            due(t);
        }
        if let Some(t) = self.shared.jobs.next_due() {
            due(t);
        }
        if let Some(t) = self.shared.notices.next_due() {
            due(t);
        }
        // The time suppliers have to answer an ask for fields.
        if let Some(t) = self.supply.next_due() {
            due(t);
        }
        // A layer update held back by the one-second rule.
        if let Some(t) = self.shared.layers.next_due() {
            due(t);
        }
        next.max(MIN_WAIT)
    }

    fn pass(&mut self) {
        let now = self.now();
        self.sync_foreground(now);
        for k in KINDS {
            self.slot_timers(k, now);
        }
        for k in KINDS {
            self.maybe_launch(k, now);
        }
        self.folders_ready(now);
        self.retry_opens(now);
        #[cfg(feature = "test-hooks")]
        self.publish_test_state();
        self.dispatch_snapshot();
        self.scan_due(now);
        self.check_storage();
        self.check_disk(now);
        // A second of dropped log lines is told once, even if the plugin
        // says nothing more.
        let told: Vec<(String, u32)> = self
            .plugs
            .iter_mut()
            .filter_map(|(id, p)| p.log.flush(now).map(|n| (id.clone(), n)))
            .collect();
        for (id, n) in told {
            self.log_dropped(&id, n);
        }
        for (id, panel) in self.shared.panels.due(now) {
            self.emit(PluginEvent::PanelChanged { id, panel });
        }
        self.jobs_changed(self.shared.jobs.due(now));
        self.buttons_changed(self.shared.buttons.due(now));
        if self.fields_gate.due(now, FIELDS_APP_EVERY) {
            self.emit(PluginEvent::FieldsChanged);
        }
        for s in self.shared.notices.due(now) {
            self.show_notice(s);
        }
        for (id, layer) in self.shared.layers.due(now) {
            self.emit(PluginEvent::LayerChanged { id, layer });
        }
        self.settle_drafts();
        // Runs that ended first: one that stopped has answered, with none.
        self.sync_supply();
        self.send_supply(now);
        for id in self.supply.waiting() {
            if !self.may_supply(&id) {
                self.supply.withdraw(&id);
            }
        }
        self.supply.due(now);
        // Read once a pass, so offers never say what is not looked at again.
        let metered = self.shared.metered.load(Ordering::SeqCst);
        if metered != self.metered_seen {
            self.metered_seen = metered;
            self.supply.offers_again();
        }
        let ids: Vec<String> = self.plugs.keys().cloned().collect();
        for id in ids {
            self.pump(&id, now);
        }
    }

    /// Start a scan of the data folder of each running plugin that has not
    /// been measured for 5 seconds (and has no scan running).
    fn scan_due(&mut self, now: Duration) {
        if self.scans.is_none() {
            return;
        }
        let due: Vec<String> = self
            .plugs
            .iter()
            .filter(|(_, p)| {
                // Starting too: a plugin writes from its first instruction,
                // in `init`. (One with no quota has no folder to measure.)
                matches!(p.state, PluginState::Starting | PluginState::Running)
                    && p.info.storage_bytes > 0
                    && p.last_scan
                        .is_none_or(|t| now.saturating_sub(t) >= SCAN_EVERY)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            let dir = self.data_dir_path(&id);
            let (Some(p), Some(tx)) = (self.plugs.get_mut(&id), &self.scans) else {
                continue;
            };
            let Some(dir) = dir else {
                continue;
            };
            if !p.quota.begin() {
                continue;
            }
            p.last_scan = Some(now);
            let job = ScanJob {
                dir,
                limit_bytes: p.info.storage_bytes,
                cell: p.quota.clone(),
            };
            if tx.try_send(job).is_err() {
                p.quota.abort();
            }
        }
    }

    /// A plugin whose folder was measured over its limit is stopped (not
    /// struck) and stays stopped until it is turned on again. Its storage
    /// writes are admitted against the quota one by one (`Folder`), so this
    /// is the brake for what gets onto the disk another way (a download's
    /// leftovers, a count that drifted): the scan, and the free-space check
    /// below.
    fn check_storage(&mut self) {
        let over: Vec<String> = self
            .plugs
            .iter()
            .filter(|(_, p)| {
                matches!(p.state, PluginState::Starting | PluginState::Running) && p.quota.over()
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in over {
            eprintln!("dhruva: plugin {id}: stopped, it used more than its storage");
            self.halt(&id, Halt::Storage, "It used more than its storage");
        }
    }

    /// Stop a plugin and keep it stopped. Unloading it drops its open
    /// files, so space it deleted but still held is given back.
    fn halt(&mut self, id: &str, why: Halt, reason: &str) {
        let Some(p) = self.plugs.get_mut(id) else {
            return;
        };
        let kind = p.kind();
        let loaded = p.load_sent_at.is_some() || p.state == PluginState::Running;
        p.reset_runtime();
        p.halt = Some(why);
        if loaded {
            self.unload(kind, id);
        }
        self.set_state(
            id,
            PluginState::Stopped {
                reason: reason.to_string(),
            },
        );
    }

    /// Is there a plugin the free-space check protects the disk from?
    fn watching_disk(&self) -> bool {
        self.shared.files.is_some()
            && (self.disk_low
                || self
                    .plugs
                    .values()
                    .any(|p| matches!(p.state, PluginState::Starting | PluginState::Running)))
    }

    fn disk_free(&self) -> Option<u64> {
        let hook = lock(&self.shared.free_space).clone();
        if let Some(f) = hook {
            return Some(f());
        }
        free_bytes(self.shared.files.as_ref()?.root())
    }

    /// Once a second: when the disk the plugins write to is nearly full,
    /// every plugin stops, so the anchor watch and the MOB
    /// record can still be saved. They come back with room to spare.
    fn check_disk(&mut self, now: Duration) {
        if !self.watching_disk() {
            return;
        }
        if self
            .last_disk
            .is_some_and(|t| now.saturating_sub(t) < DISK_EVERY)
        {
            return;
        }
        self.last_disk = Some(now);
        let Some(free) = self.disk_free() else {
            return;
        };
        if !self.disk_low && free < DISK_STOP_BELOW {
            self.disk_low = true;
            self.shared.disk_low.store(true, Ordering::SeqCst);
            let ids: Vec<String> = self
                .plugs
                .iter()
                .filter(|(_, p)| matches!(p.state, PluginState::Starting | PluginState::Running))
                .map(|(id, _)| id.clone())
                .collect();
            eprintln!("dhruva: the disk is nearly full ({free} bytes free): stopping plugins");
            for id in ids {
                self.halt(&id, Halt::Disk, super::DISK_LOW_REASON);
            }
            self.disk_notice = Some(self.set_notice(DISK_NOTICE));
        } else if self.disk_low && free > DISK_RESUME_ABOVE {
            self.disk_low = false;
            self.shared.disk_low.store(false, Ordering::SeqCst);
            {
                let mut st = lock(&self.shared.status);
                if st.notice.as_deref() == Some(DISK_NOTICE) {
                    st.notice = None;
                }
            }
            if let Some(id) = self.disk_notice.take() {
                self.emit(PluginEvent::NoticeOver { id });
            }
            let ids: Vec<String> = self
                .plugs
                .iter()
                .filter(|(_, p)| p.halt == Some(Halt::Disk))
                .map(|(id, _)| id.clone())
                .collect();
            for id in ids {
                self.resume(&id);
            }
        }
    }

    /// Start a plugin that was stopped for the disk, like `turn_on` does
    /// (no strikes are cleared: it did nothing wrong).
    fn resume(&mut self, id: &str) {
        let Some(p) = self.plugs.get_mut(id) else {
            return;
        };
        let kind = p.kind();
        let on = p.info.on;
        p.reset_runtime();
        p.clear_halt();
        if !on {
            return;
        }
        if !self.master {
            self.set_state(id, PluginState::Off);
            return;
        }
        self.set_state(id, PluginState::Starting);
        let s = &mut self.slots[si(kind)];
        s.loading_deaths = 0;
        if s.hello {
            let now = self.now();
            self.send_load(id, now);
        }
    }

    // ------------------------------------------------------------ helpers

    fn emit(&self, ev: PluginEvent) {
        (self.emit)(ev);
    }

    fn jobs_changed(&self, tell_now: bool) {
        if tell_now {
            self.emit(PluginEvent::JobsChanged);
        }
    }

    /// A plugin's layers go (it is off, removed or updated); the app is told
    /// of each.
    fn clear_layers(&self, id: &str) {
        // Its fields go with its layers: nothing it published stays on the
        // chart or in the store.
        self.shared.fields.remove_plugin(id);
        if self.shared.fields.has_notices() {
            self.shared.inbox.push_ctl(Cmd::FieldNotices);
        }
        for layer in self.shared.layers.clear_plugin(id) {
            self.emit(PluginEvent::LayerChanged {
                id: id.to_string(),
                layer,
            });
        }
    }

    fn set_state(&mut self, id: &str, state: PluginState) {
        let Some(p) = self.plugs.get_mut(id) else {
            return;
        };
        if p.state == state {
            return;
        }
        p.state = state.clone();
        let offered = if state != PluginState::Running {
            lock(&self.shared.offered_panels).remove(id)
        } else {
            None
        };
        {
            let mut stopped = lock(&self.shared.stopped_panels);
            match state {
                PluginState::Stopped { .. } | PluginState::TurnedOff { .. } => {
                    if let Some(mut panels) = offered {
                        panels.retain(|p| p.2);
                        stopped.insert(id.to_string(), panels);
                    }
                }
                PluginState::Off | PluginState::Running => {
                    stopped.remove(id);
                }
                // Loading again: the row stays until it is back.
                PluginState::Starting => {}
            }
        }
        if state != PluginState::Running {
            lock(&self.shared.offered_layers).remove(id);
            lock(&self.shared.schemas).remove(id);
            lock(&self.shared.place_buttons).remove(id);
            // What people did in its panels is not for a plugin that is
            // not running.
            lock(&self.shared.ui).remove(id);
            let tell = self.shared.buttons.clear_plugin(id, self.now());
            self.buttons_changed(tell);
            // A layer it was in the middle of sending is not finished by a
            // plugin that is not running. (What the app already sees stays.)
            self.shared.layers.stop_plugin(id);
            // The same for a field it was sending. (What is stored stays.)
            self.shared.fields.abort_uploads(id);
        }
        // Struck off or switched off: its layers go, so nothing it drew is
        // left on the chart. (After a fault they stay, marked stopped.)
        if matches!(state, PluginState::TurnedOff { .. }) {
            self.clear_layers(id);
        }
        if state == PluginState::Off {
            // Switched off: its panels, layers and waiting notices go.
            // (After a fault they stay, marked stopped; spec §6.4.)
            self.clear_layers(id);
            self.shared.panels.clear_plugin(id);
            self.shared.notices.clear_plugin(id);
            self.drop_drafts(id);
        }
        // Its job stopped with it. Turned off, the chip goes too.
        let tell = match state {
            PluginState::Running => false,
            PluginState::Off | PluginState::TurnedOff { .. } => {
                self.shared.jobs.clear_plugin(id, self.now())
            }
            _ => self.shared.jobs.interrupted(id, self.now()),
        };
        self.jobs_changed(tell);
        lock(&self.shared.states).insert(id.to_string(), state);
        self.emit(PluginEvent::StateChanged { id: id.to_string() });
    }

    /// Where the plugin's data folder is (made when it is opened).
    fn data_dir_path(&self, id: &str) -> Option<std::path::PathBuf> {
        let files = self.shared.files.as_ref()?;
        Some(files.folder(id).ok()?.join("data"))
    }

    fn send(&self, kind: HostKind, msg: ToHost) -> bool {
        match &self.slots[si(kind)].conn {
            Some(c) if !self.slots[si(kind)].closing => c.outbox.push(msg).is_ok(),
            _ => false,
        }
    }

    /// A notice of Dhruva's own; returns its number.
    fn set_notice(&self, text: &str) -> u64 {
        lock(&self.shared.status).notice = Some(text.to_string());
        let view = self.shared.notices.publish(|id| NoticeView {
            id,
            plugin: String::new(),
            plugin_name: "Plugins".into(),
            title: "Plugins".into(),
            text: text.to_string(),
            level: Level::Warning,
            sound: false,
            folded: 0,
        });
        let number = view.id;
        self.emit(PluginEvent::Notice(view));
        number
    }

    /// The name of an installed plugin that no longer fits this app's API.
    fn outdated(&self, id: &str) -> Option<String> {
        let api = self.installed_manifest(id)?.api;
        (super::package::api_fit(&api) != super::package::ApiFit::Fits)
            .then(|| self.plugin_name(id))
    }

    fn installed_manifest(&self, id: &str) -> Option<super::package::Manifest> {
        let dir = self.shared.files.as_ref()?.folder(id).ok()?;
        let bytes = std::fs::read(dir.join(super::code::MANIFEST)).ok()?;
        super::package::read_manifest(&bytes).ok()
    }

    /// The name of a plugin for its notices: the one in its manifest, or its
    /// id if there is none (it is plain text, 80 characters at most).
    fn plugin_name(&self, id: &str) -> String {
        let name = self
            .installed_manifest(id)
            .map(|m| m.name)
            .filter(|n| !n.trim().is_empty());
        super::notices::clean_title(name.as_deref().unwrap_or(id))
    }

    /// Show a notice: it is told to the app and kept among the latest. The
    /// sound is a wish that the person's mute (read from the store each time,
    /// so it holds over a restart) and the Notices permission can both turn
    /// off. Nothing here can raise an alarm, and the level has no step above
    /// Warning.
    fn show_notice(&mut self, s: super::notices::Show) {
        if !perms::allowed(&self.store, &s.plugin, Permission::Notices) {
            return;
        }
        let muted = match self.store.get(&s.plugin) {
            Ok(Some(row)) => row.notices_muted,
            // Cannot tell: quiet.
            _ => true,
        };
        let name = self.plugin_name(&s.plugin);
        let view = self.shared.notices.publish(|id| NoticeView {
            id,
            plugin: s.plugin.clone(),
            plugin_name: name,
            title: s.title,
            text: s.text,
            level: s.level,
            sound: s.wants_sound && !muted,
            folded: s.folded,
        });
        self.emit(PluginEvent::Notice(view));
    }

    fn kill_host(&mut self, kind: HostKind, cause: Cause) {
        let slot = &mut self.slots[si(kind)];
        if slot.closing {
            return;
        }
        let Some(c) = &slot.conn else {
            return;
        };
        slot.closing = true;
        slot.cause = Some(cause);
        c.outbox.close();
        let _ = c.stream.shutdown(std::net::Shutdown::Both);
        self.launcher.kill(kind);
    }

    /// Re-read the store: plugins installed since the last look.
    fn sync_plugins(&mut self) {
        let (list, _) = self.store.list_with_errors();
        let master = self.store.master_on();
        for info in list {
            match self.plugs.get_mut(&info.id) {
                Some(p) => {
                    // Settings of the plugin's record (permissions, caps) may
                    // have changed; its state is the supervisor's own.
                    p.info = info;
                }
                None => {
                    let state = if info.on && master {
                        PluginState::Starting
                    } else {
                        PluginState::Off
                    };
                    lock(&self.shared.states).insert(info.id.clone(), state.clone());
                    let id = info.id.clone();
                    self.plugs.insert(id.clone(), Plug::new(info, state));
                    self.emit(PluginEvent::StateChanged { id });
                }
            }
        }
    }

    // ------------------------------------------------------------ foreground

    fn sync_foreground(&mut self, now: Duration) {
        let fg = self.shared.foreground.load(Ordering::SeqCst);
        if fg == self.foreground {
            return;
        }
        self.foreground = fg;
        for k in KINDS {
            if self.slots[si(k)].hello {
                self.send(k, if fg { ToHost::Resume } else { ToHost::Pause });
            }
            if fg {
                // Not judged for the time it was away.
                let s = &mut self.slots[si(k)];
                s.last_ping = now;
                s.last_pong = now;
                s.last_mem = now;
            }
        }
        for p in self.plugs.values_mut() {
            if fg && p.load_sent_at.is_some() {
                p.load_sent_at = Some(now);
            }
            if p.state == PluginState::Running {
                let (kind, event) = if fg {
                    (EventKind::Resumed, Event::Resumed)
                } else {
                    (EventKind::Paused, Event::Paused)
                };
                if p.wants(kind) && p.queue.fifo.len() < QUEUE_MAX {
                    p.queue.fifo.push_back(event);
                }
            }
        }
    }

    // ------------------------------------------------------------ timers

    fn slot_timers(&mut self, kind: HostKind, now: Duration) {
        if !self.foreground {
            return;
        }
        let i = si(kind);
        if self.slots[i].conn.is_none() || self.slots[i].closing {
            return;
        }
        if now.saturating_sub(self.slots[i].last_ping) >= PING_EVERY {
            self.slots[i].ping_n += 1;
            let n = self.slots[i].ping_n;
            self.slots[i].last_ping = now;
            self.send(kind, ToHost::Ping { n });
            self.shared.pings.fetch_add(1, Ordering::SeqCst);
        }
        if now.saturating_sub(self.slots[i].last_pong) >= HEARTBEAT_DEAD {
            eprintln!("dhruva: the plugin host did not answer for 10 s; stopping it");
            self.kill_host(kind, Cause::Heartbeat);
            return;
        }
        let late = self
            .plugs
            .iter()
            .find(|(_, p)| {
                p.kind() == kind
                    && p.load_sent_at
                        .is_some_and(|t| now.saturating_sub(t) >= LOAD_TIMEOUT)
            })
            .map(|(id, _)| id.clone());
        if let Some(id) = late {
            eprintln!("dhruva: plugin {id} did not finish loading in 180 s");
            self.kill_host(kind, Cause::LoadTimeout(id));
            return;
        }
        if now.saturating_sub(self.slots[i].last_mem) >= MEMORY_EVERY {
            self.slots[i].last_mem = now;
            self.check_memory(kind);
        }
    }

    fn check_memory(&mut self, kind: HostKind) {
        let Some(m) = self.launcher.memory(kind) else {
            // A host we know the process of, whose memory cannot be read
            // again and again, is not to be trusted to be within its budget
            // (on Android the host reports its own figure and a hostile one
            // could stay silent). Restart it; nobody is struck for it.
            let s = &mut self.slots[si(kind)];
            if s.conn.as_ref().is_some_and(|c| c.pid.is_some()) {
                s.mem_unknown += 1;
                if s.mem_unknown >= MEMORY_UNKNOWN_LIMIT {
                    s.mem_unknown = 0;
                    eprintln!(
                        "dhruva: the plugin host's memory is unknown {MEMORY_UNKNOWN_LIMIT} times in a row; restarting it"
                    );
                    self.kill_host(kind, Cause::Memory(None));
                }
            }
            return;
        };
        self.slots[si(kind)].mem_unknown = 0;
        let live = |p: &&Plug| {
            p.kind() == kind && matches!(p.state, PluginState::Starting | PluginState::Running)
        };
        let caps: u64 = self
            .plugs
            .values()
            .filter(live)
            .map(|p| p.info.memory_bytes)
            .sum();
        let mut budget = caps.saturating_add(HOST_EXTRA_BYTES);
        if let Some(ram) = self.launcher.total_ram_bytes() {
            let share = if cfg!(target_os = "android") { 4 } else { 2 };
            budget = budget.min(ram / share);
        }
        if m.total_bytes <= budget {
            return;
        }
        let biggest = m
            .per_plugin
            .iter()
            .filter(|(id, _)| self.plugs.get(id).is_some_and(|p| p.kind() == kind))
            .max_by_key(|(_, b)| *b)
            .map(|(id, _)| id.clone());
        // No report per plugin (production has none): nobody is struck. The
        // manifest cap says nothing about who used the memory.
        eprintln!(
            "dhruva: the plugin host uses {} MiB, over its budget of {} MiB; stopping it",
            m.total_bytes >> 20,
            budget >> 20
        );
        self.kill_host(kind, Cause::Memory(biggest));
    }

    // ------------------------------------------------------------ launching

    fn maybe_launch(&mut self, kind: HostKind, now: Duration) {
        let i = si(kind);
        {
            let s = &self.slots[i];
            if s.conn.is_some() || s.closing || s.failed || !self.foreground || now < s.next_start {
                return;
            }
        }
        if self.jit == Some(false) || !self.plugs.values().any(|p| p.kind() == kind && p.wanted()) {
            return;
        }
        self.sync_plugins();
        if !self.plugs.values().any(|p| p.kind() == kind && p.wanted()) {
            return;
        }
        if self.jit.is_none() {
            match self.launcher.check_jit() {
                Ok(()) => self.jit = Some(true),
                Err(why) => {
                    eprintln!("dhruva: plugins are off for this run: {why}");
                    self.jit = Some(false);
                    self.turn_all_off(JIT_OFF_TEXT);
                    return;
                }
            }
        }
        self.next_generation += 1;
        let conn_gen = self.next_generation;
        match self.launcher.launch(kind) {
            Err(e) => {
                eprintln!("dhruva: cannot start the plugin host: {e}");
                if e.kind() == std::io::ErrorKind::NotFound {
                    lock(&self.shared.status).error = Some(HOST_NOT_FOUND_TEXT.to_string());
                }
                self.after_death(kind, now, true);
            }
            Ok(conn) => {
                if let Err(e) = self.attach(kind, conn_gen, conn, now) {
                    eprintln!("dhruva: cannot use the plugin host: {e}");
                    self.launcher.kill(kind);
                    self.after_death(kind, now, true);
                }
            }
        }
    }

    fn attach(
        &mut self,
        kind: HostKind,
        conn_gen: u64,
        conn: HostConn,
        now: Duration,
    ) -> std::io::Result<()> {
        let read = conn.stream.try_clone()?;
        let mut write = conn.stream.try_clone()?;
        let outbox = Arc::new(Outbox::new());
        {
            let outbox = outbox.clone();
            std::thread::Builder::new()
                .name("dhruva-plugin-write".into())
                .spawn(move || {
                    while let Some(m) = outbox.pop() {
                        match write_frame(&mut write, &m) {
                            Ok(()) => {}
                            // Refused before anything was written.
                            Err(FrameError::TooLarge(n)) => {
                                eprintln!("dhruva: a message of {n} bytes is over the frame cap");
                            }
                            Err(_) => {
                                let _ = write.shutdown(std::net::Shutdown::Both);
                                break;
                            }
                        }
                    }
                })?;
        }
        {
            let shared = self.shared.clone();
            let launcher = self.launcher.clone();
            std::thread::Builder::new()
                .name("dhruva-plugin-read".into())
                .spawn(move || reader_loop(read, shared, launcher, kind, conn_gen))?;
        }
        let s = &mut self.slots[si(kind)];
        s.conn = Some(Conn {
            conn_gen,
            stream: conn.stream,
            outbox: outbox.clone(),
            pid: conn.pid,
        });
        s.mem_unknown = 0;
        s.hello = false;
        s.closing = false;
        s.cause = None;
        s.last_ping = now;
        s.last_pong = now;
        s.last_mem = now;
        s.ping_n = 0;
        let _ = outbox.push(ToHost::Hello {
            version: PROTOCOL_VERSION,
        });
        Ok(())
    }

    /// Send `Load` for one plugin.
    fn send_load(&mut self, id: &str, now: Duration) {
        let Some(p) = self.plugs.get(id) else {
            return;
        };
        if self.disk_low {
            self.halt(id, Halt::Disk, super::DISK_LOW_REASON);
            return;
        }
        // A key the project withdrew may be stolen: what it signed does not
        // run, whatever else is true. Not a fault, so no strike. Decided
        // here, where every start (a turn-on, a restart, engine start)
        // passes.
        if p.info
            .key
            .is_some_and(|k| self.shared.project_keys().is_revoked(&k))
        {
            self.set_state(
                id,
                PluginState::Stopped {
                    reason: super::KEY_WITHDRAWN_TEXT.into(),
                },
            );
            return;
        }
        // Built for an API this app does not have: it cannot load, so it
        // offers no panel. Its Menu row, by its name, is where a person
        // hears why. Not a fault, so no strike; its files stay as they are.
        if let Some(name) = self.outdated(id) {
            lock(&self.shared.stopped_panels)
                .insert(id.to_string(), vec![(String::new(), String::new(), true)]);
            self.set_state(
                id,
                PluginState::Stopped {
                    reason: format!("{name} needs an update to work with this version of Dhruva."),
                },
            );
            return;
        }
        let kind = p.kind();
        // The plugin's data folder is open before the plugin runs, and so
        // before any storage call or download of its can be admitted. It is
        // opened on the file pool (never here: a stuck disk must not hold
        // the supervisor); this runs again when the folder is ready.
        if p.folder.is_none() {
            self.open_folder(id);
            return;
        }
        let wasm = match self.code.wasm(id) {
            Ok(w) if w.len() < MAX_FRAME_BYTES as usize - (1 << 20) => w,
            Ok(_) => {
                self.drop_folder(id);
                self.set_state(
                    id,
                    PluginState::Stopped {
                        reason: "The plugin file is too large".into(),
                    },
                );
                return;
            }
            Err(e) => {
                eprintln!("dhruva: plugin {id}: cannot read its file: {e}");
                self.drop_folder(id);
                self.set_state(
                    id,
                    PluginState::Stopped {
                        reason: "The plugin file could not be read".into(),
                    },
                );
                return;
            }
        };
        let wasm_sha: [u8; 32] = Sha256::digest(&wasm).into();
        // The frame holds the component, the cache and a little more.
        let compiled = self
            .code
            .compiled(id, &wasm_sha)
            .filter(|c| wasm.len() + c.len() < MAX_FRAME_BYTES as usize - (1 << 20));
        let first_run = compiled.is_none();
        let settings_json = self.store.settings(id).unwrap_or_else(|| "{}".to_string());
        let p = &self.plugs[id];
        let msg = ToHost::Load {
            plugin: PluginId(id.to_string()),
            wasm,
            compiled,
            limits: Limits {
                memory_bytes: p.info.memory_bytes,
                init_ms: if first_run { 10_000 } else { 5_000 },
                quick_ms: 2_000,
                storage_bytes: p.info.storage_bytes,
            },
            first_run,
            settings_json,
            permissions: p.perms(),
        };
        if !self.send(kind, msg) {
            eprintln!("dhruva: plugin {id}: the host queue is full; load not sent");
            self.drop_folder(id);
            return;
        }
        if let Some(p) = self.plugs.get_mut(id) {
            // A new run starts: what the last one held goes, except the
            // folder just opened for this one.
            let folder = p.folder.take();
            p.reset_runtime();
            p.folder = folder;
            p.cancel_job.set(None);
            p.load_sent_at = Some(now);
            p.wasm_sha = Some(wasm_sha);
        }
        self.set_state(id, PluginState::Starting);
    }

    /// A start that does not go on lets go of the folder it opened: the next
    /// start opens it afresh (so it sweeps and counts again), and nothing
    /// holds a stopped plugin's folder.
    fn drop_folder(&mut self, id: &str) {
        if let Some(p) = self.plugs.get_mut(id) {
            p.folder = None;
        }
    }

    /// Open the plugin's data folder for the run that is starting, on the
    /// file pool: the `.part` files a crash left are removed, the folder is
    /// counted into the plugin's quota, and `pass` sends `Load` when it is
    /// ready (`folders_ready`). A plugin with a quota of 0 has no folder to
    /// open and no disk is touched for it.
    fn open_folder(&mut self, id: &str) {
        let Some(p) = self.plugs.get(id) else {
            return;
        };
        let limit = p.info.storage_bytes;
        let cell = p.quota.clone();
        if limit == 0 || self.shared.files.is_none() {
            // Nothing to open: every storage call is refused (quota 0), or
            // there is no place to keep files.
            let folder = Folder::open(std::path::Path::new(""), cell, 0).map(Arc::new);
            if let Some(p) = self.plugs.get_mut(id) {
                p.folder = folder.ok();
            }
            let now = self.now();
            self.send_load(id, now);
            return;
        }
        if p.opening.is_some() {
            // Already on its way for this run.
            return;
        }
        let Some(dir) = self.data_dir_path(id) else {
            self.set_state(
                id,
                PluginState::Stopped {
                    reason: "The plugin's data folder could not be opened".into(),
                },
            );
            return;
        };
        // The downloads of an earlier run that are still ending own their
        // `.part` files.
        let running = self.shared.fetches.parts_of(id);
        let slot = Arc::new(OpenSlot::default());
        let (epoch, want) = (p.epoch.clone(), p.epoch.load(Ordering::SeqCst));
        let shared = self.shared.clone();
        let (plugin, slot2) = (id.to_string(), slot.clone());
        let submitted = self.shared.file_pool.submit(
            id,
            Box::new(move || {
                if epoch.load(Ordering::SeqCst) != want {
                    return;
                }
                file_hook(&shared, &plugin, "open", None);
                let r = catch_unwind(AssertUnwindSafe(|| {
                    Folder::open_sweeping(&dir, cell, limit, &running)
                }))
                .unwrap_or_else(|_| {
                    Err(HostError::Failed("the folder could not be opened".into()))
                });
                *lock(&slot2.result) = Some(r);
                shared.inbox.wake();
            }),
        );
        match submitted {
            Ok(()) => {
                let now = self.now();
                if let Some(p) = self.plugs.get_mut(id) {
                    p.opening = Some(slot);
                    p.open_since = Some(now);
                }
                self.set_state(id, PluginState::Starting);
            }
            Err(HostError::Busy) => {
                // The pool is full (its tasks wait on a slow disk, maybe an
                // earlier run's): not the plugin's fault and not for good.
                // It stays `Starting` and tries again soon; the disk that
                // never answers still stops it, after [`OPEN_TIMEOUT`].
                let now = self.now();
                let since = match self.plugs.get_mut(id) {
                    Some(p) => *p.open_since.get_or_insert(now),
                    None => return,
                };
                if now.saturating_sub(since) >= OPEN_TIMEOUT {
                    eprintln!(
                        "dhruva: plugin {id}: its data folder did not open (the file pool stayed full)"
                    );
                    if let Some(p) = self.plugs.get_mut(id) {
                        p.open_since = None;
                    }
                    self.set_state(
                        id,
                        PluginState::Stopped {
                            reason:
                                "The plugin's data folder did not open: the disk is not answering"
                                    .into(),
                        },
                    );
                } else {
                    if let Some(p) = self.plugs.get_mut(id) {
                        p.open_retry_at = Some(now + OPEN_RETRY);
                    }
                    self.set_state(id, PluginState::Starting);
                }
            }
            Err(e) => {
                eprintln!("dhruva: plugin {id}: cannot open its data folder: {e:?}");
                self.set_state(
                    id,
                    PluginState::Stopped {
                        reason: "The plugin's data folder could not be opened".into(),
                    },
                );
            }
        }
    }

    /// A plugin that found the file pool full tries to open its folder
    /// again once its wait is over.
    fn retry_opens(&mut self, now: Duration) {
        let due: Vec<String> = self
            .plugs
            .iter()
            .filter(|(_, p)| p.open_retry_at.is_some_and(|t| now >= t))
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            let Some(p) = self.plugs.get_mut(&id) else {
                continue;
            };
            p.open_retry_at = None;
            let kind = p.kind();
            let waiting = p.state == PluginState::Starting
                && p.load_sent_at.is_none()
                && p.folder.is_none()
                && p.opening.is_none()
                && p.wanted()
                && self.slots[si(kind)].hello
                && !self.slots[si(kind)].closing;
            if waiting {
                self.send_load(&id, now);
            } else {
                p.open_since = None;
            }
        }
    }

    /// A folder opened on the file pool is ready (or could not be): the
    /// plugin loads, or is stopped with the reason. One that is still not
    /// open after [`OPEN_TIMEOUT`] stops its plugin too (what the pool does
    /// later with that run is dropped: the run's epoch moves on).
    fn folders_ready(&mut self, now: Duration) {
        let slow: Vec<String> = self
            .plugs
            .iter()
            .filter(|(_, p)| {
                p.opening.is_some()
                    && p.open_since
                        .is_some_and(|t| now.saturating_sub(t) >= OPEN_TIMEOUT)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in slow {
            eprintln!(
                "dhruva: plugin {id}: its data folder did not open (the disk is not answering)"
            );
            if let Some(p) = self.plugs.get_mut(&id) {
                // Whatever the pool does with it later is of the old run.
                let wanted = p.state == PluginState::Starting;
                p.reset_runtime();
                if wanted {
                    self.set_state(
                        &id,
                        PluginState::Stopped {
                            reason:
                                "The plugin's data folder did not open: the disk is not answering"
                                    .into(),
                        },
                    );
                }
            }
        }
        let ready: Vec<(String, Result<Folder, HostError>)> = self
            .plugs
            .iter()
            .filter_map(|(id, p)| {
                let r = lock(&p.opening.as_ref()?.result).take()?;
                Some((id.clone(), r))
            })
            .collect();
        for (id, r) in ready {
            let Some(p) = self.plugs.get_mut(&id) else {
                continue;
            };
            p.opening = None;
            p.open_since = None;
            let kind = p.kind();
            let waiting = p.state == PluginState::Starting
                && p.load_sent_at.is_none()
                && p.wanted()
                && self.slots[si(kind)].hello
                && !self.slots[si(kind)].closing;
            match r {
                Ok(f) => {
                    p.folder = Some(Arc::new(f));
                    if waiting {
                        self.send_load(&id, now);
                    }
                }
                Err(e) => {
                    let dir = self.data_dir_path(&id);
                    eprintln!(
                        "dhruva: plugin {id}: cannot open its data folder {}: {e:?}",
                        dir.map(|d| d.display().to_string()).unwrap_or_default()
                    );
                    if waiting {
                        self.set_state(
                            &id,
                            PluginState::Stopped {
                                reason: "The plugin's data folder could not be opened".into(),
                            },
                        );
                    }
                }
            }
        }
    }

    /// What the tests look at: the picked-file counts for every plugin (a run
    /// that ended took its files with it) and each plugin's quota count.
    #[cfg(feature = "test-hooks")]
    fn publish_test_state(&self) {
        let mut g = lock(&self.shared.picked_open);
        g.clear();
        for (id, p) in &self.plugs {
            if !p.picked.is_empty() {
                g.insert(id.clone(), p.picked.len());
            }
        }
        drop(g);
        let mut q = lock(&self.shared.quota_cells);
        for (id, p) in &self.plugs {
            q.insert(id.clone(), p.quota.clone());
        }
    }

    // ------------------------------------------------------------ host input

    fn on_host(&mut self, h: HostInput) {
        let now = self.now();
        match h {
            HostInput::Msg {
                kind,
                conn_gen,
                msg,
                cost,
            } => {
                if self.slots[si(kind)].conn.as_ref().map(|c| c.conn_gen) != Some(conn_gen)
                    || self.slots[si(kind)].closing
                {
                    return;
                }
                self.on_msg(kind, *msg, cost, now);
            }
            HostInput::Bad {
                kind,
                conn_gen,
                text,
            } => {
                if self.slots[si(kind)].conn.as_ref().map(|c| c.conn_gen) != Some(conn_gen) {
                    return;
                }
                eprintln!("dhruva: the plugin host sent a bad message: {text}");
                self.kill_host(kind, Cause::Bad(None));
            }
            HostInput::Gone {
                kind,
                conn_gen,
                reason,
            } => {
                if self.slots[si(kind)].conn.as_ref().map(|c| c.conn_gen) != Some(conn_gen) {
                    return;
                }
                self.on_gone(kind, reason, now);
            }
        }
    }

    fn bad_message(&mut self, kind: HostKind, named: Option<&str>, why: &str) {
        eprintln!("dhruva: the plugin host sent a bad message: {why}");
        let owned = named
            .filter(|id| self.plugs.get(*id).is_some_and(|p| p.kind() == kind))
            .map(str::to_string);
        self.kill_host(kind, Cause::Bad(owned));
    }

    fn on_msg(&mut self, kind: HostKind, msg: FromHost, cost: usize, now: Duration) {
        if !self.slots[si(kind)].hello {
            match msg {
                FromHost::Hello { version } => self.on_hello(kind, version, now),
                _ => self.bad_message(kind, None, "the first message was not Hello"),
            }
            return;
        }
        let named = match &msg {
            FromHost::Loaded { plugin, .. }
            | FromHost::LoadFailed { plugin, .. }
            | FromHost::Fault { plugin, .. }
            | FromHost::Request { plugin, .. } => Some(plugin.0.clone()),
            _ => None,
        };
        if let Some(id) = &named
            && self.gone.contains(&(si(kind), id.clone()))
            && !self.plugs.get(id).is_some_and(|p| p.kind() == kind)
        {
            return;
        }
        let checked = validate::check(&msg, |id| {
            self.plugs.get(&id.0).is_some_and(|p| p.kind() == kind)
        });
        if let Err(inv) = checked {
            self.bad_message(kind, named.as_deref(), &inv.0);
            return;
        }
        // Bad values and strings (ids, URLs, titles, numbers) in a request
        // are that plugin's mistake, and the host should have refused them. If it did
        // not, only this message is refused: the shared host and the other
        // plugins are not touched, nobody is struck. It is not counted in
        // the plugin's request rate (it is cheap to refuse, and a host that
        // forwards it is the one at fault). The log line is limited to one
        // in ten seconds per plugin.
        if let FromHost::Request {
            plugin,
            req,
            request,
        } = &msg
            && let Err(inv) = validate::request_data(request)
        {
            if let Some(p) = self.plugs.get_mut(&plugin.0)
                && p.refusal_log_due(now)
            {
                eprintln!(
                    "dhruva: plugin {}: request refused: {}",
                    plugin.0,
                    validate::clip(&inv.0, 200)
                );
            }
            self.send(
                kind,
                ToHost::Reply {
                    req: *req,
                    result: Err(HostError::InvalidInput(inv.0)),
                },
            );
            return;
        }
        match msg {
            FromHost::Hello { .. } => self.bad_message(kind, None, "a second Hello"),
            FromHost::Pong { n } => {
                if n == 0 || n > self.slots[si(kind)].ping_n {
                    self.bad_message(kind, None, "a Pong for a Ping that was never sent");
                    return;
                }
                self.slots[si(kind)].last_pong = now;
                self.shared.pongs.fetch_add(1, Ordering::SeqCst);
            }
            FromHost::Loaded {
                plugin,
                offers,
                compiled,
            } => self.on_loaded(kind, &plugin.0, offers, compiled),
            FromHost::LoadFailed { plugin, text } => self.on_load_failed(kind, &plugin.0, &text),
            FromHost::CallDone { id, result } => self.on_call_done(kind, id, result),
            FromHost::Fault {
                plugin,
                kind: k,
                text,
            } => self.on_fault(kind, &plugin.0, k, &text, now),
            FromHost::Request {
                plugin,
                req,
                request,
            } => self.on_request(kind, &plugin.0, req, request, cost, now),
        }
    }

    fn on_hello(&mut self, kind: HostKind, version: u16, now: Duration) {
        if version != PROTOCOL_VERSION {
            let text = "The plugin host is the wrong version";
            eprintln!("dhruva: {text} (it speaks {version}, we speak {PROTOCOL_VERSION})");
            self.slots[si(kind)].failed = true;
            lock(&self.shared.status).error = Some(text.to_string());
            let ids: Vec<String> = self
                .plugs
                .iter()
                .filter(|(_, p)| p.kind() == kind && p.wanted())
                .map(|(id, _)| id.clone())
                .collect();
            for id in ids {
                self.set_state(
                    &id,
                    PluginState::TurnedOff {
                        reason: text.to_string(),
                    },
                );
            }
            self.kill_host(kind, Cause::Version);
            return;
        }
        self.slots[si(kind)].hello = true;
        if !self.foreground {
            self.send(kind, ToHost::Pause);
        }
        let ids: Vec<String> = self
            .plugs
            .iter()
            .filter(|(_, p)| p.kind() == kind && p.wanted())
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.send_load(&id, now);
        }
    }

    fn on_loaded(&mut self, kind: HostKind, id: &str, offers: Offers, compiled: Option<Vec<u8>>) {
        let Some(p) = self.plugs.get(id) else {
            return;
        };
        if p.reload_pending && p.load_sent_at.is_some() {
            // The answer for the version that was replaced: nothing in it
            // (the compiled bytes least of all) belongs to the new one.
            self.reload_after_stale_answer(kind, id);
            return;
        }
        match (&p.state, p.load_sent_at) {
            (PluginState::Starting, Some(_)) => {}
            // A plugin that was turned off or stopped meanwhile: late.
            (PluginState::Off | PluginState::TurnedOff { .. } | PluginState::Stopped { .. }, _) => {
                return;
            }
            _ => {
                self.bad_message(kind, Some(id), "Loaded for a plugin that is not loading");
                return;
            }
        }
        // The ids and names it offers are its own. A bad one stops this
        // plugin (no strike); the host and the others go on.
        if let Err(inv) = validate::offers_data(&offers) {
            eprintln!(
                "dhruva: plugin {id}: bad offers: {}",
                validate::clip(&inv.0, 200)
            );
            if let Some(p) = self.plugs.get_mut(id) {
                p.reset_runtime();
            }
            self.unload(kind, id);
            self.set_state(
                id,
                PluginState::Stopped {
                    reason: "An id or name it offers is not valid".into(),
                },
            );
            return;
        }
        if let (Some(bytes), Some(sha)) = (&compiled, p.wasm_sha) {
            self.code.store_compiled(id, &sha, bytes);
        }
        // Its settings description must be one we can check values against.
        if let Some(schema) = &offers.settings_schema
            && let Err(why) = services::check_schema(schema)
        {
            eprintln!("dhruva: plugin {id}: bad settings schema: {why}");
            if let Some(p) = self.plugs.get_mut(id) {
                p.reset_runtime();
            }
            self.unload(kind, id);
            self.set_state(
                id,
                PluginState::Stopped {
                    reason: "Its settings page is not valid".into(),
                },
            );
            return;
        }
        match &offers.settings_schema {
            Some(schema) => {
                lock(&self.shared.schemas).insert(id.to_string(), schema.clone());
            }
            None => {
                lock(&self.shared.schemas).remove(id);
            }
        }
        let layers: Vec<String> = offers.layers.iter().map(|l| l.id.clone()).collect();
        lock(&self.shared.offered_layers).insert(id.to_string(), layers);
        let panels: Vec<(String, String, bool)> = offers
            .panels
            .iter()
            .map(|p| (p.id.clone(), p.title.clone(), p.menu))
            .collect();
        lock(&self.shared.offered_panels).insert(id.to_string(), panels);
        let buttons = super::place_buttons::of(id, &offers.commands);
        if !buttons.is_empty() {
            let name = self.plugin_name(id);
            lock(&self.shared.place_buttons).insert(
                id.to_string(),
                super::place_buttons::Offered { name, buttons },
            );
        }
        let named: Vec<(String, String)> = offers
            .layers
            .iter()
            .map(|l| (l.id.clone(), l.name.clone()))
            .collect();
        self.shared.layers.set_offered(id, &named);
        let colour = self.colour;
        // The shared value, not a copy: a command can be lost.
        let chart_time = *lock(&self.shared.chart_time);
        let held = {
            let p = self.plugs.get_mut(id).expect("checked above");
            p.load_sent_at = None;
            p.offers = Some(offers);
            p.snap_seen = 0;
            p.last_scan = None;
            if let Some(m) = colour
                && p.wants(EventKind::ColourMode)
            {
                p.queue.colour = Some(m);
            }
            // A plugin that starts while the chart is not on "now" is told
            // the time at once.
            if let Some(ms) = chart_time
                && p.wants(EventKind::ChartTime)
            {
                p.queue.chart_time = Some(TimeEvent::ChartTimeChanged(ms));
            }
            p.held_bytes = 0;
            std::mem::take(&mut p.held)
        };
        self.set_state(id, PluginState::Running);
        let now = self.now();
        // Already answered "done"; now they are checked against the offers.
        for (_req, request) in held {
            if let Served::Now(Err(HostError::InvalidInput(why))) =
                self.serve(kind, id, None, request, now)
            {
                eprintln!("dhruva: plugin {id}: dropped something it set during init: {why}");
            }
        }
    }

    fn on_load_failed(&mut self, kind: HostKind, id: &str, text: &str) {
        let Some(p) = self.plugs.get(id) else {
            return;
        };
        if p.reload_pending && p.load_sent_at.is_some() {
            self.reload_after_stale_answer(kind, id);
            return;
        }
        match p.state {
            PluginState::Starting => {}
            // After a `Fault` (already stopped), or late: nothing to add.
            PluginState::Off | PluginState::TurnedOff { .. } | PluginState::Stopped { .. } => {
                return;
            }
            PluginState::Running => {
                self.bad_message(kind, Some(id), "LoadFailed for a plugin that is running");
                return;
            }
        }
        eprintln!(
            "dhruva: plugin {id}: could not load: {}",
            validate::clip(text, MAX_TEXT_CHARS)
        );
        if let Some(p) = self.plugs.get_mut(id) {
            p.reset_runtime();
        }
        self.set_state(
            id,
            PluginState::Stopped {
                reason: validate::clip(text, MAX_TEXT_CHARS),
            },
        );
    }

    fn on_call_done(&mut self, kind: HostKind, id: CallId, result: Result<CallOutput, String>) {
        let owner = self
            .plugs
            .iter_mut()
            .find(|(_, p)| p.kind() == kind && p.inflight == Some(id))
            .map(|(pid, p)| {
                p.inflight = None;
                let job = p.job.take();
                if job.is_some() {
                    // A press `jobs.wait` gave is over with the job.
                    p.ui_call = None;
                    p.job_over.store(true, Ordering::SeqCst);
                }
                (pid.clone(), job)
            });
        // A host answers only calls it was given. A call of the other host is
        // not ours to clear: that host is lying.
        if owner.is_none() && self.plugs.values().any(|p| p.inflight == Some(id)) {
            self.bad_message(kind, None, "an answer for another host's call");
            return;
        }
        match owner {
            Some((pid, job)) => {
                if let Some(job) = job {
                    let ended = match &result {
                        Ok(CallOutput::Value(Value::Text(t))) => Ok(Some(t.as_str())),
                        Ok(_) => Ok(None),
                        Err(t) => Err(t.as_str()),
                    };
                    let tell = self.shared.jobs.ended(&pid, job, ended, self.now());
                    self.jobs_changed(tell);
                    let end = result.as_ref().map(|_| ()).map_err(String::as_str);
                    self.supply.ended(&pid, job, end);
                }
                if let Err(text) = result {
                    eprintln!(
                        "dhruva: plugin {pid}: a call failed: {}",
                        validate::clip(&text, MAX_TEXT_CHARS)
                    );
                }
            }
            // An answer for a call we gave up on (the plugin stopped first):
            // fine. One we never made: the host is lying.
            None if id.0 < self.next_call => {}
            None => self.bad_message(kind, None, "an answer for a call that was never made"),
        }
    }

    fn on_fault(&mut self, _kind: HostKind, id: &str, k: FaultKind, text: &str, now: Duration) {
        let Some(p) = self.plugs.get(id) else {
            return;
        };
        if !matches!(p.state, PluginState::Starting | PluginState::Running) {
            // Already stopped or off: a second fault is not a second strike.
            return;
        }
        let reason = match k {
            FaultKind::Trap => "crashed",
            FaultKind::Deadline => "did not answer in time",
            FaultKind::OutOfMemory => "ran out of memory",
            FaultKind::StackOverflow => "overflowed its stack",
        };
        let text = validate::clip(text, MAX_TEXT_CHARS);
        eprintln!("dhruva: plugin {id} v{}: {reason}: {text}", p.info.version);
        if let Some(p) = self.plugs.get_mut(id) {
            p.reset_runtime();
        }
        self.set_state(
            id,
            PluginState::Stopped {
                reason: format!("{reason}: {text}"),
            },
        );
        self.strike(id, now);
    }

    // ------------------------------------------------------------ strikes

    /// Count a strike; three in ten minutes turn the plugin off.
    fn strike(&mut self, id: &str, now: Duration) {
        self.strike_for(id, now, "it crashed 3 times");
    }

    /// A strike with the reason shown if it is the third in ten minutes.
    fn strike_for(&mut self, id: &str, now: Duration, why: &str) {
        let wall = self.wall_ms(now);
        if let Err(e) = self.store.add_strike(id, wall) {
            eprintln!("dhruva: plugin {id}: cannot record a strike: {e}");
        }
        let window = i64::try_from(STRIKE_WINDOW.as_millis()).unwrap_or(i64::MAX);
        let recent = self
            .store
            .strikes(id)
            .into_iter()
            .filter(|t| wall.saturating_sub(*t) < window)
            .count();
        if recent >= STRIKES_TO_TURN_OFF {
            let reason = format!("{id} was turned off: {why}. Turn on again?");
            self.turn_off(id, reason, true);
        }
    }

    fn turn_off(&mut self, id: &str, reason: String, persist: bool) {
        let Some(p) = self.plugs.get_mut(id) else {
            return;
        };
        let kind = p.kind();
        p.reset_runtime();
        if persist {
            match self.store.get(id) {
                Ok(Some(mut rec)) => {
                    rec.on = false;
                    if let Err(e) = self.store.upsert(&rec) {
                        eprintln!("dhruva: plugin {id}: cannot save that it is off: {e}");
                    }
                    if let Some(p) = self.plugs.get_mut(id) {
                        p.info.on = false;
                    }
                }
                Ok(None) => {}
                Err(e) => eprintln!("dhruva: plugin {id}: cannot read its record: {e}"),
            }
        }
        self.set_state(id, PluginState::TurnedOff { reason });
        self.unload(kind, id);
    }

    /// Every plugin off for this run (not saved): the user is told.
    fn turn_all_off(&mut self, reason: &str) {
        let ids: Vec<String> = self
            .plugs
            .iter()
            .filter(|(_, p)| p.wanted())
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            if let Some(p) = self.plugs.get_mut(&id) {
                p.reset_runtime();
            }
            self.set_state(
                &id,
                PluginState::TurnedOff {
                    reason: reason.to_string(),
                },
            );
        }
        let _ = self.set_notice(reason);
        for k in KINDS {
            self.kill_host(k, Cause::Quiet);
        }
    }

    // ------------------------------------------------------------ death

    fn on_gone(&mut self, kind: HostKind, reason: ExitReason, now: Duration) {
        let i = si(kind);
        let cause = self.slots[i].cause.take();
        let fg = self.foreground;
        let running: Vec<String> = self
            .plugs
            .iter()
            .filter(|(_, p)| p.kind() == kind && p.running())
            .map(|(id, _)| id.clone())
            .collect();
        let loading = self
            .plugs
            .values()
            .any(|p| p.kind() == kind && p.wanted() && p.state == PluginState::Starting);
        {
            let s = &mut self.slots[i];
            s.conn = None;
            s.closing = false;
            s.hello = false;
        }
        // The host ended while it compiled or loaded these: their cache may be
        // what killed it. It is thrown away and rebuilt on the next load.
        let loading_now: Vec<String> = self
            .plugs
            .iter()
            .filter(|(_, p)| p.kind() == kind && p.load_sent_at.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        for id in &loading_now {
            self.code.discard_compiled(id);
        }
        self.gone.retain(|(k, _)| *k != si(kind));
        for p in self.plugs.values_mut().filter(|p| p.kind() == kind) {
            p.reset_runtime();
        }
        let ids: Vec<String> = self
            .plugs
            .iter()
            .filter(|(_, p)| {
                p.kind() == kind
                    && p.wanted()
                    && matches!(p.state, PluginState::Running | PluginState::Stopped { .. })
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.set_state(&id, PluginState::Starting);
        }
        if !running.is_empty() {
            self.emit(PluginEvent::HostRestarted {
                names: running.clone(),
            });
        }

        let verdict = match cause {
            Some(Cause::Version) => {
                // Never restarted: the version will not change.
                return;
            }
            Some(Cause::Quiet) => Verdict::Nobody,
            Some(Cause::Bad(Some(id)))
            | Some(Cause::Memory(Some(id)))
            | Some(Cause::LoadTimeout(id)) => Verdict::Strike(id),
            Some(Cause::Bad(None)) | Some(Cause::Memory(None)) => Verdict::Unclear,
            Some(Cause::Heartbeat) | None => match reason {
                ExitReason::Stuck => Verdict::Nobody,
                ExitReason::KilledBySystem => {
                    if fg {
                        Verdict::Unclear
                    } else {
                        Verdict::Nobody
                    }
                }
                ExitReason::Unknown => Verdict::Unclear,
                ExitReason::Crashed | ExitReason::KilledByUs => {
                    if running.len() == 1 {
                        Verdict::Strike(running[0].clone())
                    } else {
                        Verdict::Unclear
                    }
                }
            },
        };
        match verdict {
            Verdict::Strike(id) => self.strike(&id, now),
            Verdict::Unclear => self.unclear_death(now),
            Verdict::Nobody => {}
        }
        self.after_death(kind, now, loading);
    }

    fn unclear_death(&mut self, now: Duration) {
        self.unclear.push_back(now);
        while self
            .unclear
            .front()
            .is_some_and(|t| now.saturating_sub(*t) > STRIKE_WINDOW)
        {
            self.unclear.pop_front();
        }
        if self.unclear.len() >= UNCLEAR_TO_TURN_ALL_OFF {
            self.unclear.clear();
            self.turn_all_off(
                "Plugins were turned off: the plugin host stopped 5 times and no plugin was to blame",
            );
        }
    }

    /// Back-off and the start check, after a host ended or could not start.
    fn after_death(&mut self, kind: HostKind, now: Duration, loading: bool) {
        let s = &mut self.slots[si(kind)];
        if loading {
            s.loading_deaths += 1;
        } else {
            s.loading_deaths = 0;
        }
        s.next_start = now + s.backoff.on_death(now);
        if s.loading_deaths >= LOADING_DEATHS_FOR_SAFE_START {
            s.loading_deaths = 0;
            self.turn_all_off(
                "Plugins are off: the plugin host kept stopping while plugins started",
            );
        }
    }

    // ------------------------------------------------------------ commands

    /// Put `DraftResult` in the plugin's event queue. A plugin that is not
    /// running is not told (it is off, stopped or gone); a full queue drops
    /// the event, as for any other event.
    fn tell_draft_result(&mut self, plugin: &str, draft: String, approved: bool) {
        if let Some(p) = self.plugs.get_mut(plugin)
            && p.state == PluginState::Running
            && p.queue.fifo.len() < QUEUE_MAX
        {
            p.queue
                .fifo
                .push_back(Event::DraftResult { draft, approved });
        }
    }

    /// Drafts past their 24 hours: drop them and tell their plugins.
    fn settle_drafts(&mut self) {
        let gone = self.shared.drafts.expire();
        if gone.is_empty() {
            return;
        }
        for d in gone {
            if let Some(plugin) = d.source.plugin() {
                self.tell_draft_result(plugin, d.id.to_string(), false);
            }
        }
        self.emit(PluginEvent::DraftsChanged);
    }

    /// A plugin's drafts go (it was turned off, removed or reloaded).
    fn drop_drafts(&self, id: &str) {
        if self.shared.drafts.drop_plugin(id) > 0 {
            self.emit(PluginEvent::DraftsChanged);
        }
    }

    /// Field notices (replaced, removed, evicted) go to the plugins that
    /// asked for the `fields-changed` kind and are running, each in order.
    fn deliver_field_notices(&mut self) {
        use super::fields::FieldNoticeKind;
        let by = self.shared.fields.take_changes();
        if !by.is_empty() {
            self.fields_gate.mark();
            for (id, p) in &mut self.plugs {
                // One that is starting may have read the list already. Who
                // wants it, and may, is looked at when it is sent.
                if matches!(p.state, PluginState::Running | PluginState::Starting)
                    && by.iter().any(|b| b != id)
                {
                    p.queue.fields = true;
                }
            }
        }
        if self.shared.fields.take_buttons_changed() {
            self.buttons_changed(self.shared.buttons.touch(self.now()));
        }
        for n in self.shared.fields.take_notices() {
            let Some(p) = self.plugs.get_mut(&n.plugin) else {
                continue;
            };
            if p.state != PluginState::Running || !p.wants(EventKind::FieldsChanged) {
                continue;
            }
            let e = match n.kind {
                FieldNoticeKind::Replaced => TimeEvent::FieldReplaced(n.field_id),
                FieldNoticeKind::Evicted | FieldNoticeKind::Removed => {
                    TimeEvent::FieldDropped(n.field_id)
                }
            };
            // A plugin that does not keep up misses the newest, as with its
            // other queued events (the bound is [`QUEUE_MAX`]).
            if p.queue.time_fifo.len() < QUEUE_MAX {
                p.queue.time_fifo.push_back(e);
            }
        }
    }

    fn on_cmd(&mut self, c: Cmd) {
        match c {
            Cmd::Barrier(tx) => self.barriers.push(tx),
            Cmd::Colour(m) => {
                self.colour = Some(m);
                for p in self.plugs.values_mut() {
                    if p.state == PluginState::Running && p.wants(EventKind::ColourMode) {
                        p.queue.colour = Some(m);
                    }
                }
            }
            Cmd::ChartTime => {
                // The command only wakes us: the value is read here, so a
                // lost command is made good by the next one (or by a start).
                let t = *lock(&self.shared.chart_time);
                let e = match t {
                    Some(ms) => TimeEvent::ChartTimeChanged(ms),
                    None => TimeEvent::ChartTimeNow,
                };
                for p in self.plugs.values_mut() {
                    if p.state == PluginState::Running && p.wants(EventKind::ChartTime) {
                        p.queue.chart_time = Some(e.clone());
                    }
                }
            }
            Cmd::FieldNotices => self.deliver_field_notices(),
            #[cfg(any(test, feature = "test-hooks"))]
            Cmd::FieldLayerChanged => {
                self.deliver_field_notices();
                self.fields_gate.mark();
            }
            Cmd::ShownChanged(id) => self.shown_changed(&id),
            Cmd::Settings(id, json) => {
                if let Some(p) = self.plugs.get_mut(&id)
                    && p.state == PluginState::Running
                {
                    // Only the newest settings matter.
                    p.queue
                        .fifo
                        .retain(|e| !matches!(e, Event::SettingsChanged { .. }));
                    if p.queue.fifo.len() < QUEUE_MAX {
                        p.queue.fifo.push_back(Event::SettingsChanged {
                            settings_json: json,
                        });
                    }
                }
            }
            Cmd::DraftResult {
                plugin,
                draft,
                approved,
            } => self.tell_draft_result(&plugin, draft, approved),
            Cmd::TurnOn(id) => self.turn_on(&id),
            Cmd::TurnOff(id) => self.user_off(&id),
            Cmd::Reload(id) => self.reload(&id),
            Cmd::Remove(id) => self.forget(&id),
            Cmd::Master(on) => self.set_master(on),
            Cmd::Sync => self.sync_plugins(),
            Cmd::Picked { req, result } => self.on_picked(req, result),
            Cmd::CancelJob { plugin, job } => self.cancel_job(&plugin, job),
            Cmd::TestJob { plugin, job, name } => self.test_job(&plugin, job, name),
        }
    }

    /// The person's Cancel of a job (its chip or its progress bar), or the
    /// `supply.cancel` of the ask that started it.
    fn cancel_job(&mut self, id: &str, job: u64) {
        // A job that has not been sent yet is simply dropped: the host never
        // heard of it.
        if let Some(p) = self.plugs.get_mut(id)
            && p.pending_job.as_ref().is_some_and(|j| j.job == job)
        {
            p.pending_job = None;
            let tell = self.shared.jobs.dropped(id, job, self.now());
            self.jobs_changed(tell);
            self.supply.cancelled(id, job);
            self.supply.ended(id, job, Ok(()));
            return;
        }
        // Straight to the host: the call that runs the job is still running,
        // and the cancel must not wait for it.
        if let Some(p) = self.plugs.get(id)
            && p.state == PluginState::Running
        {
            let kind = p.kind();
            let tell = self.shared.jobs.stopping(id, job, self.now());
            self.jobs_changed(tell);
            self.supply.cancelled(id, job);
            self.send(
                kind,
                ToHost::Cancel {
                    plugin: PluginId(id.to_string()),
                    job,
                },
            );
        }
    }

    fn test_job(&mut self, id: &str, job: u64, name: String) {
        let Some(p) = self.plugs.get_mut(id) else {
            return;
        };
        let kind = p.kind();
        if p.state != PluginState::Running || p.inflight.is_some() {
            return;
        }
        let Some(conn) = self.slots[si(kind)].conn.as_ref() else {
            return;
        };
        let call_id = CallId(self.next_call);
        let msg = ToHost::Call {
            id: call_id,
            plugin: PluginId(id.to_string()),
            call: Call::Job {
                job,
                name,
                args: vec![],
            },
        };
        if conn.outbox.push(msg).is_ok() {
            self.next_call += 1;
            p.inflight = Some(call_id);
            p.job = Some(job);
            p.job_over = Arc::default();
        }
    }

    /// Tell the host to drop a plugin, if one is up.
    fn unload(&self, kind: HostKind, id: &str) {
        if self.slots[si(kind)].hello {
            // A job that was running is asked to stop first (a plugin that
            // ignores it is ended by the unload).
            if let Some(job) = self.plugs.get(id).and_then(|p| p.cancel_job.take()) {
                self.send(
                    kind,
                    ToHost::Cancel {
                        plugin: PluginId(id.to_string()),
                        job,
                    },
                );
            }
            self.send(
                kind,
                ToHost::Unload {
                    plugin: PluginId(id.to_string()),
                },
            );
        }
    }

    /// An install or an update: the old version goes first, then the new
    /// one loads (both messages take the same queue, so in this order).
    fn reload(&mut self, id: &str) {
        let old = self.plugs.get(id).map(|p| p.kind());
        self.sync_plugins();
        let Some(p) = self.plugs.get_mut(id) else {
            return;
        };
        let new_kind = p.kind();
        let moved = old.is_some_and(|o| o != new_kind);
        if p.load_sent_at.is_some() && !moved {
            p.reload_pending = true;
            return;
        }
        let wanted = p.info.on && self.master;
        p.reset_runtime();
        p.clear_halt();
        // The old version's panels, layers, drafts and job are not the new
        // one's.
        self.clear_layers(id);
        let tell = self.shared.jobs.clear_plugin(id, self.now());
        self.jobs_changed(tell);
        self.shared.panels.clear_plugin(id);
        self.shared.fields.forget_panels(id);
        self.drop_drafts(id);
        if let Some(old) = old {
            self.unload(old, id);
            if moved {
                // The old host may still say things about it.
                self.gone.insert((si(old), id.to_string()));
            }
        }
        self.gone.remove(&(si(new_kind), id.to_string()));
        if !wanted {
            self.set_state(id, PluginState::Off);
            return;
        }
        self.set_state(id, PluginState::Starting);
        self.slots[si(new_kind)].loading_deaths = 0;
        if self.slots[si(new_kind)].hello {
            let now = self.now();
            self.send_load(id, now);
        }
    }

    /// The answer of a replaced version arrived: drop it, load the new one.
    fn reload_after_stale_answer(&mut self, kind: HostKind, id: &str) {
        let wanted = self.plugs.get(id).is_some_and(|p| p.info.on) && self.master;
        if let Some(p) = self.plugs.get_mut(id) {
            p.reset_runtime();
        }
        self.unload(kind, id);
        if !wanted {
            self.set_state(id, PluginState::Off);
            return;
        }
        let now = self.now();
        self.send_load(id, now);
    }

    fn forget(&mut self, id: &str) {
        self.shared.fields.forget_panels(id);
        // The run ends before the plugin goes: its epoch moves on (what is
        // still on the network or at the picker for it stops, and cannot
        // answer a new install of the same id) and a job it had is asked
        // to cancel.
        let Some(p) = self.plugs.get_mut(id) else {
            return;
        };
        p.reset_runtime();
        let kind = p.kind();
        self.unload(kind, id);
        let Some(p) = self.plugs.remove(id) else {
            return;
        };
        if self.slots[si(p.kind())].hello {
            self.gone.insert((si(p.kind()), id.to_string()));
        }
        lock(&self.shared.states).remove(id);
        lock(&self.shared.offered_layers).remove(id);
        lock(&self.shared.offered_panels).remove(id);
        lock(&self.shared.place_buttons).remove(id);
        lock(&self.shared.stopped_panels).remove(id);
        lock(&self.shared.ui).remove(id);
        let tell = self.shared.buttons.clear_plugin(id, self.now());
        self.buttons_changed(tell);
        self.clear_layers(id);
        self.shared.panels.clear_plugin(id);
        self.shared.notices.clear_plugin(id);
        self.drop_drafts(id);
        let tell = self.shared.jobs.clear_plugin(id, self.now());
        self.jobs_changed(tell);
        self.emit(PluginEvent::StateChanged { id: id.to_string() });
    }

    fn user_off(&mut self, id: &str) {
        self.sync_plugins();
        let Some(p) = self.plugs.get_mut(id) else {
            return;
        };
        let kind = p.kind();
        p.info.on = false;
        p.reset_runtime();
        self.unload(kind, id);
        self.set_state(id, PluginState::Off);
    }

    fn set_master(&mut self, on: bool) {
        self.master = on;
        self.sync_plugins();
        let ids: Vec<String> = self.plugs.keys().cloned().collect();
        for id in ids {
            let Some(p) = self.plugs.get_mut(&id) else {
                continue;
            };
            let kind = p.kind();
            if !on {
                self.clear_layers(&id);
                let Some(p) = self.plugs.get_mut(&id) else {
                    continue;
                };
                let was = matches!(
                    p.state,
                    PluginState::Starting | PluginState::Running | PluginState::Stopped { .. }
                );
                if was {
                    p.reset_runtime();
                    self.unload(kind, &id);
                    self.set_state(&id, PluginState::Off);
                }
            } else if p.info.on && p.state == PluginState::Off {
                p.reset_runtime();
                self.set_state(&id, PluginState::Starting);
                if self.slots[si(kind)].hello {
                    let now = self.now();
                    self.send_load(&id, now);
                }
            }
        }
    }

    fn turn_on(&mut self, id: &str) {
        if self.jit == Some(false) {
            return;
        }
        self.sync_plugins();
        let Some(p) = self.plugs.get(id) else {
            return;
        };
        let kind = p.kind();
        if let Err(e) = self.store.clear_strikes(id) {
            eprintln!("dhruva: plugin {id}: cannot clear strikes: {e}");
        }
        if let Ok(Some(mut rec)) = self.store.get(id) {
            rec.on = true;
            let _ = self.store.upsert(&rec);
            if let Some(p) = self.plugs.get_mut(id) {
                p.info = rec;
            }
        }
        if let Some(p) = self.plugs.get_mut(id) {
            p.info.on = true;
            p.reset_runtime();
            p.clear_halt();
        }
        if !self.master {
            // Saved as on; it starts when the master switch is turned on.
            self.set_state(id, PluginState::Off);
            return;
        }
        self.set_state(id, PluginState::Starting);
        let s = &mut self.slots[si(kind)];
        s.loading_deaths = 0;
        if s.hello {
            let now = self.now();
            self.send_load(id, now);
        }
    }

    // ------------------------------------------------------------ events out

    fn dispatch_snapshot(&mut self) {
        let snap = lock(&self.shared.snapshot).clone();
        for p in self.plugs.values_mut() {
            if p.state != PluginState::Running {
                continue;
            }
            // The cached grant is the first look; the store is asked again
            // just before anything is sent (`pump`).
            if let Some(fix) = snap.fix
                && p.snap_seen != snap.fix_gen
                && p.has(Permission::Position)
                && p.wants(EventKind::Fix)
            {
                p.queue.fix = Some(fix);
                p.snap_seen = snap.fix_gen;
            }
            if p.has(Permission::RoutesRead) {
                if p.wants(EventKind::ActiveRoute) && p.active_sent != snap.active_id {
                    p.active_sent = snap.active_id.clone();
                    p.queue.route = Some(snap.active_id.clone());
                }
                // The follow status shows where the boat is: Position too.
                if p.has(Permission::Position)
                    && p.wants(EventKind::Follow)
                    && p.follow_sent != snap.follow_state
                {
                    p.follow_sent = snap.follow_state;
                    p.queue.follow = Some(snap.follow_state);
                }
            }
        }
    }

    /// Send the plugin's next call, if none is running.
    fn pump(&mut self, id: &str, now: Duration) {
        let Some(p) = self.plugs.get_mut(id) else {
            return;
        };
        if p.state != PluginState::Running || p.inflight.is_some() {
            return;
        }
        let kind = p.kind();
        let slot = &self.slots[si(kind)];
        let Some(conn) = slot.conn.as_ref().filter(|_| slot.hello && !slot.closing) else {
            return;
        };
        // A job a press started goes before anything else: the person asked
        // for it, and later presses and events must not starve it.
        if let Some(j) = p.pending_job.take() {
            let call_id = CallId(self.next_call);
            let msg = ToHost::Call {
                id: call_id,
                plugin: PluginId(id.to_string()),
                call: Call::Job {
                    job: j.job,
                    name: j.name.clone(),
                    args: j.args.clone(),
                },
            };
            if conn.outbox.push(msg).is_ok() {
                self.next_call += 1;
                p.inflight = Some(call_id);
                p.job = Some(j.job);
                p.job_over = Arc::default();
                let tell = self.shared.jobs.running(id, j.job, now);
                self.jobs_changed(tell);
            } else {
                p.pending_job = Some(j);
            }
            return;
        }
        // What a person did in a panel goes first (they are waiting for it).
        // Looked at again here: a press may have joined the queue just as
        // the plugin greyed its node out.
        Self::drop_off_actions(&self.shared, id);
        let ui_next = lock(&self.shared.ui)
            .get_mut(id)
            .and_then(|q| q.pop_front());
        if let Some(ui) = ui_next {
            let call_id = CallId(self.next_call);
            let msg = ToHost::Call {
                id: call_id,
                plugin: PluginId(id.to_string()),
                call: Call::Ui {
                    panel: ui.panel.clone(),
                    node: ui.node.clone(),
                    action: ui.action.clone(),
                },
            };
            if conn.outbox.push(msg).is_ok() {
                self.next_call += 1;
                p.inflight = Some(call_id);
                p.ui_call = Some(UiRun {
                    call: call_id,
                    panel: ui.panel,
                    saves: ui.saves,
                });
            } else {
                // Not sent: keep it for the next pass.
                lock(&self.shared.ui)
                    .entry(id.to_string())
                    .or_default()
                    .push_front(ui);
            }
            return;
        }
        if p.queue.fields && !p.wants(EventKind::FieldsChanged) {
            p.queue.fields = false;
        }
        // What a plugin may see is asked of the store each time, so a
        // revoked permission stops events at once. A store that cannot be
        // read gives nothing.
        let mut denied = false;
        let event = if let Some(e) = p.queue.fifo.pop_front() {
            Outgoing::Event(e)
        } else if let Some(mut e) = self.supply.next_event(id) {
            // An asker whose permission was taken away hears no more, and a
            // supplier whose permission was is not told what is asked.
            if matches!(e, SupplyEvent::Asked { .. }) {
                if !perms::allowed(&self.store, id, Permission::RoutesRead) {
                    self.supply.withdraw(id);
                    // The asker's offers may be ready: another pass.
                    self.shared.inbox.wake();
                    denied = true;
                }
            } else if !perms::allowed(&self.store, id, Permission::FieldsRead) {
                self.supply.drop_asker(id);
                denied = true;
            }
            if let SupplyEvent::Offers { metered, .. } = &mut e {
                *metered = self.metered_seen;
            }
            Outgoing::Supply(e)
        } else if let Some(e) = p.queue.time_fifo.pop_front() {
            Outgoing::Time(e)
        } else if let Some(e) = p.queue.chart_time.take() {
            Outgoing::Time(e)
        } else if p.queue.fields
            && p.last_fields_sent
                .is_none_or(|t| now.saturating_sub(t) >= FIELDS_EVERY)
        {
            p.queue.fields = false;
            if perms::allowed(&self.store, id, Permission::FieldsRead) {
                p.last_fields_sent = Some(now);
            } else {
                denied = true;
            }
            Outgoing::Time(TimeEvent::FieldsChanged)
        } else if let Some(r) = p.queue.route.take() {
            if !perms::allowed(&self.store, id, Permission::RoutesRead) {
                denied = true;
            }
            Outgoing::Event(Event::ActiveRoute(r))
        } else if let Some(c) = p.queue.colour.take() {
            Outgoing::Event(Event::ColourMode(c))
        } else if let Some(f) = p.queue.follow.take() {
            if !perms::allowed(&self.store, id, Permission::RoutesRead)
                || !perms::allowed(&self.store, id, Permission::Position)
            {
                denied = true;
            }
            Outgoing::Event(Event::Follow(f))
        } else if p.queue.fix.is_some()
            && p.last_fix_sent
                .is_none_or(|t| now.saturating_sub(t) >= FIX_EVERY)
        {
            p.last_fix_sent = Some(now);
            match p.queue.fix.take() {
                Some(f) => {
                    if !perms::allowed(&self.store, id, Permission::Position) {
                        denied = true;
                    }
                    Outgoing::Event(Event::Fix(f))
                }
                None => return,
            }
        } else {
            return;
        };
        if denied {
            return;
        }
        let call_id = CallId(self.next_call);
        let msg = ToHost::Call {
            id: call_id,
            plugin: PluginId(id.to_string()),
            call: match &event {
                Outgoing::Event(e) => Call::Event(e.clone()),
                Outgoing::Time(e) => Call::TimeEvent(e.clone()),
                Outgoing::Supply(e) => Call::SupplyEvent(e.clone()),
            },
        };
        if conn.outbox.push(msg).is_ok() {
            self.next_call += 1;
            p.inflight = Some(call_id);
        } else {
            // Not sent: keep it for the next pass.
            match event {
                Outgoing::Event(Event::Fix(f)) => p.queue.fix = Some(f),
                Outgoing::Event(Event::ActiveRoute(r)) => p.queue.route = Some(r),
                Outgoing::Event(Event::ColourMode(c)) => p.queue.colour = Some(c),
                Outgoing::Event(Event::Follow(f)) => p.queue.follow = Some(f),
                Outgoing::Event(e) => p.queue.fifo.push_front(e),
                // A newer chart time may have come meanwhile: it wins.
                Outgoing::Time(e @ (TimeEvent::ChartTimeChanged(_) | TimeEvent::ChartTimeNow)) => {
                    p.queue.chart_time.get_or_insert(e);
                }
                Outgoing::Time(TimeEvent::FieldsChanged) => {
                    p.queue.fields = true;
                    p.last_fields_sent = None;
                }
                Outgoing::Time(e) => p.queue.time_fifo.push_front(e),
                Outgoing::Supply(e) => self.supply.put_back(id, e),
            }
        }
    }

    // ------------------------------------------------------------ requests

    fn on_request(
        &mut self,
        kind: HostKind,
        id: &str,
        req: ReqId,
        request: Request,
        cost: usize,
        now: Duration,
    ) {
        let total_held: usize = self
            .plugs
            .values()
            .filter(|p| p.kind() == kind)
            .map(|p| p.held_bytes)
            .sum();
        let Some(p) = self.plugs.get_mut(id) else {
            // A request about a plugin we do not know: a file call is
            // refused (the host is waiting), the rest are late messages.
            if is_file_request(&request) {
                self.send(
                    kind,
                    ToHost::Reply {
                        req,
                        result: Err(HostError::NotAllowed),
                    },
                );
            }
            return;
        };
        // The plugin let go of a picked file: no answer, whatever the state
        // and the rate (a closed file must never stay open because a plugin
        // was busy).
        if let Request::PickedClose { pick } = &request {
            p.picked.remove(pick);
            return;
        }
        match p.state {
            // `init` waits for the answers to what it asks, so during load
            // everything is answered at once. What needs the offers (layers
            // and panels) gets a provisional "done"; its content is held and
            // checked when `Loaded` brings the offers. Permissions are known
            // already.
            PluginState::Starting
                if p.load_sent_at.is_some()
                    && !matches!(
                        request,
                        Request::SetLayer(_)
                            | Request::LayerCommit { .. }
                            | Request::RemoveLayer(_)
                            | Request::SetPanel { .. }
                            | Request::UpdateNode { .. }
                            | Request::SetChartButtons(_)
                    ) =>
            {
                self.answer(kind, id, req, request, now)
            }
            PluginState::Starting if p.load_sent_at.is_some() => {
                // A plugin that sends more than can be held while it loads is
                // told so; the host and the others are not touched.
                if p.held.len() >= HELD_MAX
                    || p.held_bytes.saturating_add(cost) > HELD_BYTES
                    || total_held.saturating_add(cost) > HELD_TOTAL_BYTES
                {
                    self.send(
                        kind,
                        ToHost::Reply {
                            req,
                            result: Err(HostError::Busy),
                        },
                    );
                    return;
                }
                // A layer in parts: what was staged waits for its own commit,
                // so a later layer of the same name cannot take its place.
                if let Request::LayerCommit { layer, parts } = &request
                    && let Err(e) = self.shared.layers.park(id, layer, *parts)
                {
                    self.send(
                        kind,
                        ToHost::Reply {
                            req,
                            result: Err(e.host_error()),
                        },
                    );
                    return;
                }
                p.held_bytes += cost;
                p.held.push_back((req, request));
                self.send(
                    kind,
                    ToHost::Reply {
                        req,
                        result: Ok(Reply::Done),
                    },
                );
            }
            PluginState::Running => self.answer(kind, id, req, request, now),
            // Stopped, off, or waiting for a host: a late message. A file
            // call is refused, not left waiting.
            _ => {
                if is_file_request(&request) {
                    self.send(
                        kind,
                        ToHost::Reply {
                            req,
                            result: Err(HostError::NotAllowed),
                        },
                    );
                }
            }
        }
    }

    fn answer(&mut self, kind: HostKind, id: &str, req: ReqId, request: Request, now: Duration) {
        if let Served::Now(result) = self.serve(kind, id, Some(req), request, now) {
            self.send(kind, ToHost::Reply { req, result });
        }
    }

    /// One line of a plugin's log, to standard error and the test sink.
    fn log_line(&self, line: &str) {
        eprintln!("{line}");
        let sink = lock(&self.shared.log_sink).clone();
        if let Some(f) = sink {
            f(line);
        }
    }

    fn log_dropped(&self, id: &str, n: u32) {
        self.log_line(&format!(
            "dhruva: plugin {id}: {n} log lines dropped (more than {} a second)",
            services::LOG_LINES_PER_SECOND
        ));
    }

    /// Ask the store whether `id` may use `perm` now. The store, not this
    /// thread's copy of the record: a revoke takes effect on the next
    /// request, and a store that cannot be read refuses.
    fn may(&self, id: &str, perm: Permission) -> Result<(), HostError> {
        if perms::allowed(&self.store, id, perm) {
            Ok(())
        } else {
            Err(HostError::NotAllowed)
        }
    }

    /// What the plugin may do, checked here whatever the host checked
    /// (spec §6.7). `req` is `None` for what was held during init (only
    /// layers and panels, which are never queued).
    fn serve(
        &mut self,
        kind: HostKind,
        id: &str,
        req: Option<ReqId>,
        request: Request,
        now: Duration,
    ) -> Served {
        if let Some(req) = req
            && matches!(
                request,
                Request::Fetch(_) | Request::StartFetch(_) | Request::PickFile { .. }
            )
        {
            return self.serve_io(kind, id, req, request, now);
        }
        // The plugin's own files and the files a person picked for it: the
        // file pool does the work and answers into the host's outbox.
        if let Some(req) = req
            && matches!(request, Request::Storage(_) | Request::PickedRead { .. })
        {
            // Not held to the 100 calls a second: a file is moved in parts of
            // 1 MiB, so a 100 MB file is 100 calls, and the file pool bounds
            // them already (1 running and 8 waiting for each plugin, then
            // `Busy`). They do not use up the budget of the other calls.
            let queued = self.queue_files(kind, id, req, request);
            return match queued {
                Ok(()) => Served::Queued,
                Err(e) => Served::Now(Err(e)),
            };
        }
        // The field store: its work (disk, sampling) runs on the file
        // workers too, never here.
        if let Some(req) = req
            && is_field_request(&request)
        {
            return match self.queue_fields(kind, id, req, request, now) {
                Ok(()) => Served::Queued,
                Err(e) => Served::Now(Err(e)),
            };
        }
        // `chart-query`: checked here (permission, rate, the numbers and
        // limits), done by the chart worker, which answers into the host's
        // outbox. Never on this thread: it can take seconds.
        if let Some(req) = req
            && is_chart_request(&request)
        {
            return match self.queue_charts(kind, id, req, request, now) {
                Ok(()) => Served::Queued,
                Err(e) => Served::Now(Err(e)),
            };
        }
        let perm = match &request {
            Request::ReadRoutes
            | Request::ReadRoute(_)
            | Request::ReadMarksInBox { .. }
            | Request::ReadMark(_)
            | Request::ReadTracks { .. }
            | Request::ReadTrack { .. }
            | Request::ReadActive { .. } => Some(Permission::RoutesRead),
            Request::ReadVariation(_) => Some(Permission::Position),
            _ => None,
        };
        let Some(perm) = perm else {
            return Served::Now(self.serve_now(id, request, now));
        };
        // Navigation reads: checked here, answered by the nav thread.
        if let Err(e) = self.rate_ok(id, now).and_then(|()| self.may(id, perm)) {
            return Served::Now(Err(e));
        }
        // What shows the live position (the follow status, the track being
        // recorded) needs Position as well: asked of the store each time.
        let position = matches!(
            request,
            Request::ReadActive { .. } | Request::ReadTracks { .. } | Request::ReadTrack { .. }
        ) && perms::allowed(&self.store, id, Permission::Position);
        match self.queue_nav(kind, id, req, request, position) {
            Ok(()) => Served::Queued,
            Err(e) => Served::Now(Err(e)),
        }
    }

    /// The per-plugin limit of 100 requests a second (not for storage and
    /// picked-file reads: see `serve`).
    fn rate_ok(&mut self, id: &str, now: Duration) -> Result<(), HostError> {
        let p = self.plugs.get_mut(id).ok_or(HostError::NotAllowed)?;
        match p.rate_start {
            Some(t) if now.saturating_sub(t) < Duration::from_secs(1) => p.rate_count += 1,
            _ => {
                p.rate_start = Some(now);
                p.rate_count = 1;
            }
        }
        if p.rate_count > REQUESTS_PER_SECOND {
            return Err(HostError::RateLimited);
        }
        Ok(())
    }

    fn serve_now(&mut self, id: &str, request: Request, now: Duration) -> Result<Reply, HostError> {
        // Log lines have a limit of their own: over it they are dropped and
        // counted, and the plugin is told nothing (it is not an error). A
        // dropped line does not spend the request budget.
        if let Request::Log(l) = &request {
            let p = self.plugs.get_mut(id).ok_or(HostError::NotAllowed)?;
            let admit = p.log.admit(now);
            if let Some(n) = admit.summary {
                self.log_dropped(id, n);
            }
            if !admit.write {
                return Ok(Reply::Done);
            }
            self.log_line(&format!(
                "dhruva: plugin {id}: [{:?}] {}",
                l.level,
                services::clean_log_text(&l.text)
            ));
        }
        // Not held to the 100 calls a second: the host asks over and over
        // while the plugin waits, and waits for each answer.
        if let Request::NextPress { job } = request {
            return self.next_press(id, job);
        }
        if let Err(e) = self.rate_ok(id, now) {
            // A notice over the rate is not shown, but it is counted with
            // the ones folded into the next.
            if matches!(request, Request::Notice(_)) {
                self.shared.notices.fold_refused(id);
            }
            return Err(e);
        }
        if matches!(
            request,
            Request::SetPanel { .. }
                | Request::UpdateNode { .. }
                | Request::Notice(_)
                | Request::Progress { .. }
                | Request::SetChartButtons(_)
                | Request::OpenPanel(_)
                | Request::ClosePanel
        ) {
            return self.serve_ui(id, request, now);
        }
        if matches!(
            request,
            Request::SetLayer(_)
                | Request::LayerPart(_)
                | Request::LayerCommit { .. }
                | Request::RemoveLayer(_)
        ) {
            return self.serve_layers(id, request, now);
        }
        // Drafts past their 24 hours go before a new one is counted.
        if matches!(request, Request::Propose(_)) {
            self.settle_drafts();
        }
        if !self.plugs.contains_key(id) {
            return Err(HostError::NotAllowed);
        }
        match &request {
            // Written above.
            Request::Log(_) => Ok(Reply::Done),
            Request::ReadFix => {
                self.may(id, Permission::Position)?;
                Ok(Reply::Fix(lock(&self.shared.snapshot).fix))
            }
            Request::Propose(d) => {
                self.may(id, Permission::Propose)?;
                self.propose(id, d)
            }
            Request::StartJob { name, args } => self.start_job(id, name, args, now),
            Request::SupplyAsk(_)
            | Request::SupplyAnswer { .. }
            | Request::SupplyGet { .. }
            | Request::SupplyCancel { .. } => self.serve_supply(id, request, now),
            Request::FieldsShow(list) => self.show_fields(id, list),
            // Handled by `serve_io`.
            Request::Fetch(_) | Request::StartFetch(_) | Request::PickFile { .. } => {
                Err(HostError::Failed("not handled here".into()))
            }
            // Handled by `serve`.
            _ => Err(HostError::Failed("not handled here".into())),
        }
    }

    /// `jobs.wait` asks for a press: the oldest one waiting, taken off the
    /// queue as `pump` would take it. It counts as `on-ui` until the next
    /// ask.
    fn next_press(&mut self, id: &str, job: u64) -> Result<Reply, HostError> {
        let p = self.plugs.get_mut(id).ok_or(HostError::NotAllowed)?;
        if p.job != Some(job) {
            return Err(HostError::NotAllowed);
        }
        p.ui_call = None;
        let call = p.inflight;
        Self::drop_off_actions(&self.shared, id);
        let next = lock(&self.shared.ui)
            .get_mut(id)
            .and_then(|q| q.pop_front());
        // Never a press that saves: the job asked for it, and what it does
        // next is the job's work.
        let press = next.map(
            |UiCall {
                 panel,
                 node,
                 action,
                 ..
             }| {
                if let Some(p) = self.plugs.get_mut(id) {
                    p.ui_call = call.map(|call| UiRun {
                        call,
                        panel: panel.clone(),
                        saves: false,
                    });
                }
                dhruva_plugin_protocol::PanelPress {
                    panel,
                    node,
                    action,
                }
            },
        );
        Ok(Reply::Press(press))
    }

    /// The panel a person is using right now. Only while the plugin runs
    /// `on-ui`, that is, right after a person pressed something: from init,
    /// an event, a command or a job it is refused, whether or not a job is
    /// running.
    fn pressed(&self, id: &str) -> Result<String, HostError> {
        let p = self.plugs.get(id).ok_or(HostError::NotAllowed)?;
        match (&p.ui_call, p.inflight) {
            (Some(ui), Some(inflight)) if ui.call == inflight => Ok(ui.panel.clone()),
            _ => Err(HostError::NotAllowed),
        }
    }

    /// `jobs.start` (spec §6.3): a press in the plugin's own panel starts one
    /// of its jobs. The context is checked first, then the name and the
    /// arguments, then the one-job rule. The job is sent when the `on-ui`
    /// call that asked has returned (`pump`).
    fn start_job(
        &mut self,
        id: &str,
        name: &str,
        args: &[(String, Value)],
        now: Duration,
    ) -> Result<Reply, HostError> {
        let pressed = self.pressed(id)?;
        let job = self.queue_job(id, name, args, Some(pressed), now)?;
        Ok(Reply::JobStarted { job })
    }

    /// Queues one of the plugin's jobs, with its chip: the name and the
    /// arguments are checked, then the one-job rule. Whoever calls it has
    /// checked that a person pressed something. `panel`: the one its chip
    /// opens.
    fn queue_job(
        &mut self,
        id: &str,
        name: &str,
        args: &[(String, Value)],
        panel: Option<String>,
        now: Duration,
    ) -> Result<u64, HostError> {
        let next = self.next_job;
        let p = self.plugs.get_mut(id).ok_or(HostError::NotAllowed)?;
        let info = p
            .offers
            .as_ref()
            .and_then(|o| o.commands.iter().find(|c| c.name == name))
            .ok_or_else(|| {
                HostError::InvalidInput(format!("no such job: {}", validate::clip(name, 64)))
            })?;
        if !info.is_job {
            return Err(HostError::InvalidInput(format!(
                "{} is not a job",
                validate::clip(name, 64)
            )));
        }
        dhruva_plugin_protocol::check_job_args(args, info.takes_position)
            .map_err(HostError::InvalidInput)?;
        if p.job.is_some() || p.pending_job.is_some() {
            return Err(HostError::Busy);
        }
        self.next_job += 1;
        p.pending_job = Some(PendingJob {
            job: next,
            name: name.to_string(),
            args: args.to_vec(),
        });
        let tell = self.shared.jobs.started(id, next, panel, now);
        self.jobs_changed(tell);
        Ok(next)
    }

    // ------------------------------------------------------------ supply

    /// The area and times of a want can show where a person is going, so
    /// only a plugin that may read routes is a supplier. Asked of the store
    /// each time.
    fn may_supply(&self, id: &str) -> bool {
        perms::allowed(&self.store, id, Permission::RoutesRead)
    }

    /// Tells the broker which runs are over.
    fn sync_supply(&mut self) {
        let plugs = &self.plugs;
        self.supply.sync(|id| {
            let p = plugs.get(id)?;
            // One that loads may have asked in `init`.
            let loading = p.state == PluginState::Starting && p.load_sent_at.is_some();
            (p.state == PluginState::Running || loading).then(|| Alive {
                epoch: p.epoch.load(Ordering::SeqCst),
                job: p.job.or(p.pending_job.as_ref().map(|j| j.job)),
            })
        });
    }

    /// Sends the asks that may go now, to the suppliers there are now.
    fn send_supply(&mut self, now: Duration) {
        let askers = self.supply.due_to_send(now);
        if askers.is_empty() {
            return;
        }
        // One whose permission was taken away while it was held asks nobody.
        for id in askers {
            if !perms::allowed(&self.store, &id, Permission::FieldsRead) {
                self.supply.drop_asker(&id);
            }
        }
        let suppliers: Vec<Supplier> = self
            .plugs
            .iter()
            .filter(|(id, p)| {
                p.state == PluginState::Running
                    && p.wants(EventKind::SupplyAsked)
                    && self.may_supply(id)
            })
            .map(|(id, p)| Supplier {
                id: id.clone(),
                epoch: p.epoch.load(Ordering::SeqCst),
            })
            .collect();
        self.supply.send(&suppliers, now);
    }

    /// `supply`: one plugin asks, others supply, and `get` starts a
    /// supplier's job after the asker's press. Neither is told the other's
    /// id.
    fn serve_supply(
        &mut self,
        id: &str,
        request: Request,
        now: Duration,
    ) -> Result<Reply, HostError> {
        self.sync_supply();
        let epoch = |p: &Plug| p.epoch.load(Ordering::SeqCst);
        let me = self.plugs.get(id).ok_or(HostError::NotAllowed)?;
        let my_epoch = epoch(me);
        match request {
            Request::SupplyAsk(want) => {
                self.may(id, Permission::FieldsRead)?;
                let ask = self.supply.ask(id, my_epoch, &want, now)?;
                // At once, unless the plugin's last one went just now.
                self.send_supply(now);
                Ok(Reply::SupplyAsked { ask })
            }
            Request::SupplyAnswer { ask, offers } => {
                if !self.may_supply(id) {
                    self.supply.withdraw(id);
                    return Err(HostError::NotAllowed);
                }
                let me = self.plugs.get(id).ok_or(HostError::NotAllowed)?;
                let commands = me.offers.as_ref().map_or(&[][..], |o| &o.commands[..]);
                let name = self.plugin_name(id);
                let commands = commands.to_vec();
                self.supply.answer(id, &name, &commands, ask, offers)?;
                Ok(Reply::Done)
            }
            Request::SupplyGet { ask, offer } => {
                // No press, no download: asked before anything else.
                self.pressed(id)?;
                self.may(id, Permission::FieldsRead)?;
                let picked = self.supply.pick(id, ask, &offer)?;
                let gone = || HostError::Unavailable("the supplier cannot supply".into());
                let p = self
                    .plugs
                    .get(&picked.supplier)
                    .filter(|p| p.state == PluginState::Running && epoch(p) == picked.epoch)
                    .filter(|_| self.may_supply(&picked.supplier))
                    .ok_or_else(gone)?;
                let panel = p.offers.as_ref().and_then(|o| {
                    let menu = o.panels.iter().find(|x| x.menu)?;
                    Some(menu.id.clone())
                });
                let job =
                    self.queue_job(&picked.supplier, &picked.job, &picked.args, panel, now)?;
                self.supply.started(id, &picked, job);
                Ok(Reply::Done)
            }
            Request::SupplyCancel { ask } => {
                if let Some((supplier, job)) = self.supply.cancel(id, ask)? {
                    self.cancel_job(&supplier, job);
                }
                Ok(Reply::Done)
            }
            _ => Err(HostError::Failed("not handled here".into())),
        }
    }

    /// Layers (plan Task 14): stored under the layer store's own short
    /// lock; the supervisor builds no tile. A layer over its cap is refused
    /// with a strike and the old one stays; one that does not fit because
    /// other plugins hold a lot, or that is mostly bad numbers, is an error
    /// only. Parts may come during init (they are staged, not held); what
    /// is applied waits for `Loaded` like everything else.
    fn serve_layers(
        &mut self,
        id: &str,
        request: Request,
        now: Duration,
    ) -> Result<Reply, HostError> {
        let (starting, offered) = self.plugs.get(id).map_or((false, None), |p| {
            (
                p.state == PluginState::Starting,
                p.offers
                    .as_ref()
                    .map(|o| o.layers.iter().map(|l| l.id.clone()).collect::<Vec<_>>()),
            )
        });
        let check = |layer: &str, may_be_early: bool| {
            let ok = offered
                .as_ref()
                .is_some_and(|o| o.iter().any(|l| l == layer))
                || (may_be_early && starting);
            if ok {
                Ok(())
            } else {
                Err(HostError::InvalidInput("that layer was not offered".into()))
            }
        };
        let (layer, result) = match request {
            Request::SetLayer(d) => {
                check(&d.layer, false)?;
                let r = self
                    .shared
                    .layers
                    .set(id, &d.layer, d.features, d.times, now);
                (d.layer, r)
            }
            Request::LayerPart(d) => {
                check(&d.layer, true)?;
                let r = self
                    .shared
                    .layers
                    .part(id, &d.layer, d.seq, d.features, d.times);
                (d.layer, r)
            }
            Request::LayerCommit { layer, parts } => {
                check(&layer, false)?;
                let r = self.shared.layers.commit(id, &layer, parts, now);
                (layer, r)
            }
            Request::RemoveLayer(layer) => {
                check(&layer, false)?;
                if self.shared.layers.remove(id, &layer) {
                    self.emit(PluginEvent::LayerChanged {
                        id: id.to_string(),
                        layer,
                    });
                }
                return Ok(Reply::Done);
            }
            _ => return Err(HostError::Failed("not handled here".into())),
        };
        match result {
            Ok(super::layers::Outcome::Changed { dropped }) => {
                if dropped > 0 {
                    self.log_line(&format!(
                        "dhruva: plugin {id}: layer {layer:?}: {dropped} features with bad numbers or times left out"
                    ));
                }
                self.emit(PluginEvent::LayerChanged {
                    id: id.to_string(),
                    layer,
                });
                Ok(Reply::Done)
            }
            Ok(super::layers::Outcome::Held) => Ok(Reply::Done),
            Err(e) => {
                self.log_line(&format!(
                    "dhruva: plugin {id}: layer {layer:?} refused: {e:?}"
                ));
                if e.is_strike() {
                    self.strike_for(id, now, "its layers were too large 3 times");
                }
                Err(e.host_error())
            }
        }
    }

    /// A plugin proposes a change (plan Task 12). The engine builds the
    /// draft, its summary and its hash itself; the plugin's text is stripped.
    /// Nothing here takes `core`. A bad or too many proposals is an error
    /// answer to the plugin, never a strike.
    fn propose(
        &mut self,
        id: &str,
        d: &dhruva_plugin_protocol::DraftProposal,
    ) -> Result<Reply, HostError> {
        let drafts = &self.shared.drafts;
        let source = crate::drafts::DraftSource::Plugin(id.to_string());
        // Refuse the 21st before building anything.
        if !drafts.has_room(&source) {
            return Err(too_many_drafts());
        }
        let (data, note) =
            crate::drafts::build(d, drafts.now()).map_err(HostError::InvalidInput)?;
        let draft = drafts
            .add(source, self.plugin_name(id), data, note)
            .map_err(|e| match e {
                crate::drafts::AddError::TooMany => too_many_drafts(),
                crate::drafts::AddError::TooMuch => too_much_in_drafts(),
            })?;
        let route = matches!(draft.data, crate::drafts::DraftData::NewRoute(_));
        if route && self.use_save_press(id) {
            self.shared.drafts.mark_pressed(draft.id);
            self.emit(PluginEvent::DraftToSave { draft: draft.id });
        } else {
            self.emit(PluginEvent::DraftsChanged);
            if self.pressed(id).is_ok() {
                self.emit(PluginEvent::DraftFromPress { draft: draft.id });
            }
        }
        Ok(Reply::Proposed {
            draft: draft.id.to_string(),
        })
    }

    /// True once for each press that saves, while its `on-ui` call runs.
    fn use_save_press(&mut self, id: &str) -> bool {
        let Some(p) = self.plugs.get_mut(id) else {
            return false;
        };
        match (&mut p.ui_call, p.inflight) {
            (Some(ui), Some(inflight)) if ui.call == inflight => std::mem::take(&mut ui.saves),
            _ => false,
        }
    }

    /// What a person did in a control that was greyed out while it waited
    /// goes, also when the control is on again later: a second tap on a
    /// button must not start its work a second time.
    fn drop_off_actions(shared: &Shared, id: &str) {
        if let Some(q) = lock(&shared.ui).get_mut(id) {
            let panels = &shared.panels;
            q.retain(|ui| {
                panels.check_action(id, &ui.panel, &ui.node, &ui.action) != Err(ActionError::Off)
            });
        }
    }

    /// Panels and notices (plan Task 11).
    fn serve_ui(&mut self, id: &str, request: Request, now: Duration) -> Result<Reply, HostError> {
        match request {
            Request::SetPanel { panel, tree } => {
                self.panel_offered(id, &panel)?;
                self.check_rows(id, &tree)?;
                let r = self.shared.panels.set(id, &panel, tree, now);
                Self::drop_off_actions(&self.shared, id);
                self.panel_done(id, panel, r, now)
            }
            Request::UpdateNode { panel, node } => {
                self.panel_offered(id, &panel)?;
                self.check_rows(id, &node)?;
                let r = self.shared.panels.update_node(id, &panel, node, now);
                Self::drop_off_actions(&self.shared, id);
                self.panel_done(id, panel, r, now)
            }
            Request::SetChartButtons(mut buttons) => {
                super::chart_buttons::check(&mut buttons)?;
                for b in &buttons {
                    if let Some(panel) = &b.opens {
                        self.panel_offered(id, panel)?;
                    }
                    for cell in &b.label {
                        self.check_cell(id, cell)?;
                    }
                }
                let tell = self.shared.buttons.set(id, buttons, now);
                self.buttons_changed(tell);
                Ok(Reply::Done)
            }
            Request::OpenPanel(panel) => {
                self.pressed(id)?;
                self.panel_offered(id, &panel)?;
                self.emit(PluginEvent::OpenPanel {
                    plugin: id.to_string(),
                    panel,
                });
                Ok(Reply::Done)
            }
            Request::ClosePanel => {
                self.pressed(id)?;
                self.emit(PluginEvent::ClosePanel {
                    plugin: id.to_string(),
                });
                Ok(Reply::Done)
            }
            Request::Notice(n) => {
                self.may(id, Permission::Notices)?;
                if let Some(s) = self.shared.notices.raise(id, &n, now) {
                    self.show_notice(s);
                }
                Ok(Reply::Done)
            }
            // A job's progress is its chip on the chart, and the progress bar
            // of that job in the plugin's panel (if it has one).
            Request::Progress {
                job,
                fraction,
                text,
            } => {
                let jobs = &self.shared.jobs;
                self.jobs_changed(jobs.progress(id, job, fraction, &text, now));
                // A job says how far it is to whoever had it started.
                self.supply.progress(id, job, fraction, &text);
                let panels = &self.shared.panels;
                match panels.set_progress(id, job, fraction, &text, now) {
                    None => Ok(Reply::Done),
                    Some((panel, r)) => self.panel_done(id, panel, r, now),
                }
            }
            _ => Err(HostError::Failed("not handled here".into())),
        }
    }

    /// The network and the file picker (plan Task 13). Neither waits: a fetch
    /// goes to the broker's workers, which answer into the host's outbox; a
    /// pick waits for the person.
    fn serve_io(
        &mut self,
        kind: HostKind,
        id: &str,
        req: ReqId,
        request: Request,
        now: Duration,
    ) -> Served {
        let queued = match request {
            Request::Fetch(f) => self
                .rate_ok(id, now)
                .and_then(|()| self.queue_fetch(kind, id, req, f, None)),
            Request::StartFetch(f) => self
                .rate_ok(id, now)
                .and_then(|()| {
                    let p = self.plugs.get(id).ok_or(HostError::NotAllowed)?;
                    p.job
                        .map(|_| p.job_over.clone())
                        .ok_or(HostError::NotAllowed)
                })
                .and_then(|over| self.queue_fetch(kind, id, req, f, Some(over))),
            Request::PickFile { title, extensions } => self
                .rate_ok(id, now)
                .and_then(|()| self.may(id, Permission::Files))
                .and_then(|()| self.queue_pick(kind, id, req, title, extensions)),
            _ => Err(HostError::Failed("not handled here".into())),
        };
        match queued {
            Ok(()) => Served::Queued,
            Err(e) => Served::Now(Err(e)),
        }
    }

    fn queue_fetch(
        &mut self,
        kind: HostKind,
        id: &str,
        req: ReqId,
        f: dhruva_plugin_protocol::FetchRequest,
        job_over: Option<Arc<AtomicBool>>,
    ) -> Result<(), HostError> {
        self.may(id, Permission::Network)?;
        // The whole broker is unused when the switch is off.
        if !self.store.internet_on() {
            return Err(HostError::NotAllowed);
        }
        if self.disk_low {
            return Err(HostError::NoRoom);
        }
        let p = self.plugs.get(id).ok_or(HostError::NotAllowed)?;
        net::precheck(&f, p.info.storage_bytes, p.quota.over())?;
        let outbox = self.slots[si(kind)]
            .conn
            .as_ref()
            .map(|c| c.outbox.clone())
            .ok_or_else(|| HostError::Unavailable("not available".into()))?;
        let ctx = net::Ctx {
            shared: self.shared.clone(),
            plugin: id.to_string(),
            folder: self
                .shared
                .files
                .as_ref()
                .and_then(|files| files.folder(id).ok()),
            storage_bytes: p.info.storage_bytes,
            quota: p.quota.clone(),
            epoch: p.epoch.clone(),
            want: p.epoch.load(Ordering::SeqCst),
            job_over,
        };
        let pool = self.shared.fetches.clone();
        pool.submit(
            id,
            Box::new(move || {
                let result = std::panic::catch_unwind(AssertUnwindSafe(|| net::run(&ctx, &f)))
                    .unwrap_or_else(|_| {
                        Err(net::Stop::Answer(HostError::Failed(
                            "the request failed".into(),
                        )))
                    });
                // Whatever the result, a plugin that was turned off, reloaded
                // or removed since the request began is not answered: the
                // answer would reach what runs under its name now.
                let gone = ctx.epoch.load(Ordering::SeqCst) != ctx.want || ctx.job_over();
                match result {
                    // The plugin went away meanwhile: nobody to tell.
                    _ if gone => {}
                    Err(net::Stop::Gone) => {}
                    Ok(r) => {
                        if outbox.push(ToHost::Reply { req, result: Ok(r) }).is_err() {
                            let _ = outbox.push(ToHost::Reply {
                                req,
                                result: Err(HostError::Busy),
                            });
                        }
                    }
                    Err(net::Stop::Answer(e)) => {
                        let _ = outbox.push(ToHost::Reply {
                            req,
                            result: Err(e),
                        });
                    }
                }
            }),
        )
    }

    fn queue_pick(
        &mut self,
        kind: HostKind,
        id: &str,
        req: ReqId,
        title: String,
        extensions: Vec<String>,
    ) -> Result<(), HostError> {
        let p = self.plugs.get(id).ok_or(HostError::NotAllowed)?;
        // Refused before the picker is shown: a person should not choose a
        // file the plugin cannot take.
        if p.picked.len() >= MAX_PICKED_OPEN {
            return Err(HostError::Unavailable(format!(
                "too many picked files are open (at most {MAX_PICKED_OPEN}): drop one first"
            )));
        }
        let (epoch, want) = (p.epoch.clone(), p.epoch.load(Ordering::SeqCst));
        // One picker at a time for a plugin; one left from an earlier run
        // does not count.
        self.picks
            .retain(|_, k| k.epoch.load(Ordering::SeqCst) == k.want);
        if self.picks.values().any(|k| k.plugin == id) {
            return Err(HostError::Busy);
        }
        let n = self.next_pick;
        self.next_pick += 1;
        self.picks.insert(
            n,
            Pick {
                plugin: id.to_string(),
                kind,
                req,
                epoch,
                want,
            },
        );
        self.emit(PluginEvent::PickFile {
            plugin: id.to_string(),
            req: n,
            title,
            extensions,
        });
        Ok(())
    }

    /// The person chose (or cancelled), or the app could not open the file.
    /// The engine keeps the file open and tells the plugin its number, name
    /// and size.
    fn on_picked(&mut self, n: u64, result: Result<Option<super::files::Picked>, HostError>) {
        // An answer for a picker nobody asked for is ignored.
        let Some(k) = self.picks.remove(&n) else {
            return;
        };
        if k.epoch.load(Ordering::SeqCst) != k.want {
            return;
        }
        let Some(p) = self.plugs.get(&k.plugin) else {
            return;
        };
        if p.state != PluginState::Running {
            return;
        }
        // The permission may have been taken back while the picker was open.
        let result = match self.may(&k.plugin, Permission::Files) {
            Err(e) => Err(e),
            Ok(()) => result,
        };
        let reply = match result {
            Ok(Some(picked)) => {
                let file = std::fs::File::from(picked.file);
                let p = self.plugs.get_mut(&k.plugin).expect("looked up above");
                if p.picked.len() >= MAX_PICKED_OPEN {
                    Err(HostError::Unavailable(format!(
                        "too many picked files are open (at most {MAX_PICKED_OPEN})"
                    )))
                } else {
                    let size_bytes = picked.size_bytes;
                    let pick = self.next_picked;
                    self.next_picked += 1;
                    p.picked.insert(pick, Arc::new(file));
                    Ok(Reply::Picked {
                        pick,
                        name: picked.name,
                        size_bytes,
                    })
                }
            }
            Ok(None) => Ok(Reply::Cancelled),
            Err(e) => Err(e),
        };
        let _ = self.send(
            k.kind,
            ToHost::Reply {
                req: k.req,
                result: reply,
            },
        );
    }

    /// A `chart-query` request: checked here, done by the chart worker. The
    /// worker is one thread for all plugins (a plugin may have 1 call running
    /// and 4 waiting, then `Busy`), so a flood of calls takes one core at
    /// most and never delays the supervisor, the file workers or an alarm.
    fn queue_charts(
        &mut self,
        kind: HostKind,
        id: &str,
        req: ReqId,
        request: Request,
        now: Duration,
    ) -> Result<(), HostError> {
        self.rate_ok(id, now)?;
        self.may(id, Permission::ChartQuery)?;
        // The numbers and the limits, before a worker is asked.
        match &request {
            Request::ChartCheck { segments, options } => {
                dhruva_plugin_protocol::check_chart_options(options)?;
                if segments.len() > dhruva_plugin_protocol::MAX_CHECK_SEGMENTS {
                    return Err(HostError::TooLarge);
                }
            }
            Request::ChartMask {
                area,
                cell_deg,
                options,
            } => {
                dhruva_plugin_protocol::check_mask_request(area, *cell_deg, options)?;
            }
            _ => {}
        }
        let svc = self
            .shared
            .charts
            .clone()
            .ok_or_else(|| HostError::Unavailable("no charts are available".into()))?;
        let p = self.plugs.get(id).ok_or(HostError::NotAllowed)?;
        let outbox = self.slots[si(kind)]
            .conn
            .as_ref()
            .map(|c| c.outbox.clone())
            .ok_or_else(|| HostError::Unavailable("not available".into()))?;
        let (epoch, want) = (p.epoch.clone(), p.epoch.load(Ordering::SeqCst));
        self.shared.chart_pool.submit(
            id,
            Box::new(move || {
                if epoch.load(Ordering::SeqCst) != want {
                    return;
                }
                let result = catch_unwind(AssertUnwindSafe(|| match request {
                    Request::ChartCheck { segments, options } => svc
                        .check_segments(&segments, &options)
                        .map(Reply::ChartResults),
                    Request::ChartMask {
                        area,
                        cell_deg,
                        options,
                    } => svc
                        .safety_mask(&area, cell_deg, &options)
                        .map(Reply::ChartGrid),
                    _ => Ok(Reply::ChartDepth(svc.safety_depth_m())),
                }))
                .unwrap_or_else(|_| Err(HostError::Failed("the chart check failed".into())));
                if epoch.load(Ordering::SeqCst) != want {
                    return;
                }
                if outbox.push(ToHost::Reply { req, result }).is_err() {
                    let _ = outbox.push(ToHost::Reply {
                        req,
                        result: Err(HostError::Busy),
                    });
                }
            }),
        )
    }

    /// A field request: checked here (permission, rate), done by the file
    /// workers, which answer into the host's outbox. Parts of a field and
    /// of a read are not held to the 100 requests a second (a field of
    /// 16 MB is 16 parts); the file pool's bounds hold them (1 running and
    /// 8 waiting for each plugin, then `Busy`).
    fn queue_fields(
        &mut self,
        kind: HostKind,
        id: &str,
        req: ReqId,
        request: Request,
        now: Duration,
    ) -> Result<(), HostError> {
        if !matches!(
            request,
            Request::FieldPart(_)
                | Request::FieldCommit { .. }
                | Request::FieldAbort { .. }
                | Request::FieldsRead { .. }
        ) {
            self.rate_ok(id, now)?;
        }
        let p = self.plugs.get(id).ok_or(HostError::NotAllowed)?;
        let outbox = self.slots[si(kind)]
            .conn
            .as_ref()
            .map(|c| c.outbox.clone())
            .ok_or_else(|| HostError::Unavailable("not available".into()))?;
        // Her own fields need no permission; other plugins' fields need
        // `fields-read`, checked now (a revoke takes effect on the next
        // request).
        let may_read_others = self.may(id, Permission::FieldsRead).is_ok();
        let (shared, plugin) = (self.shared.clone(), id.to_string());
        let fields = self.shared.fields.clone();
        let (inbox_shared, fields_after) = (self.shared.clone(), self.shared.fields.clone());
        let (epoch, want) = (p.epoch.clone(), p.epoch.load(Ordering::SeqCst));
        let work: FileWork = Box::new(move || {
            file_hook(&shared, &plugin, "fields", None);
            run_fields(&fields, &plugin, may_read_others, request)
        });
        self.shared.file_pool.submit(
            id,
            Box::new(move || {
                if epoch.load(Ordering::SeqCst) != want {
                    return;
                }
                let result = catch_unwind(AssertUnwindSafe(work))
                    .unwrap_or_else(|_| Err(HostError::Failed("the field call failed".into())));
                if epoch.load(Ordering::SeqCst) == want
                    && outbox.push(ToHost::Reply { req, result }).is_err()
                {
                    let _ = outbox.push(ToHost::Reply {
                        req,
                        result: Err(HostError::Busy),
                    });
                }
                // A replace, a remove or an eviction tells the readers: the
                // supervisor delivers it (never waits). Also when the run has
                // stopped meanwhile: the change is made.
                if fields_after.has_notices() {
                    inbox_shared.inbox.push_ctl(Cmd::FieldNotices);
                }
            }),
        )
    }

    /// A plugin's own file call, or a read of a picked file: handed to the
    /// file pool, which answers into the host's outbox. Refused here when it
    /// cannot be served at all.
    fn queue_files(
        &mut self,
        kind: HostKind,
        id: &str,
        req: ReqId,
        request: Request,
    ) -> Result<(), HostError> {
        let p = self.plugs.get(id).ok_or(HostError::NotAllowed)?;
        let (shared0, plugin0) = (self.shared.clone(), id.to_string());
        let outbox = self.slots[si(kind)]
            .conn
            .as_ref()
            .map(|c| c.outbox.clone())
            .ok_or_else(|| HostError::Unavailable("not available".into()))?;
        let work: FileWork = match request {
            Request::PickedRead { pick, offset, len } => {
                // The person's permission may have been taken back since the
                // file was picked.
                self.may(id, Permission::Files)?;
                let file = p
                    .picked
                    .get(&pick)
                    .cloned()
                    .ok_or_else(|| HostError::InvalidInput("no such picked file".into()))?;
                Box::new(move || {
                    file_hook(&shared0, &plugin0, "picked-read", None);
                    read_picked(&file, offset, len)
                })
            }
            Request::Storage(op) => {
                // No storage at all with a quota of 0.
                if p.info.storage_bytes == 0 {
                    return Err(HostError::NotAllowed);
                }
                let folder = p.folder.clone().ok_or_else(|| {
                    HostError::Unavailable("the plugin's storage is not open".into())
                })?;
                for name in storage_names(&op) {
                    storage::check_name(name).map_err(|m| HostError::InvalidInput(m.into()))?;
                }
                let what = storage_op_name(&op);
                Box::new(move || {
                    file_hook(&shared0, &plugin0, what, Some(&folder));
                    run_storage(&folder, op, &shared0)
                })
            }
            _ => return Err(HostError::Failed("not handled here".into())),
        };
        let (epoch, want) = (p.epoch.clone(), p.epoch.load(Ordering::SeqCst));
        self.shared.file_pool.submit(
            id,
            Box::new(move || {
                // An earlier run's call that had not started never does.
                if epoch.load(Ordering::SeqCst) != want {
                    return;
                }
                let result = catch_unwind(AssertUnwindSafe(work))
                    .unwrap_or_else(|_| Err(HostError::Failed("the file call failed".into())));
                // A plugin that was stopped, reloaded or removed meanwhile is
                // not answered: the answer would reach what runs under its
                // name now (or nothing).
                if epoch.load(Ordering::SeqCst) != want {
                    return;
                }
                if outbox.push(ToHost::Reply { req, result }).is_err() {
                    let _ = outbox.push(ToHost::Reply {
                        req,
                        result: Err(HostError::Busy),
                    });
                }
            }),
        )
    }

    /// A plugin's fields, layers and buttons came or went: the app reads
    /// them all again.
    fn shown_changed(&mut self, id: &str) {
        // The buttons are told once, below.
        self.shared.fields.take_buttons_changed();
        self.deliver_field_notices();
        self.fields_gate.mark();
        self.buttons_changed(self.shared.buttons.touch(self.now()));
        // What is on the chart, not only what is offered: a stopped plugin
        // offers nothing, and its layers are still drawn.
        let layers = self.shared.layers.list();
        for (_, layer, _) in layers.into_iter().filter(|(p, _, _)| p == id) {
            self.emit(PluginEvent::LayerChanged {
                id: id.to_string(),
                layer,
            });
        }
    }

    /// `fields.show`. From a job a person started it also switches the
    /// plugin on again.
    fn show_fields(&mut self, id: &str, list: &[FieldShow]) -> Result<Reply, HostError> {
        let list: Vec<_> = list
            .iter()
            .map(|s| (s.field.clone(), s.look.into()))
            .collect();
        let may_read_others = self.may(id, Permission::FieldsRead).is_ok();
        self.shared.fields.show(id, &list, may_read_others)?;
        self.deliver_field_notices();
        let job = self.plugs.get(id).and_then(|p| p.job);
        if let Some(job) = job {
            // The app is told when the job ends, at the latest.
            self.shared
                .jobs
                .showed(id, job, !list.is_empty(), self.now());
        }
        // One that goes with its panel has no switch to turn on.
        if job.is_some()
            && !self.shared.fields.goes_with_panel(id)
            && self.shared.fields.is_hidden(id)
            && self.store.set_shown(id, true).is_ok()
        {
            self.shared.fields.set_hidden(id, false);
            self.shown_changed(id);
        }
        Ok(Reply::Done)
    }

    fn buttons_changed(&self, tell: bool) {
        if tell {
            self.emit(PluginEvent::ChartButtonsChanged);
        }
    }

    /// A value in a cell of a row or a chart button: its numbers and times,
    /// and that the plugin may read the fields it names. An id of no field is
    /// allowed (it may have just gone).
    fn check_cell(&self, id: &str, cell: &dhruva_plugin_protocol::Cell) -> Result<(), HostError> {
        use dhruva_plugin_protocol::{cell_time, cell_values};
        cell_values(cell, "cell")
            .and_then(|()| cell_time(cell, "cell time"))
            .map_err(HostError::InvalidInput)?;
        let dhruva_plugin_protocol::Cell::FieldHere(fields) = cell else {
            return Ok(());
        };
        if fields.len() > dhruva_plugin_protocol::MAX_FIELD_HERE_IDS {
            return Err(HostError::TooLarge);
        }
        let foreign = fields.iter().any(|f| {
            self.shared
                .fields
                .publisher_of(f)
                .is_some_and(|publisher| publisher != id)
        });
        if foreign && self.may(id, Permission::FieldsRead).is_err() {
            return Err(HostError::InvalidInput(
                "a field this plugin may not read".into(),
            ));
        }
        Ok(())
    }

    /// Every `rows` node of a tree: its ids, and the values in its cells.
    fn check_rows(&self, id: &str, root: &dhruva_plugin_protocol::UiNode) -> Result<(), HostError> {
        let mut todo = vec![root];
        while let Some(n) = todo.pop() {
            if let dhruva_plugin_protocol::UiKind::Rows { rows, .. } = &n.kind {
                if rows.len() > dhruva_plugin_protocol::MAX_UI_ROWS {
                    return Err(HostError::TooLarge);
                }
                let mut ids = std::collections::HashSet::new();
                for row in rows {
                    dhruva_plugin_protocol::check_id(&row.id, "row")
                        .map_err(HostError::InvalidInput)?;
                    if !ids.insert(row.id.as_str()) {
                        return Err(HostError::InvalidInput("two rows have the same id".into()));
                    }
                    if row.detail.len() > dhruva_plugin_protocol::MAX_ROW_CELLS {
                        return Err(HostError::TooLarge);
                    }
                    for cell in row.detail.iter().chain(&row.value) {
                        self.check_cell(id, cell)?;
                    }
                }
            }
            todo.extend(n.children.iter());
        }
        Ok(())
    }

    fn panel_offered(&self, id: &str, panel: &str) -> Result<(), HostError> {
        let offered = self
            .plugs
            .get(id)
            .and_then(|p| p.offers.as_ref())
            .is_some_and(|o| o.panels.iter().any(|x| x.id == panel));
        if offered {
            Ok(())
        } else {
            Err(HostError::InvalidInput("that panel was not offered".into()))
        }
    }

    /// A panel too deep or too big is refused with a strike and the previous
    /// one stays. Other refusals are errors only.
    fn panel_done(
        &mut self,
        id: &str,
        panel: String,
        r: Result<bool, super::panels::PanelError>,
        now: Duration,
    ) -> Result<Reply, HostError> {
        match r {
            Ok(tell_now) => {
                // The newest tree says what this panel does to the chart.
                if let Some((goes, mine)) = self.shared.panels.root_hints(id, &panel) {
                    if self.shared.fields.set_panel_hints(id, &panel, goes, mine) {
                        self.shown_changed(id);
                    } else {
                        self.deliver_field_notices();
                    }
                }
                if tell_now {
                    self.emit(PluginEvent::PanelChanged {
                        id: id.to_string(),
                        panel,
                    });
                }
                Ok(Reply::Done)
            }
            Err(e) => {
                if e.is_strike() {
                    eprintln!("dhruva: plugin {id}: panel {panel:?} refused: {}", e.text());
                    self.strike_for(id, now, &format!("its panels were {} 3 times", e.text()));
                }
                Err(HostError::InvalidInput(e.text().into()))
            }
        }
    }

    /// Hand a navigation read to the nav thread, which answers into the
    /// host's outbox.
    fn queue_nav(
        &self,
        kind: HostKind,
        id: &str,
        req: Option<ReqId>,
        request: Request,
        position: bool,
    ) -> Result<(), HostError> {
        let unavailable = || HostError::Unavailable("not available".into());
        let (Some(tx), Some(req), Some(p)) = (&self.nav, req, self.plugs.get(id)) else {
            return Err(unavailable());
        };
        let Some(conn) = self.slots[si(kind)].conn.as_ref() else {
            return Err(unavailable());
        };
        // At most a few reads of one plugin wait or run; the rest are told
        // "busy" at once. (Not a strike: it is the plugin's turn to wait.)
        if p.nav_inflight.fetch_add(1, Ordering::AcqRel) >= NAV_PER_PLUGIN {
            p.nav_inflight.fetch_sub(1, Ordering::AcqRel);
            return Err(HostError::Busy);
        }
        let snap = lock(&self.shared.snapshot).clone();
        let job = NavJob {
            plugin: id.to_string(),
            outbox: conn.outbox.clone(),
            req,
            request,
            view: NavView {
                follow: snap.follow.clone(),
                active_id: snap.active_id.clone(),
                position,
            },
            queued: Instant::now(),
            inflight: p.nav_inflight.clone(),
        };
        tx.try_send(job).map_err(|_| {
            p.nav_inflight.fetch_sub(1, Ordering::AcqRel);
            HostError::Busy
        })
    }
}

/// Answers navigation reads, one at a time, into the host's outbox. Each
/// plugin has its own line and the lines take turns, so one plugin's slow
/// reads delay the others by one read at most. A read that waited over
/// [`NAV_QUEUE_AGE`] is answered "busy" without being run. Ends when the
/// supervisor is gone and the lines are empty.
fn nav_thread(nav: Arc<dyn NavSource>, rx: Receiver<NavJob>) {
    let mut lines: Vec<(String, VecDeque<NavJob>)> = Vec::new();
    // The plugin served last.
    let mut last = String::new();
    loop {
        if lines.is_empty() {
            match rx.recv() {
                Ok(job) => add_nav_job(&mut lines, job),
                Err(_) => return,
            }
        }
        while let Ok(job) = rx.try_recv() {
            add_nav_job(&mut lines, job);
        }
        // The next plugin after the one served last (lines stay in the
        // order their first read came).
        let at = lines
            .iter()
            .position(|(id, _)| *id == last)
            .map_or(0, |i| (i + 1) % lines.len());
        let Some(job) = lines[at].1.pop_front() else {
            lines.remove(at);
            continue;
        };
        last = lines[at].0.clone();
        if lines[at].1.is_empty() {
            lines.remove(at);
        }
        let NavJob {
            outbox,
            req,
            request,
            view,
            queued,
            inflight,
            ..
        } = job;
        let result = if queued.elapsed() > NAV_QUEUE_AGE {
            Err(HostError::Busy)
        } else {
            match catch_unwind(AssertUnwindSafe(|| {
                services::serve_nav(&request, nav.as_ref(), &view)
            })) {
                Ok(r) => r,
                Err(_) => Err(HostError::Failed("the read failed".into())),
            }
        };
        // A full or closed outbox: the host is gone or not reading; the
        // plugin's wait ends with it.
        let _ = outbox.push(ToHost::Reply { req, result });
        inflight.fetch_sub(1, Ordering::AcqRel);
    }
}

fn add_nav_job(lines: &mut Vec<(String, VecDeque<NavJob>)>, job: NavJob) {
    match lines.iter_mut().find(|(id, _)| *id == job.plugin) {
        Some((_, q)) => q.push_back(job),
        None => lines.push((job.plugin.clone(), VecDeque::from([job]))),
    }
}

/// What a file task computes; it runs on a file worker.
type FileWork = Box<dyn FnOnce() -> Result<Reply, HostError> + Send>;

/// A request the file workers answer: a storage call, a read of a picked
/// file or a field call. If it cannot be served, it is refused, not left
/// waiting.
fn is_file_request(r: &Request) -> bool {
    matches!(r, Request::Storage(_) | Request::PickedRead { .. })
        || is_field_request(r)
        || is_chart_request(r)
}

fn is_chart_request(r: &Request) -> bool {
    matches!(
        r,
        Request::ChartCheck { .. } | Request::ChartMask { .. } | Request::ChartSafetyDepth
    )
}

fn is_field_request(r: &Request) -> bool {
    matches!(
        r,
        Request::FieldPart(_)
            | Request::FieldCommit { .. }
            | Request::FieldAbort { .. }
            | Request::FieldsList
            | Request::FieldsRead { .. }
            | Request::FieldsSample { .. }
            | Request::FieldRemove(_)
            | Request::FieldRemoveDataset(_)
    )
}

/// One field call, on a file worker.
fn run_fields(
    fields: &super::fields::FieldStore,
    plugin: &str,
    may_read_others: bool,
    request: Request,
) -> Result<Reply, HostError> {
    match request {
        Request::FieldPart(part) => fields.upload_part(plugin, part).map(|()| Reply::Done),
        Request::FieldAbort { upload } => {
            fields.abort_upload(plugin, upload);
            Ok(Reply::Done)
        }
        Request::FieldCommit { upload, parts } => fields
            .upload_commit(plugin, upload, parts)
            .map(Reply::FieldId),
        Request::FieldsList => Ok(Reply::Fields(fields.list(plugin, may_read_others))),
        Request::FieldsRead {
            id,
            area,
            from_ms,
            to_ms,
            part,
            generation,
        } => fields
            .read_grid_part(
                plugin,
                may_read_others,
                &id,
                area,
                from_ms,
                to_ms,
                part,
                generation,
            )
            .map(Reply::GridPart),
        Request::FieldsSample {
            ids,
            points,
            time_ms,
        } => {
            let points: Vec<(f64, f64)> = points.iter().map(|p| (p.lat_deg, p.lon_deg)).collect();
            let rows = fields.sample_for(plugin, may_read_others, &ids, &points, time_ms)?;
            Ok(Reply::Samples(
                rows.iter().map(|r| SampleValues(floats_to_le(r))).collect(),
            ))
        }
        Request::FieldRemove(id) => fields.remove(plugin, &id).map(|()| Reply::Done),
        Request::FieldRemoveDataset(d) => fields.remove_dataset(plugin, &d).map(|()| Reply::Done),
        _ => Err(HostError::Failed("not a field call".into())),
    }
}

/// The test hook of the file workers (nothing in a build without it).
fn file_hook(shared: &Shared, plugin: &str, what: &str, folder: Option<&Folder>) {
    #[cfg(feature = "test-hooks")]
    if let Some(h) = &shared.storage_hook {
        h(plugin, what, folder);
    }
    #[cfg(not(feature = "test-hooks"))]
    let _ = (shared, plugin, what, folder);
}

fn storage_op_name(op: &StorageOp) -> &'static str {
    match op {
        StorageOp::Read { .. } => "read",
        StorageOp::Write { .. } => "write",
        StorageOp::SetSize { .. } => "set-size",
        StorageOp::Size { .. } => "size",
        StorageOp::List => "list",
        StorageOp::Remove { .. } => "remove",
        StorageOp::Rename { .. } => "rename",
    }
}

/// The names a storage call carries.
fn storage_names(op: &StorageOp) -> Vec<&str> {
    match op {
        StorageOp::Read { name, .. }
        | StorageOp::Write { name, .. }
        | StorageOp::SetSize { name, .. }
        | StorageOp::Size { name }
        | StorageOp::Remove { name } => vec![name],
        StorageOp::Rename { from, to } => vec![from, to],
        StorageOp::List => vec![],
    }
}

/// "No room": a write that would pass the quota and a full disk look the
/// same to a plugin (it can do nothing about which).
fn no_room() -> HostError {
    HostError::NoRoom
}

/// One storage call on the plugin's folder. Writes and growth are refused
/// while the disk is nearly full (the supervisor looks at the free space
/// once a second; this is the check in between).
fn run_storage(f: &Folder, op: StorageOp, shared: &Shared) -> Result<Reply, HostError> {
    let low = || shared.disk_low.load(Ordering::SeqCst);
    let room = |r: Result<(), HostError>| {
        r.map_err(|e| match e {
            HostError::TooLarge => no_room(),
            e => e,
        })
    };
    match op {
        StorageOp::Read { name, offset, len } => f
            .read(&name, offset, len.min(MAX_FILE_PART_BYTES as u32))
            .map(Reply::Bytes),
        StorageOp::Write { name, offset, data } => {
            if low() {
                return Err(no_room());
            }
            room(f.write(&name, offset, &data)).map(|()| Reply::Done)
        }
        StorageOp::SetSize { name, size_bytes } => {
            // A cut gives room back: it is allowed on a full disk.
            if low() && f.size(&name).is_none_or(|now| size_bytes > now) {
                return Err(no_room());
            }
            room(f.set_size(&name, size_bytes)).map(|()| Reply::Done)
        }
        StorageOp::Size { name } => Ok(Reply::Size(f.size(&name))),
        StorageOp::List => Ok(Reply::Stored(
            f.list()
                .into_iter()
                .map(|(name, size_bytes)| StoredFile { name, size_bytes })
                .collect(),
        )),
        StorageOp::Remove { name } => f.remove(&name).map(|()| Reply::Done),
        StorageOp::Rename { from, to } => room(f.rename(&from, &to)).map(|()| Reply::Done),
    }
}

/// Up to one part of a picked file from `offset` (fewer at the end).
fn read_picked(file: &std::fs::File, offset: u64, len: u32) -> Result<Reply, HostError> {
    use std::os::unix::fs::FileExt;
    let size = file
        .metadata()
        .map_err(|e| HostError::Failed(format!("cannot read the file: {e}")))?
        .len();
    let want = u64::from(len)
        .min(MAX_FILE_PART_BYTES as u64)
        .min(size.saturating_sub(offset));
    let mut buf = vec![0u8; usize::try_from(want).unwrap_or(0)];
    let mut got = 0;
    while got < buf.len() {
        match file.read_at(&mut buf[got..], offset + got as u64) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(HostError::Failed(format!("cannot read the file: {e}"))),
        }
    }
    buf.truncate(got);
    Ok(Reply::Bytes(buf))
}

/// Measures data folders, one at a time.
fn scan_thread(rx: Receiver<ScanJob>, shared: &Shared) {
    while let Ok(job) = rx.recv() {
        let scan = services::scan_folder(&job.dir, SCAN_MAX_ENTRIES, SCAN_MAX_DEPTH);
        job.cell.finish(scan, job.limit_bytes);
        // The supervisor looks at what the scan found now, not at its next
        // timer.
        shared.inbox.wake();
    }
}

/// Bytes a program may still write on the file system that holds `path`.
fn free_bytes(path: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c` is a NUL-terminated path, and `st` is written by the call.
    let st = unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut st) != 0 {
            return None;
        }
        st
    };
    Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

/// Read frames into the inbox until the connection ends. False if the inbox
/// was closed.
fn read_host_frames(stream: &UnixStream, inbox: &Inbox, kind: HostKind, conn_gen: u64) -> bool {
    loop {
        match read_frame_no_fds_measured::<FromHost>(stream, MSG_COST_MAX) {
            Ok((msg, cost)) => {
                let input = HostInput::Msg {
                    kind,
                    conn_gen,
                    msg: Box::new(msg),
                    cost,
                };
                if !inbox.push_host(input) {
                    return false;
                }
            }
            Err(FrameError::Io(_) | FrameError::Truncated) => return true,
            Err(e) => {
                let text = e.to_string();
                return inbox.push_host(HostInput::Bad {
                    kind,
                    conn_gen,
                    text,
                });
            }
        }
    }
}

/// Reads frames from one host until the connection ends, then asks the
/// launcher why it ended. A thread per connection: it is the only one that
/// ever waits on the host's socket for reading.
fn reader_loop(
    stream: UnixStream,
    shared: Arc<Shared>,
    launcher: Arc<dyn HostLauncher>,
    kind: HostKind,
    conn_gen: u64,
) {
    if !read_host_frames(&stream, &shared.inbox, kind, conn_gen) {
        return;
    }
    let reason = launcher.exit_reason(kind);
    shared.inbox.push_host(HostInput::Gone {
        kind,
        conn_gen,
        reason,
    });
}

fn too_much_in_drafts() -> HostError {
    HostError::InvalidInput(format!(
        "too much waiting in drafts ({} MiB at most); wait for a person to answer",
        crate::drafts::MAX_BYTES_PER_SOURCE >> 20
    ))
}

fn too_many_drafts() -> HostError {
    HostError::InvalidInput(format!(
        "too many drafts waiting ({} at most); wait for a person to answer",
        crate::drafts::MAX_PER_SOURCE
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn backoff_is_1_5_30_then_300() {
        let mut b = Backoff::new();
        let got: Vec<_> = (0..7).map(|i| b.on_death(s(i))).collect();
        assert_eq!(got, [s(1), s(5), s(30), s(300), s(300), s(300), s(300)]);
    }

    #[test]
    fn a_quiet_hour_resets_the_backoff() {
        let mut b = Backoff::new();
        assert_eq!(b.on_death(s(0)), s(1));
        assert_eq!(b.on_death(s(2)), s(5));
        assert_eq!(b.on_death(s(10)), s(30));
        // Just under an hour since the last death: no reset.
        assert_eq!(b.on_death(s(10 + 3599)), s(300));
        // An hour with no death: back to the start.
        assert_eq!(b.on_death(s(10 + 3599 + 3600)), s(1));
        assert_eq!(b.on_death(s(10 + 3599 + 3600 + 1)), s(5));
    }

    fn msg(cost: usize) -> HostInput {
        HostInput::Msg {
            kind: HostKind::Gpl,
            conn_gen: 1,
            msg: Box::new(FromHost::Pong { n: 1 }),
            cost,
        }
    }

    #[test]
    fn inbox_holds_at_most_its_bytes_and_the_reader_waits() {
        let inbox = Arc::new(Inbox::new());
        // Two messages of a quarter of the cap fit; a third that would go
        // over waits until one is taken.
        let q = INBOX_HOST_BYTES / 4 * 3;
        assert!(inbox.push_host(msg(q)));
        let done = Arc::new(AtomicBool::new(false));
        let (i2, d2) = (inbox.clone(), done.clone());
        let t = std::thread::spawn(move || {
            assert!(i2.push_host(msg(q)));
            d2.store(true, Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(!done.load(Ordering::SeqCst), "the reader must wait");
        assert!(matches!(inbox.next(Duration::from_secs(1)), Next::Host(_)));
        // Its bytes are freed when the supervisor asks for the next message.
        assert!(matches!(inbox.next(Duration::from_secs(2)), Next::Host(_)));
        t.join().unwrap();
        assert!(done.load(Ordering::SeqCst));
    }

    /// A `SetLayer` of 200,000 empty polylines: about 1.6 MB on the wire, and
    /// 200,000 `Feature`s (tens of MB) once decoded.
    fn empty_polyline_frame() -> Vec<u8> {
        use dhruva_plugin_protocol::{
            ColourRole, Feature, Geometry, LayerData, LineStyle, PluginId, ReqId, Request,
            write_frame,
        };
        let features = (0..200_000)
            .map(|_| Feature {
                id: None,
                details: None,
                role: ColourRole::Primary,
                geometry: Geometry::Polyline {
                    points: vec![],
                    width_mm: 0.3,
                    style: LineStyle::Solid,
                    label: None,
                },
            })
            .collect();
        let m = FromHost::Request {
            plugin: PluginId("org.a".into()),
            req: ReqId(1),
            request: Request::SetLayer(LayerData {
                times: Vec::new(),
                layer: "ring".into(),
                features,
            }),
        };
        let mut v = Vec::new();
        write_frame(&mut v, &m).unwrap();
        v
    }

    /// Memory a queued message really uses: its features at their size in
    /// memory, plus its wire size (strings).
    fn real_bytes(h: &HostInput) -> usize {
        use dhruva_plugin_protocol::{Feature, Request};
        match h {
            HostInput::Msg { msg, .. } => match &**msg {
                FromHost::Request {
                    request: Request::SetLayer(d),
                    ..
                } => d.features.len() * std::mem::size_of::<Feature>() + (2 << 20),
                _ => 0,
            },
            _ => 0,
        }
    }

    #[test]
    fn a_flood_of_empty_polyline_layers_cannot_fill_the_inbox_past_its_cap() {
        use std::io::Write;
        let inbox = Arc::new(Inbox::new());
        let (host_end, engine_end) = UnixStream::pair().unwrap();
        let frame = empty_polyline_frame();
        let writer = std::thread::spawn(move || {
            let mut w = host_end;
            for _ in 0..20 {
                if w.write_all(&frame).is_err() {
                    return;
                }
            }
        });
        let reader = {
            let inbox = inbox.clone();
            std::thread::spawn(move || {
                read_host_frames(&engine_end, &inbox, HostKind::Gpl, 1);
            })
        };
        // Nobody takes messages out: the reader fills the inbox and waits.
        // (Decoding one frame takes a while in a debug build, so "nothing new
        // for 2 s" is the sign that the reader is waiting.)
        let mut last = (usize::MAX, std::time::Instant::now());
        for _ in 0..400 {
            std::thread::sleep(Duration::from_millis(50));
            let n = lock(&inbox.q).host.len();
            if n != last.0 {
                last = (n, std::time::Instant::now());
            } else if n > 0 && last.1.elapsed() > Duration::from_secs(2) {
                break;
            }
        }
        let (real, largest) = {
            let q = lock(&inbox.q);
            (
                q.host.iter().map(real_bytes).sum::<usize>(),
                q.host.iter().map(real_bytes).max().unwrap_or(0),
            )
        };
        inbox.close();
        let _ = reader.join();
        let _ = writer.join();
        // The cap is on real memory: at most the cap, or one message alone.
        assert!(
            real <= INBOX_HOST_BYTES.max(largest),
            "the inbox holds {} messages, {} MiB decoded (cap {} MiB)",
            lock(&inbox.q).host.len(),
            real >> 20,
            INBOX_HOST_BYTES >> 20
        );
    }

    #[test]
    fn a_message_over_the_cost_cap_is_refused_while_decoding_and_never_queued() {
        use std::io::Write;
        let inbox = Inbox::new();
        let (mut host_end, engine_end) = UnixStream::pair().unwrap();
        let frame = empty_polyline_frame();
        let writer = std::thread::spawn(move || {
            let _ = host_end.write_all(&frame);
        });
        read_host_frames(&engine_end, &inbox, HostKind::Gpl, 1);
        drop(engine_end);
        let _ = writer.join();
        let q = lock(&inbox.q);
        assert!(
            !q.host.iter().any(|h| matches!(h, HostInput::Msg { .. })),
            "a message over the cap was queued"
        );
        assert!(
            q.host.iter().any(|h| matches!(h, HostInput::Bad { .. })),
            "the host is told it sent a bad message"
        );
        assert_eq!(q.host_bytes, 0);
    }

    #[test]
    fn a_message_whose_strings_would_double_its_cost_is_refused() {
        use dhruva_plugin_protocol::{PluginId, write_frame};
        use std::io::Write;
        // One 3.5 MiB string: the body is under the 4 MiB cap and nothing is
        // charged for it, but the decoder copies it out of the body, so the
        // decode peak is twice the body.
        let m = FromHost::LoadFailed {
            plugin: PluginId("org.a".into()),
            text: "x".repeat(3_500_000),
        };
        let mut frame = Vec::new();
        write_frame(&mut frame, &m).unwrap();
        let inbox = Inbox::new();
        let (mut host_end, engine_end) = UnixStream::pair().unwrap();
        let writer = std::thread::spawn(move || {
            let _ = host_end.write_all(&frame);
        });
        read_host_frames(&engine_end, &inbox, HostKind::Gpl, 1);
        drop(engine_end);
        let _ = writer.join();
        let q = lock(&inbox.q);
        assert!(
            !q.host.iter().any(|h| matches!(h, HostInput::Msg { .. })),
            "a message that doubles its cost was queued"
        );
        assert!(q.host.iter().any(|h| matches!(h, HostInput::Bad { .. })));
    }

    #[test]
    fn the_message_being_handled_still_counts_against_the_inbox() {
        let inbox = Arc::new(Inbox::new());
        let big = INBOX_HOST_BYTES / 4 * 3;
        assert!(inbox.push_host(msg(big)));
        // The supervisor takes it and is busy with it.
        assert!(matches!(inbox.next(Duration::from_secs(1)), Next::Host(_)));
        let done = Arc::new(AtomicBool::new(false));
        let (i2, d2) = (inbox.clone(), done.clone());
        let t = std::thread::spawn(move || {
            assert!(i2.push_host(msg(big)));
            d2.store(true, Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            !done.load(Ordering::SeqCst),
            "the reader filled the inbox while the supervisor held a message"
        );
        // Done with the first: asking for the next frees its bytes.
        assert!(matches!(inbox.next(Duration::from_secs(2)), Next::Host(_)));
        t.join().unwrap();
        assert!(done.load(Ordering::SeqCst));
    }
}
