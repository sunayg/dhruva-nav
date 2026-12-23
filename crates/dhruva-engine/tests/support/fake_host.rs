// SPDX-License-Identifier: GPL-3.0-or-later
//! A launcher whose host end the test drives, and the host end itself.
#![allow(dead_code)]

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use dhruva_engine::plugins::{ExitReason, HostConn, HostKind, HostLauncher, HostMemory};
use dhruva_plugin_protocol::{
    FromHost, PROTOCOL_VERSION, ToHost, read_frame_with_fds, write_frame,
};

struct Shared {
    tx: Mutex<Sender<FakeHost>>,
    launches: AtomicUsize,
    exits: AtomicUsize,
    kills: AtomicUsize,
    jit_ok: AtomicBool,
    jit_calls: AtomicUsize,
    exit: Mutex<ExitReason>,
    memory: Mutex<Option<HostMemory>>,
    ram: Mutex<Option<u64>>,
    /// `kill` was called since the last launch.
    killed: AtomicBool,
    live: Mutex<Option<Arc<Ctl>>>,
    launch_fails: AtomicBool,
    pid: AtomicU32,
    /// The protocol version the next launched host answers `Hello` with.
    hello_version: AtomicU16,
}

/// What a test can do to the host end after it was handed over.
pub struct Ctl {
    write: Mutex<UnixStream>,
    raw: UnixStream,
    pub auto_pong: AtomicBool,
    pub answer_hello: AtomicBool,
    pub hello_version: AtomicU16,
    gate: Mutex<bool>,
    gate_cv: Condvar,
    /// Handles that came with the last frame that had any.
    pub fds: Mutex<Vec<std::os::fd::OwnedFd>>,
}

impl Ctl {
    /// The host end is gone: the engine reads end-of-file.
    fn shutdown(&self) {
        let _ = self.raw.shutdown(std::net::Shutdown::Both);
        // Free a pump that waits at the gate.
        *self.gate.lock().unwrap() = false;
        self.gate_cv.notify_all();
    }
}

#[derive(Clone)]
pub struct FakeLauncher {
    st: Arc<Shared>,
}

impl FakeLauncher {
    /// The launcher, and a receiver that yields each host it starts.
    pub fn new() -> (FakeLauncher, Receiver<FakeHost>) {
        let (tx, rx) = channel();
        let st = Arc::new(Shared {
            tx: Mutex::new(tx),
            launches: AtomicUsize::new(0),
            exits: AtomicUsize::new(0),
            kills: AtomicUsize::new(0),
            jit_ok: AtomicBool::new(true),
            jit_calls: AtomicUsize::new(0),
            exit: Mutex::new(ExitReason::Crashed),
            memory: Mutex::new(None),
            ram: Mutex::new(Some(16 << 30)),
            killed: AtomicBool::new(false),
            live: Mutex::new(None),
            launch_fails: AtomicBool::new(false),
            pid: AtomicU32::new(0),
            hello_version: AtomicU16::new(PROTOCOL_VERSION),
        });
        (FakeLauncher { st }, rx)
    }

    /// Hosts whose end has been looked at (`exit_reason` called).
    pub fn exits(&self) -> usize {
        self.st.exits.load(Ordering::SeqCst)
    }
    pub fn launches(&self) -> usize {
        self.st.launches.load(Ordering::SeqCst)
    }
    pub fn kills(&self) -> usize {
        self.st.kills.load(Ordering::SeqCst)
    }
    pub fn jit_calls(&self) -> usize {
        self.st.jit_calls.load(Ordering::SeqCst)
    }
    /// What `exit_reason` says for a host that ended on its own.
    pub fn set_exit(&self, r: ExitReason) {
        *self.st.exit.lock().unwrap() = r;
    }
    pub fn set_memory(&self, m: Option<HostMemory>) {
        *self.st.memory.lock().unwrap() = m;
    }
    /// The pid the next launched host reports (0: none).
    pub fn set_pid(&self, pid: u32) {
        self.st.pid.store(pid, Ordering::SeqCst);
    }
    pub fn set_jit_ok(&self, ok: bool) {
        self.st.jit_ok.store(ok, Ordering::SeqCst);
    }
    /// The protocol version hosts launched from now on answer with.
    pub fn set_hello_version(&self, v: u16) {
        self.st.hello_version.store(v, Ordering::SeqCst);
    }
    pub fn set_launch_fails(&self, f: bool) {
        self.st.launch_fails.store(f, Ordering::SeqCst);
    }
}

impl HostLauncher for FakeLauncher {
    fn launch(&self, _kind: HostKind) -> std::io::Result<HostConn> {
        if self.st.launch_fails.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("fake launch failure"));
        }
        self.st.launches.fetch_add(1, Ordering::SeqCst);
        self.st.killed.store(false, Ordering::SeqCst);
        let (engine_end, host_end) = UnixStream::pair()?;
        let ctl = Arc::new(Ctl {
            write: Mutex::new(host_end.try_clone()?),
            raw: host_end.try_clone()?,
            auto_pong: AtomicBool::new(true),
            answer_hello: AtomicBool::new(true),
            hello_version: AtomicU16::new(self.st.hello_version.load(Ordering::SeqCst)),
            gate: Mutex::new(false),
            gate_cv: Condvar::new(),
            fds: Mutex::new(Vec::new()),
        });
        *self.st.live.lock().unwrap() = Some(ctl.clone());
        let (tx, rx) = channel();
        let seen = Arc::new(Mutex::new(Vec::new()));
        {
            let (ctl, seen) = (ctl.clone(), seen.clone());
            std::thread::spawn(move || pump(host_end, ctl, tx, seen));
        }
        let host = FakeHost { ctl, rx, seen };
        let _ = self.st.tx.lock().unwrap().send(host);
        Ok(HostConn {
            stream: engine_end,
            pid: std::num::NonZeroU32::new(self.st.pid.load(Ordering::SeqCst)).map(|p| p.get()),
        })
    }

    fn kill(&self, _kind: HostKind) {
        self.st.kills.fetch_add(1, Ordering::SeqCst);
        self.st.killed.store(true, Ordering::SeqCst);
        if let Some(c) = self.st.live.lock().unwrap().take() {
            c.shutdown();
        }
    }

    fn exit_reason(&self, _kind: HostKind) -> ExitReason {
        let r = if self.st.killed.load(Ordering::SeqCst) {
            ExitReason::KilledByUs
        } else {
            *self.st.exit.lock().unwrap()
        };
        self.st.exits.fetch_add(1, Ordering::SeqCst);
        r
    }

    fn check_jit(&self) -> Result<(), String> {
        self.st.jit_calls.fetch_add(1, Ordering::SeqCst);
        if self.st.jit_ok.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err("fake: probe crashed".into())
        }
    }

    fn memory(&self, _kind: HostKind) -> Option<HostMemory> {
        self.st.memory.lock().unwrap().clone()
    }

    fn total_ram_bytes(&self) -> Option<u64> {
        *self.st.ram.lock().unwrap()
    }
}

fn pump(stream: UnixStream, ctl: Arc<Ctl>, tx: Sender<ToHost>, seen: Arc<Mutex<Vec<ToHost>>>) {
    loop {
        {
            let mut paused = ctl.gate.lock().unwrap();
            while *paused {
                paused = ctl.gate_cv.wait(paused).unwrap();
            }
        }
        let Ok((msg, fds)) = read_frame_with_fds::<ToHost>(&stream) else {
            return;
        };
        if !fds.is_empty() {
            *ctl.fds.lock().unwrap() = fds;
        }
        match &msg {
            ToHost::Hello { .. } if ctl.answer_hello.load(Ordering::SeqCst) => {
                let v = ctl.hello_version.load(Ordering::SeqCst);
                let _ = write_frame(
                    &mut *ctl.write.lock().unwrap(),
                    &FromHost::Hello { version: v },
                );
            }
            ToHost::Ping { n } if ctl.auto_pong.load(Ordering::SeqCst) => {
                let _ = write_frame(&mut *ctl.write.lock().unwrap(), &FromHost::Pong { n: *n });
            }
            _ => {}
        }
        seen.lock().unwrap().push(msg.clone());
        if tx.send(msg).is_err() {
            return;
        }
    }
}

/// The host end of one connection.
pub struct FakeHost {
    ctl: Arc<Ctl>,
    rx: Receiver<ToHost>,
    seen: Arc<Mutex<Vec<ToHost>>>,
}

impl FakeHost {
    pub fn ctl(&self) -> &Ctl {
        &self.ctl
    }

    /// The next message, or `None` after `timeout`.
    pub fn recv(&self, timeout: Duration) -> Option<ToHost> {
        self.rx.recv_timeout(timeout).ok()
    }

    /// Skips messages until one matches.
    pub fn wait_for(&self, timeout: Duration, f: impl Fn(&ToHost) -> bool) -> Option<ToHost> {
        let end = Instant::now() + timeout;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let m = self.rx.recv_timeout(left).ok()?;
            if f(&m) {
                return Some(m);
            }
        }
    }

    /// How many messages matching `f` have arrived so far.
    pub fn count(&self, f: impl Fn(&ToHost) -> bool) -> usize {
        self.seen.lock().unwrap().iter().filter(|m| f(m)).count()
    }

    pub fn all(&self) -> Vec<ToHost> {
        self.seen.lock().unwrap().clone()
    }

    pub fn send(&self, m: &FromHost) {
        let _ = write_frame(&mut *self.ctl.write.lock().unwrap(), m);
    }

    pub fn send_raw(&self, bytes: &[u8]) {
        let _ = self.ctl.write.lock().unwrap().write_all(bytes);
    }

    /// Stop reading from the socket (the engine's writes pile up).
    pub fn pause_reading(&self) {
        *self.ctl.gate.lock().unwrap() = true;
    }

    /// The host process ends: the engine's socket reads end-of-file.
    pub fn die(&self) {
        self.ctl.shutdown();
    }
}
