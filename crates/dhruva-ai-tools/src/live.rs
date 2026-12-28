// SPDX-License-Identifier: GPL-3.0-or-later

//! `ai-open.sock`: the socket on which an open Dhruva answers let-in apps a
//! short, closed list of questions. It can give away where the boat is, so
//! anything unexpected gets no answer.
//!
//! One line of JSON each way. Dhruva sends 32 random bytes; the caller
//! answers with its app id, its question and an HMAC over both the bytes and
//! the question, keyed with the hash of its key. Neither key nor hash crosses
//! the socket, and a line recorded once is no use again. A program that reads
//! the user's files can still copy the hash.
//!
//! The grant is checked here, before the work and again before the answer.
//! Nothing here takes an engine lock.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hmac::{Hmac, Mac};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::net::SocketFlags;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use uuid::Uuid;

use crate::gate::{AppGrant, AppKey, hex, unhex};
use crate::socket::{Listening, connect_by, is_user};
use crate::vpn::apps_in;

const SOCKET_FILE: &str = "ai-open.sock";
const LOCK_FILE: &str = "ai-open.sock.lock";
const DOMAIN: &[u8] = b"dhruva-ai-open-1";
const VERSION: u32 = 1;
/// How long one line may take.
const LINE_TIME: Duration = Duration::from_secs(2);
/// How long the work for one call may take.
const WORK_TIME: Duration = Duration::from_secs(10);
const MAX_HELLO: usize = 4096;
/// Room for 8 KiB of a plugin's arguments, every byte of them escaped.
const MAX_QUESTION: usize = 20 * 1024;
const MAX_ANSWER: usize = 64 * 1024;
/// Also the number of workers.
const AT_ONCE: usize = 2;
/// Callers whose question is still coming. Enough that a burst of others does
/// not push out one that is on its way.
const MAX_CALLERS: usize = 64;
/// How often the listener looks at the clock when nothing happens.
const TICK: Duration = Duration::from_millis(250);
const MIND_EVERY: Duration = Duration::from_secs(2);
/// How often a second window looks whether the first has gone.
const RETRY: Duration = Duration::from_secs(5);
const NICE: i32 = 10;

/// What Dhruva and its MCP server both say or look for.
pub mod words {
    /// Why a draft is refused. A refusal reason is short and holds no path.
    pub const EXPIRED: &str = "It is too old.";
    pub const ENDED: &str = "That proposal has already ended.";
    pub const TOO_MANY: &str = "20 proposals are already waiting. A person must answer some first.";
    pub const STARTING: &str = "Dhruva is still starting. Ask again in a few seconds.";
    pub const FOLLOWING: &str = "A route is being followed. A person must stop it first.";
    pub const MOB: &str = "A man overboard alarm is active. A person must clear it first.";
    /// Instead of the two above, for an app without Position: neither a man
    /// overboard nor a followed route is for it to know.
    pub const NOT_NOW: &str = "Dhruva can't take this proposal now. Look at Dhruva.";
    pub const NO_SUCH_ROUTE: &str = "There is no saved route with that id.";
    pub const KNOWN_ALREADY: &str = "Dhruva already knows that proposal. Look at my_drafts.";
    pub const NO_ROOM: &str = "That proposal is too big to add to those waiting. \
         A person must answer some first.";
    pub const TOO_MANY_PLACES: &str = "Ask for at most 25 places and times at once.";
    pub const TOO_MUCH_WEATHER: &str =
        "Too much weather for one answer. Ask for fewer places and times.";
    /// The answer too for a plugin that isn't there: an app that may not use
    /// one learns nothing of it.
    pub const NOT_SWITCHED_ON: &str = "This app may not use that plugin. A person can allow it \
         in Dhruva, under Settings › Connected apps.";
    pub const NO_SUCH_TOOL: &str = "That plugin has no such tool.";
    pub const NO_SUCH_RUN: &str = "There is no such run. A result is kept for 10 minutes.";
    /// Said of a plugin that is switched on for the app, which lacks what it
    /// needs.
    pub const NEEDS_POSITION: &str = "That plugin needs Position, which is off for this app.";
    pub const NEEDS_ROUTES: &str = "That plugin needs Routes and marks, which is off for this app.";
    pub const NEEDS_BOTH: &str =
        "That plugin needs Position and Routes and marks, which are off for this app.";
    pub const PLUGIN_BUSY: &str = "That plugin is busy. Ask again in a moment.";
    pub const PLUGIN_NOT_RUNNING: &str = "That plugin is not running.";
    pub const PLUGIN_PERSON: &str = "A person is using that plugin. Ask again later.";
    pub const PLUGIN_LATE: &str = "The plugin did not answer in time.";
    pub const PLUGIN_STOPPED: &str = "The plugin stopped.";
    pub const PLUGIN_BROKE: &str = "The plugin broke on this question.";
    pub const PLUGIN_BROKEN: &str = "That plugin broke on an AI app's question. It is closed \
         to AI apps until Dhruva restarts.";
    pub const NEEDS_YES: &str = "A person says yes to that in Dhruva first.";
    /// What a draft's file says of a download the plugin would not make. The
    /// plugin's own words are not written there.
    pub const PLUGIN_REFUSED: &str = "The plugin refused it.";
    /// The largest list of plugins: more are left out by name.
    pub const MAX_PLUGIN_LIST_BYTES: usize = 48 * 1024;

    /// A draft a person was approving when Dhruva stopped.
    pub const CANT_TELL_ROUTE: &str = "Can't tell: look at the routes in Dhruva.";
    pub const CANT_TELL_MARKS: &str = "Can't tell: look at the marks in Dhruva.";
    pub const CANT_TELL_DOWNLOAD: &str = "Can't tell: look at that plugin in Dhruva.";

    /// [`AlarmsNow::anchor`](super::AlarmsNow) is one of these.
    pub const ANCHOR_OFF: &str = "off";
    pub const ANCHOR_WATCHING: &str = "watching";
    pub const ANCHOR_DRAGGING: &str = "dragging";
    pub const ANCHOR_GPS_LOST: &str = "gps_lost";
    pub const ANCHOR_POOR_ACCURACY: &str = "poor_accuracy";
    pub const ANCHOR_NOT_ON_THIS_DEVICE: &str = "not_on_this_device";

    /// The most places and times of one weather question.
    pub const MAX_WEATHER_ASKS: usize = 25;
    /// The largest weather answer: room in the 64 KiB for what is around it.
    pub const MAX_WEATHER_BYTES: usize = 60 * 1024;
}

/// A place and time to read the weather at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherAsk {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub time_ms: i64,
}

/// Every question there is. None of them changes anything a person saved: a
/// plugin's run only reads and computes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Ask {
    Boat,
    Alarms,
    Weather(Vec<WeatherAsk>),
    /// Read the draft file `id` of this app.
    Draft {
        id: Uuid,
    },
    /// The plugins this app may use.
    Plugins,
    /// One plugin the app may use, without the schemas of its tools.
    PluginOne {
        plugin: String,
    },
    /// One tool with the schema of its arguments.
    PluginTool {
        plugin: String,
        tool: String,
    },
    /// Start a tool that needs no yes. Answered at once with a run's number.
    PluginRun {
        plugin: String,
        tool: String,
        args: serde_json::Value,
    },
    /// How a run stands.
    PluginResult {
        run: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Told {
    Boat(BoatNow),
    Alarms(AlarmsNow),
    Weather(WeatherNow),
    Draft(DraftNow),
    Plugins(PluginsNow),
    PluginOne(PluginNow),
    PluginTool(ToolNow),
    Run(RunNow),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum No {
    Busy,
    NotAllowed,
    Version,
    Refused(String),
    /// The plugin's own words for why not: data, never an instruction.
    Plugin(String),
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoatNow {
    pub fix: Option<FixNow>,
    pub simulator: bool,
    pub route: Option<RouteNow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FixNow {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub age_s: i64,
    pub accuracy_m: Option<f64>,
    pub sog_kn: Option<f64>,
    pub cog_deg: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteNow {
    pub name: Option<String>,
    pub next_name: Option<String>,
    pub next_point: Option<usize>,
    pub points: usize,
    pub to_next_nm: Option<f64>,
    pub bearing_deg: Option<f64>,
    /// Positive when the boat is right of the leg.
    pub off_track_nm: Option<f64>,
    /// The time at the next point, not at the end of the route.
    pub arrive_ms: Option<i64>,
    /// The last point is reached.
    pub finished: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlarmsNow {
    pub known: bool,
    /// The position the alarms go by comes from the simulator.
    pub simulator: bool,
    pub anchor: String,
    pub anchor_alarm: bool,
    pub anchor_distance_m: Option<f64>,
    pub anchor_radius_m: Option<f64>,
    pub mob: bool,
    pub mob_sounding: bool,
    pub mob_elapsed_s: Option<i64>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherValue {
    pub ask: usize,
    pub what: String,
    pub value: f64,
    pub from_deg: Option<f64>,
    pub towards_deg: Option<f64>,
    pub level: String,
    pub source: String,
    pub run_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherNow {
    pub available: bool,
    /// The master switch: with it off, no plugin can run.
    pub plugins_on: bool,
    pub values: Vec<WeatherValue>,
    pub unreadable: usize,
    /// The last valid time of all saved forecasts.
    #[serde(default)]
    pub last_valid_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DraftNow {
    pub summary: String,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginsNow {
    pub plugins: Vec<PluginNow>,
    /// Plugins that did not fit in the answer.
    pub left_out: Vec<LeftOut>,
}

/// A plugin that did not fit in the list: it is asked for by its id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeftOut {
    pub id: String,
    pub name: String,
}

/// A plugin the app may use. Its names and descriptions are its own words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginNow {
    pub id: String,
    pub name: String,
    pub tools: Vec<ToolNow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolNow {
    pub name: String,
    pub description: String,
    /// It uses the internet: a person says yes to each use.
    pub needs_yes: bool,
    /// Only in [`Told::PluginTool`].
    pub input_schema: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunNow {
    pub run: u64,
    pub running: bool,
    /// The plugin's latest progress line.
    pub text: String,
    pub answer: Option<serde_json::Value>,
    pub failed: Option<String>,
    /// The saved forecasts on hand: the plugin may have used one.
    pub forecasts: Vec<ForecastNow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastNow {
    pub source: String,
    pub run_ms: i64,
    pub last_valid_ms: i64,
}

/// What an open Dhruva does for the socket.
pub trait Live: Send + Sync + 'static {
    /// Answer `ask`, by `until`. The app is let in; what it may use is for
    /// this to look at.
    fn answer(&self, app: &AppGrant, ask: Ask, until: Instant) -> Result<Told, No>;
    /// On the minder thread, while this window is the one that answers: every
    /// 2 seconds, and after [`OpenDesk::wake`].
    fn mind(&self);
    /// This window stopped answering because of an error (false), or
    /// answers (true). Must not wait for a lock: the listener calls it.
    fn holding(&self, _holds: bool) {}
    /// On the minder thread while this window does not answer: what
    /// [`Live::holding`] could not do without waiting.
    fn while_lost(&self) {}
}

/// What [`ask_dhruva`] got.
#[derive(Debug, Clone, PartialEq)]
pub enum Reached {
    Told(Told),
    No(No),
    /// No Dhruva listens.
    Closed,
    /// Something answered or closed on us, and there is nothing to go on.
    NoAnswer,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    v: u32,
    nonce: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    v: u32,
    app: Uuid,
    proof: String,
    /// An [`Ask`] as text, so that the proof covers it byte for byte.
    ask: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    v: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    told: Option<Told>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    no: Option<No>,
}

/// The version of a line, whatever else is in it.
#[derive(Deserialize)]
struct Versioned {
    v: u32,
}

/// What the threads share.
struct Shared {
    data: PathBuf,
    live: Arc<dyn Live>,
    shut: AtomicBool,
    /// This window is the one with the socket.
    holding: AtomicBool,
    /// Only a caller running as this user is heard.
    uid: u32,
}

impl Shared {
    fn is_shut(&self) -> bool {
        self.shut.load(Ordering::SeqCst)
    }

    /// The app `id`, if it is in now. Any doubt: `None`.
    fn app(&self, id: Uuid) -> Option<AppGrant> {
        apps_in(&self.data).ok()?.into_iter().find(|a| a.id == id)
    }
}

/// The socket of an open Dhruva. Dropping it takes the socket away; it does
/// not wait for a worker.
pub struct OpenDesk {
    shared: Arc<Shared>,
    wake: UnixStream,
    minder: SyncSender<()>,
    listener: Option<JoinHandle<()>>,
}

impl OpenDesk {
    /// Answer let-in apps from Dhruva's data folder. When another window
    /// already does, this one waits and takes over when that one closes.
    pub fn start(dhruva_data: &Path, live: Arc<dyn Live>) -> io::Result<OpenDesk> {
        let uid = rustix::process::getuid().as_raw();
        OpenDesk::start_as(dhruva_data, live, uid)
    }

    /// For tests: the same, hearing callers of user `uid`.
    #[doc(hidden)]
    pub fn start_as(dhruva_data: &Path, live: Arc<dyn Live>, uid: u32) -> io::Result<OpenDesk> {
        let listening = match Listening::at(dhruva_data, SOCKET_FILE, LOCK_FILE) {
            Ok(listening) => Some(listening),
            Err(crate::gate::GateError::AnotherWindow) => None,
            Err(e) => return Err(io::Error::other(e.to_string())),
        };
        let (wake, woken) = UnixStream::pair()?;
        let shared = Arc::new(Shared {
            data: dhruva_data.to_path_buf(),
            live,
            shut: AtomicBool::new(false),
            holding: AtomicBool::new(listening.is_some()),
            uid,
        });
        // Also for a `live` that lost the socket of an earlier desk.
        if listening.is_some() {
            shared.live.holding(true);
        }
        let (minder, minded) = sync_channel(1);
        let (jobs, taken) = channel();
        let taken = Arc::new(Mutex::new(taken));
        for _ in 0..AT_ONCE {
            let (theirs, taken) = (shared.clone(), taken.clone());
            spawn("ai-work", move || work(&theirs, &taken))?;
        }
        let theirs = shared.clone();
        spawn("ai-mind", move || mind(&theirs, &minded))?;
        let theirs = shared.clone();
        let again = minder.clone();
        let listener = spawn("ai-open", move || {
            keep(listening, &woken, &theirs, &jobs, &again);
        })?;
        Ok(OpenDesk {
            shared,
            wake,
            minder,
            listener: Some(listener),
        })
    }

    /// Have the minder look now.
    pub fn wake(&self) {
        // Full: it is already going to.
        let _ = self.minder.try_send(());
    }
}

impl Drop for OpenDesk {
    fn drop(&mut self) {
        self.shared.shut.store(true, Ordering::SeqCst);
        let _ = self.wake.write_all(&[0]);
        self.wake();
        // Only the listener, which never waits for a lock of `live`.
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name(name.to_string())
        .spawn(move || {
            // On Linux this is the calling thread alone.
            let _ = rustix::process::setpriority_process(None, NICE);
            run();
        })
}

fn mind(shared: &Shared, woken: &Receiver<()>) {
    while !shared.is_shut() {
        if shared.holding.load(Ordering::SeqCst) {
            // A panic costs this round, not the minder.
            let _ = catch_unwind(AssertUnwindSafe(|| shared.live.mind()));
        } else {
            let _ = catch_unwind(AssertUnwindSafe(|| shared.live.while_lost()));
        }
        if woken.recv_timeout(MIND_EVERY) == Err(RecvTimeoutError::Disconnected) {
            return;
        }
    }
}

/// The listener's thread: hold the socket, or wait for the window that does.
fn keep(
    mut listening: Option<Listening>,
    woken: &UnixStream,
    shared: &Shared,
    jobs: &Sender<Job>,
    minder: &SyncSender<()>,
) {
    while !shared.is_shut() {
        if let Some(held) = listening.take() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                listen(&held, woken, shared, jobs);
            }));
            shared.holding.store(false, Ordering::SeqCst);
            if !shared.is_shut() {
                let _ = catch_unwind(AssertUnwindSafe(|| shared.live.holding(false)));
            }
            drop(held);
        }
        if shared.is_shut() {
            return;
        }
        let mut fds = [PollFd::new(woken, PollFlags::IN)];
        match poll(&mut fds, Timespec::try_from(RETRY).ok().as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(_) => return,
        }
        if shared.is_shut() {
            return;
        }
        listening = Listening::at(&shared.data, SOCKET_FILE, LOCK_FILE).ok();
        if listening.is_some() {
            let _ = catch_unwind(AssertUnwindSafe(|| shared.live.holding(true)));
            shared.holding.store(true, Ordering::SeqCst);
            let _ = minder.try_send(());
        }
    }
}

/// One caller whose question is still coming in.
struct Caller {
    stream: UnixStream,
    nonce: [u8; 32],
    line: Vec<u8>,
    until: Instant,
}

/// A caller's stream while a worker is on its question. Whoever takes it is
/// the one to answer or to hang up.
type Line = Arc<Mutex<Option<UnixStream>>>;

fn take(line: &Line) -> Option<UnixStream> {
    line.lock().unwrap_or_else(PoisonError::into_inner).take()
}

struct Job {
    app: AppGrant,
    ask: Ask,
    until: Instant,
    line: Line,
    done: Arc<AtomicBool>,
}

/// The listener's note of a job that holds one of the places.
struct Busy {
    app: Uuid,
    until: Instant,
    line: Line,
    done: Arc<AtomicBool>,
}

impl Drop for Busy {
    /// Closing down hangs up on the caller.
    fn drop(&mut self) {
        take(&self.line);
    }
}

fn listen(listening: &Listening, woken: &UnixStream, shared: &Shared, jobs: &Sender<Job>) {
    // Oldest first.
    let mut callers: VecDeque<Caller> = VecDeque::new();
    let mut busy: Vec<Busy> = Vec::new();
    loop {
        if shared.is_shut() {
            return;
        }
        let now = Instant::now();
        callers.retain(|c| c.until > now);
        for late in busy.iter().filter(|b| b.until <= now) {
            // The worker keeps its place until it has ended.
            take(&late.line);
        }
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
        match poll(&mut fds, Timespec::try_from(wait).ok().as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(_) => return,
        }
        let ready: Vec<bool> = fds.iter().map(|fd| !fd.revents().is_empty()).collect();
        drop(fds);
        if shared.is_shut() {
            return;
        }

        let mut still = VecDeque::new();
        for (i, mut caller) in callers.drain(..).enumerate() {
            if !ready[i + 2] {
                still.push_back(caller);
                continue;
            }
            match read_question(&mut caller) {
                Question::Coming => still.push_back(caller),
                Question::Whole(end) => admit(caller, end, shared, &mut busy, jobs),
                Question::Gone => {}
            }
        }
        callers = still;

        if ready[1] {
            // One at a time, so that a flood can't keep the others waiting.
            let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
            match rustix::net::accept_with(&listening.listener, flags) {
                Ok(fd) => {
                    if let Some(caller) = greet(UnixStream::from(fd), shared.uid) {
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

/// Send a new caller its 32 random bytes. Another user gets nothing.
fn greet(mut stream: UnixStream, uid: u32) -> Option<Caller> {
    if !is_user(&stream, uid) {
        return None;
    }
    let mut nonce = [0; 32];
    getrandom::fill(&mut nonce).ok()?;
    let hello = Hello {
        v: VERSION,
        nonce: hex(&nonce),
    };
    // A few bytes into an empty buffer: this never waits.
    stream.write_all(&json_line(&hello)?).ok()?;
    Some(Caller {
        stream,
        nonce,
        line: Vec::new(),
        until: Instant::now() + LINE_TIME,
    })
}

enum Question {
    Coming,
    /// The length of the line.
    Whole(usize),
    Gone,
}

fn read_question(caller: &mut Caller) -> Question {
    let mut buf = [0; 4096];
    loop {
        match caller.stream.read(&mut buf) {
            Ok(0) => return Question::Gone,
            Ok(n) => {
                caller.line.extend_from_slice(&buf[..n]);
                if let Some(end) = caller.line.iter().position(|b| *b == b'\n') {
                    return if end < MAX_QUESTION {
                        Question::Whole(end)
                    } else {
                        Question::Gone
                    };
                }
                if caller.line.len() >= MAX_QUESTION {
                    return Question::Gone;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Question::Coming,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Question::Gone,
        }
    }
}

/// Check the caller's proof, then give its question to a worker. Without a
/// right proof the line is closed and nothing is said.
fn admit(caller: Caller, end: usize, shared: &Shared, busy: &mut Vec<Busy>, jobs: &Sender<Job>) {
    let Ok(call) = serde_json::from_slice::<Call>(&caller.line[..end]) else {
        return;
    };
    let Some(app) = shared.app(call.app) else {
        return;
    };
    let mac = proof(&app.key_sha256, &caller.nonce, &call.ask);
    if !unhex(&call.proof).is_some_and(|theirs| mac.verify_slice(&theirs).is_ok()) {
        return;
    }
    let ask = serde_json::from_str::<Ask>(&call.ask);
    let ask = match ask {
        Ok(ask) if call.v == VERSION => ask,
        _ => return say_no(caller.stream, No::Version),
    };
    busy.retain(|b| !b.done.load(Ordering::SeqCst));
    if busy.len() >= AT_ONCE || busy.iter().any(|b| b.app == app.id) {
        return say_no(caller.stream, No::Busy);
    }
    let until = Instant::now() + WORK_TIME;
    let line: Line = Arc::new(Mutex::new(Some(caller.stream)));
    let done = Arc::new(AtomicBool::new(false));
    busy.push(Busy {
        app: app.id,
        until,
        line: line.clone(),
        done: done.clone(),
    });
    // With no worker left the job is dropped, and `Busy` hangs up in time.
    let _ = jobs.send(Job {
        app,
        ask,
        until,
        line,
        done,
    });
}

/// From the listener, so it must not wait: a few bytes into an empty buffer.
fn say_no(mut stream: UnixStream, no: No) {
    let reply = Reply {
        v: VERSION,
        told: None,
        no: Some(no),
    };
    if let Some(line) = json_line(&reply) {
        let _ = stream.write_all(&line);
    }
}

fn work(shared: &Shared, jobs: &Mutex<Receiver<Job>>) {
    loop {
        // The lock is let go before the work.
        let job = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok(job) = job else {
            return;
        };
        // Nobody waits for one that is late or already hung up on.
        let gone = job
            .line
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none();
        let reply = if shared.is_shut() || gone || Instant::now() >= job.until {
            None
        } else {
            answer(shared, &job)
        };
        // Taken before the place is given up, and the place given up before
        // the answer is sent: the next call finds it free.
        let stream = take(&job.line);
        job.done.store(true, Ordering::SeqCst);
        if let (Some(stream), Some(reply)) = (stream, reply)
            && Instant::now() < job.until
        {
            send(stream, &reply);
        }
    }
}

/// The line to send back, or `None` to hang up without a word.
fn answer(shared: &Shared, job: &Job) -> Option<Vec<u8>> {
    let told = catch_unwind(AssertUnwindSafe(|| {
        shared.live.answer(&job.app, job.ask.clone(), job.until)
    }));
    // The list again: the app may have been removed or cut back meanwhile.
    let now = shared.app(job.app.id)?;
    if now.key_sha256 != job.app.key_sha256 {
        return None;
    }
    let narrowed = (job.app.allow.routes && !now.allow.routes)
        || (job.app.allow.position && !now.allow.position);
    let told = match told {
        _ if narrowed => Err(No::NotAllowed),
        Ok(told) => told,
        Err(_) => Err(No::Failed),
    };
    let (told, no) = match told {
        Ok(told) => (Some(told), None),
        Err(no) => (None, Some(no)),
    };
    let line = json_line(&Reply {
        v: VERSION,
        told,
        no,
    });
    match line {
        Some(line) if line.len() <= MAX_ANSWER => Some(line),
        _ => json_line(&Reply {
            v: VERSION,
            told: None,
            no: Some(No::Failed),
        }),
    }
}

/// Write the answer, giving a caller that does not read 2 seconds in all.
fn send(mut stream: UnixStream, mut bytes: &[u8]) {
    let until = Instant::now() + LINE_TIME;
    if stream.set_nonblocking(false).is_err() {
        return;
    }
    while !bytes.is_empty() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_write_timeout(Some(left)).is_err() {
            return;
        }
        match stream.write(bytes) {
            Ok(0) => return,
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// Whether a Dhruva listens. Any doubt: it does.
#[cfg(feature = "reader")]
pub(crate) fn dhruva_listens(dhruva_data: &Path) -> bool {
    let until = Instant::now() + Duration::from_millis(200);
    !matches!(
        connect_by(dhruva_data, SOCKET_FILE, until),
        Err(Errno::NOENT | Errno::CONNREFUSED)
    )
}

/// The MCP server's side: put one question to an open Dhruva.
pub fn ask_dhruva(
    dhruva_data: &Path,
    app: Uuid,
    key: &AppKey,
    ask: &Ask,
    until: Instant,
) -> Reached {
    ask_dhruva_by_hash(dhruva_data, app, &key.sha256(), ask, until)
}

/// The same with only the hash of the key, which is all there is of an app on
/// another device. It is what proves the app either way.
pub(crate) fn ask_dhruva_by_hash(
    dhruva_data: &Path,
    app: Uuid,
    key_sha256: &str,
    ask: &Ask,
    until: Instant,
) -> Reached {
    let stream = match connect_by(dhruva_data, SOCKET_FILE, until) {
        Ok(stream) => stream,
        Err(Errno::NOENT | Errno::CONNREFUSED) => return Reached::Closed,
        Err(Errno::AGAIN) => return Reached::No(No::Busy),
        Err(_) => return Reached::NoAnswer,
    };
    exchange(stream, app, key_sha256, ask, until).unwrap_or(Reached::NoAnswer)
}

fn exchange(
    mut stream: UnixStream,
    app: Uuid,
    key_sha256: &str,
    ask: &Ask,
    until: Instant,
) -> Option<Reached> {
    if !is_user(&stream, rustix::process::getuid().as_raw()) {
        return None;
    }
    let version = Reached::No(No::Version);
    let hello = read_line(&mut stream, MAX_HELLO, until)?;
    if serde_json::from_slice::<Versioned>(&hello).ok()?.v != VERSION {
        return Some(version);
    }
    let hello: Hello = serde_json::from_slice(&hello).ok()?;
    let nonce: [u8; 32] = unhex(&hello.nonce)?.try_into().ok()?;
    let text = serde_json::to_string(ask).ok()?;
    let call = Call {
        v: VERSION,
        app,
        proof: hex(&proof(key_sha256, &nonce, &text).finalize().into_bytes()),
        ask: text,
    };
    let line = json_line(&call)?;
    if line.len() > MAX_QUESTION {
        let why = "The question is too long.".to_string();
        return Some(Reached::No(No::Refused(why)));
    }
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return None;
    }
    stream.set_write_timeout(Some(LINE_TIME.min(left))).ok()?;
    stream.write_all(&line).ok()?;
    let reply = read_line(&mut stream, MAX_ANSWER, until)?;
    if serde_json::from_slice::<Versioned>(&reply).ok()?.v != VERSION {
        return Some(version);
    }
    let reply: Reply = serde_json::from_slice(&reply).ok()?;
    match (reply.told, reply.no) {
        // Only an answer to what was asked.
        (Some(told), None) => matches!(
            (&told, ask),
            (Told::Boat(_), Ask::Boat)
                | (Told::Alarms(_), Ask::Alarms)
                | (Told::Weather(_), Ask::Weather(_))
                | (Told::Draft(_), Ask::Draft { .. })
                | (Told::Plugins(_), Ask::Plugins)
                | (Told::PluginOne(_), Ask::PluginOne { .. })
                | (Told::PluginTool(_), Ask::PluginTool { .. })
                | (
                    Told::Run(_),
                    Ask::PluginRun { .. } | Ask::PluginResult { .. }
                )
        )
        .then_some(Reached::Told(told)),
        (None, Some(no)) => Some(Reached::No(no)),
        _ => None,
    }
}

/// One line of at most `most` bytes, by `until`.
fn read_line(stream: &mut UnixStream, most: usize, until: Instant) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        match stream.read(&mut buf) {
            Ok(0) => return None,
            Ok(n) => line.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
        let end = line.iter().position(|b| *b == b'\n');
        if end.unwrap_or(line.len()) >= most {
            return None;
        }
        if let Some(end) = end {
            line.truncate(end);
            return Some(line);
        }
    }
}

fn json_line(value: &impl Serialize) -> Option<Vec<u8>> {
    let mut line = serde_json::to_vec(value).ok()?;
    line.push(b'\n');
    Some(line)
}

fn proof(key_sha256: &str, nonce: &[u8; 32], ask: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key_sha256.as_bytes())
        .expect("HMAC takes a key of any length");
    mac.update(DOMAIN);
    mac.update(nonce);
    mac.update(ask.as_bytes());
    mac
}
