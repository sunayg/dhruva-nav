// SPDX-License-Identifier: GPL-3.0-or-later

//! Starting the plugin host (spec §6.2).
//!
//! The host is always its own process. [`ProcessLauncher`] starts it; the
//! test-only `InProcessLauncher` (cargo feature `in-process-host`) runs the
//! same code on threads so tests need no built executable.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use super::{HostKind, lock};

/// A started host: our end of the socket, and its process id if it has one.
#[derive(Debug)]
pub struct HostConn {
    pub stream: UnixStream,
    pub pid: Option<u32>,
}

/// Why a host ended, from the launcher's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitReason {
    /// A signal other than our own kill, or a non-zero exit.
    Crashed,
    /// The system ended it (Android's low-memory killer, an OOM `SIGKILL`).
    /// Never a strike.
    KilledBySystem,
    /// Exited with code 0, or nothing is known.
    Unknown,
    /// Exit code 4: the host's watchdog gave up on stuck threads. It has
    /// already sent a `Fault` for each plugin; this is a normal restart.
    Stuck,
    /// We killed it (`HostLauncher::kill`).
    KilledByUs,
}

/// What the host's memory looks like right now.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostMemory {
    pub total_bytes: u64,
    /// The host's own last report per plugin, if the launcher knows it.
    pub per_plugin: Vec<(String, u64)>,
}

pub trait HostLauncher: Send + Sync {
    fn launch(&self, kind: HostKind) -> io::Result<HostConn>;
    /// End the host now (a hard kill). Safe to call when none runs.
    fn kill(&self, kind: HostKind);
    /// Why the last host of this kind ended. Waits a short, bounded time for
    /// it to be gone, and kills it if it is not.
    fn exit_reason(&self, kind: HostKind) -> ExitReason;
    /// Called once per app run, on the supervisor thread, before the first
    /// `launch`. `Err` means the device cannot run plugins: they stay off for
    /// this run.
    fn check_jit(&self) -> Result<(), String> {
        Ok(())
    }
    /// Memory of the running host, if known.
    fn memory(&self, _kind: HostKind) -> Option<HostMemory> {
        None
    }
    /// The device's RAM, for the host budget. Default: `/proc/meminfo`.
    fn total_ram_bytes(&self) -> Option<u64> {
        system_ram_bytes()
    }
}

/// `MemTotal` from `/proc/meminfo`.
pub(crate) fn system_ram_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kb.checked_mul(1024)
}

/// The probe may take this long before it counts as failed (ruling of
/// 2026-12-22).
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long `exit_reason` waits for a host that closed its socket to be gone.
/// How long to wait for a host to be gone once its socket is closed. A crash
/// can take seconds when the system writes a crash report first (Ubuntu's
/// apport does, whatever the core limit is). Only the reader thread waits.
const EXIT_WAIT: Duration = Duration::from_secs(15);
/// After we have killed it.
const KILL_WAIT: Duration = Duration::from_secs(2);

/// A child process, reaped by a thread of its own.
struct Proc {
    pid: u32,
    killed: bool,
    /// Set (by the reaper thread) once the child has ended, *before* it is
    /// reaped. `kill` signals only while this is false, under the same lock,
    /// so it can never signal a pid that has been freed.
    gone: Arc<Mutex<bool>>,
    done: Arc<(Mutex<Option<Option<ExitStatus>>>, Condvar)>,
}

/// Block until child `pid` has ended, without reaping it: it stays a zombie,
/// so its pid cannot be reused until the owner calls `wait`.
fn wait_exited_no_reap(pid: u32) {
    loop {
        // SAFETY: `siginfo_t` is plain data; `waitid` fills it. `WNOWAIT`
        // leaves the child waitable.
        let r = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if r == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return;
        }
    }
}

impl Proc {
    fn exited(&self) -> bool {
        *lock(&self.gone) || lock(&self.done.0).is_some()
    }

    /// True if a signal was sent.
    fn kill(&mut self) -> bool {
        self.killed = true;
        let gone = lock(&self.gone);
        if *gone {
            return false;
        }
        // SAFETY: plain system call. The reaper marks `gone` (under this
        // lock) before it reaps, so while `gone` is false the child has not
        // been reaped and the pid is still ours.
        unsafe { libc::kill(self.pid as libc::pid_t, libc::SIGKILL) };
        true
    }

    /// The exit status, waiting at most `wait`.
    fn wait(&self, wait: Duration) -> Option<Option<ExitStatus>> {
        let (m, cv) = &*self.done;
        let g = lock(m);
        let (g, _) = cv
            .wait_timeout_while(g, wait, |s| s.is_none())
            .unwrap_or_else(|e| e.into_inner());
        *g
    }
}

/// Starts `<exe> --fd 3` as a child process (Linux).
pub struct ProcessLauncher {
    exe: PathBuf,
    probe_timeout: Duration,
    jit: OnceLock<Result<(), String>>,
    procs: Mutex<HashMap<HostKind, Proc>>,
}

impl ProcessLauncher {
    pub fn new(exe: PathBuf) -> Self {
        Self::with_probe_timeout(exe, PROBE_TIMEOUT)
    }

    /// Like `new`, with another probe time-out (tests).
    #[doc(hidden)]
    pub fn with_probe_timeout(exe: PathBuf, timeout: Duration) -> Self {
        ProcessLauncher {
            exe,
            probe_timeout: timeout,
            jit: OnceLock::new(),
            procs: Mutex::new(HashMap::new()),
        }
    }

    fn probe(&self) -> Result<(), String> {
        let mut cmd = Command::new(&self.exe);
        cmd.arg("--probe-jit")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = spawn_retry(&mut cmd)
            .map_err(|e| format!("cannot start {}: {e}", self.exe.display()))?;
        let pid = child.id();
        let (tx, rx) = channel();
        let gone = Arc::new(Mutex::new(false));
        let gone2 = gone.clone();
        std::thread::Builder::new()
            .name("dhruva-plugin-probe".into())
            .spawn(move || {
                wait_exited_no_reap(pid);
                *lock(&gone2) = true;
                let _ = tx.send(child.wait());
            })
            .map_err(|e| format!("cannot start a thread: {e}"))?;
        match rx.recv_timeout(self.probe_timeout) {
            Ok(Ok(st)) if st.success() => Ok(()),
            Ok(Ok(st)) => Err(format!("the JIT probe failed: {st}")),
            Ok(Err(e)) => Err(format!("the JIT probe could not be waited for: {e}")),
            Err(RecvTimeoutError::Timeout) => {
                // The waiter marks `gone` before it reaps, under this lock.
                let gone = lock(&gone);
                if !*gone {
                    // SAFETY: plain system call; not reaped, so the pid is
                    // still ours.
                    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
                }
                Err("the JIT probe timed out".into())
            }
            Err(RecvTimeoutError::Disconnected) => Err("the JIT probe thread ended".into()),
        }
    }
}

impl HostLauncher for ProcessLauncher {
    fn launch(&self, kind: HostKind) -> io::Result<HostConn> {
        let (parent, child_end) = UnixStream::pair()?;
        // Move the child's end well above fd 3, so no stdio set-up or the
        // dup below can touch it.
        // SAFETY: plain system call on an fd we own; the new fd is owned
        // right away.
        let high = unsafe {
            let fd = libc::fcntl(child_end.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            OwnedFd::from_raw_fd(fd)
        };
        drop(child_end);
        let child_fd = high.as_raw_fd();
        let mut cmd = Command::new(&self.exe);
        cmd.arg("--fd")
            .arg("3")
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        // SAFETY: the closure runs after fork, before exec, and only calls
        // `dup2` and `setrlimit`, which are async-signal-safe (no allocation,
        // no locks).
        unsafe {
            cmd.pre_exec(move || {
                // `dup2` leaves close-on-exec off on the new descriptor.
                if libc::dup2(child_fd, 3) < 0 {
                    return Err(io::Error::last_os_error());
                }
                // No core file: it would hold plugin memory and a crash
                // dump can keep the dead host around for seconds.
                let none = libc::rlimit {
                    rlim_cur: 0,
                    rlim_max: 0,
                };
                libc::setrlimit(libc::RLIMIT_CORE, &none);
                Ok(())
            });
        }
        let mut child = spawn_retry(&mut cmd)?;
        drop(high);
        let pid = child.id();
        let done = Arc::new((Mutex::new(None), Condvar::new()));
        let done2 = done.clone();
        let gone = Arc::new(Mutex::new(false));
        let gone2 = gone.clone();
        std::thread::Builder::new()
            .name("dhruva-plugin-reap".into())
            .spawn(move || {
                wait_exited_no_reap(pid);
                *lock(&gone2) = true;
                let st = child.wait().ok();
                *lock(&done2.0) = Some(st);
                done2.1.notify_all();
            })?;
        lock(&self.procs).insert(
            kind,
            Proc {
                pid,
                killed: false,
                gone,
                done,
            },
        );
        Ok(HostConn {
            stream: parent,
            pid: Some(pid),
        })
    }

    fn kill(&self, kind: HostKind) {
        if let Some(p) = lock(&self.procs).get_mut(&kind) {
            p.kill();
        }
    }

    fn exit_reason(&self, kind: HostKind) -> ExitReason {
        let (done, killed_before) = {
            let procs = lock(&self.procs);
            let Some(p) = procs.get(&kind) else {
                return ExitReason::Unknown;
            };
            (p.done.clone(), p.killed)
        };
        let probe = Proc {
            pid: 0,
            killed: killed_before,
            gone: Arc::new(Mutex::new(true)),
            done,
        };
        let status = match probe.wait(EXIT_WAIT) {
            Some(s) => s,
            None => {
                // Its socket is closed but it is still there: end it.
                if let Some(p) = lock(&self.procs).get_mut(&kind) {
                    p.kill();
                }
                match probe.wait(KILL_WAIT) {
                    Some(s) => s,
                    None => return ExitReason::Unknown,
                }
            }
        };
        let killed = lock(&self.procs).get(&kind).is_some_and(|p| p.killed);
        let Some(st) = status else {
            return ExitReason::Unknown;
        };
        match (st.signal(), st.code()) {
            (Some(s), _) if s == libc::SIGKILL => {
                if killed {
                    ExitReason::KilledByUs
                } else {
                    ExitReason::KilledBySystem
                }
            }
            (Some(_), _) => ExitReason::Crashed,
            (None, Some(4)) => ExitReason::Stuck,
            (None, Some(0)) => ExitReason::Unknown,
            (None, _) => ExitReason::Crashed,
        }
    }

    fn check_jit(&self) -> Result<(), String> {
        self.jit.get_or_init(|| self.probe()).clone()
    }

    fn memory(&self, kind: HostKind) -> Option<HostMemory> {
        let pid = {
            let procs = lock(&self.procs);
            let p = procs.get(&kind)?;
            if p.exited() {
                return None;
            }
            p.pid
        };
        let statm = std::fs::read_to_string(format!("/proc/{pid}/statm")).ok()?;
        let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
        // SAFETY: plain system call.
        let page = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
        Some(HostMemory {
            total_bytes: pages.saturating_mul(page),
            per_plugin: Vec::new(),
        })
    }
}

/// Runs the host on threads in this process. Tests only.
#[cfg(feature = "in-process-host")]
#[derive(Default)]
pub struct InProcessLauncher {
    runs: Mutex<HashMap<HostKind, Run>>,
    /// Worker threads of each host; `None`: as on a real device.
    workers: Option<usize>,
}

#[cfg(feature = "in-process-host")]
struct Run {
    killer: UnixStream,
    killed: bool,
    handle: Option<std::thread::JoinHandle<Result<(), dhruva_plugin_host::HostExit>>>,
}

#[cfg(feature = "in-process-host")]
impl InProcessLauncher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Hosts with this many worker threads. The engine is told the same
    /// number by `PluginHooks::workers`.
    pub fn with_workers(workers: usize) -> Self {
        InProcessLauncher {
            workers: Some(workers),
            ..Self::default()
        }
    }
}

#[cfg(feature = "in-process-host")]
impl HostLauncher for InProcessLauncher {
    fn launch(&self, kind: HostKind) -> io::Result<HostConn> {
        let (engine_end, host_end) = UnixStream::pair()?;
        let killer = host_end.try_clone()?;
        let mut cfg = dhruva_plugin_host::HostConfig::default();
        if let Some(n) = self.workers {
            cfg.workers = n;
        }
        let handle = std::thread::Builder::new()
            .name("dhruva-plugin-host-inproc".into())
            .spawn(move || dhruva_plugin_host::run(host_end, cfg))?;
        lock(&self.runs).insert(
            kind,
            Run {
                killer,
                killed: false,
                handle: Some(handle),
            },
        );
        Ok(HostConn {
            stream: engine_end,
            pid: None,
        })
    }

    fn kill(&self, kind: HostKind) {
        if let Some(r) = lock(&self.runs).get_mut(&kind) {
            r.killed = true;
            let _ = r.killer.shutdown(std::net::Shutdown::Both);
        }
    }

    fn exit_reason(&self, kind: HostKind) -> ExitReason {
        let (handle, killed) = {
            let mut runs = lock(&self.runs);
            let Some(r) = runs.get_mut(&kind) else {
                return ExitReason::Unknown;
            };
            (r.handle.take(), r.killed)
        };
        let Some(handle) = handle else {
            return ExitReason::Unknown;
        };
        match handle.join() {
            Ok(Ok(())) if killed => ExitReason::KilledByUs,
            Ok(Ok(())) => ExitReason::Unknown,
            Ok(Err(dhruva_plugin_host::HostExit::Stuck)) => ExitReason::Stuck,
            Ok(Err(_)) | Err(_) => {
                if killed {
                    ExitReason::KilledByUs
                } else {
                    ExitReason::Crashed
                }
            }
        }
    }
}

/// Spawn, trying again a few times when the program file is still open for
/// writing by a forked sibling ("text file busy"): that clears in
/// milliseconds.
fn spawn_retry(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) && tries < 50 => {
                tries += 1;
                std::thread::yield_now();
                std::thread::park_timeout(std::time::Duration::from_millis(10));
            }
            r => return r,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done_proc(pid: u32, exited: bool) -> Proc {
        Proc {
            pid,
            killed: false,
            gone: Arc::new(Mutex::new(exited)),
            done: Arc::new((Mutex::new(None), Condvar::new())),
        }
    }

    #[test]
    fn kill_after_the_child_is_gone_signals_nothing() {
        // The pid is this test process: a signal would end the run.
        let mut p = done_proc(std::process::id(), true);
        assert!(!p.kill());
        assert!(p.killed);
    }

    #[test]
    fn kill_before_it_is_gone_signals() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let mut p = done_proc(child.id(), false);
        assert!(p.kill());
        child.wait().unwrap();
    }

    #[test]
    fn waiting_without_reaping_leaves_a_zombie_the_pid_stays_ours() {
        let mut child = Command::new("true").spawn().unwrap();
        let pid = child.id();
        wait_exited_no_reap(pid);
        // Still in the process table, so the pid cannot be reused yet.
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        assert!(stat.contains(") Z "), "{stat}");
        child.wait().unwrap();
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
    }
}
