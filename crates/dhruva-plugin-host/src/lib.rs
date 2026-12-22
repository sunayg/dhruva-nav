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
//! deadline, unload and shutdown between slices. Blocking stream calls on
//! files (the data folder) are plain system calls and are not interrupted.

mod caps;
mod convert;
mod io;
mod linker;
mod pool;
mod runtime;
mod store;

use std::fmt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::{channel, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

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
}

impl Default for HostConfig {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        HostConfig {
            workers: cores.saturating_sub(1).max(2),
            epoch_tick: Duration::from_millis(10),
            tick_hook: None,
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
}

impl fmt::Display for HostExit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            HostExit::Protocol => "the engine sent a message the host cannot use",
            HostExit::Version => "the engine speaks another protocol version",
            HostExit::Io => "the connection to the engine failed",
            HostExit::Setup => "the host could not start",
        })
    }
}

impl std::error::Error for HostExit {}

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
    let shared = Arc::new(store::HostShared::new(out.clone(), closing));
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

    let result = match (&heartbeat, &ticker, &pool) {
        (Ok(_), Ok(_), Ok(pool)) => io::reader_loop(&conn, &rt, pool, &ping_tx),
        _ => Err(HostExit::Setup),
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
    for t in [heartbeat, ticker].into_iter().flatten() {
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
