// SPDX-License-Identifier: GPL-3.0-or-later

//! Allow over a VPN: the switch, and `dhruvad serve`, the server it starts
//! for AI apps on other devices. The server is a process of its own, which
//! goes on when Dhruva closes and stops by itself once the switch is off.
//! Nothing here takes an engine lock.

use std::fs::OpenOptions;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use dhruva_ai_tools::vpn::{
    Found, SERVE_LOCK_FILE, Switch, VpnState, begin_replacing, build_id, finish_replacing,
    is_replacing, read_status, read_switch, save_switch,
};
use rustix::fs::{FlockOperation, OFlags, flock};
use rustix::io::Errno;

use crate::api::{BridgeError, BridgeErrorKind, VpnChoice, VpnServerState, VpnStatus};

/// A server of another version, or another build of it, is replaced.
const VERSION: &str = env!("CARGO_PKG_VERSION");
const DID_NOT_STOP: &str = "Dhruva's MCP server did not stop. Restart this computer.";
/// The longest wait for a server to go, or to say what it is.
const SERVER_TIME: Duration = Duration::from_secs(2);
const LOOK_EVERY: Duration = Duration::from_millis(50);
const NICE: i32 = 10;

#[derive(Clone)]
pub(super) struct Vpn(Arc<Inner>);

struct Inner {
    /// Dhruva's data folder.
    data_dir: PathBuf,
    /// The server's folder.
    own_dir: Option<PathBuf>,
    program: Mutex<PathBuf>,
    /// The build of `program`, hashed once.
    build: Mutex<Option<String>>,
    /// One change of the switch at a time, a replacement included.
    switching: Mutex<()>,
    /// Servers this Dhruva started that still run, and starts under way.
    children: AtomicUsize,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn error(kind: BridgeErrorKind, message: impl Into<String>) -> BridgeError {
    BridgeError {
        kind,
        message: message.into(),
    }
}

/// `dhruvad` ships in `lib/` beside Dhruva.
fn server_program() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("lib/dhruvad")))
        // Never looked for on the PATH.
        .unwrap_or_else(|| PathBuf::from("/nonexistent/dhruvad"))
}

/// A running server holds its lock.
fn held(own_dir: &Path) -> bool {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(own_dir.join(SERVE_LOCK_FILE));
    file.is_ok_and(|file| {
        flock(&file, FlockOperation::NonBlockingLockShared) == Err(Errno::WOULDBLOCK)
    })
}

/// Whether no server is left, waiting [`SERVER_TIME`] for it.
fn gone(own_dir: &Path) -> bool {
    let until = Instant::now() + SERVER_TIME;
    while held(own_dir) {
        if Instant::now() >= until {
            return false;
        }
        thread::sleep(LOOK_EVERY);
    }
    true
}

/// Mark every file but standard input, output and error to close when the
/// server starts: a library may have opened one of Dhruva's without that.
fn close_on_exec() -> io::Result<()> {
    // SAFETY: both only change a flag of this process's own descriptors, and
    // neither allocates, so they may run between fork and exec.
    unsafe {
        let all = libc::syscall(
            libc::SYS_close_range,
            3 as libc::c_uint,
            libc::c_uint::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        );
        if all != 0 {
            // A kernel before 5.11.
            let most = libc::sysconf(libc::_SC_OPEN_MAX).clamp(1024, 65_536) as i32;
            for fd in 3..most {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
        }
    }
    Ok(())
}

fn start(program: &Path, data_dir: &Path) -> io::Result<Child> {
    let mut command = Command::new(program);
    command
        .arg("serve")
        .arg("--dhruva-data")
        .arg(data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: see `close_on_exec`.
    unsafe { command.pre_exec(close_on_exec) };
    let mut tries = 0;
    loop {
        match command.spawn() {
            // Just written, by an update.
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                tries += 1;
                thread::sleep(LOOK_EVERY);
            }
            done => return done,
        }
    }
}

impl Vpn {
    pub(super) fn new(data_dir: &Path, own_dir: Option<PathBuf>) -> Self {
        Vpn(Arc::new(Inner {
            data_dir: data_dir.to_path_buf(),
            own_dir,
            program: Mutex::new(server_program()),
            build: Mutex::default(),
            switching: Mutex::default(),
            children: AtomicUsize::new(0),
        }))
    }

    #[cfg(test)]
    pub(super) fn set_program(&self, program: &Path) {
        *lock(&self.0.program) = program.to_path_buf();
        *lock(&self.0.build) = None;
    }

    /// What a server of this Dhruva says of its build.
    fn build(&self) -> String {
        let program = lock(&self.0.program).clone();
        lock(&self.0.build)
            .get_or_insert_with(|| build_id(VERSION, &program))
            .clone()
    }

    /// Run `work` on a thread of its own, counted while it runs.
    fn on_a_thread(&self, work: impl FnOnce(&Vpn) + Send + 'static) {
        self.0.children.fetch_add(1, Ordering::SeqCst);
        let vpn = self.clone();
        let started = thread::Builder::new()
            .name("ai-server".to_string())
            .spawn(move || {
                // On Linux this is the calling thread alone.
                let _ = rustix::process::setpriority_process(None, NICE);
                work(&vpn);
                vpn.0.children.fetch_sub(1, Ordering::SeqCst);
            });
        if let Err(e) = started {
            self.0.children.fetch_sub(1, Ordering::SeqCst);
            eprintln!("dhruva: AI apps on other devices can't ask: {e}");
        }
    }

    /// Start a server, and wait for it so that no dead process is left. One
    /// that finds another running ends at once.
    fn serve(&self) {
        self.on_a_thread(|vpn| {
            let program = lock(&vpn.0.program).clone();
            match start(&program, &vpn.0.data_dir) {
                Ok(mut server) => {
                    let _ = server.wait();
                }
                Err(e) => eprintln!("dhruva: AI apps on other devices can't ask: {e}"),
            }
        });
    }

    /// Dhruva has opened. Returns at once.
    pub(super) fn opened(&self) {
        if read_switch(&self.0.data_dir).on || is_replacing(&self.0.data_dir) {
            self.on_a_thread(Vpn::start_at_open);
        }
    }

    /// With the switch on, have a server of this version running. A
    /// replacement that did not end is ended first.
    fn start_at_open(&self) {
        let _one = lock(&self.0.switching);
        let switch = read_switch(&self.0.data_dir);
        let Some(own) = &self.0.own_dir else {
            return;
        };
        if !switch.on {
            if is_replacing(&self.0.data_dir) && self.finish(own) {
                self.serve();
            }
            return;
        }
        // Hashed before anything is waited for.
        let build = self.build();
        // One just started has not said its version yet.
        let until = Instant::now() + SERVER_TIME;
        while held(own) {
            match read_status(own) {
                Some(status) if status.version == build => return,
                None if Instant::now() < until => thread::sleep(LOOK_EVERY),
                _ => {
                    if self.replace(own) {
                        self.serve();
                    }
                    return;
                }
            }
        }
        self.serve();
    }

    /// Turn the running server off and the switch on again. When it does not
    /// go, the switch stays off until the next open.
    fn replace(&self, own: &Path) -> bool {
        match begin_replacing(&self.0.data_dir) {
            Ok(true) => self.finish(own),
            // Turned off meanwhile.
            Ok(false) => false,
            Err(e) => {
                eprintln!("dhruva: AI apps on other devices can't ask: {e}");
                false
            }
        }
    }

    /// The switch on again, once the old server has gone. False also when a
    /// person has written the switch meanwhile.
    fn finish(&self, own: &Path) -> bool {
        let done = if gone(own) {
            finish_replacing(&self.0.data_dir).map_err(|e| e.to_string())
        } else {
            Err(DID_NOT_STOP.to_string())
        };
        done.unwrap_or_else(|e| {
            eprintln!("dhruva: AI apps on other devices can't ask: {e}");
            false
        })
    }

    pub(super) fn status(&self) -> VpnStatus {
        let mut shown = VpnStatus {
            state: VpnServerState::Off,
            url: None,
            device: None,
            choices: Vec::new(),
            forwarded: false,
        };
        if !read_switch(&self.0.data_dir).on {
            // Off only until an old server has gone: the person left it on,
            // and it is shown so, or it would turn on by itself.
            if is_replacing(&self.0.data_dir) {
                shown.state = if self.0.children.load(Ordering::SeqCst) > 0 {
                    VpnServerState::Starting
                } else {
                    VpnServerState::Failed
                };
            }
            return shown;
        }
        let said = self.0.own_dir.as_deref().and_then(read_status);
        let coming = self.0.children.load(Ordering::SeqCst) > 0;
        let build = self.build();
        let Some(said) = said.filter(|s| s.version == build) else {
            // None yet, or one that is about to be replaced.
            let held = self.0.own_dir.as_deref().is_some_and(held);
            let silent = held && self.0.own_dir.as_deref().and_then(read_status).is_none();
            shown.state = if coming || silent {
                VpnServerState::Starting
            } else {
                VpnServerState::Failed
            };
            return shown;
        };
        shown.forwarded = said.forwarded;
        shown.state = match said.state {
            VpnState::Off | VpnState::Starting => VpnServerState::Starting,
            VpnState::NoVpn => VpnServerState::NoVpn,
            VpnState::Choose(found) => {
                shown.choices = found
                    .into_iter()
                    .map(|f| VpnChoice {
                        device: f.device,
                        address: f.address.to_string(),
                    })
                    .collect();
                VpnServerState::Choose
            }
            VpnState::On { url, device } => {
                shown.url = Some(url);
                shown.device = Some(device);
                VpnServerState::Listening
            }
            VpnState::PortInUse => VpnServerState::PortInUse,
            VpnState::Failed(_) => VpnServerState::Failed,
        };
        shown
    }

    /// The VPN the person picked, if the server still offers it: the same
    /// device with the same address.
    fn offered(&self, pick: &VpnChoice) -> Option<Found> {
        match read_status(self.0.own_dir.as_deref()?)?.state {
            VpnState::Choose(found) => found
                .into_iter()
                .find(|f| f.device == pick.device && f.address.to_string() == pick.address),
            _ => None,
        }
    }

    pub(super) fn set(&self, on: bool, pick: Option<&VpnChoice>) -> Result<(), BridgeError> {
        let _one = lock(&self.0.switching);
        let save = |switch: Switch| {
            save_switch(&self.0.data_dir, &switch)
                .map_err(|e| error(BridgeErrorKind::Store, e.to_string()))
        };
        if !on {
            // The pick goes too: it is asked again.
            save(Switch::default())?;
            return match &self.0.own_dir {
                Some(own) if !gone(own) => Err(error(BridgeErrorKind::Busy, DID_NOT_STOP)),
                _ => Ok(()),
            };
        }
        if self.0.own_dir.is_none() {
            return Err(error(BridgeErrorKind::Store, "No home folder: set HOME."));
        }
        let device =
            match pick {
                Some(pick) => Some(self.offered(pick).ok_or_else(|| {
                    error(BridgeErrorKind::NotFound, "That VPN is no longer there.")
                })?),
                None => read_switch(&self.0.data_dir).device,
            };
        save(Switch { on: true, device })?;
        self.serve();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File, OpenOptions};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::channel;
    use std::thread;
    use std::time::{Duration, Instant};

    use chrono::Utc;
    use dhruva_ai_tools::vpn::{
        Found, SERVE_LOCK_FILE, STATUS_FILE, Status, Switch, VpnState, begin_replacing, build_id,
        read_switch, save_switch,
    };
    use dhruva_core::LatLon;
    use dhruva_engine::{AnchorState, Engine, EngineConfig, FixSource, PositionFix};
    use rustix::fs::{FlockOperation, flock};
    use tempfile::TempDir;

    use super::{SERVER_TIME, VERSION};
    use crate::api::{BridgeErrorKind, VpnChoice, VpnServerState};
    use crate::connected_apps::ConnectedApps;

    const WAIT: Duration = Duration::from_secs(10);

    fn data(dir: &TempDir) -> PathBuf {
        dir.path().join("data")
    }

    fn own(dir: &TempDir) -> PathBuf {
        dir.path().join("own")
    }

    /// A stand-in for `dhruvad`: `body` is run with `$OUT` the test's folder.
    fn program(dir: &TempDir, body: &str) -> PathBuf {
        let path = dir.path().join("dhruvad");
        let out = dir.path().display();
        fs::write(&path, format!("#!/bin/sh\nOUT='{out}'\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    /// Records each start and its arguments.
    const RECORD: &str = "echo \"$@\" >> \"$OUT/started\"";

    fn apps(dir: &TempDir, body: &str) -> ConnectedApps {
        let apps = ConnectedApps::with_own_dir(&data(dir), Some(own(dir)));
        apps.set_server_program(&program(dir, body));
        apps
    }

    fn until(what: &str, ready: impl Fn() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < WAIT, "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn starts(dir: &TempDir) -> Vec<String> {
        fs::read_to_string(dir.path().join("started"))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    /// Hold the server's lock, as a running server does.
    fn hold_lock(dir: &TempDir) -> File {
        fs::create_dir_all(own(dir)).unwrap();
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(own(dir).join(SERVE_LOCK_FILE))
            .unwrap();
        flock(&file, FlockOperation::NonBlockingLockExclusive).unwrap();
        file
    }

    fn write_status(dir: &TempDir, version: &str, state: VpnState, forwarded: bool) {
        let status = Status {
            v: 1,
            version: version.into(),
            state,
            forwarded,
        };
        let path = own(dir).join(STATUS_FILE);
        fs::write(&path, serde_json::to_vec(&status).unwrap()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// What a server started from the test's program says of itself.
    fn this_build(dir: &TempDir) -> String {
        build_id(VERSION, &dir.path().join("dhruvad"))
    }

    fn switch_on(dir: &TempDir, device: Option<Found>) {
        save_switch(&data(dir), &Switch { on: true, device }).unwrap();
    }

    fn wg0() -> Found {
        Found {
            device: "wg0".into(),
            address: "10.8.0.2".parse().unwrap(),
        }
    }

    #[test]
    fn on_saves_the_switch_and_starts_the_server() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, RECORD);
        assert_eq!(apps.vpn_status().unwrap().state, VpnServerState::Off);
        apps.set_vpn(true, None).unwrap();
        assert!(read_switch(&data(&dir)).on);
        until("not started", || !starts(&dir).is_empty());
        assert_eq!(
            starts(&dir),
            [format!("serve --dhruva-data {}", data(&dir).display())]
        );
        // It ended without saying anything.
        until("still starting", || {
            apps.vpn_status().unwrap().state == VpnServerState::Failed
        });
    }

    #[test]
    fn a_server_that_can_not_be_started_has_stopped() {
        let dir = TempDir::new().unwrap();
        let apps = ConnectedApps::with_own_dir(&data(&dir), Some(own(&dir)));
        apps.set_server_program(&dir.path().join("not-there"));
        apps.set_vpn(true, None).unwrap();
        until("still starting", || {
            apps.vpn_status().unwrap().state == VpnServerState::Failed
        });
    }

    #[test]
    fn the_status_is_the_servers() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, RECORD);
        switch_on(&dir, None);
        let _server = hold_lock(&dir);
        // Held, and nothing said yet.
        assert_eq!(apps.vpn_status().unwrap().state, VpnServerState::Starting);
        let on = VpnState::On {
            url: "http://100.101.2.3:8725/mcp".into(),
            device: "tailscale0".into(),
        };
        write_status(&dir, &this_build(&dir), on, true);
        let status = apps.vpn_status().unwrap();
        assert_eq!(status.state, VpnServerState::Listening);
        assert_eq!(status.url.as_deref(), Some("http://100.101.2.3:8725/mcp"));
        assert_eq!(status.device.as_deref(), Some("tailscale0"));
        assert!(status.forwarded);
        for (said, shown) in [
            (VpnState::NoVpn, VpnServerState::NoVpn),
            (VpnState::PortInUse, VpnServerState::PortInUse),
            (VpnState::Failed("x".into()), VpnServerState::Failed),
            (VpnState::Starting, VpnServerState::Starting),
        ] {
            write_status(&dir, &this_build(&dir), said, false);
            assert_eq!(apps.vpn_status().unwrap().state, shown);
        }
    }

    #[test]
    fn a_picked_vpn_is_saved_with_the_address_it_had() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, RECORD);
        switch_on(&dir, None);
        let _server = hold_lock(&dir);
        write_status(
            &dir,
            &this_build(&dir),
            VpnState::Choose(vec![wg0()]),
            false,
        );
        let status = apps.vpn_status().unwrap();
        assert_eq!(status.state, VpnServerState::Choose);
        assert_eq!(status.choices[0].device, "wg0");
        assert_eq!(status.choices[0].address, "10.8.0.2");

        let choice = |device: &str, address: &str| VpnChoice {
            device: device.into(),
            address: address.into(),
        };
        // Not offered, and offered with another address now.
        for gone in [choice("tun9", "10.8.0.2"), choice("wg0", "10.8.0.9")] {
            let err = apps.set_vpn(true, Some(gone)).unwrap_err();
            assert_eq!(err.kind, BridgeErrorKind::NotFound);
            assert_eq!(read_switch(&data(&dir)).device, None);
        }
        apps.set_vpn(true, Some(choice("wg0", "10.8.0.2"))).unwrap();
        assert_eq!(read_switch(&data(&dir)).device, Some(wg0()));
    }

    #[test]
    fn off_waits_for_the_server_to_go() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, RECORD);
        switch_on(&dir, Some(wg0()));
        let server = hold_lock(&dir);
        let gone = Arc::new(AtomicBool::new(false));
        let (theirs, path) = (gone.clone(), data(&dir));
        let stopping = thread::spawn(move || {
            until("the switch stayed on", || !read_switch(&path).on);
            thread::sleep(Duration::from_millis(300));
            theirs.store(true, Ordering::SeqCst);
            drop(server);
        });
        apps.set_vpn(false, None).unwrap();
        assert!(gone.load(Ordering::SeqCst), "did not wait");
        stopping.join().unwrap();
        // A person's off forgets the pick: it is asked again.
        assert_eq!(read_switch(&data(&dir)), Switch::default());

        // One that does not go.
        switch_on(&dir, None);
        let _stuck = hold_lock(&dir);
        let start = Instant::now();
        let err = apps.set_vpn(false, None).unwrap_err();
        assert!(start.elapsed() >= Duration::from_secs(2));
        assert!(start.elapsed() < Duration::from_secs(4));
        assert_eq!(
            err.message,
            "Dhruva's MCP server did not stop. Restart this computer."
        );
        assert!(!read_switch(&data(&dir)).on);
    }

    fn engine(dir: &TempDir) -> Arc<Engine> {
        let mut cfg = EngineConfig::new(data(dir), vec![]);
        cfg.no_tides = true;
        Arc::new(Engine::open(cfg).unwrap())
    }

    #[test]
    fn an_older_server_is_replaced() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, RECORD);
        switch_on(&dir, Some(wg0()));
        let server = hold_lock(&dir);
        write_status(&dir, "0.0.1", VpnState::NoVpn, false);
        assert_eq!(apps.vpn_status().unwrap().state, VpnServerState::Failed);
        let was_off = Arc::new(AtomicBool::new(false));
        let (theirs, path) = (was_off.clone(), data(&dir));
        let old = thread::spawn(move || {
            until("not turned off", || !read_switch(&path).on);
            theirs.store(true, Ordering::SeqCst);
            drop(server);
        });
        apps.attach(&engine(&dir));
        old.join().unwrap();
        until("no new server", || !starts(&dir).is_empty());
        assert!(was_off.load(Ordering::SeqCst));
        // On again, over the same VPN.
        assert_eq!(
            read_switch(&data(&dir)),
            Switch {
                on: true,
                device: Some(wg0())
            }
        );
    }

    /// Dhruva ended between turning the switch off and on again.
    #[test]
    fn a_replacement_left_unfinished_is_finished_at_the_next_open() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, RECORD);
        switch_on(&dir, Some(wg0()));
        assert!(begin_replacing(&data(&dir)).unwrap());
        apps.attach(&engine(&dir));
        until("no new server", || !starts(&dir).is_empty());
        let on = Switch {
            on: true,
            device: Some(wg0()),
        };
        assert_eq!(read_switch(&data(&dir)), on);
    }

    #[test]
    fn a_server_that_would_not_go_is_replaced_at_the_next_open() {
        let dir = TempDir::new().unwrap();
        let first = apps(&dir, RECORD);
        switch_on(&dir, None);
        let server = hold_lock(&dir);
        write_status(&dir, "0.0.1", VpnState::NoVpn, false);
        first.attach(&engine(&dir));
        until("not turned off", || !read_switch(&data(&dir)).on);
        // Longer than Dhruva waits for it: it gives up. The switch still
        // shows as the person left it, with a server that stopped.
        thread::sleep(SERVER_TIME + Duration::from_millis(500));
        assert!(!read_switch(&data(&dir)).on);
        assert_eq!(first.vpn_status().unwrap().state, VpnServerState::Failed);
        assert!(starts(&dir).is_empty());
        drop(first);
        drop(server);
        let next = apps(&dir, RECORD);
        next.attach(&engine(&dir));
        until("not on again", || read_switch(&data(&dir)).on);
        until("no new server", || !starts(&dir).is_empty());
    }

    #[test]
    fn off_after_a_failed_replacement_is_off_for_good() {
        let dir = TempDir::new().unwrap();
        let first = apps(&dir, RECORD);
        switch_on(&dir, Some(wg0()));
        let server = hold_lock(&dir);
        write_status(&dir, "0.0.1", VpnState::NoVpn, false);
        first.attach(&engine(&dir));
        until("not failed", || {
            !read_switch(&data(&dir)).on
                && first.vpn_status().unwrap().state == VpnServerState::Failed
        });
        // The person taps it off. The old server is still there.
        assert!(first.set_vpn(false, None).is_err());
        assert_eq!(first.vpn_status().unwrap().state, VpnServerState::Off);
        drop(first);
        drop(server);
        let next = apps(&dir, RECORD);
        next.attach(&engine(&dir));
        thread::sleep(Duration::from_millis(500));
        assert_eq!(read_switch(&data(&dir)), Switch::default());
        assert!(starts(&dir).is_empty());
    }

    #[test]
    fn a_persons_off_during_a_replacement_stays() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, RECORD);
        switch_on(&dir, None);
        let server = hold_lock(&dir);
        write_status(&dir, "0.0.1", VpnState::NoVpn, false);
        apps.attach(&engine(&dir));
        until("not turned off", || !read_switch(&data(&dir)).on);
        // Another window of Dhruva.
        save_switch(&data(&dir), &Switch::default()).unwrap();
        drop(server);
        thread::sleep(Duration::from_millis(500));
        assert_eq!(read_switch(&data(&dir)), Switch::default());
        assert!(starts(&dir).is_empty());
    }

    #[test]
    fn a_server_of_this_version_is_left_running() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, RECORD);
        switch_on(&dir, None);
        let _server = hold_lock(&dir);
        write_status(&dir, &this_build(&dir), VpnState::NoVpn, false);
        apps.attach(&engine(&dir));
        thread::sleep(Duration::from_millis(500));
        assert!(read_switch(&data(&dir)).on);
        assert!(starts(&dir).is_empty());
    }

    /// A nightly has the version of the one before it.
    #[test]
    fn another_build_of_this_version_is_replaced() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, RECORD);
        switch_on(&dir, None);
        let server = hold_lock(&dir);
        let old = build_id(VERSION, &std::env::current_exe().unwrap());
        assert_ne!(old, this_build(&dir));
        write_status(&dir, &old, VpnState::NoVpn, false);
        apps.attach(&engine(&dir));
        until("not turned off", || !read_switch(&data(&dir)).on);
        drop(server);
        until("no new server", || !starts(&dir).is_empty());
    }

    #[test]
    fn opening_with_the_switch_off_starts_nothing() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, RECORD);
        apps.attach(&engine(&dir));
        thread::sleep(Duration::from_millis(500));
        assert!(starts(&dir).is_empty());
    }

    #[test]
    fn opening_with_the_switch_on_does_not_delay_a_restored_watch() {
        let dir = TempDir::new().unwrap();
        {
            let first = engine(&dir);
            assert!(first.wait_for_data_open(WAIT));
            let here = LatLon {
                lat: 10.5,
                lon: 70.25,
            };
            first.set_boat_gps(true).unwrap();
            first.push_fix(PositionFix {
                time: Utc::now(),
                pos: here,
                sog_kn: Some(0.0),
                cog_deg: None,
                accuracy_m: Some(5.0),
                source: FixSource::Device,
            });
            first.arm_anchor(Some(here), 40.0).unwrap();
        }
        // An old server that will not stop: the longest a start can take.
        switch_on(&dir, None);
        let _server = hold_lock(&dir);
        write_status(&dir, "0.0.1", VpnState::NoVpn, false);
        let apps = apps(&dir, RECORD);

        let engine = engine(&dir);
        let start = Instant::now();
        apps.attach(&engine);
        assert!(start.elapsed() < Duration::from_millis(500));
        assert!(engine.wait_for_data_open(WAIT));
        assert!(matches!(
            engine.anchor_state(),
            AnchorState::Watching { .. }
        ));
        // While it waits for the old server no engine lock is held.
        until("not turned off", || !read_switch(&data(&dir)).on);
        assert!(!engine.core_held() && !engine.data_lock_held());
        // Closing does not wait for it either.
        let start = Instant::now();
        drop(apps);
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    /// The switch, the status and a new key, while the engine's `data` and
    /// `core` locks are held.
    #[test]
    fn vpn_calls_take_no_engine_lock() {
        let dir = TempDir::new().unwrap();
        let armed = Arc::new(AtomicBool::new(false));
        let (held_tx, held) = channel();
        let (release, released) = channel::<()>();
        let released = std::sync::Mutex::new(released);
        let mut cfg = EngineConfig::new(data(&dir), vec![]);
        cfg.no_tides = true;
        let in_clock = armed.clone();
        cfg.clock = Some(Arc::new(move || {
            if thread::current().name() == Some("holder") && in_clock.swap(false, Ordering::SeqCst)
            {
                held_tx.send(()).unwrap();
                let _ = released.lock().unwrap().recv();
            }
            Utc::now()
        }));
        let engine = Arc::new(Engine::open(cfg).unwrap());
        assert!(engine.wait_for_data_open(WAIT));
        engine.set_start_track_pause(Some(Arc::new(move || {
            armed.store(true, Ordering::SeqCst);
        })));
        let holder = {
            let engine = engine.clone();
            thread::Builder::new()
                .name("holder".to_string())
                .spawn(move || engine.start_track("T").map(|_| ()))
                .unwrap()
        };
        held.recv_timeout(WAIT).unwrap();
        assert!(engine.core_held() && engine.data_lock_held());

        let (done_tx, done) = channel();
        let calls = thread::spawn(move || {
            let apps = apps(&dir, RECORD);
            apps.set_vpn(true, None).unwrap();
            apps.open().unwrap();
            apps.new_vpn_key("Phone app").unwrap();
            apps.vpn_status().unwrap();
            apps.set_vpn(false, None).unwrap();
            apps.close();
            done_tx.send(()).unwrap();
        });
        let result = done.recv_timeout(Duration::from_secs(20));
        release.send(()).unwrap();
        holder.join().unwrap().unwrap();
        calls.join().unwrap();
        result.unwrap();
    }

    fn pid(dir: &TempDir) -> Option<u32> {
        let text = fs::read_to_string(dir.path().join("pid")).ok()?;
        text.strip_suffix('\n')?.parse().ok()
    }

    fn running(pid: u32) -> bool {
        fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z "))
    }

    fn stop(pid: u32) {
        let pid = rustix::process::Pid::from_raw(pid as i32).unwrap();
        rustix::process::kill_process(pid, rustix::process::Signal::KILL).unwrap();
    }

    #[test]
    fn server_goes_on_when_dhruva_closes() {
        let dir = TempDir::new().unwrap();
        let apps = apps(&dir, "echo $$ > \"$OUT/pid\"\nexec sleep 60");
        apps.set_vpn(true, None).unwrap();
        until("not started", || pid(&dir).is_some());
        let server = pid(&dir).unwrap();
        let start = Instant::now();
        drop(apps);
        assert!(start.elapsed() < Duration::from_secs(1));
        thread::sleep(Duration::from_millis(200));
        let still = running(server);
        stop(server);
        assert!(still, "closing stopped the server");
        // It is waited for: no dead process is left.
        until("a dead process is left", || {
            !Path::new(&format!("/proc/{server}")).exists()
        });
    }

    #[test]
    fn the_child_holds_no_file_of_dhruvas() {
        let dir = TempDir::new().unwrap();
        // Opened so that a child would get it, as a library's file may be.
        let secret = dir.path().join("dhruvas-own-file");
        let held = rustix::fs::open(
            &secret,
            rustix::fs::OFlags::WRONLY | rustix::fs::OFlags::CREATE,
            rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
        )
        .unwrap();
        let apps = apps(
            &dir,
            "ls -l /proc/self/fd > \"$OUT/fds.tmp\"\nmv \"$OUT/fds.tmp\" \"$OUT/fds\"",
        );
        apps.set_vpn(true, None).unwrap();
        until("not started", || dir.path().join("fds").exists());
        let fds = fs::read_to_string(dir.path().join("fds")).unwrap();
        drop(held);
        assert!(!fds.contains("dhruvas-own-file"), "{fds}");
        for fd in [" 0 -> /dev/null", " 2 -> /dev/null"] {
            assert!(fds.contains(fd), "{fds}");
        }
    }
}
