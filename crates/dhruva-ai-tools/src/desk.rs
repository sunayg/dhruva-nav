// SPDX-License-Identifier: GPL-3.0-or-later

//! The tool desk: every call an AI app makes goes through here, and the gate
//! is checked first. Anything unexpected means "not let in".
//!
//! The list is read at the start of a call and again before its answer is
//! given. Two calls work at once, each on a thread of its own, and the caller
//! waits 20 seconds at most.

use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{self, Component, PathBuf};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::gate::{Allow, AppGrant, AppKey, GateError, Grants};
use crate::look_ups::{LookUp, add_look_up};
use crate::pairing::{Asked, ask};
use crate::reader::{NotReady, Reader, ReaderConfig, ReaderHooks, real_path};
use crate::saved::Saved;
use crate::tools::{
    self, Answer, ChartAtArgs, ChartImageArgs, CheckRouteArgs, Ctx, Dhruva, FindPlaceArgs,
    MarksArgs, NoArgs, ProposeFollowArgs, ProposeMarksArgs, ProposeRouteArgs, RouteRef,
    RouteTimesArgs, RoutesArgs, TidesArgs, ToolError, TracksArgs, WeatherArgs,
};

/// How long a caller waits for an answer, waiting for a slot included.
const WAIT: Duration = Duration::from_secs(20);
/// Calls that work at once.
const SLOTS: usize = 2;
/// Kept back from the wait for charts, so that "still preparing" gets to the
/// caller in time.
const MARGIN: Duration = Duration::from_millis(500);
const MAX_TEXT_BYTES: usize = 64 * 1024;
const MAX_PICTURE_BYTES: usize = 4 * 1024 * 1024;

const NOT_CONNECTED: &str = "Not connected. In Dhruva, open Settings › Connected apps.";
const STILL_WORKING: &str = "Still working. Ask again in a minute.";
const PREPARING: &str = "Still preparing the charts. Ask again in a minute.";
const WENT_WRONG: &str = "Something went wrong in Dhruva's MCP server. Try again.";
const FAILED: &str = "Dhruva's MCP server could not do that. Try again.";
const REFUSED: &str = "Dhruva refused this. Look at my_drafts.";
const NO_CHARTS: &str = "The charts could not be prepared.";
const NOT_READY: &str = "The charts are not ready. Ask again.";
const BAD_INPUT: &str = "Dhruva can't use that. Change the question and ask again.";
/// Every text a tool or the reader may pass on to an AI app. `#` stands for
/// a number, `*` for a file's own name.
const KNOWN: &[&str] = &[
    // What a tool says about a question it can't use.
    "point: latitude # is not between -90 and 90.",
    "point: longitude # is not between -180 and 180.",
    "Point #: latitude # is not between -90 and 90.",
    "Point #: longitude # is not between -180 and 180.",
    "near: latitude # is not between -90 and 90.",
    "near: longitude # is not between -180 and 180.",
    "centre: latitude # is not between -90 and 90.",
    "centre: longitude # is not between -180 and 180.",
    "south west corner: latitude # is not between -90 and 90.",
    "south west corner: longitude # is not between -180 and 180.",
    "north east corner: latitude # is not between -90 and 90.",
    "north east corner: longitude # is not between -180 and 180.",
    "radius_nm must be above 0 and at most #.",
    "centre: there is no picture beyond # degrees of latitude.",
    "width_nm must be # to #.",
    "A route needs 2 to # points. This one has #.",
    "min_depth_m must be 0 to #.",
    "clearance_m must be 0 to #.",
    "speed_kn must be # to #.",
    "time_utc must be a UTC time like 2026-05-01T09:30:00Z.",
    "time_utc is too far off.",
    "start_utc is too far off.",
    "start_utc must be a UTC time like 2026-05-01T09:30:00Z.",
    "from_utc must be a UTC time like 2026-05-01T09:30:00Z.",
    "to_utc must be a UTC time like 2026-05-01T09:30:00Z.",
    "name must have 1 to # characters.",
    "id is not an id from a list.",
    "Give a name or an id, not both.",
    "Give a name or a box, not both.",
    "A box needs south_deg, west_deg, north_deg and east_deg.",
    "south_deg is above north_deg.",
    "More than one saved route has that name. Give its id, from routes.",
    "No saved route has that name or id.",
    "No saved route has that id.",
    "No saved track has that id.",
    "Nothing is saved on this computer.",
    "date must be like 2026-05-01.",
    "date needs a station_id.",
    "Give a point or a station_id, one of the two.",
    "No station has that station_id. Ask with a point to find stations.",
    "No station has that station_id. Ask with a point to find stations. \
     Some tide files could not be read.",
    "The route is too long to check.",
    "segment #: the ends are exactly opposite, so there is no shorter arc",
    // Why there is no answer now.
    "Open Dhruva once, then ask again.",
    "The charts are not ready.",
    "The charts are not ready. Ask again.",
    "The charts are busy. Ask again in a few seconds. \
     If it keeps happening, ask about a shorter route.",
    "The charts are busy. Ask again in a few seconds. \
     If it keeps happening, ask with a smaller radius.",
    // The reader's.
    "The charts could not be prepared.",
    "Two AI apps are using Dhruva's charts already.",
    "Not enough free space to prepare the charts.",
    "The MCP server's folder is in Dhruva's folder. It needs a folder of its own.",
    "Two tide files are named *. Give them different names.",
];
/// The most characters said of what is wrong with a call's arguments.
const MAX_WRONG_CHARS: usize = 300;
const TOO_LONG: &str = "The answer is too long to send. Ask for less: a smaller area, \
     or one route, station or track.";

/// One call of one tool.
#[derive(Debug, Clone)]
pub enum Call {
    FindPlace(FindPlaceArgs),
    Routes(RoutesArgs),
    Marks(MarksArgs),
    Tracks(TracksArgs),
    ChartAt(ChartAtArgs),
    ChartImage(ChartImageArgs),
    Tides(TidesArgs),
    CheckRoute(CheckRouteArgs),
    RouteTimes(RouteTimesArgs),
    BoatStatus,
    AlarmStatus,
    Weather(WeatherArgs),
    ProposeRoute(ProposeRouteArgs),
    ProposeMarks(ProposeMarksArgs),
    ProposeFollow(ProposeFollowArgs),
    MyDrafts,
}

/// What a call may read of the things a person allows one by one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Uses {
    /// Charts and tides only: every let-in app has those.
    Nothing,
    Routes,
    Position,
    /// Needs position, and says more when routes are allowed.
    PositionAndRoutesIfAllowed,
    /// Answers without it, and with more when routes are allowed.
    RoutesIfAllowed,
}

impl Uses {
    /// Whether an app allowed `allow` may make the call at all.
    fn permitted(self, allow: Allow) -> bool {
        match self {
            Uses::Nothing | Uses::RoutesIfAllowed => true,
            Uses::Routes => allow.routes,
            Uses::Position | Uses::PositionAndRoutesIfAllowed => allow.position,
        }
    }

    /// Whether an answer made with `had` holds what `has` no longer allows.
    fn lost(self, had: Allow, has: Allow) -> bool {
        match self {
            Uses::Nothing => false,
            Uses::Routes | Uses::RoutesIfAllowed => had.routes && !has.routes,
            Uses::Position => had.position && !has.position,
            Uses::PositionAndRoutesIfAllowed => {
                had.position && !has.position || had.routes && !has.routes
            }
        }
    }
}

/// The arguments of `tool`, or what is wrong with them.
fn arguments<T: DeserializeOwned>(tool: &str, args: Value) -> Result<T, String> {
    serde_path_to_error::deserialize(args).map_err(|e| {
        let field = match e.path().to_string() {
            path if path == "." => String::new(),
            path => format!("In {path}: "),
        };
        // It holds words of the app's own call: kept short and printable.
        let wrong: String = format!("{field}{}", e.inner())
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(MAX_WRONG_CHARS)
            .collect();
        format!("These arguments don't fit {tool}. {wrong}.")
    })
}

impl Call {
    /// The call of the tool named `tool`.
    fn parse(tool: &str, args: Map<String, Value>) -> Result<Call, String> {
        let a = Value::Object(args);
        Ok(match tool {
            "find_place" => Call::FindPlace(arguments(tool, a)?),
            "routes" => Call::Routes(arguments(tool, a)?),
            "marks" => Call::Marks(arguments(tool, a)?),
            "tracks" => Call::Tracks(arguments(tool, a)?),
            "chart_at" => Call::ChartAt(arguments(tool, a)?),
            "chart_image" => Call::ChartImage(arguments(tool, a)?),
            "tides" => Call::Tides(arguments(tool, a)?),
            "check_route" => Call::CheckRoute(arguments(tool, a)?),
            "route_times" => Call::RouteTimes(arguments(tool, a)?),
            "boat_status" => arguments::<NoArgs>(tool, a).map(|_| Call::BoatStatus)?,
            "alarm_status" => arguments::<NoArgs>(tool, a).map(|_| Call::AlarmStatus)?,
            "weather" => Call::Weather(arguments(tool, a)?),
            "propose_route" => Call::ProposeRoute(arguments(tool, a)?),
            "propose_marks" => Call::ProposeMarks(arguments(tool, a)?),
            "propose_follow" => Call::ProposeFollow(arguments(tool, a)?),
            "my_drafts" => arguments::<NoArgs>(tool, a).map(|_| Call::MyDrafts)?,
            _ => return Err("There is no such tool.".into()),
        })
    }

    fn name(&self) -> &'static str {
        match self {
            Call::FindPlace(_) => "find_place",
            Call::Routes(_) => "routes",
            Call::Marks(_) => "marks",
            Call::Tracks(_) => "tracks",
            Call::ChartAt(_) => "chart_at",
            Call::ChartImage(_) => "chart_image",
            Call::Tides(_) => "tides",
            Call::CheckRoute(_) => "check_route",
            Call::RouteTimes(_) => "route_times",
            Call::BoatStatus => "boat_status",
            Call::AlarmStatus => "alarm_status",
            Call::Weather(_) => "weather",
            Call::ProposeRoute(_) => "propose_route",
            Call::ProposeMarks(_) => "propose_marks",
            Call::ProposeFollow(_) => "propose_follow",
            Call::MyDrafts => "my_drafts",
        }
    }

    /// The permission each call needs. No wildcard: a new tool can't be added
    /// without deciding.
    fn uses(&self) -> Uses {
        let of_route = |route: &RouteRef| match route {
            RouteRef::Saved(_) => Uses::Routes,
            RouteRef::Points(_) => Uses::Nothing,
        };
        match self {
            Call::FindPlace(_) => Uses::RoutesIfAllowed,
            Call::Routes(_) | Call::Marks(_) => Uses::Routes,
            Call::Tracks(_) => Uses::Position,
            Call::ChartAt(_) | Call::ChartImage(_) | Call::Tides(_) => Uses::Nothing,
            Call::CheckRoute(a) => of_route(&a.route),
            Call::RouteTimes(a) => of_route(&a.route),
            Call::BoatStatus => Uses::PositionAndRoutesIfAllowed,
            Call::AlarmStatus => Uses::Position,
            Call::Weather(a) => a.route.as_ref().map_or(Uses::Nothing, of_route),
            // Points only: nothing saved is read.
            Call::ProposeRoute(_) | Call::ProposeMarks(_) | Call::MyDrafts => Uses::Nothing,
            Call::ProposeFollow(_) => Uses::Routes,
        }
    }

    fn needs_reader(&self) -> bool {
        match self {
            Call::FindPlace(_)
            | Call::ChartAt(_)
            | Call::ChartImage(_)
            | Call::Tides(_)
            | Call::CheckRoute(_) => true,
            Call::Routes(_)
            | Call::Marks(_)
            | Call::Tracks(_)
            | Call::RouteTimes(_)
            | Call::BoatStatus
            | Call::AlarmStatus
            | Call::Weather(_)
            | Call::ProposeRoute(_)
            | Call::ProposeMarks(_)
            | Call::ProposeFollow(_)
            | Call::MyDrafts => false,
        }
    }

    /// What to say when the call ran out of time. `begun`: its work started.
    fn late(&self, begun: bool) -> &'static str {
        match self {
            Call::BoatStatus | Call::AlarmStatus | Call::Weather(_) => tools::NO_ANSWER,
            Call::ProposeRoute(_) | Call::ProposeMarks(_) | Call::ProposeFollow(_) if begun => {
                tools::LATE
            }
            _ => STILL_WORKING,
        }
    }

    fn run(&self, ctx: &Ctx) -> Result<Answer, ToolError> {
        match self.clone() {
            Call::FindPlace(a) => tools::find_place(ctx, a),
            Call::Routes(a) => tools::routes(ctx, a),
            Call::Marks(a) => tools::marks(ctx, a),
            Call::Tracks(a) => tools::tracks(ctx, a),
            Call::ChartAt(a) => tools::chart_at(ctx, a),
            Call::ChartImage(a) => tools::chart_image(ctx, a),
            Call::Tides(a) => tools::tides(ctx, a),
            Call::CheckRoute(a) => tools::check_route(ctx, a),
            Call::RouteTimes(a) => tools::route_times(ctx, a),
            Call::BoatStatus => tools::boat_status(ctx),
            Call::AlarmStatus => tools::alarm_status(ctx),
            Call::Weather(a) => tools::weather(ctx, a),
            Call::ProposeRoute(a) => tools::propose_route(ctx, a),
            Call::ProposeMarks(a) => tools::propose_marks(ctx, a),
            Call::ProposeFollow(a) => tools::propose_follow(ctx, a),
            Call::MyDrafts => tools::my_drafts(ctx),
        }
    }
}

/// What a call gave.
#[derive(Debug)]
pub struct Reply {
    pub answer: Answer,
    /// The desk or the tool refused, or something went wrong: the answer says
    /// which, and holds none of what was asked for.
    pub is_error: bool,
}

/// Who the desk serves and what it reads.
#[derive(Debug, Clone)]
pub struct DeskConfig {
    /// The AI app's name. One name is one key.
    pub name: String,
    /// Dhruva's data folder, whether or not Dhruva is set up.
    pub dhruva_data: PathBuf,
    /// Holds the server's own folder, for keys, look-ups and charts. Its
    /// `dhruva_data` is taken from the field above.
    pub reader: ReaderConfig,
}

/// Test hooks.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct DeskHooks {
    /// Instead of 20 seconds.
    pub wait: Option<Duration>,
    /// Runs on the worker thread before the work, and after it.
    pub before_work: Option<Arc<dyn Fn() + Send + Sync>>,
    pub after_work: Option<Arc<dyn Fn() + Send + Sync>>,
    pub reader: ReaderHooks,
}

/// The only way in to the tools.
pub struct Desk {
    shared: Arc<Shared>,
}

struct Shared {
    name: String,
    dhruva_data: PathBuf,
    own_dir: PathBuf,
    reader: Reader,
    saved: Saved,
    hooks: DeskHooks,
    /// Slots taken.
    working: Mutex<usize>,
    freed: Condvar,
    asking: Mutex<Asking>,
    asked: Condvar,
}

/// The one question at Dhruva's socket, shared by all who wait for it.
#[derive(Default)]
struct Asking {
    running: bool,
    round: u64,
    answer: String,
}

/// A place to work, held until the work has ended.
struct Slot(Arc<Shared>);

impl Drop for Slot {
    fn drop(&mut self) {
        *lock(&self.0.working) -= 1;
        self.0.freed.notify_all();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A refusal or an error, in `text`.
fn say(text: &str) -> Reply {
    Reply {
        answer: Answer::Text(text.to_string()),
        is_error: true,
    }
}

impl Desk {
    /// Opens no chart and no data file.
    pub fn new(cfg: DeskConfig) -> Result<Desk, GateError> {
        Desk::with_hooks(cfg, DeskHooks::default())
    }

    #[doc(hidden)]
    pub fn with_hooks(cfg: DeskConfig, hooks: DeskHooks) -> Result<Desk, GateError> {
        let mut reader = cfg.reader;
        reader.dhruva_data = Some(cfg.dhruva_data.clone());
        let own_dir = path::absolute(&reader.own_dir)?;
        let theirs = path::absolute(&cfg.dhruva_data)?;
        if theirs.components().any(|c| c == Component::ParentDir) {
            return Err(GateError::Io(io::Error::other(
                "Give Dhruva's folder without \"..\" in it.",
            )));
        }
        let theirs = real_path(&theirs);
        // `..` after a folder that isn't there yet would slip past the check.
        if own_dir.components().any(|c| c == Component::ParentDir)
            || real_path(&own_dir).starts_with(theirs)
        {
            return Err(GateError::Io(io::Error::other(
                "The MCP server needs a folder of its own, outside Dhruva's folder.",
            )));
        }
        reader.own_dir = own_dir.clone();
        // Now, so that a folder that can't be used is told at the start.
        AppKey::load_or_make(&own_dir, &cfg.name)?;
        Ok(Desk {
            shared: Arc::new(Shared {
                name: cfg.name,
                saved: Saved::at(&cfg.dhruva_data),
                dhruva_data: cfg.dhruva_data,
                own_dir,
                reader: Reader::with_hooks(reader, hooks.reader.clone()),
                hooks,
                working: Mutex::default(),
                freed: Condvar::new(),
                asking: Mutex::default(),
                asked: Condvar::new(),
            }),
        })
    }

    /// Answer one call. Never takes much longer than 20 seconds.
    pub fn call(&self, call: Call) -> Reply {
        self.gated(|| Ok(call))
    }

    /// [`Desk::call`] of the tool named `tool`, with its arguments as they
    /// came. They are read only for an app that is let in.
    pub fn call_raw(&self, tool: &str, args: Map<String, Value>) -> Reply {
        self.gated(|| Call::parse(tool, args))
    }

    /// The gate, then the call `question` gives.
    fn gated(&self, question: impl FnOnce() -> Result<Call, String>) -> Reply {
        let shared = &self.shared;
        let deadline = Instant::now() + shared.hooks.wait.unwrap_or(WAIT);
        // The gate first, and before a slot: an app that isn't let in can't
        // use one up.
        let Some((app, _)) = shared.find() else {
            return say(&shared.ask());
        };
        let call = match question() {
            Ok(call) => call,
            Err(why) => return say(&why),
        };
        // No position and nothing asked. A log that can't be written must not
        // fail the call.
        let _ = add_look_up(
            &shared.own_dir,
            app.id,
            LookUp {
                at: Utc::now(),
                tool: call.name().to_string(),
                allowed: call.uses().permitted(app.allow),
            },
        );
        let Some(slot) = self.slot(deadline) else {
            return shared.gave_up(call.late(false));
        };
        let late = call.late(true);
        let (send, answer) = sync_channel(1);
        let worker = thread::Builder::new()
            .name("dhruva-tool".into())
            .spawn(move || {
                let shared = &slot.0;
                let made = catch_unwind(AssertUnwindSafe(|| shared.work(&call, deadline)));
                let answer = made.unwrap_or_else(|_| shared.gave_up(WENT_WRONG));
                // Free before the answer goes, so the next call finds it so.
                drop(slot);
                // Too late, and nobody takes it.
                let _ = send.send(answer);
            });
        if worker.is_err() {
            return shared.gave_up(FAILED);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        answer
            .recv_timeout(left)
            .unwrap_or_else(|_| shared.gave_up(late))
    }

    /// A free slot, waited for until `deadline`.
    fn slot(&self, deadline: Instant) -> Option<Slot> {
        let left = deadline.saturating_duration_since(Instant::now());
        let (mut working, _) = self
            .shared
            .freed
            .wait_timeout_while(lock(&self.shared.working), left, |n| *n >= SLOTS)
            .unwrap_or_else(PoisonError::into_inner);
        if *working >= SLOTS || Instant::now() >= deadline {
            return None;
        }
        *working += 1;
        Some(Slot(self.shared.clone()))
    }
}

impl Shared {
    /// This app's grant and key, if it is let in now.
    fn find(&self) -> Option<(AppGrant, AppKey)> {
        // With a data file of Dhruva's, only Dhruva's list counts. When that
        // can't be told, nobody is in.
        let list = match fs::symlink_metadata(self.saved_file()) {
            Ok(_) => &self.dhruva_data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => &self.own_dir,
            Err(_) => return None,
        };
        // Read each time: another server may have replaced the key.
        let key = AppKey::load_or_make(&self.own_dir, &self.name).ok()?;
        let app = Grants::at(list).find(&key)?;
        Some((app, key))
    }

    /// What to say when no answer was made. An app removed meanwhile gets the
    /// fixed text, as with an answer.
    fn gave_up(&self, text: &str) -> Reply {
        say(match self.find() {
            Some(_) => text,
            None => NOT_CONNECTED,
        })
    }

    fn saved_file(&self) -> PathBuf {
        self.dhruva_data.join(dhruva_engine::engine::DB_FILE)
    }

    /// Put a request in front of the person, one at a time, and say what to
    /// tell the app.
    fn ask(&self) -> String {
        let mut asking = lock(&self.asking);
        if asking.running {
            let round = asking.round;
            let (asking, _) = self
                .asked
                .wait_timeout_while(asking, Duration::from_secs(5), |a| a.round == round)
                .unwrap_or_else(PoisonError::into_inner);
            return if asking.round == round {
                NOT_CONNECTED.to_string()
            } else {
                asking.answer.clone()
            };
        }
        asking.running = true;
        drop(asking);
        let asked = catch_unwind(AssertUnwindSafe(|| {
            let key = AppKey::load_or_make(&self.own_dir, &self.name).ok()?;
            Some(ask(&self.dhruva_data, &self.name, &key))
        }));
        let answer = match asked {
            Ok(Some(Asked::Waiting { code })) => {
                format!("Check that Dhruva shows {code}, then tap Allow there and ask again.")
            }
            Ok(Some(Asked::Shut | Asked::Refused | Asked::Busy) | None) | Err(_) => {
                NOT_CONNECTED.to_string()
            }
        };
        let mut asking = lock(&self.asking);
        asking.running = false;
        asking.round += 1;
        asking.answer.clone_from(&answer);
        drop(asking);
        self.asked.notify_all();
        answer
    }

    /// On the worker thread: the work, then the gate again.
    fn work(&self, call: &Call, deadline: Instant) -> Reply {
        // Again: the wait for a slot may have been long.
        let Some((app, key)) = self.find() else {
            return say(NOT_CONNECTED);
        };
        let mut allow = app.allow;
        loop {
            let reply = self.run(call, &app, &key, allow, deadline);
            if let Some(hook) = &self.hooks.after_work {
                hook();
            }
            // The permission of this moment is the one that counts.
            let Some((now, _)) = self.find() else {
                return say(NOT_CONNECTED);
            };
            if !call.uses().lost(allow, now.allow) {
                return limited(reply);
            }
            // Made with more than is allowed now: make it again with less.
            // Each round takes something away, so this ends.
            allow = Allow {
                routes: allow.routes && now.allow.routes,
                position: allow.position && now.allow.position,
            };
        }
    }

    fn run(
        &self,
        call: &Call,
        app: &AppGrant,
        key: &AppKey,
        allow: Allow,
        deadline: Instant,
    ) -> Reply {
        if let Some(hook) = &self.hooks.before_work {
            hook();
        }
        // What will be refused gets no charts opened for it.
        if call.needs_reader() && call.uses().permitted(allow) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.reader.ready(left.saturating_sub(MARGIN.min(left / 4))) {
                Ok(()) => {}
                Err(NotReady::Preparing) => return say(PREPARING),
                Err(NotReady::Failed(why)) => return say(&plain(why, NO_CHARTS)),
            }
        }
        let ctx = Ctx {
            reader: &self.reader,
            saved: Some(&self.saved),
            allow,
            now: Utc::now(),
            dhruva: Some(Dhruva {
                data: &self.dhruva_data,
                own_dir: &self.own_dir,
                app,
                key,
                until: deadline,
            }),
        };
        match call.run(&ctx) {
            Ok(answer) => Reply {
                answer,
                is_error: false,
            },
            Err(ToolError::NotAllowed(text)) => say(text),
            Err(ToolError::BadInput(text)) => say(&plain(text, BAD_INPUT)),
            Err(ToolError::NotReady(text)) => say(&plain(text, NOT_READY)),
            // What failed is told in the engine's words, with paths.
            Err(ToolError::Failed(_)) => say(FAILED),
            Err(ToolError::Refused(why)) => say(&theirs(&why)),
        }
    }
}

/// Dhruva's reason for refusing, short, on one line and with no path in it.
fn theirs(why: &str) -> String {
    if why.contains(['/', '\\']) || why.chars().count() > MAX_WRONG_CHARS {
        return REFUSED.to_string();
    }
    why.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// `text` if it is one of [`KNOWN`] or a tool's own fixed text, `instead` if
/// not: the engine's own words may hold paths.
fn plain(text: String, instead: &str) -> String {
    let mut fixed = tools::LIVE_TEXTS.iter().chain(tools::PROPOSAL_TEXTS);
    if fixed.any(|t| *t == text) || KNOWN.iter().any(|k| fits(&text, k)) {
        text
    } else {
        instead.to_string()
    }
}

/// Whether `text` is `template`, with a number for each `#` and a file's name
/// for each `*`.
fn fits(text: &str, template: &str) -> bool {
    let Some(at) = template.find(['#', '*']) else {
        return text == template;
    };
    let Some(rest) = text.strip_prefix(&template[..at]) else {
        return false;
    };
    let (kind, after) = template[at..].split_at(1);
    let allowed = |c: char| match kind {
        "#" => c.is_ascii_digit() || ".-+eENaNinf".contains(c),
        _ => !c.is_control() && c != '/' && c != '\\',
    };
    rest.char_indices()
        .take_while(|&(_, c)| allowed(c))
        .any(|(i, c)| fits(&rest[i + c.len_utf8()..], after))
}

/// An answer over the limit is not cut: half an answer can mislead.
fn limited(reply: Reply) -> Reply {
    let fits = match &reply.answer {
        Answer::Text(text) => text.len() <= MAX_TEXT_BYTES,
        Answer::Image { png, text } => {
            png.len() <= MAX_PICTURE_BYTES && text.len() <= MAX_TEXT_BYTES
        }
    };
    if fits { reply } else { say(TOO_LONG) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_log_words_are_not_passed_on() {
        let kept = |t: &str| plain(t.into(), "no") == t;
        assert!(kept(
            "Two tide files are named a.idx. Give them different names."
        ));
        assert!(kept("Open Dhruva once, then ask again."));
        assert!(!kept("cannot start a thread: no"));
        assert!(!kept("store error: database is locked"));
        assert!(!kept("no such file /home/x/y"));
        // Words that are not known are not passed on, path or not.
        assert!(!kept("the database disk image is malformed"));
        assert!(!kept("point: latitude home is not between -90 and 90."));
        assert!(!kept(
            "Two tide files are named a/b. Give them different names."
        ));
        assert!(kept(
            "segment 3: the ends are exactly opposite, so there is no shorter arc"
        ));
    }

    /// The numbers the design and the plan set.
    #[test]
    fn the_limits_are_as_decided() {
        assert_eq!(WAIT, Duration::from_secs(20));
        assert_eq!(SLOTS, 2);
        assert_eq!(MAX_TEXT_BYTES, 64 * 1024);
        assert_eq!(MAX_PICTURE_BYTES, 4 * 1024 * 1024);
        assert_eq!(crate::look_ups::KEPT, 50);
    }

    #[test]
    fn a_picture_over_the_limit_is_not_sent() {
        let big = |png, text| {
            let answer = Answer::Image {
                png: vec![0; png],
                text: "x".repeat(text),
            };
            let reply = limited(Reply {
                answer,
                is_error: false,
            });
            matches!(reply.answer, Answer::Image { .. })
        };
        assert!(big(MAX_PICTURE_BYTES, MAX_TEXT_BYTES));
        assert!(!big(MAX_PICTURE_BYTES + 1, 1));
        assert!(!big(1, MAX_TEXT_BYTES + 1));
    }
}
