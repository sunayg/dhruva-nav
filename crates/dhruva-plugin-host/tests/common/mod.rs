// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test harness: runs `host::run` on a thread with one end of a socket pair
//! and plays the engine on the other end.
#![allow(dead_code)]

use dhruva_plugin_host::{HostConfig, HostExit, run};
use dhruva_plugin_protocol::*;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const MIB: u64 = 1024 * 1024;

pub fn pid(s: &str) -> PluginId {
    PluginId(s.to_string())
}

pub fn limits() -> Limits {
    Limits {
        memory_bytes: 128 * MIB,
        init_ms: 5000,
        quick_ms: 2000,
        storage_bytes: 64 * MIB,
    }
}

/// The bytes of a built test plugin (`scripts/build-plugins.sh`).
pub fn plugin_wasm(name: &str) -> Vec<u8> {
    let path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "..",
        "..",
        "target",
        "plugins",
        &format!("{name}.wasm"),
    ]
    .iter()
    .collect();
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "cannot read {}: {e} (run scripts/build-plugins.sh first)",
            path.display()
        )
    })
}

/// What the fake engine answers to a plugin's request. `None`: no answer.
pub type Responder = Box<dyn Fn(&Request) -> Option<Result<Reply, HostError>> + Send + Sync>;

pub fn default_responder() -> Responder {
    Box::new(|req| {
        Some(Ok(match req {
            Request::ReadFix => Reply::Fix(None),
            Request::ReadRoutes => Reply::Routes(vec![]),
            Request::ReadRoute(_) => Reply::Route(None),
            Request::ReadMark(_) => Reply::Mark(None),
            Request::ReadMarksInBox { .. } => Reply::Marks(vec![]),
            Request::Propose(_) => Reply::Proposed { draft: "d1".into() },
            Request::PickFile { .. } => Reply::Cancelled,
            _ => Reply::Done,
        }))
    })
}

/// `Loaded` (offers, compiled bytes) or the `LoadFailed` text.
pub type LoadResult = Result<(Offers, Option<Vec<u8>>), String>;

/// What a `Load` carries.
pub struct LoadSpec {
    pub id: String,
    pub wasm: Vec<u8>,
    pub compiled: Option<Vec<u8>>,
    pub limits: Limits,
    pub first_run: bool,
    pub settings_json: String,
    pub permissions: Vec<Permission>,
}

impl LoadSpec {
    pub fn new(id: &str, wasm: Vec<u8>) -> LoadSpec {
        LoadSpec {
            id: id.to_string(),
            wasm,
            compiled: None,
            limits: limits(),
            first_run: false,
            settings_json: "{}".to_string(),
            permissions: vec![Permission::Position],
        }
    }
}

pub struct Harness {
    stalled: Arc<std::sync::atomic::AtomicBool>,
    write: Arc<Mutex<UnixStream>>,
    sock: UnixStream,
    rx: mpsc::Receiver<(Instant, FromHost)>,
    done: mpsc::Receiver<Result<(), HostExit>>,
    host: Option<JoinHandle<()>>,
    /// Every message received so far, in order.
    pub seen: Vec<(Instant, FromHost)>,
}

impl Harness {
    pub fn start() -> Harness {
        Harness::start_with(
            HostConfig {
                workers: 3,
                ..HostConfig::default()
            },
            default_responder(),
        )
    }

    pub fn with_workers(workers: usize) -> Harness {
        Harness::start_with(
            HostConfig {
                workers,
                ..HostConfig::default()
            },
            default_responder(),
        )
    }

    /// A host whose socket holds only a few frames, so that an engine that
    /// does not read blocks its writer after a handful of messages.
    pub fn start_tiny_buffers() -> Harness {
        Harness::start_inner(
            HostConfig {
                workers: 3,
                ..HostConfig::default()
            },
            default_responder(),
            true,
        )
    }

    pub fn start_with(cfg: HostConfig, responder: Responder) -> Harness {
        Harness::start_inner(cfg, responder, false)
    }

    fn start_inner(cfg: HostConfig, responder: Responder, tiny: bool) -> Harness {
        let (engine_end, host_end) = UnixStream::pair().expect("socketpair");
        if tiny {
            use std::os::fd::AsRawFd;
            let n: libc::c_int = 4608;
            // SAFETY: a valid socket and a pointer to a c_int of that size.
            let rc = unsafe {
                libc::setsockopt(
                    host_end.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_SNDBUF,
                    (&raw const n).cast(),
                    std::mem::size_of::<libc::c_int>() as libc::socklen_t,
                )
            };
            assert_eq!(rc, 0, "SO_SNDBUF");
        }
        let (done_tx, done) = mpsc::channel();
        let host = std::thread::spawn(move || {
            let r = run(host_end, cfg);
            let _ = done_tx.send(r);
        });
        let write = Arc::new(Mutex::new(engine_end.try_clone().expect("clone")));
        let (tx, rx) = mpsc::channel();
        let reader = engine_end.try_clone().expect("clone");
        let w = write.clone();
        let stalled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stall = stalled.clone();
        std::thread::spawn(move || {
            let mut r = &reader;
            loop {
                // A stalled engine does not read: the host's writer backs up.
                while stall.load(std::sync::atomic::Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let Ok(m) = read_frame::<_, FromHost>(&mut r) else {
                    break;
                };
                if let FromHost::Request { req, request, .. } = &m
                    && let Some(result) = responder(request)
                {
                    let mut g = w.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = write_frame(&mut *g, &ToHost::Reply { req: *req, result });
                }
                if tx.send((Instant::now(), m)).is_err() {
                    break;
                }
            }
        });
        Harness {
            stalled,
            write,
            sock: engine_end,
            rx,
            done,
            host: Some(host),
            seen: Vec::new(),
        }
    }

    /// Stop reading from the host (the next frame it sends is not read).
    pub fn stall(&self) {
        self.stalled
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn unstall(&self) {
        self.stalled
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// The engine's write half, for a thread that floods the host.
    pub fn writer(&self) -> Arc<Mutex<UnixStream>> {
        self.write.clone()
    }

    pub fn send(&self, m: &ToHost) {
        let mut g = self.write.lock().unwrap_or_else(|e| e.into_inner());
        // A host that already ended shows up as a failed wait.
        let _ = write_frame(&mut *g, m);
    }

    /// A whole frame with a file handle attached to it, sent by hand: the
    /// protocol crate has no writer for that any more (no frame carries a
    /// handle). The host must refuse it and end.
    pub fn send_with_a_handle(&self, m: &ToHost, fd: std::os::fd::BorrowedFd) {
        use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
        use std::io::IoSlice;
        use std::mem::MaybeUninit;
        let body = postcard::to_allocvec(m).unwrap();
        let mut bytes = (body.len() as u32).to_le_bytes().to_vec();
        bytes.extend_from_slice(&body);
        let g = self.write.lock().unwrap_or_else(|e| e.into_inner());
        let fds = [fd];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut anc = SendAncillaryBuffer::new(&mut space);
        assert!(anc.push(SendAncillaryMessage::ScmRights(&fds)));
        let _ = sendmsg(&*g, &[IoSlice::new(&bytes)], &mut anc, SendFlags::NOSIGNAL);
    }

    /// Raw bytes, for garbage.
    pub fn send_raw(&self, bytes: &[u8]) {
        use std::io::Write;
        let mut g = self.write.lock().unwrap_or_else(|e| e.into_inner());
        let _ = g.write_all(bytes);
    }

    /// Close our end (the engine going away).
    pub fn close(&self) {
        let _ = self.sock.shutdown(std::net::Shutdown::Both);
    }

    /// The next message within `timeout`.
    pub fn next(&mut self, timeout: Duration) -> Option<FromHost> {
        let (t, m) = self.rx.recv_timeout(timeout).ok()?;
        self.seen.push((t, m.clone()));
        Some(m)
    }

    /// Consume messages until `f` accepts one; `Err` (with what was seen)
    /// when `timeout` passes first.
    pub fn wait_for<T>(
        &mut self,
        timeout: Duration,
        mut f: impl FnMut(&FromHost) -> Option<T>,
    ) -> Result<(T, Instant), String> {
        let end = Instant::now() + timeout;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok((t, m)) => {
                    self.seen.push((t, m.clone()));
                    if let Some(v) = f(&m) {
                        return Ok((v, t));
                    }
                }
                Err(e) => {
                    return Err(format!(
                        "no matching message in {timeout:?} ({e}); seen {} messages, last: {:?}",
                        self.seen.len(),
                        self.seen
                            .iter()
                            .rev()
                            .take(3)
                            .map(|s| &s.1)
                            .collect::<Vec<_>>()
                    ));
                }
            }
        }
    }

    /// Whether any `Fault` has been seen so far.
    pub fn seen_faults(&self) -> bool {
        self.seen
            .iter()
            .any(|(_, m)| matches!(m, FromHost::Fault { .. }))
    }

    /// Requests seen so far from `plugin`.
    pub fn requests(&self) -> Vec<&Request> {
        self.seen
            .iter()
            .filter_map(|(_, m)| match m {
                FromHost::Request { request, .. } => Some(request),
                _ => None,
            })
            .collect()
    }

    /// The tools for AI apps in the `Loaded` of `plugin`.
    pub fn tools(&self, plugin: &str) -> Vec<AssistTool> {
        let me = pid(plugin);
        self.seen
            .iter()
            .rev()
            .find_map(|(_, m)| match m {
                FromHost::Loaded { plugin, tools, .. } if *plugin == me => Some(tools.clone()),
                _ => None,
            })
            .expect("the plugin loaded")
    }

    pub fn load(&mut self, id: &str, wasm_name: &str) -> LoadResult {
        self.load_spec(LoadSpec::new(id, plugin_wasm(wasm_name))).0
    }

    /// Send `Load` and wait for `Loaded` or `LoadFailed`. Also returns the time
    /// from sending to the answer.
    pub fn load_spec(&mut self, spec: LoadSpec) -> (LoadResult, Duration) {
        let me = pid(&spec.id);
        let msg = ToHost::Load {
            plugin: me.clone(),
            wasm: spec.wasm,
            compiled: spec.compiled,
            limits: spec.limits,
            first_run: spec.first_run,
            settings_json: spec.settings_json,
            permissions: spec.permissions,
        };
        let start = Instant::now();
        self.send(&msg);
        let r = self.wait_for(Duration::from_secs(30), |m| match m {
            FromHost::Loaded {
                plugin,
                offers,
                compiled,
                ..
            } if *plugin == me => Some(Ok((offers.clone(), compiled.clone()))),
            FromHost::LoadFailed { plugin, text } if *plugin == me => Some(Err(text.clone())),
            _ => None,
        });
        let took = start.elapsed();
        match r {
            Ok((v, _)) => (v, took),
            Err(e) => (Err(e), took),
        }
    }

    pub fn unload(&self, id: &str) {
        self.send(&ToHost::Unload { plugin: pid(id) });
    }

    pub fn call(&self, call_id: u64, id: &str, call: Call) {
        self.send(&ToHost::Call {
            id: CallId(call_id),
            plugin: pid(id),
            call,
        });
    }

    /// Wait for `CallDone` of `call_id`.
    pub fn wait_done(
        &mut self,
        call_id: u64,
        timeout: Duration,
    ) -> Result<Result<CallOutput, String>, String> {
        self.wait_for(timeout, |m| match m {
            FromHost::CallDone { id, result } if id.0 == call_id => Some(result.clone()),
            _ => None,
        })
        .map(|(v, _)| v)
    }

    /// Wait for a `Fault` of `plugin`; returns its kind, text and arrival time.
    pub fn wait_fault(
        &mut self,
        plugin: &str,
        timeout: Duration,
    ) -> Result<(FaultKind, String, Instant), String> {
        let me = pid(plugin);
        self.wait_for(timeout, |m| match m {
            FromHost::Fault { plugin, kind, text } if *plugin == me => Some((*kind, text.clone())),
            _ => None,
        })
        .map(|((k, t), at)| (k, t, at))
    }

    pub fn ping_pong(&mut self, n: u64, timeout: Duration) -> Result<Duration, String> {
        let start = Instant::now();
        self.send(&ToHost::Ping { n });
        self.wait_for(timeout, |m| match m {
            FromHost::Pong { n: got } if *got == n => Some(()),
            _ => None,
        })?;
        Ok(start.elapsed())
    }

    /// The result of `run`, within `timeout`.
    pub fn finish(&mut self, timeout: Duration) -> Option<Result<(), HostExit>> {
        let r = self.done.recv_timeout(timeout).ok();
        if r.is_some()
            && let Some(h) = self.host.take()
        {
            let _ = h.join();
        }
        r
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        // Close first: a flood thread may sit in a blocked write holding the
        // write lock, and locking it here would hang a failing test. The
        // closed socket frees that write, and the host ends on the EOF.
        let _ = self.sock.shutdown(std::net::Shutdown::Both);
        // Do not hang a failing test: wait a little, then leave the thread.
        let _ = self.finish(Duration::from_secs(10));
    }
}
