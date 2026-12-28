// SPDX-License-Identifier: GPL-3.0-or-later

//! The socket between Dhruva and the MCP server. It exists only while a
//! person holds the gate open, and it gives nothing away: it only puts a
//! request in front of the person. Being let in is read from the list.
//!
//! One line of JSON each way. Nothing here takes an engine lock.

use std::collections::{HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{FlockOperation, Mode, OFlags, flock};
use rustix::io::Errno;
use rustix::net::sockopt::{Timeout, set_socket_timeout};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
use rustix::time::{ClockId, clock_gettime};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::gate::{
    Allow, AppKey, GateError, Grants, clean_name, code, is_key_hash, make_private_folder,
    open_lock_file,
};

const SOCKET_FILE: &str = "ai.sock";
const LOCK_FILE: &str = "ai.sock.lock";
/// How long the gate stays open.
const OPEN_FOR: Duration = Duration::from_secs(10 * 60);
/// How long one line may take, each way.
const LINE_TIME: Duration = Duration::from_secs(2);
const MAX_LINE: usize = 4096;
const MAX_CALLERS: usize = 4;
/// The longest path a Unix socket address holds.
const MAX_SOCKET_PATH: usize = 107;
/// How often the window looks at the clock when nothing happens.
const TICK: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingEvent {
    /// An app asks to be let in. Answer it with [`Window::answer`].
    Request {
        id: Uuid,
        name: String,
        code: String,
    },
    /// The gate has shut.
    Closed,
}

/// What [`ask`] got back. None of these lets an app in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Shut,
    Waiting { code: String },
    Refused,
    Busy,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    v: u32,
    name: String,
    key_sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    v: u32,
    state: State,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Waiting,
    Refused,
    Busy,
}

/// Time since some fixed point. It never goes back.
type Clock = Box<dyn Fn() -> Duration + Send + Sync>;

/// Time since start-up, counting time asleep: a laptop shut with the gate open
/// must not wake with it still open.
fn boot_time() -> Duration {
    let now = clock_gettime(ClockId::Boottime);
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

struct Pending {
    id: Uuid,
    name: String,
    key_sha256: String,
}

#[derive(Default)]
struct Requests {
    /// The one request a person is being shown.
    pending: Option<Pending>,
    /// Keys a person refused. Only a person's tap adds one.
    refused: HashSet<String>,
}

struct Shared {
    requests: Mutex<Requests>,
    shut: AtomicBool,
    clock: Clock,
    until: Duration,
    /// Only a caller running as this user is heard.
    uid: u32,
}

impl Shared {
    fn is_shut(&self) -> bool {
        self.shut.load(Ordering::SeqCst) || (self.clock)() >= self.until
    }

    fn requests(&self) -> MutexGuard<'_, Requests> {
        self.requests.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The gate, held open. Dropping it shuts the gate.
pub struct Window {
    shared: Arc<Shared>,
    grants: Grants,
    wake: UnixStream,
    thread: Option<JoinHandle<()>>,
}

impl Window {
    /// Open the gate in Dhruva's data folder for 10 minutes.
    pub fn open(dhruva_data: &Path, on: Sender<PairingEvent>) -> Result<Window, GateError> {
        let uid = rustix::process::getuid().as_raw();
        Window::start(dhruva_data, on, uid, Box::new(boot_time))
    }

    /// For tests: the same, hearing callers of user `uid` and telling the
    /// time by `clock`.
    #[doc(hidden)]
    pub fn open_with_clock(
        dhruva_data: &Path,
        on: Sender<PairingEvent>,
        uid: u32,
        clock: impl Fn() -> Duration + Send + Sync + 'static,
    ) -> Result<Window, GateError> {
        Window::start(dhruva_data, on, uid, Box::new(clock))
    }

    fn start(
        dhruva_data: &Path,
        on: Sender<PairingEvent>,
        uid: u32,
        clock: Clock,
    ) -> Result<Window, GateError> {
        let listening = Listening::at(dhruva_data)?;
        let (wake, woken) = UnixStream::pair()?;
        let until = clock() + OPEN_FOR;
        let shared = Arc::new(Shared {
            requests: Mutex::default(),
            shut: AtomicBool::new(false),
            clock,
            until,
            uid,
        });
        let theirs = shared.clone();
        let thread = thread::Builder::new()
            .name("ai-gate".to_string())
            .spawn(move || {
                // A panic shuts the gate like anything else that goes wrong.
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    listen(&listening, &woken, &theirs, &on);
                }));
                theirs.shut.store(true, Ordering::SeqCst);
                drop(listening);
                let _ = on.send(PairingEvent::Closed);
            })?;
        Ok(Window {
            shared,
            grants: Grants::at(dhruva_data),
            wake,
            thread: Some(thread),
        })
    }

    /// The person's answer to `request`: what the app may use, or `None` to
    /// refuse it.
    pub fn answer(&self, request: Uuid, yes: Option<Allow>) -> Result<(), GateError> {
        let mut requests = self.shared.requests();
        if self.shared.is_shut() {
            return Err(GateError::Shut);
        }
        let pending = match &requests.pending {
            Some(pending) if pending.id == request => pending,
            _ => return Err(GateError::NoRequest),
        };
        match yes {
            Some(allow) => {
                self.grants.add(&pending.name, &pending.key_sha256, allow)?;
            }
            None => {
                let hash = pending.key_sha256.clone();
                requests.refused.insert(hash);
            }
        }
        requests.pending = None;
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.shared.shut.store(true, Ordering::SeqCst);
        let _ = self.wake.write_all(&[0]);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The socket while the gate is open. Dropping it takes the socket away.
struct Listening {
    listener: OwnedFd,
    path: PathBuf,
    /// Device and inode of the socket made here.
    made: (u64, u64),
    /// Locked, so that only one window has a socket in this folder.
    _lock: File,
}

impl Listening {
    fn at(folder: &Path) -> Result<Listening, GateError> {
        make_private_folder(folder)?;
        let lock = open_lock_file(&folder.join(LOCK_FILE))?;
        match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(Errno::WOULDBLOCK) => return Err(GateError::AnotherWindow),
            Err(e) => return Err(e.into()),
        }
        let path = folder.join(SOCKET_FILE);
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.file_type().is_socket() => {
                return Err(GateError::Io(io::Error::other(format!(
                    "{} is in the way. Delete it.",
                    path.display()
                ))));
            }
            Ok(_) => match connect(folder) {
                // Left by a crash: nobody listens.
                Err(Errno::CONNREFUSED) => fs::remove_file(&path)?,
                Ok(_) | Err(Errno::AGAIN) => return Err(GateError::AnotherWindow),
                Err(e) => return Err(e.into()),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }

        let listener = private_socket()?;
        let (address, _folder) = address(folder)?;
        rustix::net::bind(&listener, &address)?;
        let meta = fs::symlink_metadata(&path)?;
        let listening = Listening {
            listener,
            made: (meta.dev(), meta.ino()),
            path,
            _lock: lock,
        };
        // The umask may have taken the owner's bits. Before `listen`, so
        // nobody is in yet.
        rustix::fs::chmod(&listening.path, Mode::RUSR | Mode::WUSR)?;
        rustix::net::listen(&listening.listener, 16)?;
        Ok(listening)
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        if let Ok(meta) = fs::symlink_metadata(&self.path)
            && (meta.dev(), meta.ino()) == self.made
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn socket() -> Result<OwnedFd, Errno> {
    rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )
}

/// A socket whose file `bind` makes private from the start: the file takes
/// its mode from the socket.
fn private_socket() -> Result<OwnedFd, Errno> {
    let socket = socket()?;
    rustix::fs::fchmod(&socket, Mode::RUSR | Mode::WUSR)?;
    Ok(socket)
}

/// The address of the socket in `folder`. A path too long for an address is
/// reached through the opened folder, which must be kept until it is used.
fn address(folder: &Path) -> Result<(SocketAddrUnix, Option<OwnedFd>), Errno> {
    let path = folder.join(SOCKET_FILE);
    if path.as_os_str().len() <= MAX_SOCKET_PATH {
        return Ok((SocketAddrUnix::new(path)?, None));
    }
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let dir = rustix::fs::open(folder, flags, Mode::empty())?;
    let path = format!("/proc/self/fd/{}/{SOCKET_FILE}", dir.as_raw_fd());
    Ok((SocketAddrUnix::new(path)?, Some(dir)))
}

/// Connect without ever waiting: `AGAIN` means a full queue.
fn connect(folder: &Path) -> Result<UnixStream, Errno> {
    let socket = socket()?;
    let (address, _folder) = address(folder)?;
    rustix::net::connect(&socket, &address)?;
    Ok(UnixStream::from(socket))
}

/// Connect, waiting until `until` for a place in the queue: `AGAIN` means
/// none came free. The wait is in the kernel's own queue, so callers that
/// keep trying can't keep taking the place first.
fn connect_by(folder: &Path, until: Instant) -> Result<UnixStream, Errno> {
    let socket = rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )?;
    let (address, _folder) = address(folder)?;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Errno::AGAIN);
        }
        set_socket_timeout(&socket, Timeout::Send, Some(left))?;
        match rustix::net::connect(&socket, &address) {
            Ok(()) => return Ok(UnixStream::from(socket)),
            Err(Errno::INTR) => {}
            Err(e) => return Err(e),
        }
    }
}

/// One caller whose line is still coming in.
struct Caller {
    stream: UnixStream,
    line: Vec<u8>,
    until: Instant,
}

/// The window's one thread: take callers, read their line, answer. It returns
/// when the gate is to shut.
fn listen(listening: &Listening, woken: &UnixStream, shared: &Shared, on: &Sender<PairingEvent>) {
    // Oldest first.
    let mut callers: VecDeque<Caller> = VecDeque::new();
    loop {
        if shared.is_shut() {
            return;
        }
        let now = Instant::now();
        callers.retain(|c| c.until > now);
        let wait = callers
            .iter()
            .map(|c| c.until - now)
            .fold(TICK, Duration::min);

        let mut fds = vec![
            PollFd::new(woken, PollFlags::IN),
            PollFd::new(&listening.listener, PollFlags::IN),
        ];
        fds.extend(
            callers
                .iter()
                .map(|c| PollFd::new(&c.stream, PollFlags::IN)),
        );
        let wait = Timespec {
            tv_sec: 0,
            tv_nsec: wait.subsec_nanos().into(),
        };
        match poll(&mut fds, Some(&wait)) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(_) => return,
        }
        let ready: Vec<bool> = fds.iter().map(|fd| !fd.revents().is_empty()).collect();
        drop(fds);
        // The clock again: the wait may have been a night's sleep.
        if shared.is_shut() {
            return;
        }

        let mut still = VecDeque::new();
        for (i, mut caller) in callers.drain(..).enumerate() {
            if !ready[i + 2] || !serve(&mut caller, shared, on) {
                still.push_back(caller);
            }
        }
        callers = still;

        if ready[1] {
            // One at a time, so that a flood can't keep the others waiting.
            let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
            match rustix::net::accept_with(&listening.listener, flags) {
                Ok(fd) => {
                    let mut caller = Caller {
                        stream: UnixStream::from(fd),
                        line: Vec::new(),
                        until: Instant::now() + LINE_TIME,
                    };
                    // An honest caller has mostly sent its line by now.
                    if is_user(&caller.stream, shared.uid) && !serve(&mut caller, shared, on) {
                        // Too many: the one silent longest goes, so silent
                        // callers can't shut an honest one out.
                        if callers.len() == MAX_CALLERS {
                            callers.pop_front();
                        }
                        callers.push_back(caller);
                    }
                }
                Err(Errno::AGAIN | Errno::INTR | Errno::CONNABORTED) => {}
                Err(_) => return,
            }
        }
    }
}

fn is_user(stream: &UnixStream, uid: u32) -> bool {
    rustix::net::sockopt::socket_peercred(stream).is_ok_and(|peer| peer.uid.as_raw() == uid)
}

/// Read what the caller has sent. True when it is done with, answered or not.
fn serve(caller: &mut Caller, shared: &Shared, on: &Sender<PairingEvent>) -> bool {
    let mut buf = [0; MAX_LINE];
    let end = loop {
        match caller.stream.read(&mut buf) {
            Ok(0) => return true,
            Ok(n) => {
                caller.line.extend_from_slice(&buf[..n]);
                if let Some(end) = caller.line.iter().position(|b| *b == b'\n') {
                    break end;
                }
                if caller.line.len() >= MAX_LINE {
                    return true;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return false,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return true,
        }
    };
    if end < MAX_LINE
        && let Some(state) = take(&caller.line[..end], shared, on)
        && let Ok(mut reply) = serde_json::to_vec(&Reply { v: 1, state })
    {
        reply.push(b'\n');
        // A few bytes into an empty buffer: this never waits.
        let _ = caller.stream.write_all(&reply);
    }
    true
}

/// Act on one question. `None` gets no answer.
fn take(line: &[u8], shared: &Shared, on: &Sender<PairingEvent>) -> Option<State> {
    let question: Question = serde_json::from_slice(line).ok()?;
    if question.v != 1 || !is_key_hash(&question.key_sha256) {
        return None;
    }
    if shared.is_shut() {
        return None;
    }
    let mut requests = shared.requests();
    if requests.refused.contains(&question.key_sha256) {
        return Some(State::Refused);
    }
    if let Some(pending) = &requests.pending {
        return Some(if pending.key_sha256 == question.key_sha256 {
            State::Waiting
        } else {
            State::Busy
        });
    }
    let pending = Pending {
        id: Uuid::new_v4(),
        name: clean_name(&question.name),
        key_sha256: question.key_sha256,
    };
    let event = PairingEvent::Request {
        id: pending.id,
        name: pending.name.clone(),
        code: code(&pending.key_sha256),
    };
    // Nobody is watching the gate any more: shut it.
    if on.send(event).is_err() {
        shared.shut.store(true, Ordering::SeqCst);
        return None;
    }
    // Still under the lock, so an answer can't come before this.
    requests.pending = Some(pending);
    Some(State::Waiting)
}

/// The MCP server's side: put a request in front of the person, if Dhruva has
/// the gate open. Takes at most 2 seconds.
pub fn ask(dhruva_data: &Path, name: &str, key: &AppKey) -> Asked {
    let until = Instant::now() + LINE_TIME;
    let mut stream = match connect_by(dhruva_data, until) {
        Ok(stream) => stream,
        Err(Errno::AGAIN) => return Asked::Busy,
        Err(_) => return Asked::Shut,
    };
    let hash = key.sha256();
    let question = Question {
        v: 1,
        name: clean_name(name),
        key_sha256: hash.clone(),
    };
    let Ok(mut line) = serde_json::to_vec(&question) else {
        return Asked::Shut;
    };
    line.push(b'\n');
    // Dhruva closing on us, or saying nothing, is "busy"; an answer that
    // makes no sense is "shut".
    let sent = stream
        .set_write_timeout(Some(LINE_TIME))
        .and_then(|()| stream.write_all(&line));
    if sent.is_err() {
        return Asked::Busy;
    }
    let mut reply = Vec::new();
    let mut buf = [0; 256];
    while !reply.contains(&b'\n') {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return Asked::Busy;
        }
        match stream.read(&mut buf) {
            Ok(0) => return Asked::Busy,
            Ok(n) => reply.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Asked::Busy,
        }
        if reply.len() > MAX_LINE {
            return Asked::Shut;
        }
    }
    match serde_json::from_slice::<Reply>(&reply) {
        Ok(Reply { v: 1, state }) => match state {
            State::Waiting => Asked::Waiting { code: code(&hash) },
            State::Refused => Asked::Refused,
            State::Busy => Asked::Busy,
        },
        _ => Asked::Shut,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// The file must be private from the moment `bind` makes it.
    #[test]
    fn the_socket_file_is_private_as_soon_as_it_is_bound() {
        let dir = tempfile::tempdir().unwrap();
        let listener = private_socket().unwrap();
        let (address, _folder) = address(dir.path()).unwrap();
        rustix::net::bind(&listener, &address).unwrap();
        let meta = fs::symlink_metadata(dir.path().join(SOCKET_FILE)).unwrap();
        assert_eq!(meta.permissions().mode() & 0o077, 0);
    }
}
