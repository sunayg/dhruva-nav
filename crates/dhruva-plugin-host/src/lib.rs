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
//! - one **ticker** thread bumps the Wasmtime epoch every `epoch_tick`;
//! - `workers` **worker** threads (8 MiB stack) run plugin code: loads,
//!   events, UI actions, commands and jobs. One call at a time per plugin;
//!   jobs may use all but one worker, which stays free for quick calls.
//!
//! Every thread is joined before `run` returns.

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

#[derive(Debug, Clone)]
pub struct HostConfig {
    /// Worker threads that run plugin code. One is always kept for quick
    /// calls, so jobs run on `workers - 1` (at least 1).
    pub workers: usize,
    /// Epoch tick; every deadline is checked this often.
    pub epoch_tick: Duration,
    /// Spike only: run the Pulley interpreter instead of Cranelift code.
    pub pulley: bool,
}

impl Default for HostConfig {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        HostConfig {
            workers: cores.saturating_sub(1).max(2),
            epoch_tick: Duration::from_millis(10),
            pulley: false,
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

fn spawn<F: FnOnce() + Send + 'static>(name: &str, f: F) -> Result<JoinHandle<()>, HostExit> {
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(f)
        .map_err(|_| HostExit::Setup)
}

/// Serve the engine on `conn` until it ends the session.
pub fn run(conn: UnixStream, cfg: HostConfig) -> Result<(), HostExit> {
    let write_half = conn.try_clone().map_err(|_| HostExit::Io)?;
    let (out, out_rx) = store::Outbox::new();
    let shared = Arc::new(store::HostShared::new(out.clone()));
    let rt =
        Arc::new(runtime::Runtime::new(shared.clone(), cfg.pulley).map_err(|_| HostExit::Setup)?);

    let writer = spawn("dhruva-host-writer", move || {
        io::writer_loop(write_half, out_rx)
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
        spawn("dhruva-host-ticker", move || {
            io::ticker_loop(engine, tick, stop_rx)
        })
    };
    let pool = pool::Pool::start(cfg.workers).map_err(|_| HostExit::Setup);

    let result = match (&heartbeat, &ticker, &pool) {
        (Ok(_), Ok(_), Ok(pool)) => io::reader_loop(&conn, &rt, pool, &ping_tx),
        _ => Err(HostExit::Setup),
    };

    // Teardown. Plugin calls end at their next tick or reply wait.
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
    out.stop();
    let _ = writer.join();
    result
}
