// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine side of the plugin system.
//!
//! # Threads
//!
//! Plugin work never runs on a thread the anchor watch, MOB or route
//! following uses, and none of those paths takes a plugin lock, waits on a
//! plugin queue or does plugin I/O:
//!
//! - **supervisor** (`dhruva-plugins`): one thread. Owns every plugin's state,
//!   decides what to send to which host, and handles what comes back. It does
//!   no blocking I/O (sends go to a bounded outbox) and never takes the
//!   engine's `core` lock.
//! - **events** (`dhruva-plugin-events`): an ordinary subscriber to the
//!   engine's event channel. It drains the channel at once and publishes the
//!   latest fix as a [`Snapshot`] (a mutex held for a few nanoseconds), then
//!   wakes the supervisor. This is the only link from the engine to plugins:
//!   `push_fix` and the simulator do what they always did (a `send` on an
//!   unbounded channel).
//! - **nav** (`dhruva-plugin-nav`): answers a plugin's reads of marks, routes,
//!   tracks and variation, one at a time, straight into the host's outbox.
//!   It reads the engine's second database connection (`aux`) and the
//!   magnetic model, and what the engine published for plugins
//!   ([`services::NavPub`]: the active route and the variation setting,
//!   written where `core` changes them). It never takes `core`. The
//!   supervisor only hands it a job (a bounded queue; full means "busy").
//! - **files** (`dhruva-plugin-files`): two workers that do every plugin's
//!   file work: opening a data folder, a storage read or write, a read of a
//!   picked file. At most one task of a plugin runs at a time and each plugin
//!   has a short bounded queue, so a stuck disk holds one worker for one
//!   plugin, never the pool and never the supervisor. The answer goes
//!   straight into the host's outbox. The host holds no file handle at all
//!   (spec §10.3).
//! - **scan** (`dhruva-plugin-scan`): measures plugin data folders every 5 s
//!   (bounded by entries and depth; a limit hit counts as over quota).
//! - per host connection: a **reader** (`dhruva-plugin-read`; reads frames,
//!   hands them to the supervisor through a bounded inbox, then asks the
//!   launcher why the host ended) and a **writer** (`dhruva-plugin-write`;
//!   takes frames from the bounded outbox and writes them; it is the only
//!   thread that can block on a host that does not read, and killing the host
//!   shuts the socket down, which frees it).
//!
//! Nothing here is joined at shutdown (see `PluginManager::shutdown`): the
//! threads hold no reference to the engine, only a weak emitter.

mod chart_buttons;
pub mod chart_query;
pub mod chart_time;
mod code;
mod engine_api;
pub mod field_render;
pub mod fields;
pub mod files;
pub(crate) mod install;
pub mod jobs;
mod launcher;
pub mod layers;
pub mod net;
pub mod notices;
mod outbox;
pub mod package;
pub mod panels;
pub mod perms;
mod place_buttons;
pub mod services;
pub mod storage;
mod store;
mod supervisor;
pub mod supply;
pub mod validate;
mod view_box;

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dhruva_plugin_protocol::{ColourModeKind, FixData, FollowState, FollowStatus, Level, UiAction};

pub use chart_buttons::ChartButton;
pub use chart_time::ChartTime;
pub use install::{InstallOffer, PluginInfo};
#[cfg(feature = "in-process-host")]
pub use launcher::InProcessLauncher;
pub use launcher::{ExitReason, HostConn, HostLauncher, HostMemory, ProcessLauncher};
pub use layers::{LayerStats, PanelPick, PluginLayerInfo, PluginPlace};
pub use place_buttons::{PLACE_PANEL, PlaceButton};
pub use store::{HostKind, InstallSource, InstalledPlugin, LayerPref, PluginStore};
#[cfg(test)]
pub(crate) use supervisor::MSG_COST_MAX;

use crate::engine::EngineEvent;

/// Shown once when the device cannot run generated code (spec §6.3).
pub const JIT_OFF_TEXT: &str = "Plugins need a newer phone system";
/// Shown when no host program can be started.
pub const HOST_NOT_FOUND_TEXT: &str = "Plugin host not found";

/// Why a plugin whose signing key the project withdrew does not run.
pub const KEY_WITHDRAWN_TEXT: &str =
    "This plugin's signature key was withdrawn. Reinstall it from its source.";

/// What a plugin is doing now (spec §6.4, §8.4).
#[derive(Debug, Clone, PartialEq)]
pub enum PluginState {
    /// Switched off by the user (or the master switch).
    Off,
    /// Waiting for the host, or loading.
    Starting,
    Running,
    /// A fault; layers and panels stay, marked "(stopped)".
    Stopped {
        reason: String,
    },
    /// Turned off by the engine until the user turns it on again.
    TurnedOff {
        reason: String,
    },
}

/// A notice for the banner (spec §9.6). `plugin` is empty for one from the
/// plugin system itself. `level` is the protocol's [`Level`], which has no
/// step above Warning, so a plugin notice can never be an alarm.
#[derive(Debug, Clone, PartialEq)]
pub struct NoticeView {
    /// Counts up from 1 for each notice shown, for the life of the engine.
    pub id: u64,
    pub plugin: String,
    pub plugin_name: String,
    /// At most 80 characters, plain text.
    pub title: String,
    /// At most 300 characters, plain text.
    pub text: String,
    pub level: Level,
    /// False if the plugin is muted or its Notices permission is off. Never
    /// the alarm sound, whatever it is (spec §9.6).
    pub sound: bool,
    /// How many more it raised since the last one shown (rate limit of one
    /// a minute).
    pub folded: u32,
}

/// Sent as `EngineEvent::Plugins`.
#[derive(Debug, Clone, PartialEq)]
pub enum PluginEvent {
    StateChanged {
        id: String,
    },
    PanelChanged {
        id: String,
        panel: String,
    },
    LayerChanged {
        id: String,
        layer: String,
    },
    Notice(NoticeView),
    /// What a notice of Dhruva's own said is over: the app takes it away if
    /// it is still on show.
    NoticeOver {
        id: u64,
    },
    DraftsChanged,
    /// The plugin made this draft right after a person's press, so the app
    /// may open it at once. Sent after `DraftsChanged`. It approves nothing.
    DraftFromPress {
        draft: uuid::Uuid,
    },
    /// The person pressed a button that says it saves a route, and the
    /// plugin proposed one in that call: the app saves it at once
    /// (`Engine::save_pressed_draft`). Sent instead of `DraftsChanged` and
    /// `DraftFromPress`.
    DraftToSave {
        draft: uuid::Uuid,
    },
    /// `Engine::plugin_chart_buttons` changed.
    ChartButtonsChanged,
    /// A plugin, right after a person's press, asks for one of its panels to
    /// be opened.
    OpenPanel {
        plugin: String,
        panel: String,
    },
    /// The same, to close the panel it has open.
    ClosePanel {
        plugin: String,
    },
    /// `Engine::plugin_jobs` changed. At most four a second.
    JobsChanged,
    /// A field was published, replaced, removed or dropped, or a
    /// field layer was switched or changed its look: read `field_layers`
    /// and `chart_time_steps` again. At most four a second.
    FieldsChanged,
    /// A plugin asks the person to pick a file (spec §10.3). The app shows
    /// its picker and answers with `Engine::plugin_file_picked` (or
    /// `plugin_file_picked_fd`) for this `req`, with nothing if they cancel.
    PickFile {
        plugin: String,
        req: u64,
        title: String,
        extensions: Vec<String>,
    },
    /// The host ended while these plugins had a call running (ids).
    HostRestarted {
        names: Vec<String>,
    },
}

/// What the plugin system as a whole says about itself.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PluginsStatus {
    /// Why plugins cannot run at all ("Plugin host not found", a bad
    /// plugin database).
    pub error: Option<String>,
    /// A message for the user that is not an error (plugins turned off after
    /// repeated host deaths, the JIT notice).
    pub notice: Option<String>,
    /// Ids of installed plugins whose stored row could not be read.
    pub skipped: Vec<String>,
}

/// Gives the supervisor the plugin's code and keeps its compile cache
/// (`code.rs`).
pub trait PluginCode: Send + Sync {
    /// The component bytes.
    fn wasm(&self, id: &str) -> io::Result<Vec<u8>>;
    /// Compiled bytes that passed their check, for the component with this
    /// sha256, if any.
    fn compiled(&self, _id: &str, _wasm_sha256: &[u8; 32]) -> Option<Vec<u8>> {
        None
    }
    /// The host compiled the component with this sha256; keep the bytes if
    /// you can check them later.
    fn store_compiled(&self, _id: &str, _wasm_sha256: &[u8; 32], _bytes: &[u8]) {}
    /// Throw the cache of this plugin away (the host died while it loaded).
    fn discard_compiled(&self, _id: &str) {}
    /// Throw every cache away.
    fn clear_compiled(&self) {}
}

/// Time for the supervisor: monotonic, and in tests moved by hand. Every
/// duration in the supervisor (back-off, heartbeat, load time-out, the
/// ten-minute windows) reads this clock.
#[doc(hidden)]
#[derive(Clone)]
pub struct PluginTime(Arc<TimeInner>);

struct TimeInner {
    start: Instant,
    /// `Some`: a test clock, in milliseconds.
    test_ms: Option<AtomicU64>,
    on_advance: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl PluginTime {
    pub fn real() -> Self {
        PluginTime(Arc::new(TimeInner {
            start: Instant::now(),
            test_ms: None,
            on_advance: Mutex::new(None),
        }))
    }

    /// A clock that starts at zero and only moves with [`advance`](Self::advance).
    pub fn test() -> Self {
        PluginTime(Arc::new(TimeInner {
            start: Instant::now(),
            test_ms: Some(AtomicU64::new(0)),
            on_advance: Mutex::new(None),
        }))
    }

    pub fn now(&self) -> Duration {
        match &self.0.test_ms {
            Some(ms) => Duration::from_millis(ms.load(Ordering::SeqCst)),
            None => self.0.start.elapsed(),
        }
    }

    /// Move a test clock forward and wake the supervisor.
    pub fn advance(&self, by: Duration) {
        if let Some(ms) = &self.0.test_ms {
            ms.fetch_add(by.as_millis() as u64, Ordering::SeqCst);
        }
        let f = lock(&self.0.on_advance).clone();
        if let Some(f) = f {
            f();
        }
    }

    pub(crate) fn set_waker(&self, f: Arc<dyn Fn() + Send + Sync>) {
        *lock(&self.0.on_advance) = Some(f);
    }
}

impl std::fmt::Debug for PluginTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PluginTime({:?})", self.now())
    }
}

/// Test hooks, in `EngineConfig::plugin_hooks`.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct PluginHooks {
    pub time: Option<PluginTime>,
    /// Component bytes (and compiled bytes) from a test instead of the
    /// installed files. Compiled only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub code: Option<Arc<dyn PluginCode>>,
    /// The network broker's test settings (a resolver, one address let
    /// through, a certificate trusted). Compiled only with the `test-hooks`
    /// feature.
    #[cfg(feature = "test-hooks")]
    pub net: Option<net::NetTest>,
    /// Project keys instead of the ones the app ships (none are shipped
    /// yet; tests make their own). Compiled only with the `test-hooks`
    /// feature.
    #[cfg(feature = "test-hooks")]
    pub project_keys: Option<package::ProjectKeys>,
    /// Called on the file pool's worker thread before each file task
    /// (plugin id, task name: `open`, `read`, `write`, `set-size`, `size`,
    /// `list`, `remove`, `rename`, `picked-read`, and the plugin's open
    /// folder for the storage tasks). A test blocks in it to make the disk
    /// slow, or calls the folder's own full-disk hooks. Compiled only with
    /// the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub storage_hook: Option<StorageHook>,
    /// Charts for `chart-query` in place of the device's. Compiled only with
    /// the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub charts: Option<Arc<dyn chart_query::ChartData>>,
    /// Smaller limits for `chart-query` (a call's time, the CPU budget).
    /// Compiled only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub chart_limits: Option<chart_query::Limits>,
}

/// See [`PluginHooks::storage_hook`].
#[cfg(feature = "test-hooks")]
pub type StorageHook = Arc<dyn Fn(&str, &str, Option<&storage::Folder>) + Send + Sync>;

/// Tells the engine's subscribers about a plugin event.
pub type Emitter = Arc<dyn Fn(PluginEvent) + Send + Sync>;

/// What the engine hands to [`PluginManager::start`].
pub struct StartArgs {
    pub data_dir: PathBuf,
    pub wall_now_ms: i64,
    pub launcher: Option<Arc<dyn HostLauncher>>,
    pub hooks: PluginHooks,
    /// A subscription to the engine's own events.
    pub events: Receiver<EngineEvent>,
    pub emit: Emitter,
    /// Reads of marks, routes, tracks and variation. `None`: those reads
    /// are "not available" (tests of the plugin system alone).
    pub nav: Option<Arc<dyn services::NavSource>>,
    /// What the engine publishes outside its `core` lock.
    pub nav_pub: Arc<services::NavPub>,
    /// The drafts queue the engine owns (plan Task 12).
    pub drafts: Arc<crate::drafts::Drafts>,
    /// The device's charts for `chart-query`. `None`: the service answers
    /// "unavailable".
    pub charts: Option<Arc<dyn chart_query::ChartData>>,
    /// The network is metered now (set by downloads, read for supply
    /// offers).
    pub metered: Arc<AtomicBool>,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the engine last said about the boat, published for the supervisor.
///
/// Each part has its own counter, so a change of one never makes a plugin
/// see another again. Only the events thread writes it; it publishes a new
/// `Arc` when something changed.
#[derive(Debug, Clone)]
pub(crate) struct Snapshot {
    pub fix: Option<FixData>,
    pub fix_gen: u64,
    /// The follow status of the route being followed, if it has one.
    pub follow: Option<FollowStatus>,
    pub follow_state: FollowState,
    pub follow_gen: u64,
    /// Id of the route being followed.
    pub active_id: Option<String>,
    pub active_gen: u64,
    /// Bumped on every change of any part.
    pub generation: u64,
}

impl Default for Snapshot {
    fn default() -> Self {
        Snapshot {
            fix: None,
            fix_gen: 0,
            follow: None,
            follow_state: FollowState::Off,
            follow_gen: 0,
            active_id: None,
            active_gen: 0,
            generation: 0,
        }
    }
}

/// Where plugin log lines go besides standard error (tests).
pub(crate) type FreeSpace = Arc<dyn Fn() -> u64 + Send + Sync>;
pub(crate) type LogSink = Arc<dyn Fn(&str) + Send + Sync>;

/// State the API reads without waiting for the supervisor.
pub(crate) struct Shared {
    pub metered: Arc<AtomicBool>,
    pub inbox: supervisor::Inbox,
    pub states: Mutex<BTreeMap<String, PluginState>>,
    pub status: Mutex<PluginsStatus>,
    pub snapshot: Mutex<Arc<Snapshot>>,
    pub foreground: AtomicBool,
    pub closed: AtomicBool,
    /// A supervisor thread is running.
    pub supervised: AtomicBool,
    /// Pongs handled, for tests.
    pub pongs: AtomicU64,
    /// Pings sent, for tests (so a test can wait for every pong due).
    pub pings: AtomicU64,
    pub store: Option<Arc<PluginStore>>,
    pub time: PluginTime,
    /// The plugin folders (install, remove, the compile cache).
    pub files: Option<Arc<code::PackageCode>>,
    /// Install offers waiting for a yes (`install.rs`).
    pub offers: Mutex<VecDeque<install::Held>>,
    /// One install, update or remove at a time.
    pub install_lock: Mutex<()>,
    /// Layer ids each running plugin offers. Test hook.
    pub offered_layers: Mutex<BTreeMap<String, Vec<String>>>,
    /// The panels each running plugin offers: id, title, and whether the
    /// app's Menu lists it.
    pub offered_panels: Mutex<BTreeMap<String, Vec<OfferedPanel>>>,
    /// The buttons running plugins put on the chart.
    pub buttons: chart_buttons::Buttons,
    /// The buttons each running plugin has on a tapped place.
    pub place_buttons: Mutex<BTreeMap<String, place_buttons::Offered>>,
    /// Each running plugin's settings schema, for the settings the person
    /// saves while it runs.
    pub schemas: Mutex<BTreeMap<String, String>>,
    /// Reads of marks, routes, tracks and variation (the engine's).
    pub nav: Option<Arc<dyn services::NavSource>>,
    /// Test hook: a second place for plugin log lines.
    pub log_sink: Mutex<Option<LogSink>>,
    /// Test hook: the free space, in bytes, in place of the disk's.
    pub free_space: Mutex<Option<FreeSpace>>,
    /// The Menu panels of plugins the engine stopped or turned off, so the
    /// app can say why they are gone.
    pub stopped_panels: Mutex<BTreeMap<String, Vec<OfferedPanel>>>,
    /// The panels plugins sent. Read by the app's calls; written by the
    /// supervisor, each under the store's own short lock (never `core`).
    pub panels: panels::Panels,
    /// The jobs people started in panels, for the chart. Under its own short
    /// lock.
    pub jobs: jobs::Jobs,
    /// The vector layers plugins sent, with their own draw-list cache and
    /// tile workers (plan Task 14). The supervisor stores into it; tiles
    /// are built on the workers; nothing here takes `core`.
    pub layers: layers::Layers,
    /// Notice rates and the latest notices shown.
    pub notices: notices::Notices,
    /// Changes plugins propose, waiting for a person (plan Task 12).
    pub drafts: Arc<crate::drafts::Drafts>,
    /// What people did in panels, waiting for each plugin (at most
    /// [`UI_QUEUE_MAX`] each); sent as `Call::Ui`, one call at a time.
    pub ui: Mutex<BTreeMap<String, VecDeque<UiCall>>>,
    /// The network broker's workers.
    pub fetches: Arc<net::FetchPool>,
    /// The file workers: every plugin's storage and picked-file work, the
    /// field store's work, and the opening of data folders (never on the
    /// supervisor's thread).
    pub file_pool: Arc<net::FetchPool>,
    /// The chart worker (`chart-query`): CPU work, a thread of its own.
    pub chart_pool: Arc<net::FetchPool>,
    /// The `chart-query` service; `None` when the engine gave no charts.
    pub charts: Option<Arc<chart_query::ChartQuery>>,
    /// The field store (G15): gridded data plugins publish.
    pub fields: Arc<fields::FieldStore>,
    /// The chart time the person chose; `None` is "now" (see
    /// [`chart_time`]).
    pub chart_time: Mutex<Option<i64>>,
    /// The field tile cache (Task B3).
    pub field_render: field_render::FieldRender,
    /// How many picked files each plugin has open (the supervisor keeps
    /// them; this is its count, for the tests).
    #[cfg(feature = "test-hooks")]
    pub picked_open: Mutex<BTreeMap<String, usize>>,
    /// The quota count of each plugin (for the tests to compare with the
    /// disk).
    #[cfg(feature = "test-hooks")]
    pub quota_cells: Mutex<BTreeMap<String, Arc<services::QuotaCell>>>,
    /// Test hook: see [`PluginHooks::storage_hook`].
    #[cfg(feature = "test-hooks")]
    pub storage_hook: Option<StorageHook>,
    /// The disk is nearly full (set by the supervisor, read by downloads).
    pub disk_low: AtomicBool,
    /// What tests changed about the broker (all defaults in a build
    /// without the `test-hooks` feature).
    pub net_knobs: net::Knobs,
    /// The project keys a test put in place of the shipped ones.
    #[cfg(feature = "test-hooks")]
    pub project_keys: Option<package::ProjectKeys>,
}

impl Shared {
    /// The project keys in force: the test hook's, else the shipped ones.
    /// Without the `test-hooks` feature only the shipped ones exist.
    pub(crate) fn project_keys(&self) -> &package::ProjectKeys {
        #[cfg(feature = "test-hooks")]
        if let Some(k) = self.project_keys.as_ref() {
            return k;
        }
        package::ProjectKeys::shipped()
    }
}

/// Why a plugin is stopped when the disk is nearly full.
pub(crate) const DISK_LOW_REASON: &str = "The disk is nearly full";

/// A Menu panel of a plugin the engine stopped or turned off.
#[derive(Debug, Clone, PartialEq)]
pub struct StoppedPanel {
    pub plugin: String,
    pub panel: String,
    pub title: String,
    /// `Stopped`, `TurnedOff` or, while it loads again, `Starting`.
    pub state: PluginState,
    /// Stopped because storage is nearly full: it comes back by itself.
    pub low_storage: bool,
}

/// An offered panel: id, title, listed in the Menu.
pub(crate) type OfferedPanel = (String, String, bool);

/// A person's action in a panel: panel, node, what they did.
#[derive(Debug, Clone)]
pub(crate) struct UiCall {
    pub panel: String,
    pub node: String,
    pub action: UiAction,
    /// A press on a button that says it saves a route (see
    /// `Panels::check_press`).
    pub saves: bool,
}

/// Actions waiting for one plugin (spec §6.6: the event queue is 64).
pub(crate) const UI_QUEUE_MAX: usize = 64;

/// The plugin system. `Send + Sync`; every method returns without waiting
/// for a host.
pub struct PluginManager {
    pub(crate) shared: Arc<Shared>,
    launcher: Option<Arc<dyn HostLauncher>>,
}

impl PluginManager {
    /// Start the plugin system. Never fails: a plugin database that cannot
    /// be opened, or no launcher, gives a manager with plugins off and an
    /// error text in [`PluginsStatus`].
    pub fn start(args: StartArgs) -> Arc<PluginManager> {
        supervisor::start(args)
    }

    /// Stop the threads and kill the hosts. Joins nothing (it may run on a
    /// plugin thread, or while a host is slow to die).
    pub fn shutdown(&self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        self.shared.fetches.close();
        self.shared.file_pool.close();
        self.shared.chart_pool.close();
        self.shared.inbox.close();
        if let Some(l) = &self.launcher {
            l.kill(HostKind::Gpl);
            l.kill(HostKind::Other);
        }
    }

    pub(crate) fn from_parts(shared: Arc<Shared>, launcher: Option<Arc<dyn HostLauncher>>) -> Self {
        PluginManager { shared, launcher }
    }

    pub fn states(&self) -> Vec<(String, PluginState)> {
        lock(&self.shared.states)
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    pub fn status(&self) -> PluginsStatus {
        lock(&self.shared.status).clone()
    }

    /// `Shared::metered` changed: the supervisor looks at it now.
    pub(crate) fn metered_changed(&self) {
        self.shared.inbox.wake();
    }

    pub fn set_foreground(&self, fg: bool) {
        self.shared.foreground.store(fg, Ordering::SeqCst);
        self.shared.inbox.wake();
    }

    /// Store the chart time and tell the plugins that want it.
    pub fn set_chart_time(&self, utc_ms: Option<i64>) {
        *lock(&self.shared.chart_time) = utc_ms;
        // The command only wakes the supervisor, which reads the value; if
        // the queue is full the next command or a plugin start still sees it.
        if !self.shared.inbox.push_ctl(supervisor::Cmd::ChartTime) {
            static LOGGED: AtomicBool = AtomicBool::new(false);
            if !LOGGED.swap(true, Ordering::Relaxed) {
                eprintln!("dhruva: the plugin control queue is full; a chart time change waits");
            }
        }
    }

    #[cfg(feature = "test-hooks")]
    pub(crate) fn wake_chart_time(&self) {
        self.shared.inbox.push_ctl(supervisor::Cmd::ChartTime);
    }

    pub fn set_colour_mode(&self, mode: ColourModeKind) {
        self.shared.layers.set_night(mode == ColourModeKind::Night);
        self.shared.inbox.push_ctl(supervisor::Cmd::Colour(mode));
    }

    pub fn turn_on(&self, id: &str) -> bool {
        self.shared
            .inbox
            .push_ctl(supervisor::Cmd::TurnOn(id.to_string()))
    }

    /// A draft of this plugin was approved, dismissed or expired. The plugin
    /// is told if it is running; else nothing is sent.
    pub(crate) fn draft_result(&self, id: &str, draft: String, approved: bool) -> bool {
        self.shared.inbox.push_ctl(supervisor::Cmd::DraftResult {
            plugin: id.to_string(),
            draft,
            approved,
        })
    }

    pub fn settings_changed(&self, id: &str, json: String) -> bool {
        self.shared
            .inbox
            .push_ctl(supervisor::Cmd::Settings(id.to_string(), json))
    }

    /// An installed or updated plugin: unload the old one, load the new.
    pub(crate) fn reload(&self, id: &str) -> bool {
        self.shared
            .inbox
            .push_ctl(supervisor::Cmd::Reload(id.to_string()))
    }

    pub(crate) fn forget(&self, id: &str) -> bool {
        self.shared
            .inbox
            .push_ctl(supervisor::Cmd::Remove(id.to_string()))
    }

    pub(crate) fn turn_off(&self, id: &str) -> bool {
        self.shared
            .inbox
            .push_ctl(supervisor::Cmd::TurnOff(id.to_string()))
    }

    pub(crate) fn set_master(&self, on: bool) -> bool {
        self.shared.inbox.push_ctl(supervisor::Cmd::Master(on))
    }

    /// A person picked a file (or cancelled) for a pending `PickFile`.
    pub(crate) fn file_picked(
        &self,
        req: u64,
        result: Result<Option<files::Picked>, dhruva_plugin_protocol::HostError>,
    ) -> bool {
        self.shared
            .inbox
            .push_ctl(supervisor::Cmd::Picked { req, result })
    }

    /// Tell a plugin's running job to stop. A message of its own to the
    /// host, not a call: it never waits behind the call that runs the job.
    pub(crate) fn cancel_job(&self, id: &str, job: u64) -> bool {
        self.shared.inbox.push_ctl(supervisor::Cmd::CancelJob {
            plugin: id.to_string(),
            job,
        })
    }

    /// Picked files the plugin has open in the engine. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn picked_open(&self, id: &str) -> usize {
        lock(&self.shared.picked_open).get(id).copied().unwrap_or(0)
    }

    /// Nothing runs or waits on the file workers. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn file_pool_idle(&self) -> bool {
        self.shared.file_pool.idle()
    }

    /// The bytes the plugin's quota count holds. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn quota_stored(&self, id: &str) -> Option<u64> {
        lock(&self.shared.quota_cells).get(id).map(|c| c.stored())
    }

    /// The `chart-query` service (tests).
    pub fn chart_query(&self) -> Option<Arc<chart_query::ChartQuery>> {
        self.shared.charts.clone()
    }

    /// Nothing runs or waits on the chart worker. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn chart_pool_idle(&self) -> bool {
        self.shared.chart_pool.idle()
    }

    /// Chart calls of a plugin that run and wait. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn chart_counts(&self, id: &str) -> (usize, usize) {
        self.shared.chart_pool.counts(id)
    }

    /// File tasks of a plugin that run and wait. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn file_counts(&self, id: &str) -> (usize, usize) {
        self.shared.file_pool.counts(id)
    }

    /// Requests of a plugin the broker runs and holds back. Test hook.
    pub fn fetch_counts(&self, id: &str) -> (usize, usize) {
        self.shared.fetches.counts(id)
    }

    /// The store changed (a permission was revoked): look again.
    pub(crate) fn sync(&self) -> bool {
        self.shared.inbox.push_ctl(supervisor::Cmd::Sync)
    }

    pub(crate) fn host_memory(&self, kind: HostKind) -> Option<HostMemory> {
        self.launcher.as_ref().and_then(|l| l.memory(kind))
    }

    /// Wait until the supervisor has handled everything sent to it before
    /// this call and has looked at its timers. Test hook.
    pub fn barrier(&self) {
        if !self.shared.supervised.load(Ordering::SeqCst) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        if self.shared.inbox.push_ctl(supervisor::Cmd::Barrier(tx)) {
            let _ = rx.recv_timeout(Duration::from_secs(10));
        }
    }

    /// Pings the supervisor has sent. Test hook.
    pub fn pings(&self) -> u64 {
        self.shared.pings.load(Ordering::SeqCst)
    }

    /// Pongs the supervisor has handled. Test hook.
    pub fn pongs(&self) -> u64 {
        self.shared.pongs.load(Ordering::SeqCst)
    }

    /// A line to standard error and the test sink (for callers that are not
    /// the supervisor).
    pub(crate) fn log_line(&self, line: &str) {
        eprintln!("{line}");
        let sink = lock(&self.shared.log_sink).clone();
        if let Some(f) = sink {
            f(line);
        }
    }

    /// The field store: for the engine's own drawing and reads.
    pub fn fields(&self) -> &Arc<fields::FieldStore> {
        &self.shared.fields
    }

    pub(crate) fn store(&self) -> Option<&Arc<PluginStore>> {
        self.shared.store.as_ref()
    }
}
