// SPDX-License-Identifier: GPL-3.0-or-later

//! `dhruvad serve`: MCP over HTTP for AI apps on other devices, on the VPN's
//! own address and tied to its network device. In doubt it does not listen.
//!
//! One thread does the calls' input and output. What can wait (the kernel's
//! list of devices, Dhruva's answer, a tool) runs beside it, so that the
//! switch is seen within a second.

use std::collections::HashMap;
use std::convert::Infallible;
use std::fs::{self, File, OpenOptions};
use std::future::pending;
use std::io::{self, Write};
use std::net::{IpAddr, SocketAddr, TcpListener as StdListener};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::{Pin, pin};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::task::{Context, Poll, ready};
use std::thread;
use std::time::Duration;

use bytes::Bytes;
use http::header::{AUTHORIZATION, CONNECTION, CONTENT_TYPE};
use http::{Request, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::{Body, Frame, Incoming, SizeHint};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rustix::fs::{FlockOperation, OFlags, flock};
use rustix::io::Errno;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, timeout};

use dhruva_ai_tools::desk::{Desk, DeskConfig, DeskHooks};
use dhruva_ai_tools::vpn::{Found, SERVE_LOCK_FILE, STATUS_FILE, Status, VpnState, read_switch};

use crate::guard::{Tries, Verdict, check};
use crate::mcp::{AT_ONCE, Server};
use crate::net::{self, Changes, Link, Pick, Wanted};
use crate::out::{say, tell};

/// The port unless another is given.
pub const PORT: u16 = 8725;
/// The engine's name for Dhruva's data file.
const DATA_FILE: &str = "dhruva.sqlite";
const TURN_ON: &str = "Turn on Allow over a VPN in Dhruva, Settings › Connected apps.";
const NO_DEVICES: &str = "Dhruva's MCP server can't read this computer's network devices.";
const NO_LISTENING: &str = "Dhruva's MCP server can't listen on the VPN.";
/// Connections at once, and of them for one device.
const MOST: usize = 16;
const MOST_EACH: usize = 4;
/// The request line and headers.
const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 64 * 1024;
const HEAD_TIME: Duration = Duration::from_secs(5);
const BODY_TIME: Duration = Duration::from_secs(10);
/// A whole call, sending its answer included.
const CALL_TIME: Duration = Duration::from_secs(60);
const IDLE_TIME: Duration = Duration::from_secs(30);
/// How long after the last call a program here passed on that is still told.
const FORWARDED_FOR: Duration = Duration::from_secs(5 * 60);
/// How often the switch is read.
const TICK: Duration = Duration::from_millis(250);
/// How long another may hold the lock before it counts as a server:
/// `read_status` holds it for a moment.
const LOCK_TRIES: u32 = 20;
const LOCK_WAIT: Duration = Duration::from_millis(50);

/// What `serve` was started with.
pub struct ServeConfig {
    /// `name` is not used: only apps on other devices are served.
    pub desk: DeskConfig,
    /// Dhruva's usual data folder. Where it is set up, its switch counts too,
    /// also with `--dhruva-data` naming another one.
    pub usual: Option<PathBuf>,
    /// `--device`, for this run.
    pub device: Option<String>,
    pub port: u16,
}

/// Test hooks, which the command line can't reach: a listener of the test's
/// own instead of the VPN's, and which device a caller counts as.
#[doc(hidden)]
pub struct Hooks {
    pub listener: StdListener,
    pub caller: Arc<dyn Fn(IpAddr) -> IpAddr + Send + Sync>,
    pub desk: DeskHooks,
}

/// Whether Dhruva has a data file in `folder`. When that can't be told, it
/// counts as there, as at the gate.
pub fn set_up(folder: &Path) -> bool {
    !matches!(fs::symlink_metadata(folder.join(DATA_FILE)),
        Err(e) if e.kind() == io::ErrorKind::NotFound)
}

/// Dhruva is set up in one of `folders` and its switch there is not on.
fn switched_off(folders: &[PathBuf]) -> bool {
    folders.iter().any(|f| set_up(f) && !read_switch(f).on)
}

/// A listener on `at` that hears only what comes in through the network device
/// `device`, which must still have the number `index`.
pub fn listen_on(index: u32, device: &str, at: SocketAddr) -> io::Result<StdListener> {
    let socket = Socket::new(Domain::for_address(at), Type::STREAM, Some(Protocol::TCP))?;
    if at.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    // Before the address: there is no moment with one and not the other.
    socket.bind_device(Some(device.as_bytes()))?;
    if socket.device()?.as_deref() != Some(device.as_bytes()) {
        return Err(io::Error::other("the socket is not tied to the device"));
    }
    // So that a restart is not kept waiting by closed connections.
    socket.set_reuse_address(true)?;
    socket.bind(&at.into())?;
    socket.listen(MOST as i32)?;
    socket.set_nonblocking(true)?;
    if rustix::net::netdevice::name_to_index(&socket, device)? != index {
        return Err(io::Error::other("the device is another one now"));
    }
    Ok(socket.into())
}

/// Serve until the switch goes off.
pub async fn run(cfg: ServeConfig) -> ExitCode {
    run_with(cfg, None).await
}

#[doc(hidden)]
pub async fn run_with(cfg: ServeConfig, hooks: Option<Hooks>) -> ExitCode {
    match serve(cfg, hooks).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            tell(&format!("Dhruva's MCP server can't start: {why}"));
            ExitCode::FAILURE
        }
    }
}

/// What every connection shares.
struct Shared {
    desk: Arc<Desk>,
    tries: Mutex<Tries>,
    /// Connections open, by device.
    open: Mutex<HashMap<IpAddr, usize>>,
    /// Heads being judged. A check outlives its connection, so these are
    /// counted apart.
    checks: Arc<Semaphore>,
    /// Tool calls in hand.
    free: Arc<Semaphore>,
    /// When a program on this computer last passed a call on.
    forwarded: Mutex<Option<Instant>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One of the [`MOST`] connections, given back when dropped.
///
/// A connection and the check of its head share one, so that a device never
/// holds more than [`MOST_EACH`] checks, also with its connections gone.
struct Place {
    shared: Arc<Shared>,
    device: IpAddr,
}

impl Place {
    fn take(shared: &Arc<Shared>, device: IpAddr) -> Option<Place> {
        let mut open = lock(&shared.open);
        let all: usize = open.values().sum();
        let theirs = open.get(&device).copied().unwrap_or_default();
        if all >= MOST || theirs >= MOST_EACH {
            return None;
        }
        open.insert(device, theirs + 1);
        drop(open);
        Some(Place {
            shared: shared.clone(),
            device,
        })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut open = lock(&self.shared.open);
        if let Some(n) = open.get_mut(&self.device) {
            *n -= 1;
            if *n == 0 {
                open.remove(&self.device);
            }
        }
    }
}

/// The lock of the one server of `own_dir`. `None`: another one holds it.
fn take_lock(own_dir: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(own_dir.join(SERVE_LOCK_FILE))?;
    for _ in 0..LOCK_TRIES {
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(Some(file)),
            Err(Errno::WOULDBLOCK) => thread::sleep(LOCK_WAIT),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(None)
}

/// Whether the last such call, at `last`, is recent enough to be told.
fn passed_on_lately(last: Option<Instant>, now: Instant) -> bool {
    last.is_some_and(|at| now.saturating_duration_since(at) < FORWARDED_FOR)
}

/// This program's build, hashed once.
fn build() -> &'static String {
    static BUILD: OnceLock<String> = OnceLock::new();
    BUILD.get_or_init(|| {
        dhruva_ai_tools::vpn::build_id(env!("CARGO_PKG_VERSION"), Path::new("/proc/self/exe"))
    })
}

fn write_status(own_dir: &Path, state: &VpnState, forwarded: bool) -> io::Result<()> {
    let status = Status {
        v: 1,
        version: build().clone(),
        state: state.clone(),
        forwarded,
    };
    let bytes = serde_json::to_vec(&status)?;
    let temp = own_dir.join(format!("{STATUS_FILE}.tmp"));
    match fs::remove_file(&temp) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    // Whatever the umask: a status open to others is not read.
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.write_all(&bytes)?;
    fs::rename(&temp, own_dir.join(STATUS_FILE))
}

/// Write the status, or remove the old one: it may say what is no longer so.
/// Whether it was written.
fn keep_status(own_dir: &Path, state: &VpnState, forwarded: bool) -> bool {
    let written = write_status(own_dir, state, forwarded).is_ok();
    if !written {
        let _ = fs::remove_file(own_dir.join(STATUS_FILE));
    }
    written
}

/// Where it listens now.
#[derive(Default)]
struct Listening {
    listener: Option<TcpListener>,
    /// The device's number and name, and the address.
    on: Option<(u32, String, SocketAddr)>,
    connections: JoinSet<()>,
}

impl Listening {
    /// Close the listener and every connection.
    async fn close(&mut self) {
        self.listener = None;
        self.on = None;
        self.connections.shutdown().await;
    }

    /// Follow what the kernel says of its devices now.
    async fn follow(
        &mut self,
        links: io::Result<Vec<Link>>,
        wanted: Option<Wanted<'_>>,
        port: u16,
    ) -> VpnState {
        let Ok(links) = links else {
            self.close().await;
            return VpnState::Failed(NO_DEVICES.into());
        };
        let (index, device, address) = match net::pick(&links, wanted) {
            Pick::Use {
                index,
                device,
                address,
            } => (index, device, address),
            Pick::Choose(found) => {
                self.close().await;
                return VpnState::Choose(found);
            }
            Pick::None => {
                self.close().await;
                return VpnState::NoVpn;
            }
        };
        let at = SocketAddr::new(address, port);
        let on = VpnState::On {
            url: format!("http://{at}/mcp"),
            device: device.clone(),
        };
        let now = (index, device, at);
        if self.on.as_ref() == Some(&now) {
            return on;
        }
        self.close().await;
        match listen_on(now.0, &now.1, now.2).and_then(TcpListener::from_std) {
            Ok(listener) => {
                self.listener = Some(listener);
                self.on = Some(now);
                on
            }
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => VpnState::PortInUse,
            Err(_) => VpnState::Failed(NO_LISTENING.into()),
        }
    }
}

/// The next of the VPN's news, if it is watched.
async fn news(changes: &mut Option<Changes>) {
    match changes {
        Some(changes) => changes.next().await,
        None => pending().await,
    }
}

fn look() -> JoinHandle<io::Result<Vec<Link>>> {
    tokio::task::spawn_blocking(net::links)
}

async fn serve(cfg: ServeConfig, hooks: Option<Hooks>) -> Result<(), String> {
    let data = cfg.desk.dhruva_data.clone();
    let own = std::path::absolute(&cfg.desk.reader.own_dir).map_err(|e| e.to_string())?;
    let folders: Vec<PathBuf> = cfg.usual.iter().chain([&data]).cloned().collect();
    let (listener, caller, desk_hooks) = match hooks {
        Some(h) => (Some(h.listener), Some(h.caller), h.desk),
        None => (None, None, DeskHooks::default()),
    };
    // Makes the server's own folder.
    let desk = DeskConfig {
        name: None,
        ..cfg.desk
    };
    let desk = Desk::with_hooks(desk, desk_hooks).map_err(|e| e.to_string())?;
    let Some(_lock) = take_lock(&own).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    // One a killed server left would be taken for ours.
    match fs::remove_file(own.join(STATUS_FILE)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    if switched_off(&folders) {
        say(TURN_ON);
        return Ok(());
    }
    let shared = Arc::new(Shared {
        desk: Arc::new(desk),
        tries: Mutex::default(),
        open: Mutex::default(),
        checks: Arc::new(Semaphore::new(MOST)),
        free: Arc::new(Semaphore::new(AT_ONCE)),
        forwarded: Mutex::default(),
    });

    let mut now = Listening::default();
    let mut state = VpnState::Starting;
    // Before the first look, so that no change is missed.
    let (mut changes, mut looking) = match listener {
        Some(listener) => {
            listener.set_nonblocking(true).map_err(|e| e.to_string())?;
            let listener = TcpListener::from_std(listener).map_err(|e| e.to_string())?;
            let at = listener.local_addr().map_err(|e| e.to_string())?;
            state = VpnState::On {
                url: format!("http://{at}/mcp"),
                device: "test".into(),
            };
            now.on = Some((0, "test".into(), at));
            now.listener = Some(listener);
            (None, None)
        }
        None => {
            let changes = Changes::open().map_err(|_| NO_DEVICES.to_string())?;
            (Some(changes), Some(look()))
        }
    };
    let watched = changes.is_some();
    let mut picked: Option<Found> = read_switch(&data).device;
    let mut look_again = false;
    let mut written = None;
    let mut tick = interval(TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let forwarded = passed_on_lately(*lock(&shared.forwarded), Instant::now());
        if written.as_ref() != Some(&(state.clone(), forwarded)) {
            written = keep_status(&own, &state, forwarded).then(|| (state.clone(), forwarded));
        }
        let mut wanted_changed = false;
        tokio::select! {
            _ = tick.tick() => {
                if switched_off(&folders) {
                    break;
                }
                let device = read_switch(&data).device;
                wanted_changed = device != picked;
                picked = device;
            }
            () = news(&mut changes) => wanted_changed = true,
            links = async { looking.as_mut().expect("looking").await }, if looking.is_some() => {
                looking = None;
                let links = links.unwrap_or_else(|_| Err(io::Error::other("no list")));
                let wanted = match (&cfg.device, &picked) {
                    (Some(name), _) => Some(Wanted::Named(name)),
                    (None, Some(saved)) => Some(Wanted::Saved(saved)),
                    (None, None) => None,
                };
                state = now.follow(links, wanted, cfg.port).await;
            }
            accepted = async { now.listener.as_ref().expect("listening").accept().await },
                if now.listener.is_some() =>
            {
                let Ok((stream, peer)) = accepted else {
                    // Out of files, say: not a busy loop.
                    sleep(Duration::from_millis(100)).await;
                    continue;
                };
                let from = peer.ip().to_canonical();
                let from = caller.as_ref().map_or(from, |c| c(from));
                let here = now.on.as_ref().map(|on| on.2);
                // An ignored device, and more than there is room for, are
                // closed.
                if lock(&shared.tries).ignored(from, std::time::Instant::now()) {
                    continue;
                }
                if let (Some(here), Some(place)) = (here, Place::take(&shared, from)) {
                    now.connections.spawn(connection(Arc::new(place), stream, here));
                }
            }
            Some(_) = now.connections.join_next(), if !now.connections.is_empty() => {}
        }
        look_again |= wanted_changed && watched;
        if look_again && looking.is_none() {
            look_again = false;
            looking = Some(look());
        }
    }
    now.close().await;
    let _ = fs::remove_file(own.join(STATUS_FILE));
    Ok(())
}

/// What a connection is doing, and until when it may.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The head of a request is coming.
    Head,
    /// The call is being answered.
    Call,
    /// The answer is made and is on its way out.
    Sent,
    Idle,
}

/// The time limits of one connection.
struct Clock(Mutex<(Phase, Instant)>);

impl Clock {
    fn new() -> Clock {
        Clock(Mutex::new((Phase::Head, Instant::now() + HEAD_TIME)))
    }

    fn until(&self) -> Instant {
        lock(&self.0).1
    }

    /// Something was read.
    fn read(&self) {
        let mut now = lock(&self.0);
        if now.0 == Phase::Idle {
            *now = (Phase::Head, Instant::now() + HEAD_TIME);
        }
    }

    /// The head is read: the call begins.
    fn call(&self) {
        *lock(&self.0) = (Phase::Call, Instant::now() + CALL_TIME);
    }

    /// The whole answer was handed over to be written.
    fn sent(&self) {
        let mut now = lock(&self.0);
        if now.0 == Phase::Call {
            now.0 = Phase::Sent;
        }
    }

    /// All that was to be written is written.
    fn flushed(&self) {
        let mut now = lock(&self.0);
        if now.0 == Phase::Sent {
            *now = (Phase::Idle, Instant::now() + IDLE_TIME);
        }
    }
}

/// The stream, telling the clock what passes.
struct Watched {
    stream: TcpStream,
    clock: Arc<Clock>,
}

impl AsyncRead for Watched {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        ready!(Pin::new(&mut self.stream).poll_read(cx, buf))?;
        if buf.filled().len() > before {
            self.clock.read();
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Watched {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        ready!(Pin::new(&mut self.stream).poll_flush(cx))?;
        self.clock.flushed();
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// An answer's body, which tells the clock when it has all been taken.
struct Answered {
    body: BoxBody<Bytes, Infallible>,
    clock: Arc<Clock>,
}

impl Body for Answered {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

impl Drop for Answered {
    fn drop(&mut self) {
        self.clock.sent();
    }
}

/// The connection is to be closed with no answer.
#[derive(Debug)]
struct Gone;

impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("closed with no answer")
    }
}

impl std::error::Error for Gone {}

/// One connection, until it ends or runs out of time.
async fn connection(place: Arc<Place>, stream: TcpStream, here: SocketAddr) {
    let clock = Arc::new(Clock::new());
    let watched = Watched {
        stream,
        clock: clock.clone(),
    };
    let service = service_fn(|request| answer(place.clone(), clock.clone(), here, request));
    let mut served = pin!(
        http1::Builder::new()
            .max_buf_size(MAX_HEAD)
            .serve_connection(TokioIo::new(watched), service)
    );
    loop {
        let left = clock.until().saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        tokio::select! {
            _ = &mut served => return,
            () = sleep(left.min(TICK)) => {}
        }
    }
}

/// `Refused.`, never why. The connection closes after it.
fn refused(status: StatusCode, clock: Arc<Clock>) -> Response<Answered> {
    let body = Full::new(Bytes::from_static(b"Refused.")).boxed();
    let mut response = Response::new(Answered { body, clock });
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, http::HeaderValue::from_static("text/plain"));
    headers.insert(CONNECTION, http::HeaderValue::from_static("close"));
    response
}

/// One call: the guard on its head, then its body, then MCP.
async fn answer(
    place: Arc<Place>,
    clock: Arc<Clock>,
    here: SocketAddr,
    request: Request<Incoming>,
) -> Result<Response<Answered>, Gone> {
    clock.call();
    let (shared, from) = (place.shared.clone(), place.device);
    let (mut head, body) = request.into_parts();
    // The guard reads the devices and may wait for Dhruva.
    let Ok(permit) = shared.checks.clone().try_acquire_owned() else {
        return Err(Gone);
    };
    let theirs = shared.clone();
    let judged = tokio::task::spawn_blocking(move || {
        let (_permit, _place) = (permit, place);
        // Every address of this computer, as they are now. With none, what is
        // our own can't be told: nothing passes.
        let own: Vec<IpAddr> = net::links()
            .map(|links| links.into_iter().flat_map(|l| l.addresses).collect())
            .unwrap_or_default();
        let verdict = if own.is_empty() {
            Verdict::Close { forwarded: false }
        } else {
            check(&head, from, here, &own, &theirs.tries, |key, device| {
                theirs.desk.entry(key, device)
            })
        };
        // The key has done its work: nothing after this sees it.
        head.headers.remove(AUTHORIZATION);
        (head, verdict)
    });
    let (head, verdict) = judged.await.map_err(|_| Gone)?;
    let caller = match verdict {
        Verdict::Pass(caller) => caller,
        Verdict::Answer(status) => return Ok(refused(status, clock)),
        Verdict::Close { forwarded } => {
            if forwarded {
                *lock(&shared.forwarded) = Some(Instant::now());
            }
            return Err(Gone);
        }
    };
    // All of it before rmcp sees any.
    let body = match timeout(BODY_TIME, Limited::new(body, MAX_BODY).collect()).await {
        Ok(Ok(body)) => body.to_bytes(),
        Ok(Err(e)) if e.is::<LengthLimitError>() => {
            return Ok(refused(StatusCode::PAYLOAD_TOO_LARGE, clock));
        }
        _ => return Err(Gone),
    };
    let server = Server::new(shared.desk.clone(), shared.free.clone(), caller);
    // The guard checked first; these are a second lock.
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts([here.to_string()])
        .enforce_origin_validation()
        .with_max_request_body_bytes(MAX_BODY);
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    let response = service
        .handle(Request::from_parts(head, Full::new(body)))
        .await;
    Ok(response.map(|body| Answered { body, clock }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers the plan sets.
    #[test]
    fn the_limits_are_as_decided() {
        assert_eq!((PORT, MOST, MOST_EACH), (8725, 16, 4));
        assert_eq!((MAX_HEAD, MAX_BODY), (16 * 1024, 64 * 1024));
        let secs = [HEAD_TIME, BODY_TIME, CALL_TIME, IDLE_TIME].map(|t| t.as_secs());
        assert_eq!(secs, [5, 10, 60, 30]);
        assert_eq!(TICK, Duration::from_millis(250));
    }

    #[test]
    fn a_call_passed_on_is_told_for_five_minutes() {
        let at = Instant::now();
        let after = |secs| at + Duration::from_secs(secs);
        assert!(!passed_on_lately(None, at));
        assert!(passed_on_lately(Some(at), at));
        assert!(passed_on_lately(Some(at), after(299)));
        assert!(!passed_on_lately(Some(at), after(300)));
        // A later call starts the five minutes again.
        assert!(passed_on_lately(Some(after(200)), after(300)));
    }

    #[test]
    fn a_status_that_cannot_be_written_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let status = dir.path().join(STATUS_FILE);
        assert!(keep_status(dir.path(), &VpnState::NoVpn, false));
        assert!(status.exists());
        // Its temporary name is taken by what can't be removed as a file.
        fs::create_dir(dir.path().join(format!("{STATUS_FILE}.tmp"))).unwrap();
        assert!(!keep_status(dir.path(), &VpnState::PortInUse, false));
        assert!(!status.exists());
    }

    #[test]
    fn a_listener_is_tied_to_its_device_or_not_made() {
        let at = SocketAddr::from(([127, 0, 0, 1], 0));
        // The loopback device is number 1 on every Linux.
        let listener = listen_on(1, "lo", at).unwrap();
        let socket = Socket::from(listener);
        assert_eq!(socket.device().unwrap().as_deref(), Some(&b"lo"[..]));
        assert!(listen_on(2, "lo", at).is_err(), "another number");
        assert!(listen_on(1, "nosuchvpn0", at).is_err(), "no such device");
    }
}
