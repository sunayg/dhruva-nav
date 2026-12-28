// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Plugin host: runs WebAssembly plugins for Dhruva in a separate process.
//!
//! [`run`] serves one engine over a Unix socket until the engine says
//! `Shutdown` or closes it. It is plain library code: no signals, no exit, no
//! process-wide state. Priority (`nice`) and such belong to `main.rs`, so
//! `run` may also be called on a thread inside another process.
//!
//! # Threads
//!
//! - the **calling thread** reads and dispatches messages (the reader);
//! - one **writer** thread sends frames (bounded queue of 256);
//! - one **heartbeat** thread answers `Ping`, so a host whose workers are all
//!   inside plugin code still looks alive;
//! - one **ticker** thread bumps the Wasmtime epoch every `epoch_tick`, and
//!   credits time the process was frozen (a long gap between ticks);
//! - `workers` **worker** threads (8 MiB stack) run plugin code: loads,
//!   events, UI actions, commands and jobs. One call at a time per plugin;
//!   jobs may use all but one worker, which stays free for quick calls.
//!
//! Every thread `run` starts is joined before it returns.
//!
//! # What is shared across `run` calls
//!
//! `wasmtime-wasi` (WASI 0.2, sync API) keeps **one lazily created tokio
//! runtime for the whole process**. Its threads are started on first use,
//! shared by every `run` call (and every plugin) and never stopped, so they
//! outlive `run`. Everything else is per `run`.
//!
//! # Waiting in host code
//!
//! Epoch interruption only fires in wasm code. WASI's own `poll` and
//! `pollable.block` wait in host code, so they are replaced (see
//! `linker.rs`) by versions that wait in 5 ms slices and look at the
//! deadline, unload and shutdown between slices. The host holds no file
//! handle but its socket: a plugin's data folder and the files a person
//! picked for it are read and written by the engine, in parts, on the host's
//! request (see `caps.rs` and the `storage` and `files` interfaces).

mod android;
mod caps;
mod convert;
mod io;
mod linker;
mod netfilter;
mod pool;
mod probe;
mod runtime;
mod store;

use std::fmt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::{channel, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

/// What the test kit for plugin authors plugs into the host (feature
/// `testkit`, off by default; see `crates/dhruva-plugin-testkit`).
///
/// The engine and the app never turn the feature on and `HostConfig` has no
/// way to ask for it without it, so a real host never offers the reserved
/// (stage 5) `chart-query` interface; a plugin cannot reach
/// this. (`fields` is in the plugin world, and the kit answers it from its own
/// fake when it gave one; `chart-query` is the reserved one.) The kit is a separate cargo workspace, so the feature cannot be
/// switched on by unification with the engine's build either.
#[cfg(feature = "testkit")]
pub mod testkit {
    pub use crate::linker::bindings::dhruva::plugin::fields;
    pub use crate::linker::bindings::dhruva::plugin::types::{HostError, LatLon};
    pub use crate::linker::unstable_bindings::dhruva::plugin::chart_query;

    /// Answers the reserved interfaces. Calls come from the plugin's worker
    /// thread, one plugin at a time per plugin, several plugins at once.
    pub trait UnstableServices: Send + Sync {
        fn list_fields(&self) -> Result<Vec<fields::FieldInfo>, HostError>;
        fn publish(
            &self,
            meta: fields::FieldMeta,
            data: Vec<fields::Grid>,
        ) -> Result<String, HostError>;
        fn replace(
            &self,
            field_id: String,
            meta: fields::FieldMeta,
            data: Vec<fields::Grid>,
        ) -> Result<(), HostError>;
        fn remove(&self, field_id: String) -> Result<(), HostError>;
        fn remove_dataset(&self, dataset: String) -> Result<(), HostError>;
        fn sample(
            &self,
            field_ids: Vec<String>,
            points: Vec<LatLon>,
            time_ms: i64,
        ) -> Result<Vec<Vec<f32>>, HostError>;
        fn read_grid(
            &self,
            field_id: String,
            area: fields::Bbox,
            from_ms: i64,
            to_ms: i64,
        ) -> Result<fields::GridSet, HostError>;
        fn check_segments(
            &self,
            segments: Vec<chart_query::Segment>,
            options: chart_query::CheckOptions,
        ) -> Result<Vec<chart_query::SegmentResult>, HostError>;
        fn safety_mask(
            &self,
            area: chart_query::MaskArea,
            cell_deg: f64,
            options: chart_query::CheckOptions,
        ) -> Result<chart_query::SafetyGrid, HostError>;
        fn safety_depth_m(&self) -> Result<f64, HostError>;
    }

    /// The services in a `HostConfig`.
    #[derive(Clone)]
    pub struct Unstable(pub std::sync::Arc<dyn UnstableServices>);

    impl std::fmt::Debug for Unstable {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Unstable")
        }
    }
}

pub use android::serve_fd;
pub use netfilter::deny_ip_sockets;
pub use probe::probe_jit;

/// Called by the ticker thread at the top of each loop. For tests, which use
/// it to stall the ticker the way a frozen process would.
#[doc(hidden)]
#[derive(Clone)]
pub struct TickHook(pub Arc<dyn Fn() + Send + Sync>);

impl fmt::Debug for TickHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TickHook")
    }
}

#[derive(Debug, Clone)]
pub struct HostConfig {
    /// Worker threads that run plugin code. One is always kept for quick
    /// calls, so jobs run on `workers - 1` (at least 1).
    pub workers: usize,
    /// Epoch tick; every deadline is checked this often.
    pub epoch_tick: Duration,
    /// Test hook; leave `None`.
    #[doc(hidden)]
    pub tick_hook: Option<TickHook>,
    /// Test hook, called at the start of the plugin's `log` import. A test
    /// uses it to block inside host code. Leave `None`.
    #[doc(hidden)]
    pub import_hook: Option<TickHook>,
    /// Test hook, called before a plugin is compiled: a test makes the
    /// compile slow with it. Leave `None`.
    #[doc(hidden)]
    pub compile_hook: Option<TickHook>,
    /// How long after its deadline a call may stay inside host code before
    /// the watchdog abandons its worker. Tests shorten it; leave the default.
    #[doc(hidden)]
    pub stuck_grace: Duration,
    /// The most memory any one plugin's store may use, whatever the engine
    /// asks for. 1 GiB on Linux, 512 MiB on Android (spec §6.6).
    pub max_plugin_memory_bytes: u64,
    /// Fakes for the reserved `fields` and `chart-query` interfaces. Only
    /// with the `testkit` feature (the test kit for plugin authors).
    #[cfg(feature = "testkit")]
    pub unstable: Option<testkit::Unstable>,
}

/// The per-plugin memory cap on Linux (spec §6.6).
pub const MAX_PLUGIN_MEMORY_LINUX: u64 = 1 << 30;
/// The per-plugin memory cap on Android (spec §6.6).
pub const MAX_PLUGIN_MEMORY_ANDROID: u64 = 512 << 20;

impl HostConfig {
    /// What the Android host library runs with. The same code as Linux, with
    /// Android's lower per-plugin memory cap.
    pub fn android() -> HostConfig {
        HostConfig {
            max_plugin_memory_bytes: MAX_PLUGIN_MEMORY_ANDROID,
            ..HostConfig::default()
        }
    }
}

impl Default for HostConfig {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        HostConfig {
            workers: cores.saturating_sub(1).max(2),
            epoch_tick: Duration::from_millis(10),
            tick_hook: None,
            import_hook: None,
            compile_hook: None,
            stuck_grace: STUCK_GRACE,
            max_plugin_memory_bytes: MAX_PLUGIN_MEMORY_LINUX,
            #[cfg(feature = "testkit")]
            unstable: None,
        }
    }
}

/// Why `run` ended with an error. (An engine that says `Shutdown` or closes
/// the socket is a normal end.)
#[derive(Debug, PartialEq, Eq)]
pub enum HostExit {
    /// The engine sent a frame the host cannot decode or may not receive.
    Protocol,
    /// The engine speaks another protocol version.
    Version,
    /// The socket failed.
    Io,
    /// The host could not start (Wasmtime, threads).
    Setup,
    /// Too many workers are stuck inside host calls (see `MAX_ABANDONED`):
    /// the host should be restarted.
    Stuck,
}

impl fmt::Display for HostExit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            HostExit::Protocol => "the engine sent a message the host cannot use",
            HostExit::Version => "the engine speaks another protocol version",
            HostExit::Io => "the connection to the engine failed",
            HostExit::Setup => "the host could not start",
            HostExit::Stuck => "too many plugin calls are stuck in host code",
        })
    }
}

impl std::error::Error for HostExit {}

/// How long past its deadline a call may stay inside host code (a blocked
/// file or other host call, which no epoch tick can reach) before its worker
/// is given up (spec §6.3, ruling of 2026-12-22).
pub const STUCK_GRACE: Duration = Duration::from_secs(5);

/// How many given-up workers the host puts up with (each is a thread that
/// stays stuck); one more and `run` ends with [`HostExit::Stuck`].
pub const MAX_ABANDONED: usize = 4;

/// How long the writer may take to send what is queued when the host ends.
const WRITER_GRACE: Duration = Duration::from_secs(1);

fn spawn<F: FnOnce() + Send + 'static>(name: &str, f: F) -> Result<JoinHandle<()>, HostExit> {
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(f)
        .map_err(|_| HostExit::Setup)
}

/// Serve the engine on `conn` until it ends the session.
pub fn run(conn: UnixStream, cfg: HostConfig) -> Result<(), HostExit> {
    let write_half = conn.try_clone().map_err(|_| HostExit::Io)?;
    let closing = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (out, out_rx) = store::Outbox::new(closing.clone());
    #[allow(unused_mut)]
    let mut host_shared = store::HostShared::new(
        out.clone(),
        closing,
        cfg.import_hook.clone(),
        cfg.compile_hook.clone(),
        cfg.stuck_grace,
    );
    host_shared.max_plugin_memory_bytes = cfg.max_plugin_memory_bytes;
    #[cfg(feature = "testkit")]
    {
        host_shared.unstable = cfg.unstable.clone();
    }
    let shared = Arc::new(host_shared);
    let rt = Arc::new(runtime::Runtime::new(shared.clone()).map_err(|_| HostExit::Setup)?);

    let (writer_done_tx, writer_done) = channel::<()>();
    let writer = spawn("dhruva-host-writer", move || {
        io::writer_loop(write_half, out_rx, writer_done_tx)
    })?;
    let (ping_tx, ping_rx) = channel::<u64>();
    let heartbeat = {
        let out = out.clone();
        spawn("dhruva-host-heartbeat", move || {
            io::heartbeat_loop(ping_rx, out)
        })
    };
    let (stop_tx, stop_rx) = sync_channel::<()>(0);
    let ticker = {
        let engine = rt.engine.clone();
        let tick = cfg.epoch_tick.max(Duration::from_millis(1));
        let (host, hook) = (shared.clone(), cfg.tick_hook.clone());
        spawn("dhruva-host-ticker", move || {
            io::ticker_loop(engine, tick, stop_rx, host, hook)
        })
    };
    let pool = pool::Pool::start(cfg.workers).map_err(|_| HostExit::Setup);
    let stuck = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (watch_stop_tx, watch_stop_rx) = sync_channel::<()>(0);
    let watchdog = match (&pool, conn.try_clone()) {
        (Ok(pool), Ok(c)) => {
            let (watch, host, stuck) = (pool.watch(), shared.clone(), stuck.clone());
            spawn("dhruva-host-watchdog", move || {
                io::watchdog_loop(watch, host, watch_stop_rx, stuck, c)
            })
        }
        _ => Err(HostExit::Setup),
    };

    let result = match (&heartbeat, &ticker, &pool, &watchdog) {
        (Ok(_), Ok(_), Ok(pool), Ok(_)) => io::reader_loop(&conn, &rt, pool, &ping_tx),
        _ => Err(HostExit::Setup),
    };
    // Too many workers stuck in host code: say so, whatever ended the reader.
    let result = if stuck.load(std::sync::atomic::Ordering::SeqCst) {
        Err(HostExit::Stuck)
    } else {
        result
    };

    // Teardown. Plugins blocked in a WASI wait, a reply wait or a full outbox
    // all look at the closing flag, so the workers end in a few milliseconds.
    shared
        .closing
        .store(true, std::sync::atomic::Ordering::SeqCst);
    shared.drop_all_waiters();
    if let Ok(pool) = pool {
        pool.shutdown();
    }
    drop(ping_tx);
    drop(stop_tx);
    drop(watch_stop_tx);
    for t in [heartbeat, ticker, watchdog].into_iter().flatten() {
        let _ = t.join();
    }
    // The writer ends after what is queued. If the engine does not read, it
    // is stuck in a write: close the socket to free it.
    if !out.stop(WRITER_GRACE) || writer_done.recv_timeout(WRITER_GRACE).is_err() {
        let _ = conn.shutdown(std::net::Shutdown::Both);
        out.stop(Duration::from_secs(5));
    }
    let _ = writer.join();
    result
}
