// SPDX-License-Identifier: Apache-2.0 OR MIT
//! What the host keeps per plugin and for the whole connection: the shared
//! state that threads use to talk to each other, the pause-aware clock, the
//! memory limiter and the data a Wasmtime `Store` holds.

use dhruva_plugin_protocol::{FromHost, PluginId, Reply, ReqId};
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wasmtime::ResourceLimiter;
use wasmtime::component::ResourceTable;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

/// A plugin that was told to cancel its job gets this long to stop.
pub const CANCEL_GRACE: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------- the clock

/// Time as plugins' deadlines see it: monotonic, minus the time the engine
/// said the app was paused (`Pause`..`Resume`). A frozen process (Android in
/// the background) must not wake up to a missed deadline.
pub struct Clock {
    base: Instant,
    inner: Mutex<ClockInner>,
}

#[derive(Default)]
struct ClockInner {
    paused_total: Duration,
    paused_since: Option<Instant>,
}

impl Clock {
    pub fn new() -> Clock {
        Clock {
            base: Instant::now(),
            inner: Mutex::new(ClockInner::default()),
        }
    }

    /// Elapsed time since the host started, not counting paused time.
    pub fn now(&self) -> Duration {
        let g = lock(&self.inner);
        let real = Instant::now();
        let paused_now = g
            .paused_since
            .map_or(Duration::ZERO, |s| real.duration_since(s));
        real.duration_since(self.base)
            .saturating_sub(g.paused_total + paused_now)
    }

    pub fn pause(&self) {
        let mut g = lock(&self.inner);
        if g.paused_since.is_none() {
            g.paused_since = Some(Instant::now());
        }
    }

    pub fn resume(&self) {
        let mut g = lock(&self.inner);
        if let Some(s) = g.paused_since.take() {
            g.paused_total += s.elapsed();
        }
    }
}

/// A poisoned lock means another thread panicked; the data is still ours to
/// use (the host must go on serving the other plugins).
pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- the outbox

/// What the writer thread takes.
pub enum Out {
    Msg(Box<FromHost>),
    Stop,
}

/// The way to the writer thread. Bounded: a stalled engine slows the senders
/// instead of growing memory.
#[derive(Clone)]
pub struct Outbox {
    tx: SyncSender<Out>,
}

pub const OUTBOX_CAPACITY: usize = 256;

impl Outbox {
    pub fn new() -> (Outbox, Receiver<Out>) {
        let (tx, rx) = sync_channel(OUTBOX_CAPACITY);
        (Outbox { tx }, rx)
    }

    /// False when the writer is gone.
    pub fn send(&self, m: FromHost) -> bool {
        self.tx.send(Out::Msg(Box::new(m))).is_ok()
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Out::Stop);
    }
}

// ---------------------------------------------------------------- requests in flight

/// The engine's answer to a request, and the file handle that came with it.
pub struct Answer {
    pub result: Result<Reply, dhruva_plugin_protocol::HostError>,
    pub file: Option<OwnedFd>,
}

/// State shared by every thread of one host.
pub struct HostShared {
    pub out: Outbox,
    pub closing: AtomicBool,
    pub clock: Clock,
    pending: Mutex<HashMap<u64, SyncSender<Answer>>>,
    next_req: AtomicU64,
}

impl HostShared {
    pub fn new(out: Outbox) -> HostShared {
        HostShared {
            out,
            closing: AtomicBool::new(false),
            clock: Clock::new(),
            pending: Mutex::new(HashMap::new()),
            next_req: AtomicU64::new(1),
        }
    }

    pub fn is_closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    /// A new request id and the place its answer will arrive.
    pub fn register(&self) -> (ReqId, Receiver<Answer>) {
        let id = self.next_req.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = sync_channel(1);
        lock(&self.pending).insert(id, tx);
        (ReqId(id), rx)
    }

    pub fn forget(&self, req: ReqId) {
        lock(&self.pending).remove(&req.0);
    }

    /// Hand an answer to the worker waiting for it. An unknown id (the
    /// worker gave up) is ignored.
    pub fn complete(&self, req: ReqId, answer: Answer) {
        if let Some(tx) = lock(&self.pending).remove(&req.0) {
            let _ = tx.try_send(answer);
        }
    }

    /// Wake every waiting worker with nothing (they see the host closing).
    pub fn drop_all_waiters(&self) {
        lock(&self.pending).clear();
    }
}

// ---------------------------------------------------------------- per plugin

/// Per-plugin state that threads other than its worker touch (the reader
/// thread: cancel, unload, settings).
pub struct PluginShared {
    pub id: PluginId,
    /// The settings JSON, for `settings.get`.
    settings: Mutex<String>,
    /// Unloaded, or the host is closing: calls must end now.
    dead: AtomicBool,
    job: Mutex<JobCtl>,
}

#[derive(Default)]
struct JobCtl {
    running: Option<u64>,
    /// When (host clock) the running job was told to cancel.
    cancelled_at: Option<Duration>,
    /// A cancel that arrived before its job started running (it had left the
    /// queue but not begun): `(job, when)`.
    early: Option<(u64, Duration)>,
}

impl PluginShared {
    pub fn new(id: PluginId, settings_json: String) -> PluginShared {
        PluginShared {
            id,
            settings: Mutex::new(settings_json),
            dead: AtomicBool::new(false),
            job: Mutex::new(JobCtl::default()),
        }
    }

    pub fn settings(&self) -> String {
        lock(&self.settings).clone()
    }

    pub fn set_settings(&self, json: String) {
        *lock(&self.settings) = json;
    }

    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::SeqCst)
    }

    pub fn kill(&self) {
        self.dead.store(true, Ordering::SeqCst);
    }

    pub fn job_started(&self, job: u64, now: Duration) {
        let mut g = lock(&self.job);
        let early = g.early.take().filter(|(j, _)| *j == job).map(|(_, t)| t);
        g.running = Some(job);
        g.cancelled_at = early.map(|t| t.min(now));
    }

    pub fn job_ended(&self) {
        let mut g = lock(&self.job);
        g.running = None;
        g.cancelled_at = None;
    }

    /// The job `job` is told to stop. If it is not running yet, the cancel is
    /// kept for when it starts.
    pub fn cancel(&self, job: u64, now: Duration) {
        let mut g = lock(&self.job);
        if g.running == Some(job) {
            g.cancelled_at.get_or_insert(now);
        } else {
            g.early = Some((job, now));
        }
    }

    pub fn is_cancelled(&self, job: u64) -> bool {
        let g = lock(&self.job);
        g.running == Some(job) && g.cancelled_at.is_some()
    }

    fn cancel_deadline(&self) -> Option<Duration> {
        lock(&self.job).cancelled_at.map(|t| t + CANCEL_GRACE)
    }
}

// ---------------------------------------------------------------- the store's data

/// Stops a plugin that asks for more memory than its cap, and remembers that
/// it did, so a trap that follows is named "out of memory".
pub struct Limiter {
    inner: wasmtime::StoreLimits,
    pub hit: bool,
}

impl Limiter {
    pub fn new(memory_bytes: u64) -> Limiter {
        let cap = usize::try_from(memory_bytes).unwrap_or(usize::MAX);
        Limiter {
            inner: wasmtime::StoreLimitsBuilder::new()
                .memory_size(cap)
                .table_elements(1_000_000)
                .instances(64)
                .tables(64)
                .memories(16)
                .trap_on_grow_failure(true)
                .build(),
            hit: false,
        }
    }
}

impl ResourceLimiter for Limiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        // With `trap_on_grow_failure` a refusal is an `Err`, not `Ok(false)`.
        let r = self.inner.memory_growing(current, desired, maximum);
        if !matches!(r, Ok(true)) {
            self.hit = true;
        }
        r
    }

    fn memory_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()> {
        self.hit = true;
        self.inner.memory_grow_failed(error)
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        self.inner.table_growing(current, desired, maximum)
    }

    fn table_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()> {
        self.inner.table_grow_failed(error)
    }

    fn instances(&self) -> usize {
        self.inner.instances()
    }

    fn tables(&self) -> usize {
        self.inner.tables()
    }

    fn memories(&self) -> usize {
        self.inner.memories()
    }
}

/// A file the user picked: the handle came over the socket.
pub struct PickedFile {
    pub name: String,
    pub file: std::fs::File,
    pub size_bytes: u64,
}

/// What the current call is allowed.
#[derive(Default, Clone, Copy)]
pub struct CallInfo {
    /// When (host clock) a quick call or init must be done. `None` for jobs.
    pub deadline: Option<Duration>,
    /// The job this call runs, if it is one.
    pub job: Option<u64>,
}

/// The data inside each plugin's `Store`.
pub struct PluginState {
    pub host: Arc<HostShared>,
    pub shared: Arc<PluginShared>,
    pub limiter: Limiter,
    pub call: CallInfo,
    pub wasi: WasiCtx,
    pub table: ResourceTable,
}

impl WasiView for PluginState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl PluginState {
    /// `Err(Interrupt)` when this call must end now: it overran its
    /// deadline, its cancel grace ran out, or the plugin or host is going
    /// away. Checked at every epoch tick and while waiting for the engine.
    pub fn check_alive(&self) -> wasmtime::Result<()> {
        if self.host.is_closing() || self.shared.is_dead() {
            return Err(wasmtime::Trap::Interrupt.into());
        }
        let now = self.host.clock.now();
        if self.call.deadline.is_some_and(|d| now >= d) {
            return Err(wasmtime::Trap::Interrupt.into());
        }
        if self.call.job.is_some() && self.shared.cancel_deadline().is_some_and(|d| now >= d) {
            return Err(wasmtime::Trap::Interrupt.into());
        }
        Ok(())
    }
}
