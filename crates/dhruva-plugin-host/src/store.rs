// SPDX-License-Identifier: Apache-2.0 OR MIT
//! What the host keeps per plugin and for the whole connection: the shared
//! state that threads use to talk to each other, the pause-aware clock, the
//! memory limiter and the data a Wasmtime `Store` holds.

use dhruva_plugin_protocol::{FromHost, PluginId, Reply, ReqId};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wasmtime::ResourceLimiter;
use wasmtime::component::ResourceTable;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

/// A plugin that was told to cancel its job gets this long to stop.
pub const CANCEL_GRACE: Duration = Duration::from_secs(5);

/// The longest a call's deadline stays paused while the plugin waits for a
/// person (the file picker). Past it the call is held to its deadline again,
/// so a picker nobody answers cannot hold a plugin for good.
pub const PERSON_WAIT_MAX: Duration = Duration::from_secs(10 * 60);

// ---------------------------------------------------------------- the clock

/// Time as plugins' deadlines see it: monotonic, minus the time the whole
/// process was frozen (Android in the background). The ticker finds frozen
/// time as a gap between its ticks and credits it here (`add_frozen`), so a
/// plugin wakes up to the time it had left, not to a missed deadline.
pub struct Clock {
    base: Instant,
    frozen_ns: AtomicU64,
}

impl Clock {
    pub fn new() -> Clock {
        Clock {
            base: Instant::now(),
            frozen_ns: AtomicU64::new(0),
        }
    }

    /// Elapsed time since the host started, not counting frozen time.
    pub fn now(&self) -> Duration {
        let frozen = Duration::from_nanos(self.frozen_ns.load(Ordering::SeqCst));
        self.base.elapsed().saturating_sub(frozen)
    }

    pub fn add_frozen(&self, d: Duration) {
        let ns = u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
        self.frozen_ns.fetch_add(ns, Ordering::SeqCst);
    }
}

/// A gap this long between two looks at the clock (a tick, a wait) means the
/// process did not run.
pub const FROZEN_GAP: Duration = Duration::from_millis(500);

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
/// instead of growing memory, but a sender never waits without a way out: it
/// leaves when the host is closing or when its own check says stop.
#[derive(Clone)]
pub struct Outbox {
    tx: SyncSender<Out>,
    closing: Arc<AtomicBool>,
}

pub const OUTBOX_CAPACITY: usize = 256;
/// How often a sender waiting for room looks at its way out.
const FULL_POLL: Duration = Duration::from_millis(10);

impl Outbox {
    pub fn new(closing: Arc<AtomicBool>) -> (Outbox, Receiver<Out>) {
        Outbox::with_capacity(closing, OUTBOX_CAPACITY)
    }

    pub fn with_capacity(closing: Arc<AtomicBool>, n: usize) -> (Outbox, Receiver<Out>) {
        let (tx, rx) = sync_channel(n);
        (Outbox { tx, closing }, rx)
    }

    /// Queue `m`, waiting for room while `check` allows. `Ok(false)`: not
    /// queued (writer gone, or the host is closing); `Err`: `check` said stop.
    pub fn send_while<E>(
        &self,
        m: FromHost,
        mut check: impl FnMut() -> Result<(), E>,
    ) -> Result<bool, E> {
        let mut item = Out::Msg(Box::new(m));
        loop {
            match self.tx.try_send(item) {
                Ok(()) => return Ok(true),
                Err(TrySendError::Disconnected(_)) => return Ok(false),
                Err(TrySendError::Full(back)) => {
                    if self.closing.load(Ordering::SeqCst) {
                        return Ok(false);
                    }
                    check()?;
                    item = back;
                    std::thread::sleep(FULL_POLL);
                }
            }
        }
    }

    /// False when the message was not queued (see `send_while`).
    pub fn send(&self, m: FromHost) -> bool {
        self.send_while::<()>(m, || Ok(())).unwrap_or(false)
    }

    /// Ask the writer to end after what is queued. False if the queue stayed
    /// full for `wait`.
    pub fn stop(&self, wait: Duration) -> bool {
        let end = Instant::now() + wait;
        loop {
            match self.tx.try_send(Out::Stop) {
                Ok(()) => return true,
                Err(TrySendError::Disconnected(_)) => return true,
                Err(TrySendError::Full(_)) => {
                    if Instant::now() >= end {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}

// ---------------------------------------------------------------- requests in flight

/// The engine's answer to a request.
pub struct Answer {
    pub result: Result<Reply, dhruva_plugin_protocol::HostError>,
}

/// State shared by every thread of one host.
pub struct HostShared {
    pub out: Outbox,
    pub closing: Arc<AtomicBool>,
    pub clock: Clock,
    /// Test only: called at the start of the `log` import (see
    /// `HostConfig::import_hook`).
    pub import_hook: Option<crate::TickHook>,
    /// Test only: called before a plugin is compiled (see
    /// `HostConfig::compile_hook`).
    pub compile_hook: Option<crate::TickHook>,
    /// How long past its deadline a call may sit inside host code before the
    /// watchdog gives up on its worker.
    pub stuck_grace: Duration,
    /// The most memory one plugin's store may use (`HostConfig`).
    pub max_plugin_memory_bytes: u64,
    /// The test kit's fakes for the reserved interfaces (see
    /// `HostConfig::unstable`).
    #[cfg(feature = "testkit")]
    pub unstable: Option<crate::testkit::Unstable>,
    pending: Mutex<HashMap<u64, SyncSender<Answer>>>,
    next_req: AtomicU64,
}

impl HostShared {
    pub fn new(
        out: Outbox,
        closing: Arc<AtomicBool>,
        import_hook: Option<crate::TickHook>,
        compile_hook: Option<crate::TickHook>,
        stuck_grace: Duration,
    ) -> HostShared {
        HostShared {
            out,
            closing,
            clock: Clock::new(),
            import_hook,
            compile_hook,
            stuck_grace,
            max_plugin_memory_bytes: crate::MAX_PLUGIN_MEMORY_LINUX,
            #[cfg(feature = "testkit")]
            unstable: None,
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
    /// When (host clock) it was marked dead.
    dead_at: Mutex<Option<Duration>>,
    /// The plugin code that is running now (a call or an init), from when
    /// it started; `None` while the worker only compiles, instantiates or
    /// waits. Only running code can be stuck in host code.
    exec: Mutex<Option<Exec>>,
    job: Mutex<JobCtl>,
    /// The component exports `forecast-guest`, so it may ask for forecasts.
    forecast_guest: AtomicBool,
    /// When a refusal of this plugin's data was last logged.
    pub refusals: crate::caps::RefusalLog,
}

#[derive(Clone, Copy)]
struct Exec {
    started: Duration,
    deadline: Option<Duration>,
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
            dead_at: Mutex::new(None),
            exec: Mutex::new(None),
            job: Mutex::new(JobCtl::default()),
            forecast_guest: AtomicBool::new(false),
            refusals: crate::caps::RefusalLog::default(),
        }
    }

    pub fn set_forecast_guest(&self, yes: bool) {
        self.forecast_guest.store(yes, Ordering::SeqCst);
    }

    pub fn has_forecast_guest(&self) -> bool {
        self.forecast_guest.load(Ordering::SeqCst)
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

    /// Mark it dead (`now` is the host clock).
    pub fn kill(&self, now: Duration) {
        if !self.dead.swap(true, Ordering::SeqCst) {
            *lock(&self.dead_at) = Some(now);
        }
    }

    /// Plugin code starts running (host clock `now`), with its deadline if
    /// it has one.
    pub fn begin_exec(&self, now: Duration, deadline: Option<Duration>) {
        *lock(&self.exec) = Some(Exec {
            started: now,
            deadline,
        });
    }

    /// Takes the running call's deadline away for a wait that is the
    /// person's, not the plugin's (the file picker), putting `limit` after
    /// `now` in its place so the wait still ends. A call without a deadline
    /// (a job) gets none. Returns the deadline taken, for [`Self::resume_exec`].
    pub fn pause_exec(&self, now: Duration, limit: Duration) -> Option<Duration> {
        let mut g = lock(&self.exec);
        let ex = g.as_mut()?;
        let was = ex.deadline?;
        ex.deadline = Some(now + limit);
        Some(was)
    }

    /// Puts back the deadline `pause_exec` took, later by `waited`.
    pub fn resume_exec(&self, was: Option<Duration>, waited: Duration) {
        if let (Some(was), Some(ex)) = (was, lock(&self.exec).as_mut()) {
            ex.deadline = Some(was + waited);
        }
    }

    pub fn end_exec(&self) {
        *lock(&self.exec) = None;
    }

    /// The host-clock time after which a worker running this plugin's code
    /// is stuck in host code, past anything an epoch tick can stop, plus
    /// `grace`: its call deadline, a job's cancel grace, or the unload
    /// (counted from when the code started, if that was later). `None` if
    /// no code is running or nothing is due (a job nobody cancelled).
    pub fn stuck_after(&self, grace: Duration) -> Option<Duration> {
        let ex = (*lock(&self.exec))?;
        let mut due = ex.deadline;
        let mut earlier = |t: Duration| due = Some(due.map_or(t, |d| d.min(t)));
        if let Some(t) = *lock(&self.dead_at) {
            earlier(t.max(ex.started));
        }
        if let Some(t) = self.cancel_deadline() {
            earlier(t);
        }
        due.map(|t| t + grace)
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

/// A file the user picked. The engine holds the open file; the host knows
/// it by the `pick` number the engine gave and asks for its bytes by that
/// number. (The host holds no file handle.)
pub struct PickedFile {
    pub pick: u64,
    pub name: String,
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
    /// The fetches the running job started and has not been given.
    pub(crate) fetches: Vec<crate::linker::StartedFetch>,
    pub next_fetch: u64,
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

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_plugin_protocol::FromHost;

    #[test]
    fn full_outbox_does_not_hold_a_sender_past_its_check() {
        let closing = Arc::new(AtomicBool::new(false));
        let (out, _rx) = Outbox::with_capacity(closing.clone(), 1);
        assert!(out.send(FromHost::Pong { n: 1 }));
        // Full now, and nobody reads. The sender's own check ends the wait.
        // Run it on a thread: a hang must fail the test, not hold the build.
        let (tx, rx) = std::sync::mpsc::channel();
        let out2 = out.clone();
        std::thread::spawn(move || {
            let start = Instant::now();
            let r = out2.send_while(FromHost::Pong { n: 2 }, || {
                if start.elapsed() > Duration::from_millis(100) {
                    Err("deadline")
                } else {
                    Ok(())
                }
            });
            let _ = tx.send((r, start.elapsed()));
        });
        let (r, took) = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("send_while hung on a full outbox past its check");
        assert_eq!(r, Err("deadline"));
        assert!(took < Duration::from_secs(1));
        // And so does the host closing.
        closing.store(true, Ordering::SeqCst);
        assert!(!out.send(FromHost::Pong { n: 3 }));
        assert!(!out.stop(Duration::from_millis(20)));
    }

    #[test]
    fn frozen_time_is_not_counted() {
        let c = Clock::new();
        std::thread::sleep(Duration::from_millis(30));
        let before = c.now();
        c.add_frozen(Duration::from_millis(20));
        assert!(c.now() < before + Duration::from_millis(10));
    }
}
