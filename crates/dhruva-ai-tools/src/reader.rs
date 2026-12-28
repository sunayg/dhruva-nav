// SPDX-License-Identifier: GPL-3.0-or-later

//! The MCP server's own chart and tide reader: an [`Engine`] of its own, on
//! its own folder. It also runs a copy of Dhruva's plugins while Dhruva is
//! closed (see [`Reader::plugins_ready`]). It copies from Dhruva the chart and tide settings, the
//! chart groups, the user's tide files and the saved chart list, and copies
//! them again when they change. It writes nothing in Dhruva's folder.
//!
//! The engine is opened on a thread of low priority, so a large chart set
//! does not slow Dhruva down and [`Reader::ready`] can answer in time.

use std::collections::HashMap;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{
    Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, RwLockWriteGuard, TryLockError, Weak,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDate, Utc};
use dhruva_core::{Bounds, ColourMode, LatLon};
use dhruva_engine::chart_features::ChartFeatures;
use dhruva_engine::engine::{
    CHART_LIST_FILE, DB_FILE, KEY_CHART_DIRS, KEY_CM93_OFFSETS, KEY_GROUP_ACTIVE,
    KEY_LIBRARY_KNOWN, KEY_S52, PREPARED_DIR,
};
use dhruva_engine::plugins::copy::{CopyError, NEWER_TEXT, STOPPED_TEXT, TOO_SLOW_TEXT};
use dhruva_engine::plugins::{
    ExitReason, HostConn, HostLauncher, HostMemory, PluginState, ProcessLauncher,
};
use dhruva_engine::tides::{KEY_FILES, USER_DIR};
use dhruva_engine::{
    ChartGroup, Engine, EngineConfig, EngineError, HostKind, ObjectsAt, OpenHooks, Prediction,
    StationInfo, StationState, Store,
};
use dhruva_plugin_protocol::{ChartOptions, ChartSegment, HostError, SegmentResult};
use dhruva_s52::{DisplayCategory, LOGICAL_PX_PER_MM, S52Settings};
use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;

use crate::saved::{COPIED_KEYS, Saved};

type Result<T> = std::result::Result<T, EngineError>;

/// The engine folders in `own_dir`: one for each AI app at a time.
const SLOTS: [&str; 2] = ["engine", "engine-2"];
const BOTH_IN_USE: &str = "Two AI apps are using Dhruva's charts already.";
const NO_SPACE: &str = "Not enough free space to prepare the charts.";
const IN_DHRUVA: &str =
    "The MCP server's folder is in Dhruva's folder. It needs a folder of its own.";
const NOT_READY: &str = "The charts are not ready.";
/// The most skipped charts [`Reader::chart_errors`] names.
const MAX_CHART_ERRORS: usize = 20;
/// Free space wanted on top of what the prepared charts take.
const SPARE_BYTES: u64 = 1 << 30;
/// Dhruva's own Charts folder, in its data folder.
const DHRUVA_CHARTS: &str = "Charts";
/// The wait for the engine's own data file.
const DATA_WAIT: Duration = Duration::from_secs(60);

const NO_HOST: &str = "The plugin host was not found, so plugins can't run while Dhruva is closed.";
const NO_DHRUVA: &str = "Dhruva's folder was not found, so there are no plugins to run.";
const PLUGINS_OFF: &str = "No plugin is on in Dhruva.";
const NO_PLUGIN_SPACE: &str = "Not enough free space to prepare the plugins.";
const OPEN_ONCE: &str = "Open Dhruva once, then ask again.";
const NOT_COPIED: &str = "The plugins can't be copied.";
const NOT_STARTED: &str = "The plugins did not start.";
/// How long the plugins run with no question about them.
const IDLE: Duration = Duration::from_secs(600);
/// How often the plugins are told their settings while they settle.
const RESEND_EVERY: Duration = Duration::from_secs(1);
/// The list of forecasts has settled when it was the same this long.
const SAME_FOR: Duration = Duration::from_secs(3);
/// Settling ends this long after the last plugin has loaded, at most.
const SETTLE_WITHIN: Duration = Duration::from_secs(30);
/// The engine stops a plugin that does not load. This is for one that it
/// does not.
const LOAD_WITHIN: Duration = Duration::from_secs(600);
/// A plugin whose list changed after more resends than this gets no more.
const MAX_CHANGES: u32 = 5;
/// The plugin host is stopped before Dhruva when memory runs out.
const OOM_SCORE: i32 = 500;

/// Where the reader works and what it reads.
#[derive(Debug, Clone)]
pub struct ReaderConfig {
    /// The MCP server's own folder.
    pub own_dir: PathBuf,
    /// Dhruva's data folder, if there is one to copy from.
    pub dhruva_data: Option<PathBuf>,
    /// Chart folders to read instead of Dhruva's (none: Dhruva's).
    pub charts: Vec<PathBuf>,
    /// Tide files to read instead of the user's files in Dhruva (none:
    /// Dhruva's).
    pub tides: Vec<PathBuf>,
    /// The plugin host program; `None`: no plugin runs here.
    pub plugin_host: Option<PathBuf>,
}

/// Test hooks.
#[doc(hidden)]
#[derive(Debug, Clone, Default)]
pub struct ReaderHooks {
    /// Free bytes on the volume holding a path (`None`: the real number).
    pub free_bytes: Option<fn(&Path) -> io::Result<u64>>,
    pub open: OpenHooks,
    /// Runs before what the engine is made from is read.
    pub before_check: Option<fn()>,
    /// Runs after the engine answered a question about charts.
    pub after_query: Option<fn()>,
    /// How long the plugins run with no question (`None`: 10 minutes).
    pub idle: Option<Duration>,
    /// How long settling takes at most once all has loaded (`None`: 30 s).
    pub settle_within: Option<Duration>,
    /// Runs after the plugins are copied and started.
    pub after_copy: Option<fn()>,
}

/// Where [`Reader::safety_depth_m`] came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafetyFrom {
    /// Saved by the person in Dhruva.
    Saved,
    /// Dhruva's default: none is saved.
    Default,
    /// Dhruva's default: the saved one can't be read.
    Unreadable,
}

/// Why the reader can't answer yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotReady {
    /// The charts are still being prepared. Ask again: the work goes on.
    Preparing,
    Failed(String),
}

/// Why the copied plugins can't answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginsNotReady {
    /// They are still being copied or loading. Ask again: the work goes on.
    Preparing,
    /// Ask Dhruva.
    DhruvaIsOpen,
    None(String),
}

/// Charts and tides for the MCP server. See the module docs.
pub struct Reader {
    shared: Arc<Shared>,
    /// Stops the idle thread when the reader goes.
    idle: Mutex<Option<Sender<()>>>,
}

struct Shared {
    /// Held for writing while the engine is replaced, so that no answer
    /// comes from an engine whose folder is being filled again. First, so
    /// that it is closed before the folder's lock is let go.
    engine: RwLock<Option<Engine>>,
    /// Counts the engines: it changes before one is closed.
    engine_id: AtomicU64,
    cfg: ReaderConfig,
    hooks: ReaderHooks,
    state: Mutex<State>,
    done: Condvar,
    /// The plugin host's starter, kept over engines.
    launcher: Option<Arc<dyn HostLauncher>>,
    plugins: Mutex<Plugins>,
    plugins_done: Condvar,
}

/// The copied plugins. Its lock is never held while they are worked on.
struct Plugins {
    /// A thread is copying, settling, resting or deleting.
    busy: bool,
    /// What the last copy came to: when Dhruva's files were read.
    outcome: std::result::Result<DateTime<Utc>, PluginsNotReady>,
    /// The engine whose plugins may be asked.
    ready: Option<u64>,
    /// The engine whose plugins have loaded and put their forecasts back.
    settled: Option<u64>,
    /// The list of forecasts may not be complete.
    incomplete: bool,
    last_used: Instant,
}

struct State {
    worker: Option<JoinHandle<()>>,
    running: bool,
    /// The worker is replacing the engine: queries don't wait for it.
    replacing: bool,
    /// What the open engine was made from.
    opened: Option<Opened>,
    /// Why the last open failed.
    error: Option<String>,
    /// No caller has been told `error` yet.
    untold: bool,
    /// What was missing when the engine was opened, and at the last check.
    missing_open: Missing,
    missing_check: Missing,
    safety_m: f64,
    safety_from: SafetyFrom,
    slot: Option<Slot>,
}

/// What could not be read.
#[derive(Default)]
struct Missing {
    dirs: Vec<PathBuf>,
    tides: Vec<PathBuf>,
}

#[derive(Clone)]
struct Opened {
    fingerprint: u64,
    dirs: Vec<PathBuf>,
    /// The S-52 settings row: it holds the safety depth.
    s52: Option<String>,
}

/// An engine folder, held for as long as the reader lives.
#[derive(Clone)]
struct Slot {
    dir: PathBuf,
    _lock: Arc<File>,
}

/// What an engine is made from.
struct Plan {
    rows: Vec<(String, String)>,
    groups: Vec<ChartGroup>,
    dirs: Vec<PathBuf>,
    /// Dhruva's own Charts folder, which may well be empty.
    own_charts: Option<PathBuf>,
    /// Changes when the engine must be made again.
    fingerprint: u64,
}

impl Plan {
    fn s52(&self) -> Option<String> {
        self.rows
            .iter()
            .find(|(k, _)| k == KEY_S52)
            .map(|(_, v)| v.clone())
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Reader {
    /// Cheap: opens nothing.
    pub fn new(cfg: ReaderConfig) -> Reader {
        Reader::with_hooks(cfg, ReaderHooks::default())
    }

    #[doc(hidden)]
    pub fn with_hooks(cfg: ReaderConfig, hooks: ReaderHooks) -> Reader {
        let launcher = cfg
            .plugin_host
            .clone()
            .map(|exe| Arc::new(GivesWay(ProcessLauncher::new(exe))) as Arc<dyn HostLauncher>);
        Reader {
            idle: Mutex::new(None),
            shared: Arc::new(Shared {
                launcher,
                plugins: Mutex::new(Plugins {
                    busy: false,
                    outcome: Err(PluginsNotReady::Preparing),
                    ready: None,
                    settled: None,
                    incomplete: false,
                    last_used: Instant::now(),
                }),
                plugins_done: Condvar::new(),
                cfg,
                hooks,
                state: Mutex::new(State {
                    worker: None,
                    running: false,
                    replacing: false,
                    opened: None,
                    error: None,
                    untold: false,
                    missing_open: Missing::default(),
                    missing_check: Missing::default(),
                    safety_m: S52Settings::default().safety_m,
                    safety_from: SafetyFrom::Default,
                    slot: None,
                }),
                done: Condvar::new(),
                engine: RwLock::new(None),
                engine_id: AtomicU64::new(0),
            }),
        }
    }

    /// Open the engine, or open it again if what it was made from has
    /// changed, and wait for it for at most `wait`. All reading of disks is
    /// done on the worker thread, so `wait` holds even if a disk hangs.
    pub fn ready(&self, wait: Duration) -> std::result::Result<(), NotReady> {
        let shared = &self.shared;
        let deadline = Instant::now() + wait;
        let mut waited = false;
        // A worker of this call, which saw everything changed before it.
        let mut mine = false;
        loop {
            let mut state = lock(&shared.state);
            while state.running {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(NotReady::Preparing);
                }
                waited = true;
                state = shared
                    .done
                    .wait_timeout(state, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            if let Some(worker) = state.worker.take() {
                // It has finished its work; let it go fully.
                let _ = worker.join();
            }
            if let Some(why) = state.error.clone()
                && (mine || waited || state.untold)
            {
                state.untold = false;
                return Err(NotReady::Failed(why));
            }
            if mine {
                return Ok(());
            }
            state.error = None;
            state.running = true;
            let me = shared.clone();
            let spawned = std::thread::Builder::new()
                .name("dhruva-reader".into())
                .spawn(move || me.work());
            match spawned {
                Ok(worker) => state.worker = Some(worker),
                Err(e) => {
                    state.running = false;
                    return Err(NotReady::Failed(format!("cannot start a thread: {e}")));
                }
            }
            mine = true;
        }
    }

    /// Copy Dhruva's plugins, run them and wait for them for at most
    /// `wait`: when Dhruva's files were read. Looks at Dhruva's plugins at
    /// every call. `dhruva_open` is asked before the copy and after it.
    pub fn plugins_ready(
        &self,
        dhruva_open: &dyn Fn() -> bool,
        wait: Duration,
    ) -> std::result::Result<DateTime<Utc>, PluginsNotReady> {
        let shared = &self.shared;
        let deadline = Instant::now() + wait;
        if dhruva_open() {
            // A copy still going is of no use now.
            self.stop_copy();
            return Err(PluginsNotReady::DhruvaIsOpen);
        }
        match self.ready(wait) {
            Ok(()) => {}
            Err(NotReady::Preparing) => return Err(PluginsNotReady::Preparing),
            Err(NotReady::Failed(why)) => return Err(PluginsNotReady::None(why)),
        }
        self.watch_idle();
        let mut plugins = lock(&shared.plugins);
        let mut mine = false;
        loop {
            while plugins.busy {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(PluginsNotReady::Preparing);
                }
                plugins = shared
                    .plugins_done
                    .wait_timeout(plugins, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            if mine {
                break;
            }
            plugins.busy = true;
            plugins.last_used = Instant::now();
            mine = true;
            let me = shared.clone();
            let spawned = std::thread::Builder::new()
                .name("dhruva-reader-plugins".into())
                .spawn(move || me.plugins_work());
            if let Err(e) = spawned {
                plugins.busy = false;
                return Err(PluginsNotReady::None(format!("cannot start a thread: {e}")));
            }
        }
        let outcome = plugins.outcome.clone();
        drop(plugins);
        // Dhruva opened meanwhile: what was copied may be half old.
        if outcome.is_ok() && dhruva_open() {
            lock(&shared.plugins).ready = None;
            return Err(PluginsNotReady::DhruvaIsOpen);
        }
        outcome
    }

    /// Ask the engine about its plugins. `None` until
    /// [`Reader::plugins_ready`] has succeeded, and again once they rest or
    /// the engine is made anew.
    pub fn with_plugins<T>(&self, f: impl FnOnce(&Engine) -> T) -> Option<T> {
        let id = {
            let mut plugins = lock(&self.shared.plugins);
            plugins.last_used = Instant::now();
            plugins.ready?
        };
        self.with_engine(|e| (self.engine_id() == id).then(|| f(e)))
            .flatten()
    }

    /// The plugins did not finish putting their forecasts back: an answer
    /// about weather says that the list may not be complete.
    pub fn forecasts_incomplete(&self) -> bool {
        lock(&self.shared.plugins).incomplete
    }

    /// Delete the copied plugins and what they made, for when no AI app is
    /// let in any more. Also what an earlier server left.
    pub fn drop_plugin_copy(&self) {
        let shared = &self.shared;
        let mut plugins = lock(&shared.plugins);
        while plugins.busy {
            plugins = shared
                .plugins_done
                .wait(plugins)
                .unwrap_or_else(PoisonError::into_inner);
        }
        plugins.busy = true;
        plugins.ready = None;
        plugins.settled = None;
        drop(plugins);
        shared.drop_copies();
        lock(&shared.plugins).busy = false;
        shared.plugins_done.notify_all();
    }

    /// End a copy that goes now. It leaves no copy.
    fn stop_copy(&self) {
        let _ = self.with_engine(Engine::plugins_stop_copy);
    }

    /// The thread that stops idle plugins, started once.
    fn watch_idle(&self) {
        let mut idle = lock(&self.idle);
        if idle.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let shared = Arc::downgrade(&self.shared);
        let after = self.shared.hooks.idle.unwrap_or(IDLE);
        let spawned = std::thread::Builder::new()
            .name("dhruva-reader-idle".into())
            .spawn(move || rest_when_idle(&shared, after, &rx));
        // Without the thread the hosts stay until the server ends.
        if spawned.is_ok() {
            *idle = Some(tx);
        }
    }

    /// The chart folders that the last [`Reader::ready`] could not read (an
    /// unplugged disk), when the engine was opened or since. A saved or named
    /// chart folder that is there but empty counts too: an unmounted disk
    /// leaves such a folder. Dhruva's own Charts folder may be empty. Reads
    /// no disk.
    pub fn missing_folders(&self) -> Vec<PathBuf> {
        self.missing(|m| &m.dirs)
    }

    /// The tide files named in the config that could not be read, as
    /// [`Reader::missing_folders`].
    pub fn missing_tide_files(&self) -> Vec<PathBuf> {
        self.missing(|m| &m.tides)
    }

    fn missing(&self, of: fn(&Missing) -> &Vec<PathBuf>) -> Vec<PathBuf> {
        let state = lock(&self.shared.state);
        let mut missing = of(&state.missing_open).clone();
        for p in of(&state.missing_check) {
            if !missing.contains(p) {
                missing.push(p.clone());
            }
        }
        missing
    }

    /// The names of the tide files the engine could not load. Empty while the
    /// engine is not there.
    pub fn tide_load_errors(&self) -> Vec<String> {
        self.with_engine(Engine::tide_sources)
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.enabled && s.error.is_some())
            // The reason holds paths: the name is enough.
            .map(|s| {
                let name = Path::new(&s.name).file_name();
                name.map_or(s.name.clone(), |n| n.to_string_lossy().into_owned())
            })
            .collect()
    }

    /// [`Engine::chart_unread_everywhere`]. True while there is no engine
    /// to ask, so that nothing is called clear.
    pub fn chart_unread_everywhere(&self) -> bool {
        self.with_engine(Engine::chart_unread_everywhere)
            .unwrap_or(true)
    }

    /// Charts the engine skipped, as "file name: reason", at most 20. Empty
    /// while the engine is not there.
    pub fn chart_errors(&self) -> Vec<String> {
        self.skipped_charts().0
    }

    /// [`Reader::chart_errors`], and how many more there are than it names.
    pub fn skipped_charts(&self) -> (Vec<String>, usize) {
        let mut errors = self.with_engine(Engine::chart_errors).unwrap_or_default();
        // A missing folder is named as that, not as a skipped chart too.
        let missing = self.missing_folders();
        errors.retain(|(path, _)| !missing.contains(path));
        errors.sort();
        let more = errors.len().saturating_sub(MAX_CHART_ERRORS);
        let named = errors
            .into_iter()
            .take(MAX_CHART_ERRORS)
            .map(|(path, why)| {
                // A path with no last part is not a name to give.
                let name = path.file_name().map(|n| n.to_string_lossy());
                let name = name.as_deref().unwrap_or("chart");
                format!("{name}: {}", without_paths(&why))
            })
            .collect();
        (named, more)
    }

    /// `None` while there is no engine to ask: a caller never waits for one
    /// to be prepared. A running query makes the preparing wait.
    fn with_engine<T>(&self, f: impl FnOnce(&Engine) -> T) -> Option<T> {
        if lock(&self.shared.state).replacing {
            return None;
        }
        let engine = match self.shared.engine.try_read() {
            Ok(engine) => engine,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        engine.as_ref().map(f)
    }

    /// Which engine answers now. An answer read before and after this changed
    /// may mix two.
    pub fn engine_id(&self) -> u64 {
        self.shared.engine_id.load(Ordering::SeqCst)
    }

    fn queried(&self) {
        if let Some(hook) = self.shared.hooks.after_query {
            hook();
        }
    }

    fn engine_result<T>(&self, f: impl FnOnce(&Engine) -> Result<T>) -> Result<T> {
        self.with_engine(f)
            .unwrap_or_else(|| Err(EngineError::DataUnavailable(NOT_READY.into())))
    }

    /// [`Engine::objects_at`].
    pub fn objects_at(&self, at: LatLon, zoom: f64, radius_px: f32) -> Result<ObjectsAt> {
        self.engine_result(|e| e.objects_at(at, zoom, radius_px, LOGICAL_PX_PER_MM))
    }

    /// One chart tile as a PNG.
    pub fn tile_png(&self, z: u8, x: u32, y: u32, mode: ColourMode) -> Result<Vec<u8>> {
        let tile =
            self.engine_result(|e| e.render_tile_with_vectors(z, x, y, mode, LOGICAL_PX_PER_MM));
        self.queried();
        tile
    }

    /// [`Engine::check_chart_segments`].
    pub fn check(
        &self,
        legs: &[ChartSegment],
        o: &ChartOptions,
    ) -> std::result::Result<Vec<SegmentResult>, HostError> {
        let checked = self
            .with_engine(|e| e.check_chart_segments(legs, o))
            .unwrap_or_else(|| Err(HostError::Unavailable(NOT_READY.into())));
        self.queried();
        checked
    }

    /// [`Engine::chart_features_near`].
    pub fn features_near(
        &self,
        at: LatLon,
        radius_nm: f64,
        max: usize,
    ) -> std::result::Result<ChartFeatures, HostError> {
        let found = self
            .with_engine(|e| e.chart_features_near(at, radius_nm, max))
            .unwrap_or_else(|| Err(HostError::Unavailable(NOT_READY.into())));
        self.queried();
        found
    }

    /// The person's own safety depth, as of the last [`Reader::ready`].
    pub fn safety_depth_m(&self) -> f64 {
        lock(&self.shared.state).safety_m
    }

    /// Where [`Reader::safety_depth_m`] came from.
    pub fn safety_from(&self) -> SafetyFrom {
        lock(&self.shared.state).safety_from
    }

    /// [`Engine::tide_stations_in`].
    pub fn stations_in(
        &self,
        b: Bounds,
        at: DateTime<Utc>,
        max: usize,
    ) -> Result<Vec<StationState>> {
        self.engine_result(|e| Ok(e.tide_stations_in(b, at, max)))
    }

    /// [`Engine::tide_list_in`]: stations without their state, so it is
    /// quick.
    pub fn list_stations(&self, b: Bounds, max: usize) -> Result<Vec<StationInfo>> {
        self.engine_result(|e| Ok(e.tide_list_in(b, max)))
    }

    /// [`Engine::tide_station_day`].
    pub fn station_day(&self, id: &str, date: NaiveDate) -> Result<(DateTime<Utc>, DateTime<Utc>)> {
        self.engine_result(|e| e.tide_station_day(id, date))
    }

    /// The curve and events of a tide station.
    pub fn prediction(
        &self,
        id: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Prediction> {
        self.engine_result(|e| e.tide_prediction(id, from, to).map(|(p, _)| p))
    }

    /// What the engine holds of the safety state: it must be nothing.
    #[doc(hidden)]
    pub fn safety_state_for_tests(
        &self,
    ) -> Option<(
        dhruva_engine::AnchorState,
        Option<String>,
        dhruva_engine::MobState,
    )> {
        self.with_engine(|e| (e.anchor_state(), e.anchor_restore_error(), e.mob_state()))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop_copy();
    }
}

impl Shared {
    /// The worker thread: [`Shared::refresh`], and keep why it failed.
    fn work(&self) {
        // Dhruva comes first. The engine's threads inherit this.
        let _ = rustix::process::setpriority_process(None, 10);
        let made = catch_unwind(AssertUnwindSafe(|| self.refresh()));
        let mut state = lock(&self.state);
        let why = match made {
            Ok(Ok(())) => None,
            Ok(Err(EngineError::InvalidInput(text))) => Some(text),
            Ok(Err(e)) => Some(e.to_string()),
            Err(_) => Some("The charts could not be prepared.".into()),
        };
        state.untold = why.is_some();
        state.error = why;
        state.running = false;
        state.replacing = false;
        drop(state);
        self.done.notify_all();
    }

    /// The plugin thread: [`Shared::take_plugins`].
    fn plugins_work(&self) {
        // Dhruva comes first. The plugin threads inherit this.
        let _ = rustix::process::setpriority_process(None, 10);
        let outcome = catch_unwind(AssertUnwindSafe(|| self.take_plugins())).unwrap_or_else(|_| {
            // Whatever it had started goes.
            let engine = self.engine.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(e) = engine.as_ref() {
                e.plugins_rest();
            }
            lock(&self.plugins).settled = None;
            Err(PluginsNotReady::None(NOT_STARTED.into()))
        });
        let mut plugins = lock(&self.plugins);
        if outcome.is_err() {
            plugins.ready = None;
        }
        plugins.outcome = outcome;
        plugins.last_used = Instant::now();
        plugins.busy = false;
        drop(plugins);
        self.plugins_done.notify_all();
    }

    /// Run `f` on the engine `id`; `Preparing` once it is replaced.
    fn on_engine<T>(
        &self,
        id: u64,
        f: impl FnOnce(&Engine) -> T,
    ) -> std::result::Result<T, PluginsNotReady> {
        let engine = self.engine.read().unwrap_or_else(PoisonError::into_inner);
        engine
            .as_ref()
            .filter(|_| self.engine_id.load(Ordering::SeqCst) == id)
            .map(f)
            .ok_or(PluginsNotReady::Preparing)
    }

    /// Make the engine's plugins a copy of Dhruva's as they are now, and
    /// wait until they have loaded.
    fn take_plugins(&self) -> std::result::Result<DateTime<Utc>, PluginsNotReady> {
        let none = |why: &str| PluginsNotReady::None(why.into());
        if !self.cfg.plugin_host.as_ref().is_some_and(|p| p.is_file()) {
            return Err(none(NO_HOST));
        }
        let dhruva = self.cfg.dhruva_data.as_deref().filter(|d| d.is_dir());
        let dhruva = dhruva.ok_or_else(|| none(NO_DHRUVA))?;
        let slot = lock(&self.state).slot.clone();
        let dir = slot.ok_or(PluginsNotReady::Preparing)?.dir;
        let id = self.engine_id.load(Ordering::SeqCst);

        if !self.room_for_plugins(id, dhruva, &dir)? {
            self.on_engine(id, Engine::plugins_rest)?;
            return Err(none(NO_PLUGIN_SPACE));
        }
        let report = match self.on_engine(id, |e| e.plugins_take_copy(dhruva))? {
            Ok(report) => report,
            Err(e) => {
                // What still runs may be what Dhruva has turned off.
                self.on_engine(id, Engine::plugins_rest)?;
                return Err(match e {
                    CopyError::Changed => PluginsNotReady::Preparing,
                    // Stopped because Dhruva has opened.
                    CopyError::Failed(why) if why == STOPPED_TEXT => PluginsNotReady::Preparing,
                    CopyError::Failed(why) if why == NEWER_TEXT || why == TOO_SLOW_TEXT => {
                        none(&why)
                    }
                    CopyError::NoSpace => none(NO_PLUGIN_SPACE),
                    CopyError::OpenDhruvaOnce => none(OPEN_ONCE),
                    CopyError::Failed(why) => {
                        eprintln!("dhruva: cannot copy the plugins: {why}");
                        none(NOT_COPIED)
                    }
                    CopyError::NotForCopies => none(NOT_COPIED),
                });
            }
        };
        if let Some(hook) = self.hooks.after_copy {
            hook();
        }
        if report.copied + report.unchanged == 0 {
            return Err(match report.skipped.first() {
                None => none(PLUGINS_OFF),
                Some((plugin, why)) => PluginsNotReady::None(format!(
                    "No plugin could be copied. {plugin}: {}",
                    without_paths(why)
                )),
            });
        }
        let settle = {
            let mut plugins = lock(&self.plugins);
            if report.restarted {
                plugins.settled = None;
            }
            let settle = plugins.settled != Some(id);
            if settle {
                plugins.ready = None;
            }
            settle
        };
        let incomplete = if settle {
            match self.settle(id) {
                Ok(incomplete) => Some(incomplete),
                // Something still loads: it is left to do so.
                Err(PluginsNotReady::Preparing) => return Err(PluginsNotReady::Preparing),
                Err(e) => {
                    self.on_engine(id, Engine::plugins_rest)?;
                    return Err(e);
                }
            }
        } else {
            None
        };
        let mut plugins = lock(&self.plugins);
        if let Some(incomplete) = incomplete {
            plugins.incomplete = incomplete;
        }
        plugins.settled = Some(id);
        plugins.ready = Some(id);
        Ok(report.taken)
    }

    /// Room for what a copy of Dhruva's plugins would write now, and the
    /// spare. An unchanged copy writes nothing and needs none.
    fn room_for_plugins(
        &self,
        id: u64,
        dhruva: &Path,
        dir: &Path,
    ) -> std::result::Result<bool, PluginsNotReady> {
        let bytes = self.on_engine(id, |e| e.plugins_bytes_to_take(dhruva))?;
        if bytes == 0 {
            return Ok(true);
        }
        let free_bytes = self
            .hooks
            .free_bytes
            .unwrap_or(dhruva_engine::import::free_bytes);
        // Where free space can't be told, go on.
        Ok(!matches!(free_bytes(dir), Ok(free) if free < bytes.saturating_add(SPARE_BYTES)))
    }

    /// Wait until no plugin is starting and the list of forecasts stays the
    /// same. A plugin may put its forecasts back only on later events, and
    /// the one every plugin gets is "settings changed": each is told its own
    /// again, once a second. True: the list may not be complete.
    fn settle(&self, id: u64) -> std::result::Result<bool, PluginsNotReady> {
        let within = self.hooks.settle_within.unwrap_or(SETTLE_WITHIN);
        let loaded_by = Instant::now() + LOAD_WITHIN;
        // Set once nothing loads: the time to settle starts then.
        let mut end: Option<Instant> = None;
        let mut changes: HashMap<String, u32> = HashMap::new();
        // The list of each plugin when it was last told.
        let mut told: HashMap<String, Vec<String>> = HashMap::new();
        let mut same: Option<(Vec<String>, Instant)> = None;
        let mut incomplete = false;
        let mut resend_at = Instant::now();
        loop {
            let (states, list, error) = self.on_engine(id, |e| {
                e.plugins_barrier();
                (
                    e.plugin_states(),
                    forecast_list(e),
                    e.plugins_status().error,
                )
            })?;
            if let Some(why) = error {
                return Err(PluginsNotReady::None(without_paths(&why).to_string()));
            }
            let starting = states.iter().any(|(_, s)| *s == PluginState::Starting);
            let running = states.iter().any(|(_, s)| *s == PluginState::Running);
            let now = Instant::now();
            match &same {
                Some((last, _)) if !starting && *last == list => {}
                _ => same = Some((list.clone(), now)),
            }
            if end.is_none() && (!starting || now >= loaded_by) {
                end = Some(now + within);
                resend_at = now;
            }
            let settled = !starting
                && same
                    .as_ref()
                    .is_some_and(|(_, since)| now - *since >= SAME_FOR);
            if settled || end.is_some_and(|end| now >= end) {
                return if running {
                    Ok(incomplete || !settled)
                } else if starting && now < loaded_by {
                    // Loading again.
                    Err(PluginsNotReady::Preparing)
                } else {
                    Err(PluginsNotReady::None(NOT_STARTED.into()))
                };
            }
            if now >= resend_at {
                resend_at = now + RESEND_EVERY;
                for (plugin, state) in &states {
                    if *state != PluginState::Running {
                        continue;
                    }
                    let prefix = format!("{plugin} ");
                    let its: Vec<String> = list
                        .iter()
                        .filter(|f| f.starts_with(&prefix))
                        .cloned()
                        .collect();
                    let count = changes.entry(plugin.clone()).or_default();
                    if told.get(plugin).is_some_and(|before| *before != its) {
                        *count += 1;
                    }
                    if *count > MAX_CHANGES {
                        incomplete = true;
                        told.remove(plugin);
                        continue;
                    }
                    told.insert(plugin.clone(), its);
                    // Settings that no longer fit the plugin's page are
                    // not sent: it has what it loaded with.
                    let _ = self.on_engine(id, |e| {
                        e.plugin_settings(plugin)
                            .and_then(|json| e.plugin_set_settings(plugin, &json))
                    })?;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Delete the copy in every engine folder no other server holds.
    fn drop_copies(&self) {
        let slot = lock(&self.state).slot.clone();
        if let Some(slot) = &slot {
            let engine = self.engine.read().unwrap_or_else(PoisonError::into_inner);
            match engine.as_ref() {
                Some(e) => {
                    if let Err(e) = e.plugins_drop_copy() {
                        eprintln!("dhruva: cannot delete the copied plugins: {e:?}");
                    }
                }
                None => remove_copy(&slot.dir),
            }
        }
        let own = &self.cfg.own_dir;
        for name in SLOTS {
            let dir = own.join(name);
            if slot.as_ref().is_some_and(|s| s.dir == dir) || self.refuse_dhruvas(&dir).is_err() {
                continue;
            }
            let Ok(file) = File::open(own.join(format!("{name}.lock"))) else {
                continue;
            };
            if flock(&file, FlockOperation::NonBlockingLockExclusive).is_ok() {
                remove_copy(&dir);
            }
        }
    }

    /// Replace the engine if what it is made from has changed.
    fn refresh(&self) -> Result<()> {
        if let Some(hook) = self.hooks.before_check {
            hook();
        }
        let plan = plan(&self.cfg)?;
        let missing = find_missing(&self.cfg, &plan);
        let opened = {
            let mut state = lock(&self.state);
            state.missing_check = missing;
            state.opened.clone()
        };
        if opened
            .as_ref()
            .is_some_and(|o| o.fingerprint == plan.fingerprint)
        {
            return Ok(());
        }
        let slot = self.slot()?;
        // Asked before the working engine is dropped.
        if let Err(e) = self.check_space(&slot.dir) {
            // The old charts will do if they are from the same folders and
            // judge depths the same way.
            if opened
                .as_ref()
                .is_some_and(|o| o.dirs == plan.dirs && o.s52 == plan.s52())
            {
                return Ok(());
            }
            drop(self.close());
            return Err(e);
        }
        let mut engine = self.close();
        let new = self.open(&plan, slot.dir)?;
        let safety_m = new.s52_settings().safety_m;
        let safety_from = if new.s52_restore_error().is_some() {
            SafetyFrom::Unreadable
        } else if plan.s52().is_some() {
            SafetyFrom::Saved
        } else {
            SafetyFrom::Default
        };
        *engine = Some(new);
        drop(engine);
        let missing = find_missing(&self.cfg, &plan);
        let mut state = lock(&self.state);
        state.safety_m = safety_m;
        state.safety_from = safety_from;
        state.opened = Some(Opened {
            s52: plan.s52(),
            fingerprint: plan.fingerprint,
            dirs: plan.dirs,
        });
        state.missing_open = missing;
        Ok(())
    }

    /// Drop the engine, once the running queries are done. Its place is
    /// returned, held.
    fn close(&self) -> RwLockWriteGuard<'_, Option<Engine>> {
        {
            let mut state = lock(&self.state);
            self.engine_id.fetch_add(1, Ordering::SeqCst);
            state.replacing = true;
            state.opened = None;
            state.missing_open = Missing::default();
        }
        let mut engine = self.engine.write().unwrap_or_else(PoisonError::into_inner);
        // Closed before its folder is filled again.
        *engine = None;
        engine
    }

    fn open(&self, plan: &Plan, dir: PathBuf) -> Result<Engine> {
        private_folder(&dir)?;
        self.copy(plan, &dir)?;

        let mut cfg = EngineConfig::new(dir, plan.dirs.clone());
        // Its plugins are copies, and off until a question needs them.
        cfg.plugins_disabled = false;
        cfg.plugin_copies = true;
        cfg.no_tick_thread = true;
        cfg.plugin_launcher = self.launcher.clone();
        cfg.library_dirs = Vec::new();
        cfg.may_be_empty_dirs = plan.own_charts.iter().cloned().collect();
        let engine = Engine::open_with_hooks(cfg, self.hooks.open.clone())?;
        if !engine.wait_for_data_open(DATA_WAIT) {
            return Err(EngineError::Store(
                "the MCP server's own data file can't be opened".into(),
            ));
        }
        // A large chart set takes as long as it takes.
        while !engine.wait_for_first_chart_scan(DATA_WAIT) {}
        while !engine.wait_for_tides(DATA_WAIT) {}
        // Show every object: what the person's display leaves out, such as
        // soundings, must not be missing from an answer. Depths and other
        // settings stay theirs.
        let mut s52 = engine.s52_settings();
        s52.category = DisplayCategory::Other;
        engine.set_s52_settings(s52)?;
        Ok(engine)
    }

    /// The engine folder of this reader: the one it has, or a free one.
    fn slot(&self) -> Result<Slot> {
        if let Some(slot) = lock(&self.state).slot.clone() {
            return Ok(slot);
        }
        let own = &self.cfg.own_dir;
        self.refuse_dhruvas(own)?;
        private_folder(own)?;
        fs::set_permissions(own, Permissions::from_mode(0o700)).map_err(|e| cannot(own, e))?;
        for name in SLOTS {
            let path = own.join(format!("{name}.lock"));
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(&path)
                .map_err(|e| cannot(&path, e))?;
            match flock(&file, FlockOperation::NonBlockingLockExclusive) {
                Ok(()) => {}
                Err(Errno::WOULDBLOCK) => continue,
                Err(e) => return Err(cannot(&path, e.into())),
            }
            let dir = own.join(name);
            self.refuse_dhruvas(&dir)?;
            let slot = Slot {
                dir,
                _lock: Arc::new(file),
            };
            lock(&self.state).slot = Some(slot.clone());
            return Ok(slot);
        }
        Err(EngineError::InvalidInput(BOTH_IN_USE.into()))
    }

    fn refuse_dhruvas(&self, folder: &Path) -> Result<()> {
        match &self.cfg.dhruva_data {
            Some(dhruva) if real_path(folder).starts_with(real_path(dhruva)) => {
                Err(EngineError::InvalidInput(IN_DHRUVA.into()))
            }
            _ => Ok(()),
        }
    }

    /// Prepared charts take as much room here as in Dhruva's folder.
    fn check_space(&self, dir: &Path) -> Result<()> {
        let theirs = self
            .cfg
            .dhruva_data
            .as_ref()
            .map_or(0, |d| folder_bytes(&d.join(PREPARED_DIR)));
        let need = theirs.saturating_sub(folder_bytes(&dir.join(PREPARED_DIR))) + SPARE_BYTES;
        let free_bytes = self
            .hooks
            .free_bytes
            .unwrap_or(dhruva_engine::import::free_bytes);
        // The folder may not be there yet: ask about the one that will hold it.
        let there = dir.ancestors().find(|p| p.exists()).unwrap_or(dir);
        // Where free space can't be told, go on.
        match free_bytes(there) {
            Ok(free) if free < need => Err(EngineError::InvalidInput(NO_SPACE.into())),
            _ => Ok(()),
        }
    }

    /// Fill the engine folder `dir` with what `plan` and Dhruva hold.
    fn copy(&self, plan: &Plan, dir: &Path) -> Result<()> {
        let mut store = Store::open(&dir.join(DB_FILE))?;
        // Nothing Dhruva no longer has may stay.
        for key in COPIED_KEYS {
            store.delete_setting(key)?;
        }
        for (key, _) in store.settings_with_prefix(KEY_CM93_OFFSETS)? {
            store.delete_setting(&key)?;
        }
        for group in store.list_chart_groups()? {
            store.delete_chart_group(&group.id)?;
        }
        for (key, value) in &plan.rows {
            store.set_setting(key, value)?;
        }
        for group in &plan.groups {
            store.save_chart_group(group)?;
        }
        drop(store);

        let tides = dir.join(USER_DIR);
        match fs::remove_dir_all(&tides) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(cannot(&tides, e)),
            _ => {}
        }
        if self.cfg.tides.is_empty() {
            if let Some(dhruva) = &self.cfg.dhruva_data {
                for file in files_in(&dhruva.join(USER_DIR)) {
                    copy_into(&file, &tides)?;
                }
            }
        } else {
            for file in self.cfg.tides.iter().filter(|p| p.is_file()) {
                copy_into(file, &tides)?;
                // An IDX file goes with the HARMONIC file beside it.
                if let Some(harmonic) = harmonic_of(file).filter(|p| p.is_file()) {
                    copy_into(&harmonic, &tides)?;
                }
            }
        }

        // Saves opening every chart again. Ours stays if Dhruva has none.
        if let Some(dhruva) = &self.cfg.dhruva_data
            && self.cfg.charts.is_empty()
        {
            let list = dhruva.join(CHART_LIST_FILE);
            if list.is_file() {
                fs::copy(&list, dir.join(CHART_LIST_FILE)).map_err(|e| cannot(&list, e))?;
            }
        }
        Ok(())
    }
}

/// Stop the plugins once nothing was asked about them for `after`.
fn rest_when_idle(shared: &Weak<Shared>, after: Duration, stop: &Receiver<()>) {
    let mut wait = after;
    while let Err(RecvTimeoutError::Timeout) = stop.recv_timeout(wait) {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let mut plugins = lock(&shared.plugins);
        let idle = plugins.last_used.elapsed();
        if plugins.busy || plugins.settled.is_none() || idle < after {
            wait = after.saturating_sub(idle).max(after / 10);
            continue;
        }
        plugins.busy = true;
        plugins.ready = None;
        plugins.settled = None;
        drop(plugins);
        if let Some(engine) = shared
            .engine
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            engine.plugins_rest();
        }
        lock(&shared.plugins).busy = false;
        shared.plugins_done.notify_all();
        wait = after;
    }
}

/// The host as usual, marked to be stopped before Dhruva when memory runs
/// out.
struct GivesWay(ProcessLauncher);

impl HostLauncher for GivesWay {
    fn launch(&self, kind: HostKind) -> io::Result<HostConn> {
        let conn = self.0.launch(kind)?;
        if let Some(pid) = conn.pid {
            let path = format!("/proc/{pid}/oom_score_adj");
            let lower = fs::read_to_string(&path)
                .ok()
                .and_then(|s| s.trim().parse::<i32>().ok())
                .is_some_and(|now| now < OOM_SCORE);
            // A failure only means the usual order.
            if lower {
                let _ = fs::write(&path, OOM_SCORE.to_string());
            }
        }
        Ok(conn)
    }

    fn kill(&self, kind: HostKind) {
        self.0.kill(kind);
    }

    fn exit_reason(&self, kind: HostKind) -> ExitReason {
        self.0.exit_reason(kind)
    }

    fn check_jit(&self) -> std::result::Result<(), String> {
        self.0.check_jit()
    }

    fn memory(&self, kind: HostKind) -> Option<HostMemory> {
        self.0.memory(kind)
    }
}

/// The forecasts in the store, each as a line that starts with its
/// publisher. A replaced forecast of the same run and times is the same one.
fn forecast_list(e: &Engine) -> Vec<String> {
    let mut list: Vec<String> = e
        .plugin_fields()
        .map(|f| f.list_with_generation())
        .unwrap_or_default()
        .into_iter()
        .map(|(f, _)| format!("{} {:?}", f.publisher, f.meta))
        .collect();
    list.sort();
    list
}

/// Delete the copied plugins of an engine folder with no engine on it.
fn remove_copy(dir: &Path) {
    let _ = fs::remove_file(dir.join("plugin-copy.json"));
    let _ = fs::remove_dir_all(dir.join("plugins"));
    for name in ["plugins.sqlite", "plugins.sqlite-wal", "plugins.sqlite-shm"] {
        let _ = fs::remove_file(dir.join(name));
    }
}

/// The engine's reason for skipping a chart, unless it holds a path: paths
/// can't be cut out safely, so then nothing of it is kept.
fn without_paths(why: &str) -> &str {
    if why.replace("I/O", "").contains(['/', '\\']) {
        "could not be read"
    } else {
        why
    }
}

/// What the engine would be made from now.
fn plan(cfg: &ReaderConfig) -> Result<Plan> {
    let saved = cfg.dhruva_data.as_deref().map(Saved::at);
    let (mut rows, groups) = match saved.filter(Saved::exists) {
        Some(saved) => {
            let s = saved.reader_settings()?;
            (s.rows, s.groups)
        }
        None => (Vec::new(), Vec::new()),
    };
    let saved_dirs: Option<Vec<PathBuf>> = rows
        .iter()
        .find(|(k, _)| k == KEY_CHART_DIRS)
        .and_then(|(_, json)| serde_json::from_str(json).ok());
    let known = rows
        .iter()
        .find(|(k, _)| k == KEY_LIBRARY_KNOWN)
        .and_then(|(_, json)| serde_json::from_str::<Vec<KnownFolder>>(json).ok())
        .unwrap_or_default();
    // The engine here has no library folders: it would name Dhruva's as
    // lost. Dhruva's Charts folder is one of the chart folders instead.
    // The chart folders are set below.
    rows.retain(|(k, _)| k != KEY_LIBRARY_KNOWN && k != KEY_CHART_DIRS);

    let mut own_charts = None;
    let dirs = if cfg.charts.is_empty() {
        let mut dirs = saved_dirs.unwrap_or_else(|| {
            default_chart_dirs(
                std::env::var("DHRUVA_CHART_DIRS").ok(),
                std::env::var_os("HOME").map(PathBuf::from),
            )
        });
        if let Some(dhruva) = &cfg.dhruva_data {
            let own = dhruva.join(DHRUVA_CHARTS);
            // Wanted also when it can't be reached, unless it never was.
            let was_there = Saved::at(dhruva).exists()
                && (fs::symlink_metadata(&own).is_ok() || known.iter().any(|k| k.path == own));
            if (own.is_dir() || was_there) && !dirs.contains(&own) {
                dirs.push(own.clone());
            }
            own_charts = Some(own);
        }
        dirs
    } else {
        // A group of Dhruva's folders would hide the named ones.
        rows.retain(|(k, _)| k != KEY_GROUP_ACTIVE);
        cfg.charts.clone()
    };
    let json = |v| serde_json::to_string(v).map_err(|e| EngineError::Store(e.to_string()));
    rows.push((KEY_CHART_DIRS.into(), json(&dirs)?));
    if !cfg.tides.is_empty() {
        one_name_each(&cfg.tides)?;
        rows.retain(|(k, _)| k != KEY_FILES);
        // A HARMONIC file named with its IDX is not a source of its own.
        let companions: Vec<PathBuf> = cfg.tides.iter().filter_map(|p| harmonic_of(p)).collect();
        let names: Vec<PathBuf> = cfg
            .tides
            .iter()
            .filter(|p| p.is_file() && !companions.contains(p))
            .filter_map(|p| p.file_name().map(PathBuf::from))
            .collect();
        rows.push((KEY_FILES.into(), json(&names)?));
    }

    let mut h = DefaultHasher::new();
    rows.hash(&mut h);
    for g in &groups {
        (&g.id, &g.name).hash(&mut h);
        for e in &g.elements {
            (&e.path, &e.excluded).hash(&mut h);
        }
    }
    // A chart folder that comes or goes, or gets a new chart.
    for dir in &dirs {
        (dir, fs::read_dir(dir).is_ok()).hash(&mut h);
        hash_file(dir, &mut h);
    }
    for file in &cfg.tides {
        hash_file(file, &mut h);
    }
    if let Some(dhruva) = &cfg.dhruva_data {
        // Not copied when charts are named: it may change at any time.
        if cfg.charts.is_empty() {
            hash_file(&dhruva.join(CHART_LIST_FILE), &mut h);
        }
        for file in files_in(&dhruva.join(USER_DIR)) {
            file.hash(&mut h);
            hash_file(&file, &mut h);
        }
    }
    Ok(Plan {
        rows,
        groups,
        dirs,
        own_charts,
        fingerprint: h.finish(),
    })
}

/// The chart folders and named tide files that can't be read now, and the
/// chart folders that are empty (see [`Reader::missing_folders`]).
fn find_missing(cfg: &ReaderConfig, plan: &Plan) -> Missing {
    let dirs = plan.dirs.iter().filter(|dir| match fs::read_dir(dir) {
        Ok(mut entries) => plan.own_charts.as_ref() != Some(*dir) && entries.next().is_none(),
        Err(_) => true,
    });
    Missing {
        dirs: dirs.cloned().collect(),
        tides: cfg.tides.iter().filter(|p| !p.is_file()).cloned().collect(),
    }
}

/// Named tide files are copied into one folder: two of one name would
/// leave only one.
fn one_name_each(tides: &[PathBuf]) -> Result<()> {
    let mut seen: HashMap<_, PathBuf> = HashMap::new();
    let companions = tides.iter().filter_map(|p| harmonic_of(p));
    for file in tides.iter().cloned().chain(companions) {
        let Some(name) = file.file_name().filter(|_| file.is_file()) else {
            continue;
        };
        if let Some(other) = seen.insert(name.to_os_string(), file.clone())
            && other != file
        {
            return Err(EngineError::InvalidInput(format!(
                "Two tide files are named {}. Give them different names.",
                name.to_string_lossy()
            )));
        }
    }
    Ok(())
}

/// A folder of Dhruva's `library_dirs_known` setting.
#[derive(serde::Deserialize)]
struct KnownFolder {
    path: PathBuf,
}

/// The chart folders of a Dhruva that has saved none, as the app picks them
/// (`_defaultChartDirs` in `app/lib/main.dart`).
fn default_chart_dirs(env: Option<String>, home: Option<PathBuf>) -> Vec<PathBuf> {
    if let Some(env) = env.filter(|e| !e.is_empty()) {
        return env
            .split(':')
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .collect();
    }
    home.map(|h| h.join("Documents/Charts"))
        .filter(|d| d.is_dir())
        .into_iter()
        .collect()
}

/// Add the size and modified time of `path` to `h`.
fn hash_file(path: &Path, h: &mut DefaultHasher) {
    fs::metadata(path)
        .ok()
        .map(|m| (m.len(), m.modified().ok()))
        .hash(h);
}

/// The files in `dir`, in name order. None if it can't be read.
fn files_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    files
}

/// The bytes of the files under `dir`; links are not followed.
fn folder_bytes(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => folder_bytes(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

fn harmonic_of(path: &Path) -> Option<PathBuf> {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("idx"))
        .then(|| path.with_extension(""))
}

fn copy_into(file: &Path, dir: &Path) -> Result<()> {
    let Some(name) = file.file_name() else {
        return Ok(());
    };
    private_folder(dir)?;
    fs::copy(file, dir.join(name)).map_err(|e| cannot(file, e))?;
    Ok(())
}

fn private_folder(dir: &Path) -> Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| cannot(dir, e))
}

fn cannot(path: &Path, e: io::Error) -> EngineError {
    EngineError::Store(format!("cannot use {}: {e}", path.display()))
}

/// `path` with the links of the part that exists followed.
pub(crate) fn real_path(path: &Path) -> PathBuf {
    for there in path.ancestors() {
        if let Ok(real) = there.canonicalize() {
            return match path.strip_prefix(there) {
                Ok(rest) if !rest.as_os_str().is_empty() => real.join(rest),
                _ => real,
            };
        }
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_chart_folders_are_those_of_the_app() {
        let home = tempfile::tempdir().unwrap();
        let h = || Some(home.path().to_path_buf());
        assert!(default_chart_dirs(None, h()).is_empty());
        let docs = home.path().join("Documents/Charts");
        fs::create_dir_all(&docs).unwrap();
        assert_eq!(default_chart_dirs(None, h()), std::slice::from_ref(&docs));
        assert_eq!(default_chart_dirs(Some(String::new()), h()), [docs]);
        assert_eq!(
            default_chart_dirs(Some("/a::/b".into()), h()),
            [PathBuf::from("/a"), PathBuf::from("/b")]
        );
    }

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn two_threads_may_share_a_reader() {
        assert_send_sync::<Reader>();
    }
}
