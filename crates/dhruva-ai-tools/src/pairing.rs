// SPDX-License-Identifier: GPL-3.0-or-later

//! The socket between Dhruva and the MCP server. It exists only while a
//! person holds the gate open, and it gives nothing away: it only puts a
//! request in front of the person. Being let in is read from the list.
//!
//! A question with a device comes from the server for other devices. Only the
//! key Dhruva is waiting for makes a request then, under the name the person
//! typed in Dhruva.
//!
//! One line of JSON each way. Nothing here takes an engine lock.

use std::collections::{HashSet, VecDeque};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::os::unix::net::UnixStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::net::SocketFlags;
use rustix::time::{ClockId, clock_gettime};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::gate::{Allow, AppKey, GateError, Grants, clean_name, code, is_key_hash};
use crate::socket::{Listening, connect_by, is_user};
use crate::vpn::VpnKey;

const SOCKET_FILE: &str = "ai.sock";
const LOCK_FILE: &str = "ai.sock.lock";
/// How long the gate stays open.
const OPEN_FOR: Duration = Duration::from_secs(10 * 60);
/// How long one line may take, each way.
const LINE_TIME: Duration = Duration::from_secs(2);
const MAX_LINE: usize = 4096;
const MAX_CALLERS: usize = 4;
/// How often the window looks at the clock when nothing happens.
const TICK: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingEvent {
    /// An app asks to be let in. Answer it with [`Window::answer`].
    Request {
        id: Uuid,
        name: String,
        code: String,
        /// Its VPN address, for an app on another device.
        device: Option<IpAddr>,
    },
    /// The gate has shut.
    Closed,
}

/// What [`ask`] got back. None of these lets an app in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Shut,
    Waiting {
        code: String,
    },
    Refused,
    Busy,
    /// Not a key Dhruva is waiting for. Nothing was shown.
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    v: u32,
    name: String,
    key_sha256: String,
    /// The VPN address of the other device, if that is where the app is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device: Option<IpAddr>,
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
    Unknown,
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
    device: Option<IpAddr>,
}

/// The key Dhruva made for an app on another device, not used yet.
struct Expected {
    name: String,
    key_sha256: String,
}

#[derive(Default)]
struct Requests {
    /// The one request a person is being shown.
    pending: Option<Pending>,
    /// The one key from another device that may ask.
    expected: Option<Expected>,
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
        let listening = Listening::at(dhruva_data, SOCKET_FILE, LOCK_FILE)?;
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

    /// Let the app on another device that holds `key` ask, under `name`. An
    /// earlier key that was not let in is forgotten.
    pub fn expect(&self, name: &str, key: &VpnKey) -> Result<(), GateError> {
        let mut requests = self.shared.requests();
        if self.shared.is_shut() {
            return Err(GateError::Shut);
        }
        requests.pending.take_if(|p| p.device.is_some());
        requests.expected = Some(Expected {
            name: clean_name(name),
            key_sha256: key.sha256(),
        });
        Ok(())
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
            Some(allow) if pending.device.is_some() => {
                self.grants
                    .add_vpn(&pending.name, &pending.key_sha256, allow)?;
                // Used up.
                requests.expected = None;
            }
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
    // From another device only the key Dhruva made may ask, and that key only
    // from another device: a stranger can't make Dhruva show anything.
    let expected = requests
        .expected
        .as_ref()
        .filter(|e| e.key_sha256 == question.key_sha256);
    let name = match (question.device, expected) {
        (None, None) => clean_name(&question.name),
        (Some(_), Some(expected)) => expected.name.clone(),
        _ => return Some(State::Unknown),
    };
    if requests.refused.contains(&question.key_sha256) {
        return Some(State::Refused);
    }
    // The code goes to the device the person is shown, and no other.
    if let Some(pending) = &requests.pending {
        let same = pending.key_sha256 == question.key_sha256 && pending.device == question.device;
        return Some(if same { State::Waiting } else { State::Busy });
    }
    let pending = Pending {
        id: Uuid::new_v4(),
        name,
        key_sha256: question.key_sha256,
        device: question.device,
    };
    let event = PairingEvent::Request {
        id: pending.id,
        name: pending.name.clone(),
        code: code(&pending.key_sha256),
        device: pending.device,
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
    put(
        dhruva_data,
        Question {
            v: 1,
            name: clean_name(name),
            key_sha256: key.sha256(),
            device: None,
        },
    )
}

/// The same for an app on another device, at `device`. Dhruva shows a request
/// only for the key it made and is waiting for.
pub fn ask_vpn(dhruva_data: &Path, key_sha256: &str, device: IpAddr) -> Asked {
    put(
        dhruva_data,
        Question {
            v: 1,
            // Dhruva uses the name the person typed there.
            name: String::new(),
            key_sha256: key_sha256.to_string(),
            device: Some(device),
        },
    )
}

/// One question to Dhruva's gate, and its answer.
fn put(dhruva_data: &Path, question: Question) -> Asked {
    let until = Instant::now() + LINE_TIME;
    let mut stream = match connect_by(dhruva_data, SOCKET_FILE, until) {
        Ok(stream) => stream,
        Err(Errno::AGAIN) => return Asked::Busy,
        Err(_) => return Asked::Shut,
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
            State::Waiting => Asked::Waiting {
                code: code(&question.key_sha256),
            },
            State::Refused => Asked::Refused,
            State::Busy => Asked::Busy,
            State::Unknown => Asked::Unknown,
        },
        _ => Asked::Shut,
    }
}
