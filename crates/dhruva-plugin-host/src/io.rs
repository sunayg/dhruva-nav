// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The socket: the writer thread, the heartbeat thread, and the reading loop
//! that hands each message from the engine to the right place.

use crate::HostExit;
use crate::pool::{Class, Pool, Task};
use crate::runtime::{LoadArgs, PluginEntry, Runtime};
use crate::store::{Answer, Out, PluginShared};
use dhruva_plugin_protocol::{
    Call, CallId, Event, FdIndex, FrameError, FromHost, PROTOCOL_VERSION, PluginId, Reply, ToHost,
    read_frame_with_fds, write_frame,
};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// Sends frames, in order. After a failed write the engine is gone: close the
/// socket (that wakes the reader) and discard what is still queued, so no
/// sender ever waits on a dead writer. A message too large for a frame is
/// never dropped silently: it is logged and replaced by a short error form.
/// `done` is told when the loop ends.
pub fn writer_loop(mut stream: UnixStream, rx: Receiver<Out>, done: Sender<()>) {
    let mut broken = false;
    while let Ok(item) = rx.recv() {
        match item {
            Out::Stop => break,
            Out::Msg(m) => {
                if broken {
                    continue;
                }
                match write_frame(&mut stream, &*m) {
                    Ok(()) => {}
                    // Refused before anything was written: the stream is fine.
                    Err(FrameError::TooLarge(n)) => {
                        eprintln!(
                            "dhruva-plugin-host: a message of {n} bytes is over the frame cap"
                        );
                        if let Some(short) = crate::caps::shrink(*m)
                            && write_frame(&mut stream, &short).is_err()
                        {
                            broken = true;
                            let _ = stream.shutdown(Shutdown::Both);
                        }
                    }
                    Err(_) => {
                        broken = true;
                        let _ = stream.shutdown(Shutdown::Both);
                    }
                }
            }
        }
    }
    let _ = done.send(());
}

/// Answers `Ping` on a thread of its own, so a host whose workers are all
/// inside plugin code still looks alive.
pub fn heartbeat_loop(rx: Receiver<u64>, out: crate::store::Outbox) {
    while let Ok(n) = rx.recv() {
        out.send(FromHost::Pong { n });
    }
}

/// Ticks the epoch every `tick`, until `stop` is dropped or sent to. A gap
/// between ticks far longer than `tick` means the whole process did not run
/// (frozen): the lost time is credited to the clock, so deadlines count only
/// the time plugins could run.
pub fn ticker_loop(
    engine: wasmtime::Engine,
    tick: Duration,
    stop: Receiver<()>,
    host: Arc<crate::store::HostShared>,
    hook: Option<crate::TickHook>,
) {
    let mut last = Instant::now();
    loop {
        if let Some(h) = &hook {
            (h.0)();
        }
        if !matches!(
            stop.recv_timeout(tick),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ) {
            return;
        }
        let now = Instant::now();
        let gap = now.duration_since(last);
        last = now;
        if gap > crate::store::FROZEN_GAP {
            host.clock.add_frozen(gap.saturating_sub(tick));
        }
        engine.increment_epoch();
    }
}

/// Read and dispatch messages until the engine says `Shutdown`, closes the
/// socket (both are `Ok`), or sends something the host cannot use.
///
/// This thread answers some messages itself (`CallDone` for an unknown
/// plugin, a refused load), so with a full outbox (an engine that does not
/// read) it waits for room. That is meant: the engine's heartbeat covers it.
/// A host that does not answer `Ping` with `Pong` in time is stuck, and the
/// engine restarts it. (Test:
/// `host_is_silent_while_the_outbox_is_full_and_answers_after`.)
pub fn reader_loop(
    conn: &UnixStream,
    rt: &Arc<Runtime>,
    pool: &Pool,
    ping: &Sender<u64>,
) -> Result<(), HostExit> {
    let host = &rt.host;
    // Only this thread creates and removes entries; workers hold their own Arc.
    let mut plugins: HashMap<PluginId, Arc<PluginEntry>> = HashMap::new();
    let call_done = |id: CallId, text: &str| {
        host.out.send(FromHost::CallDone {
            id,
            result: Err(text.to_string()),
        });
    };

    let result = loop {
        let (msg, fds) = match read_frame_with_fds::<ToHost>(conn) {
            Ok(x) => x,
            Err(FrameError::Io(e)) if e.kind() == ErrorKind::UnexpectedEof => break Ok(()),
            Err(FrameError::Io(_) | FrameError::Truncated) => break Err(HostExit::Io),
            Err(_) => break Err(HostExit::Protocol),
        };
        let mut fds: Vec<Option<OwnedFd>> = fds.into_iter().map(Some).collect();
        match msg {
            ToHost::Hello { version } => {
                host.out.send(FromHost::Hello {
                    version: PROTOCOL_VERSION,
                });
                if version != PROTOCOL_VERSION {
                    break Err(HostExit::Version);
                }
            }
            ToHost::Ping { n } => {
                let _ = ping.send(n);
            }
            // The app going to the background does not stop plugins or their
            // deadlines; frozen time is found by the ticker.
            ToHost::Pause | ToHost::Resume => {}
            ToHost::Shutdown => break Ok(()),
            ToHost::Reply { req, result } => {
                let file = match &result {
                    Ok(Reply::File(FdIndex(i))) => {
                        fds.get_mut(usize::from(*i)).and_then(Option::take)
                    }
                    _ => None,
                };
                host.complete(req, Answer { result, file });
            }
            ToHost::Load {
                plugin,
                wasm,
                compiled,
                limits,
                first_run,
                settings_json,
                permissions,
                data_dir,
            } => {
                // An update: the old one goes first.
                if let Some(old) = plugins.remove(&plugin) {
                    unload(&old, pool, &call_done);
                }
                let data_dir = match data_dir {
                    None => None,
                    Some(FdIndex(i)) => match fds.get_mut(usize::from(i)).and_then(Option::take) {
                        Some(fd) => Some(fd),
                        None => {
                            host.out.send(FromHost::LoadFailed {
                                plugin,
                                text: "the data folder handle did not arrive".into(),
                            });
                            continue;
                        }
                    },
                };
                let shared = Arc::new(PluginShared::new(plugin.clone(), settings_json.clone()));
                let entry = Arc::new(PluginEntry {
                    shared,
                    inst: std::sync::Mutex::new(None),
                    limits,
                });
                plugins.insert(plugin.clone(), entry.clone());
                let args = LoadArgs {
                    wasm,
                    compiled,
                    first_run,
                    settings_json,
                    permissions,
                    data_dir,
                };
                let rt2 = rt.clone();
                let task = Task {
                    class: Class::Quick,
                    job: None,
                    call: None,
                    run: Box::new(move || rt2.load(&entry, args)),
                };
                if pool.submit(&plugin, task).is_err() {
                    plugins.remove(&plugin);
                    host.out.send(FromHost::LoadFailed {
                        plugin,
                        text: "the host is busy".into(),
                    });
                }
            }
            ToHost::Unload { plugin } => {
                if let Some(old) = plugins.remove(&plugin) {
                    unload(&old, pool, &call_done);
                }
            }
            ToHost::Call { id, plugin, call } => {
                let Some(entry) = plugins.get(&plugin) else {
                    call_done(id, "no such plugin");
                    continue;
                };
                if let Call::Event(Event::SettingsChanged { settings_json }) = &call {
                    entry.shared.set_settings(settings_json.clone());
                }
                let (class, job) = match &call {
                    Call::Job { job, .. } => (Class::Job, Some(*job)),
                    _ => (Class::Quick, None),
                };
                let (rt2, entry2) = (rt.clone(), entry.clone());
                let task = Task {
                    class,
                    job,
                    call: Some(id),
                    run: Box::new(move || rt2.run_call(&entry2, id, call)),
                };
                if pool.submit(&plugin, task).is_err() {
                    call_done(id, "the plugin has too many calls waiting");
                }
            }
            ToHost::Cancel { plugin, job } => {
                if let Some(entry) = plugins.get(&plugin) {
                    match pool.cancel_queued_job(&plugin, job) {
                        // It had not started: it never will.
                        Some(Some(id)) => call_done(id, "cancelled"),
                        Some(None) => {}
                        None => entry.shared.cancel(job, host.clock.now()),
                    }
                }
            }
        }
    };
    for entry in plugins.values() {
        entry.shared.kill();
    }
    result
}

/// Stop a plugin: what it has queued is answered, what it is running ends at
/// its next epoch tick.
fn unload(entry: &PluginEntry, pool: &Pool, call_done: &dyn Fn(CallId, &str)) {
    entry.shared.kill();
    for id in pool.drop_queued(&entry.shared.id) {
        call_done(id, "the plugin was unloaded");
    }
}
